#!/bin/bash
# The web apps test (docs/WEBAPPS.md, docs/TESTS.md): a web app package
# (Kind: webapp) for a test site served over HTTPS from the host, its
# Scope https://10.0.2.2:PORT/app/, its Sign-In https://10.0.2.2:PORT/signin/,
# and an outside site https://10.0.2.2:PORT/outside/. Checks:
#   0. Guacable (com.guacable.app), preinstalled, is installed at the start;
#   1. the package installs (rpg install, a file built here by rpg build);
#      Applications lists it (launcher --list), started by appctl;
#   2. started (appctl webapp ID): its window, the start page, no address
#      bar, the toolbar in its Theme-Color, its icon on the panel;
#   3. a link inside the Scope stays in the window; a link outside opens
#      the web browser (a new browser window), the app's page unchanged;
#   4. a Sign-In address loads in the app window and its redirect back into
#      the Scope stays there, through a third address as Google's does
#      (accounts/SetSID: G5, 2026-12-22);
#   5. a cookie set in the app is not the browser's, and one set in the
#      browser is not the app's;
#   6. bridge.js ran on the app's page (with navigator.standalone and
#      display-mode: standalone), and not on the sign-in provider's;
#   7. started a second time: the same window comes forward, no other;
#   8. quit and started again: still signed in (its cookie kept), the
#      window's size kept.
# Exit status 0 if all is well.
#
#   scripts/run-webapp-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, python3, openssl and cargo (rpg
# is built for the host to make the package).
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy python3 openssl cargo; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
W=$(mktemp -d)
trap 'kill $Q $SRV 2>/dev/null; rm -rf "$W"' EXIT
Q=""
SRV=""

# rpg for the host, to build the test's package
( cd userspace/rust/rpg && cargo build --quiet --target x86_64-unknown-linux-gnu ) || { echo "rpg did not build for the host"; exit 2; }
RPG=userspace/rust/rpg/target/x86_64-unknown-linux-gnu/debug/rpg

dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
echo desktop nowelcome > "$W/cmdline.txt"
mcopy -i "$W/boot.img" "$W/cmdline.txt" ::/EFI/BOOT/cmdline.txt

# The test CA and the site's certificate (for 10.0.2.2)
mkdir -p "$W/www"
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=Rustica web apps test CA" \
    -keyout "$W/ca.key" -out "$W/www/ca.pem" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj "/CN=10.0.2.2" -keyout "$W/srv.key" -out "$W/srv.csr" 2>/dev/null
printf 'subjectAltName=IP:10.0.2.2\nbasicConstraints=CA:FALSE\n' > "$W/ext.cnf"
openssl x509 -req -in "$W/srv.csr" -CA "$W/www/ca.pem" -CAkey "$W/ca.key" -CAcreateserial -days 2 \
    -extfile "$W/ext.cnf" -out "$W/srv.pem" 2>/dev/null

# The sites (HTTPS): the app's pages under /app/, the sign-in provider's
# under /signin/, another site's under /outside/ and /web/. Colours say
# what a page saw: the bridge, its cookies
python3 - "$W" > "$W/ports" 2>"$W/www.log" <<'PY' &
import functools, http.server, ssl, sys, threading
W = sys.argv[1]
def block(colour, h=70, inner='', href=None, ident=None):
    tag = 'a' if href else 'div'
    return '<%s %s%s style="display:block;width:420px;height:%dpx;background:#%s">%s</%s>' % (
        tag, ('href="%s" ' % href) if href else '', ('id="%s"' % ident) if ident else '', h, colour, inner, tag)
BRIDGE_JS = ("<script>var ok = !!(window.TestNative && TestNative.isRustica()) && navigator.standalone === true"
             " && window.matchMedia('(display-mode: standalone)').matches;"
             " document.getElementById('b').style.background = ok ? '#c08020' : '#444444';</script>")
class H(http.server.SimpleHTTPRequestHandler):
    def page(self, body, bg, cookie=None, code=200, location=None, refresh=None):
        head = '<meta http-equiv="refresh" content="1;url=%s">' % refresh if refresh else ''
        data = ('<!doctype html><html><head><title>Rxtest</title>%s</head><body style="margin:0;background:#%s">%s</body></html>' % (head, bg, body)).encode()
        self.send_response(code)
        if cookie:
            self.send_header('Set-Cookie', cookie + '; Max-Age=3600; Path=/; Secure')
        if location:
            self.send_header('Location', location)
        self.send_header('Content-Type', 'text/html')
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def who(self):
        c = self.headers.get('Cookie', '')
        app, web = 'app=1' in c, 'web=1' in c
        return 'ff00ff' if app and web else '20a0b0' if app else 'a02060' if web else '888888'
    def do_GET(self):
        p = self.path.split('?')[0]
        if p in ('/app/', '/app/index.html'):
            self.page(block('444444', ident='b') + block(self.who()) + block('3355aa', href='two.html') +
                      block('aa5533', href='/outside/page.html') + block('d05050', href='/signin/login.html') +
                      block('d0a050', href='login') + BRIDGE_JS, '2a7f62')
        elif p == '/app/two.html':
            self.page('', '3355aa')
        elif p == '/app/signed.html':
            self.page('', '7a2a9e')
        elif p == '/app/login':
            self.page('', 'b0b020', cookie='app=1', refresh='/app/')
        elif p == '/signin/login.html':
            # (red if the app's bridge ran here: it must not)
            self.page(block('e0e040', href='/signin/back') +
                      "<script>if (window.TestNative) document.body.style.background = '#ff0000';</script>", '5050d0')
        elif p == '/signin/back':
            # (as Google's: back through a third address, outside both the
            # Scope and Sign-In, before the app: G5; a navigation of the
            # page's own, as Google's is, so the app's routing sees it:
            # HTTP redirects inside one load are not routed)
            self.page("<script>location.replace('/accounts/SetSID?ssdc=1')</script>", 'ffffff')
        elif p == '/accounts/SetSID':
            self.page('', 'ffffff', code=302, location='/app/signed.html')
        elif p == '/outside/page.html':
            self.page("<script>if (window.TestNative) document.body.style.background = '#ff0000';</script>", '20c0c0')
        elif p == '/web/setcookie':
            self.page('', 'b0b020', cookie='web=1', refresh='/web/whoami')
        elif p == '/web/whoami':
            self.page(block(self.who(), h=300), '777777')
        else:
            return super().do_GET()
F = functools.partial(H, directory=W + '/www')
web = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(http.server.SimpleHTTPRequestHandler, directory=W + '/www'))
webs = http.server.ThreadingHTTPServer(('127.0.0.1', 0), F)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(W + '/srv.pem', W + '/srv.key')
webs.socket = ctx.wrap_socket(webs.socket, server_side=True)
print(web.server_address[1], webs.server_address[1], flush=True)
threading.Thread(target=webs.serve_forever, daemon=True).start()
web.serve_forever()
PY
SRV=$!
for _ in $(seq 50); do [ -s "$W/ports" ] && break; sleep 0.1; done
read -r HP HS < "$W/ports"

# The test's web app: its Scope at the test site's port, an icon of one
# colour (magenta: found on the panel), a bridge
A="$W/test.rustica.webapp"
mkdir -p "$A/RPG"
cat > "$A/webapp" <<EOF
Id: test.rustica.webapp
Name: Rxtest
Summary: the web apps test's site
Version: 1.0
Start-URL: https://10.0.2.2:$HS/app/
Scope: https://10.0.2.2:$HS/app/
Sign-In: https://10.0.2.2:$HS/signin/
Theme-Color: #1B4D1F
Icon: icon.png
Categories: Utility
User-Agent-Append: RxTest/1.0
Bridge: bridge.js
Window-Size: 900x600
Window-Min-Size: 600x400
EOF
echo 'window.TestNative = { isRustica: function () { return true; } };' > "$A/bridge.js"
python3 -c "
import struct, zlib
raw = b''.join(b'\x00' + bytes((0xe0, 0x18, 0x90)) * 64 for _ in range(64))
ch = lambda t, d: struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d))
open('$A/icon.png', 'wb').write(b'\x89PNG\r\n\x1a\n' + ch(b'IHDR', struct.pack('>IIBBBBB', 64, 64, 8, 2, 0, 0, 0)) + ch(b'IDAT', zlib.compress(raw)) + ch(b'IEND', b''))
"
cat > "$A/RPG/control" <<'EOF'
Package: test.rustica.webapp
Version: 1.0-1
Architecture: all
Kind: webapp
Description: the web apps test's site
EOF
chmod 644 "$A/webapp" "$A/bridge.js" "$A/icon.png"
$RPG build "$A" -o "$W/www/t.rpg" || { echo "rpg build of the test web app failed"; exit 2; }

qemu-system-x86_64 -machine q35 -m 1536M -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw,if=none,id=u \
    -device qemu-xhci -device usb-storage,drive=u -device usb-tablet \
    -nic user,model=virtio-net-pci \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
    -qmp unix:"$W/qmp",server,nowait >/dev/null 2>&1 &
Q=$!
python3 - "$W" "$HP" "$HS" <<'PY'
import json, math, re, socket, sys, time
W_DIR, HP, HS = sys.argv[1], sys.argv[2], sys.argv[3]
LOG, MON = W_DIR + '/console.log', W_DIR + '/mon'
ID = 'test.rustica.webapp'
fails = 0

def check(ok, what):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what, flush=True)
    if not ok:
        fails += 1

def connect(path):
    for _ in range(100):
        try:
            c = socket.socket(socket.AF_UNIX)
            c.connect(path)
            return c
        except OSError:
            time.sleep(0.1)
    raise SystemExit('no QEMU socket ' + path)

def mon(cmd):
    c = connect(MON)
    c.recv(4096)
    c.sendall((cmd + '\n').encode())
    time.sleep(0.2)
    c.close()

qmp = connect(W_DIR + '/qmp').makefile('rw')
qmp.readline()
qmp.write(json.dumps({'execute': 'qmp_capabilities'}) + '\n')
qmp.flush()
qmp.readline()

def qmp_events(events):
    qmp.write(json.dumps({'execute': 'input-send-event', 'arguments': {'events': events}}) + '\n')
    qmp.flush()
    qmp.readline()
    time.sleep(0.15)

SW, SH = 1280, 800

def to(x, y):
    qmp_events([{'type': 'abs', 'data': {'axis': 'x', 'value': math.ceil(x * 32767 / (SW - 1))}},
                {'type': 'abs', 'data': {'axis': 'y', 'value': math.ceil(y * 32767 / (SH - 1))}}])

def click(x, y):
    to(x, y)
    qmp_events([{'type': 'btn', 'data': {'down': True, 'button': 'left'}}])
    qmp_events([{'type': 'btn', 'data': {'down': False, 'button': 'left'}}])
    time.sleep(0.3)

def log():
    try:
        return open(LOG, 'rb').read().decode('latin1')
    except OSError:
        return ''

def wait(pat, t, start=0):
    end = time.time() + t
    while time.time() < end:
        m = re.search(pat, log()[start:])
        if m:
            return m
        time.sleep(0.3)
    return None

NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', ':': 'shift-semicolon',
         '&': 'shift-7', '>': 'shift-dot', '<': 'shift-comma', '|': 'shift-backslash', '_': 'shift-minus', '=': 'equal',
         '"': 'shift-apostrophe', "'": 'apostrophe', '#': 'shift-3', '$': 'shift-4', '(': 'shift-9', ')': 'shift-0',
         ',': 'comma', '*': 'shift-8', '+': 'shift-equal', '?': 'shift-slash'}

def type_(text):
    for ch in text:
        mon('sendkey ' + ('shift-' + ch.lower() if ch.isupper() else ch if ch.isalnum() else NAMES[ch]))

def console(cmd, settle=2):
    mon('sendkey ctrl-alt-f1')
    time.sleep(1.5)
    n = len(log())
    type_(cmd + '\n')
    wait(re.escape(cmd[-14:]), 120, n)
    time.sleep(settle)
    return n

def desktop():
    mon('sendkey ctrl-alt-f7')
    time.sleep(1.5)

shot = [0]
def screen():
    shot[0] += 1
    f = '%s/s%d.ppm' % (W_DIR, shot[0])
    mon('screendump ' + f)
    for _ in range(50):
        try:
            d = open(f, 'rb').read()
            if len(d) > SW * SH * 3:
                break
        except OSError:
            pass
        time.sleep(0.2)
    head = d.split(b'\n', 3)
    w, h = map(int, head[1].split())
    return w, h, head[3]

import os
def snap(name):
    if os.environ.get('SHOTS'):
        mon('screendump %s/%s.ppm' % (os.environ['SHOTS'], name)); time.sleep(1)

def count(colour, box=(0, 0, SW, SH), tol=6):
    w, h, data = screen()
    r0, g0, b0 = colour >> 16, (colour >> 8) & 255, colour & 255
    n = 0
    for y in range(box[1], box[3], 2):
        row = data[3 * y * w:3 * (y + 1) * w]
        for x in range(box[0], box[2], 2):
            r, g, b = row[3 * x], row[3 * x + 1], row[3 * x + 2]
            if abs(r - r0) <= tol and abs(g - g0) <= tol and abs(b - b0) <= tol:
                n += 1
    return n * 4

def wait_colour(colour, least, t, box=(0, 0, SW, SH)):
    end = time.time() + t
    n = 0
    while time.time() < end:
        n = count(colour, box)
        if n >= least:
            return n
        time.sleep(2)
    return n

def find(colour, box=(0, 0, SW, SH), tol=8, run=40):
    w, h, data = screen()
    r0, g0, b0 = colour >> 16, (colour >> 8) & 255, colour & 255
    def same(x, y):
        p = 3 * (y * w + x)
        return abs(data[p] - r0) <= tol and abs(data[p + 1] - g0) <= tol and abs(data[p + 2] - b0) <= tol
    for y in range(box[1], box[3]):
        for x in range(box[0], min(box[2], w - run + 1)):
            if same(x, y) and all(same(x + i, y) for i in range(0, run, 4)):
                return x, y
    return None

def press(colour, what):
    """A click on the page's block of that colour (Servo follows the
    pointer once the page has had a click: one on its background first)"""
    bg = find(0x2A7F62)
    if bg:
        click(bg[0] + 600, bg[1] + 30)
        time.sleep(0.5)
    p = find(colour)
    if not p:
        print('  (no %s on the screen)' % what)
        return False
    click(p[0] + 30, p[1] + 25)
    return True

def ended(logf, who):
    n = console('for i in $(seq 60); do grep -q "%s ended" %s && break; sleep 1; done; echo GONE-$((40+2))' % (who, logf), 3)
    wait(r'GONE-42', 90, n)

if not wait(r'rustux.*:.*/root.* > ', 150):
    print('no shell prompt')
    print(log()[-3000:])
    sys.exit(1)
end = time.time() + 120
while time.time() < end and count(0x6E89F8, (0, SH - 30, 50, SH)) < 40:  # the fox of BlackFox
    time.sleep(2)
time.sleep(10)
n0 = len(log())

# The test CA into the system's bundle; the browser installed (it shows
# web apps)
# (first alone: while the browser is unpacked the guest is busy, and keys
# typed then can lose their Shift)
n = console('for i in $(seq 300); do test -f /apps/org.rustica.browser/manifest && break; sleep 1; done; echo BR-$((40+2))', 3)
check(wait(r'BR-42', 320, n) is not None, 'the web browser installed as the system starts')
n = console('for i in $(seq 120); do test -f /run/rpg-preinstall || break; sleep 1; done; '
            'rpg list --apps | grep com.guacable; grep -c Kind:.webapp /apps/com.guacable.app/manifest; echo GU-$((40+2))', 3)
wait(r'GU-42', 150, n)
out = log()[n:]
check(re.search(r'com\.guacable\.app\s+1\.0\.1-1', out) is not None and re.search(r'^1\s*$', out, re.M) is not None,
      'Guacable installed as the system starts (the preinstalled web app)')
# (System Monitor's source, sysinfod: not a web app, but no other test reads it)
n = console('sleep 3; echo P=$(grep -c . /run/sysinfo/processes) $(grep -c sysinfod /run/sysinfo/processes) '
            'D=$(cut -f1 /run/sysinfo/disks | grep -cx /) N=$(grep -c . /run/sysinfo/net) SI-$((40+2))', 3)
m = wait(r'P=(\d+) (\d+) D=(\d+) N=(\d+) SI-42', 30, n)
check(m is not None and int(m.group(1)) > 10 and m.group(2) == '1' and m.group(3) == '1' and int(m.group(4)) >= 1,
      'sysinfod writes /run/sysinfo (processes, disks, net)' + (' (%s)' % m.group(0) if m else ''))
time.sleep(15)
n = console('curltest -o /tmp/ca.pem http://10.0.2.2:%s/ca.pem && cat /tmp/ca.pem >> /etc/ssl/certs/ca-certificates.crt && echo CA-$((40+2))' % HP, 6)
check(wait(r'CA-42', 60, n) is not None, 'the test CA added to the system\'s certificates')

# 1. Installed; Applications lists it
n = console('curltest -o /tmp/t.rpg http://10.0.2.2:%s/t.rpg && rpg install -y /tmp/t.rpg; rpg list --apps | grep %s; '
            'cat /apps/%s/manifest; launcher --list | grep Rxtest; echo INST-$((40+2))' % (HP, ID, ID), 6)
wait(r'INST-42', 120, n)
out = log()[n:]
check(re.search(r'test\.rustica\.webapp\s+1\.0-1', out) is not None, 'rpg installed the web app package (rpg list --apps)')
check('Kind: webapp' in out and 'Icon: icon.png' in out and 'Exec' not in out.split('manifest')[-1].split('launcher --list')[0],
      'its manifest (made by rpg build): Kind: webapp, its icon, no Exec')
check(re.search(r'Rxtest\t%s\t\w+\t/bin/appctl run %s' % (re.escape(ID), re.escape(ID)), out) is not None,
      'Applications lists it, started by appctl run')

# 2. Its window
console('appctl webapp %s > /tmp/app.log 2>&1 &' % ID)
desktop()
home = wait_colour(0x2A7F62, 30000, 90)
check(home >= 30000, 'the app\'s window shows its start page (%d pixels of #2a7f62)' % home)
snap('app')
p = find(0x2A7F62)
if p:
    bar = (p[0], max(0, p[1] - 30), p[0] + 800, p[1] - 4)
    tint = count(0x1B4D1F, bar, 10)
    check(tint >= 8000, 'the toolbar in its Theme-Color #1b4d1f (%d pixels)' % tint)
    # (a browser window's address bar: a field of the theme's on the
    # toolbar, and tabs above it; an app window has only the slim bar)
    above = count(0x1B4D1F, (p[0], max(0, p[1] - 80), p[0] + 800, max(0, p[1] - 40)), 10)
    check(above < 2000, 'one slim toolbar, no tab strip or address bar above the page (%d pixels of the tint above it)' % above)
bridge = wait_colour(0xC08020, 9000, 20)
check(bridge >= 9000, 'the bridge ran on the app\'s page, with navigator.standalone and display-mode: standalone (%d pixels of #c08020)' % bridge)
icon = count(0xE01890, (0, SH - 52, SW, SH), 12)
check(icon >= 60, 'the app\'s icon on the panel (%d pixels of its magenta)' % icon)

# 3. Inside the Scope: stays; outside: the web browser
press(0x3355AA, 'the link inside the Scope')
two = wait_colour(0x3355AA, 100000, 30)
check(two >= 100000, 'a link inside the Scope stays in the window (%d pixels of #3355aa)' % two)
mon('sendkey alt-left')
check(wait_colour(0xAA5533, 9000, 30) >= 9000, 'Back to the start page')
press(0xAA5533, 'the link outside the Scope')
out_page = wait_colour(0x20C0C0, 100000, 90)
check(out_page >= 100000, 'a link outside the Scope opens the web browser (its window: %d pixels of #20c0c0)' % out_page)
snap('outside')
mon('sendkey alt-f4')
time.sleep(3)
ended('/tmp/app.log', 'org.rustica.browser')
desktop()
still = count(0xAA5533)
check(still >= 9000, 'the app\'s page unchanged after it (%d pixels of its link)' % still)

# 4. Sign-in: in the window, the redirect back too
press(0xD05050, 'the sign-in link')
signin = wait_colour(0x5050D0, 100000, 30)
check(signin >= 100000, 'a Sign-In address loads in the app window (%d pixels of #5050d0)' % signin)
red = count(0xFF0000)
check(red < 2000, 'the bridge did not run on the sign-in provider\'s page (%d red pixels)' % red)
p = find(0xE0E040)
if p:
    click(p[0] + 30, p[1] + 25)
back = wait_colour(0x7A2A9E, 100000, 30)
check(back >= 100000, 'its redirect back into the Scope, through a third address, stays in the window (%d pixels of #7a2a9e)' % back)
n = console('grep -c "part of the sign-in, stays: https://10.0.2.2:%s/accounts/SetSID" /tmp/app.log; grep -c "outside the scope: .*SetSID" /tmp/app.log; echo SG-$((40+2))' % HS, 3)
m = wait(r'(\d+)\s+(\d+)\s+SG-42', 20, n)
check(m is not None and int(m.group(1)) >= 1 and m.group(2) == '0',
      'the sign-in\'s third address (SetSID) stayed in the app, not sent to the web browser (G5; %s)' % (str(m.groups()) if m else '?'))
desktop()

# 5. Cookies apart
mon('sendkey alt-home')
wait_colour(0xD0A050, 9000, 30)
press(0xD0A050, 'the sign-in (cookie) link')
app_only = wait_colour(0x20A0B0, 9000, 40)
check(app_only >= 9000, 'signed in to the app: its cookie sent back (%d pixels of #20a0b0)' % app_only)
console('browser https://10.0.2.2:%s/web/setcookie > /tmp/web.log 2>&1 &' % HS)
desktop()
web_only = wait_colour(0xA02060, 60000, 90)
check(web_only >= 60000, 'the web browser has its own cookie, not the app\'s (%d pixels of #a02060)' % web_only)
both = count(0xFF00FF)
check(both < 2000, 'nor both (%d pixels of #ff00ff)' % both)
mon('sendkey alt-f4')
time.sleep(3)
ended('/tmp/web.log', 'org.rustica.browser')
desktop()
p = find(0x2A7F62)
if p:
    click(p[0] + 600, p[1] + 30)
mon('sendkey alt-home')
time.sleep(4)
again = wait_colour(0x20A0B0, 9000, 30)
check(again >= 9000 and count(0xFF00FF) < 2000, 'the app has not the browser\'s cookie (%d pixels of #20a0b0)' % again)

# 7. Started again: its window forward
n = console('appctl webapp %s > /tmp/app2.log 2>&1; cat /tmp/app2.log; echo TWO-$((40+2))' % ID, 4)
wait(r'TWO-42', 30, n)
check('its window brought forward' in log()[n:], 'started again, appctl brings its window forward (and starts none)')
desktop()

# 8. Quit, started again: signed in, its size kept (the window tiled to
# fill the screen, Super+T, before it quits)
mon('sendkey meta_l-t')
time.sleep(4)
mon('sendkey ctrl-q')
ended('/tmp/app.log', ID)
desktop()
mon('sendkey meta_l-t')
time.sleep(2)
n = console('appctl webapp %s > /tmp/app3.log 2>&1 &' % ID)
desktop()
kept = wait_colour(0x20A0B0, 9000, 90)
check(kept >= 9000, 'quit and started again: still signed in (%d pixels of #20a0b0)' % kept)
snap('again')

n = console('cat /tmp/app.log /tmp/app3.log | grep -E "appctl|browser: (app|user agent|start)" | grep -v WARN | head -40; '
            'ls -d /root/.local/share/apps/%s/browser/servo; logs | grep -E "brought forward|asked to come forward" | tail -5; echo END-$((40+2))' % ID, 4)
wait(r'END-42', 30, n)
out = log()[n:]
check('appctl: started %s (a web app, in org.rustica.browser\'s sandbox' % ID in out, 'appctl started it in the browser\'s sandbox')
check(re.search(r'browser: user agent .*RxTest/1\.0', out) is not None, 'its user agent: the browser\'s with User-Agent-Append at the end')
check(re.search(r'appctl: %s: opens https://10\.0\.2\.2:%s/outside/page\.html in the web browser' % (re.escape(ID), HS), out) is not None,
      'the outside link went to the web browser through appctl')
check('/signin/' not in ''.join(l for l in out.splitlines() if 'in the web browser' in l), 'no sign-in address went to the web browser')
check('/root/.local/share/apps/%s/browser/servo' % ID in out and 'No such file' not in out, 'its own profile in ~/.local/share/apps/%s/browser' % ID)
check('brought forward (by itself)' in out, 'the compositor brought the window forward at its asking')
m = re.findall(r'browser: app %s "Rxtest" (\d+)x(\d+)' % re.escape(ID), out)
check(len(m) >= 2 and m[0] == ('900', '600') and int(m[-1][0]) > 1000,
      'the window\'s size: 900x600 from the webapp file, then the size it had (%s)' % m)
if fails:
    print(out[-3000:])
sys.exit(1 if fails else 0)
PY
r=$?
[ $r = 0 ] && echo "run-webapp-test: all checks passed" || echo "run-webapp-test: some checks failed"
exit $r

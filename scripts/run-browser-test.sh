#!/bin/bash
# The web browser test (phase W, docs/BROWSER.md, docs/TESTS.md): NetSurf
# on the Rustica desktop in QEMU, against web servers on the host (QEMU's
# user networking reaches the host as 10.0.2.2). Checks:
#   0. NetSurf is an app (org.rustica.browser), installed as the system
#      starts, and the default browser (/bin/browser starts it);
#   1. a page over HTTP: NetSurf's window, the page's colours and its text
#      in the fonts (the heading and a box in colours of their own); the
#      pointer over a link is the hand;
#   2. a click on a link to a file downloads it into ~/Downloads, the same
#      bytes as on the host (sha256), and the status line says so;
#   3. typing a URL into the address bar (the keyboard's text) loads a page
#      over HTTPS, its certificate from a test CA the script makes (added to
#      the system's bundle from the console);
#   4. a local file opened by its path (as Files opens one);
#   5. libcurl's own checks (curltest): an unknown CA refused;
#   6. a page whose body scrolls (overflow on body) has one scrollbar, the
#      window's, not a second inside it;
#   7. a heavy page (160 pictures from 40 host names) loads, the network
#      still answering after it;
#   8. hundreds of sockets open at once;
#   9. JavaScript: scripts run, change the page after it was laid out
#      (querySelector and friends, timers, a click handler), and
#      XMLHttpRequest fetches from the page's own origin;
#  10. the clipboard: copied in the browser, pasted in another window, and
#      the other way;
#  11. a file upload: the file field asks the system's file chooser, and
#      the form sends the file picked;
#  12. a cookie that lasts is sent again after the browser is restarted;
#  13. Rustica's window around NetSurf (2026-12-04, W2): the start page,
#      zoom (Ctrl+=, Ctrl+0), find in page (Ctrl+F), a bookmark (Ctrl+D)
#      kept in the bookmarks file, tabs (Ctrl+T, Ctrl+W), the address bar's
#      suggestions from the addresses visited (kept from an earlier run),
#      words typed there searched for, full screen (F11);
#  14. WF2: the right-click menu (Copy link address), a middle click to a
#      tab behind, the library (Ctrl+J, Ctrl+H), Ctrl+Shift+T, Ctrl+U;
#      (B1, 2026-12-21) a page that cancels contextmenu gets the right
#      click, and the browser's menu does not open over it;
#  15. WF3: zoom kept per site, the site's menu, the settings clearing
#      browsing data, a private window, the tabs back after a crash.
# Exit status 0 if all is well.
#
#   scripts/run-browser-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, python3, openssl, gcc and the
# C library built (userspace/build.sh: userspace/build/libc.a). No root:
# the test's DNS server listens on a high port of the host and a relay in
# the guest (scripts/test-progs/dnsrelay.c, fetched over the test's HTTP)
# answers on the guest's port 53 (2026-12-19).
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy python3 openssl gcc; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
W=$(mktemp -d)
trap 'kill $Q $SRV 2>/dev/null; rm -rf "$W"' EXIT
Q=""
SRV=""

# The boot medium (the kernel holds the system and its apps: about 180 MB)
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
echo desktop nowelcome > "$W/cmdline.txt"
mcopy -i "$W/boot.img" "$W/cmdline.txt" ::/EFI/BOOT/cmdline.txt

# The guest's DNS relay (a test's program, not the system's): built as
# userspace/build.sh builds a program, against the C library built there
U=userspace
[ -f $U/build/libc.a ] && [ -f $U/build/libc/crt0.o ] || { echo "the C library is not built (userspace/build.sh)"; exit 2; }
mkdir -p "$W/www"
gcc -std=gnu11 -O2 -Wall -Wextra -Werror -ffreestanding -fno-stack-protector -fno-pie -fno-pic -fno-asynchronous-unwind-tables -nostdinc \
    -isystem "$(gcc -print-file-name=include)" -isystem $U/libc/include -c scripts/test-progs/dnsrelay.c -o "$W/dnsrelay.o" &&
    gcc -static -nostdlib -no-pie -Wl,--build-id=none -Wl,-z,noseparate-code -T $U/libc/rustux.ld \
        $U/build/libc/crt0.o "$W/dnsrelay.o" $U/build/libc.a "$(gcc -print-libgcc-file-name)" -o "$W/www/dnsrelay" ||
    { echo "dnsrelay did not build"; exit 2; }

# The web: a page, a file to download, the test CA; and over HTTPS a
# second page, its certificate for 10.0.2.2 from that CA
mkdir -p "$W/www"
cat > "$W/www/index.html" <<'EOF'
<!doctype html><html><head><title>Rustica browser test</title>
<style>body{font-family:sans-serif;background:#fff;margin:20px} h1{color:#3456cd}
.box{background:#12ab34;width:240px;height:80px}</style></head>
<body><h1>Rustica browser test</h1><p>Plain, <b>bold</b>, <i>italic</i>, <code>mono</code>.</p>
<div class="box"></div><p style="font-size:28px"><a href="big.zip">Download the file</a></p></body></html>
EOF
cat > "$W/www/secure.html" <<'EOF'
<!doctype html><html><head><title>Secure</title></head>
<body style="background:#ab12cd"><h1 style="color:#fff">Over HTTPS</h1></body></html>
EOF
head -c 2500000 /dev/urandom > "$W/www/big.zip"
python3 -c "print('<html><head><style>body{overflow-y:scroll;background:#ab12cd;margin:0}</style></head><body>' + ''.join('<p>Line %d</p>' % i for i in range(200)) + '</body></html>')" > "$W/www/scroll.html"
# A heavy page, as a news portal's: 160 pictures from 40 host names, over
# connections kept open (HTTP/1.1), then another site (heavy.html's port
# comes from the server below, so it is written there)
python3 -c "
import struct, zlib
def png(c):
    raw = b''.join(b'\x00' + bytes(c) * 16 for _ in range(16))
    ch = lambda t, d: struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d))
    return b'\x89PNG\r\n\x1a\n' + ch(b'IHDR', struct.pack('>IIBBBBB', 16, 16, 8, 2, 0, 0, 0)) + ch(b'IDAT', zlib.compress(raw)) + ch(b'IEND', b'')
open('$W/www/img.png', 'wb').write(png((200, 120, 40)))
# (B8) a picture only for those signed in: served with the cookie only
open('$W/member.png', 'wb').write(png((60, 180, 140)))
"
echo '<html><body style="background:#2468ac;margin:0"><h1>After</h1></body></html>' > "$W/www/after.html"
echo '<html><body style="background:#888888;margin:0"><img src="/member.png" style="display:block;width:400px;height:300px"></body></html>' > "$W/www/memberimg.html"
# (M-rv, M-ad) an article among a site's menus and sidebars, with an ad
# from a host the test's blocklist names
python3 -c "
para = ' '.join(['The fox ran over the frozen river and the hills beyond it, where the snow was deep.'] * 6)
open('$W/www/article.html', 'w').write('<html><head><title>An article</title></head><body style=\"margin:0;background:#5b2a86\">'
  + '<nav style=\"background:#123456;height:80px\"><a href=/>Home</a> <a href=/>News</a></nav>'
  + '<div style=\"float:right;width:200px;background:#654321\">' + '<a href=/>Related</a> ' * 20 + '</div>'
  + '<article style=\"background:#5b2a86;color:white\"><h1>The fox and the river</h1>' + ''.join('<p>%s</p>' % para for _ in range(8)) + '</article>'
  + '<img src=\"http://10.0.2.3:1/ad.png\" width=300 height=250></body></html>')
"
# (B7) a drop zone, as upload pages have: the file dropped read back
cat > "$W/www/dropzone.html" <<'EOF'
<!doctype html><html><body style="margin:0"><div id="z" style="height:100vh;background:#3a6ea5">Drop a file here</div>
<script>
var z = document.getElementById('z');
z.addEventListener('dragover', function (e) { e.preventDefault(); });
z.addEventListener('drop', function (e) {
  e.preventDefault();
  var f = e.dataTransfer && e.dataTransfer.files[0];
  if (!f) return;
  var r = new FileReader();
  r.onload = function () { if (f.name === 'dropped.txt' && r.result.indexOf('dropped note') === 0) z.style.background = '#c86432'; };
  r.readAsText(f);
});
</script></body></html>
EOF
# (B1, 2026-12-21) a page with a menu of its own: it cancels contextmenu
cat > "$W/www/ownmenu.html" <<'EOF'
<html><body style="background:#2468ac;margin:0;height:100vh" oncontextmenu="event.preventDefault(); document.body.style.background='#ab12cd'"><h1>Own menu</h1></body></html>
EOF
# JavaScript (2026-11-30, W2a): a script that runs as the page is parsed
# (the box turns green), what most scripts use that NetSurf's bindings lack
# (the polyfills: querySelector and the rest; a blue box), a timer that adds
# an element (purple), a click handler (the green box turns red)
cat > "$W/www/js.html" <<'JS'
<!doctype html><html><head><title>Scripted</title></head><body style="margin:0">
<!-- small: the browser's window cascades and may reach below the screen -->
<div id="a" style="height:120px;background:#ffffff">No script ran</div>
<div class="box other" style="font-size:8px;line-height:9px"><p style="margin:0">One</p><p style="margin:0">Two <span data-k="v">here</span></p><p style="margin:0">Three</p></div>
<div id="c" style="height:20px">querySelector not run</div>
<div id="x" style="height:20px">XMLHttpRequest not done</div>
<div id="idb" style="height:10px"></div>
<script>
var t = document.querySelector('div.box > p:nth-child(2) span[data-k=v]');
localStorage.setItem('k', 'stored');
if (t && document.querySelectorAll('.box p').length === 3 && document.getElementsByClassName('box other').length === 1 &&
    t.closest('.box') === document.querySelector('.box') && t.matches('p span') && localStorage.getItem('k') === 'stored' &&
    document.querySelector('.box').children.length === 3) {
    document.getElementById('c').setAttribute('style', 'height:60px;background:#2050d0');
}
try {
    var b = document.querySelector('.box');
    console.log('querySelector checks: ' + [!!t, document.querySelectorAll('.box p').length,
        document.getElementsByClassName('box other').length, !!t && t.closest('.box') === b,
        !!t && t.matches('p span'), localStorage.getItem('k'), b ? b.children.length : -1].join(' '));
} catch (e) { console.log('querySelector checks failed: ' + e); }
</script>
<script>
var got = null, other = 'pending';
var r = new XMLHttpRequest();
r.onload = function () {
    got = [r.status, r.readyState, /After/.test(r.responseText), /html/.test(r.getResponseHeader('Content-Type') || '')];
    console.log('XMLHttpRequest: ' + got.join(' ') + ', another origin: ' + other);
    done();
};
r.open('GET', 'after.html?xhr=1');
r.send();
var o = new XMLHttpRequest();
o.onerror = function () { other = 'refused'; done(); };
o.onload = function () { other = 'loaded'; done(); };
o.open('GET', location.protocol + '//' + location.hostname + ':1/');
o.send();
function done() {
    if (got && got[0] === 200 && got[1] === 4 && got[2] && got[3] && other === 'refused' && location.protocol === 'http:') {
        document.getElementById('x').setAttribute('style', 'height:60px;background:#c08020');
    }
}
</script>
<script>
var a = document.getElementById('a');
a.setAttribute('style', 'height:120px;background:#208040');
a.textContent = 'Script ran';
a.addEventListener('click', function () { a.setAttribute('style', 'height:120px;background:#c02040'); });
setTimeout(function () {
    var d = document.createElement('div');
    d.setAttribute('style', 'height:40px;background:#8020c0');
    document.body.insertBefore(d, document.body.firstChild);
}, 500);
</script>
<script>
// (B6) IndexedDB: a database opened, a value stored and read back
try {
  var q = indexedDB.open('rxtest', 1);
  q.onupgradeneeded = function () { q.result.createObjectStore('s'); };
  q.onsuccess = function () {
    var db = q.result, tx = db.transaction('s', 'readwrite');
    tx.objectStore('s').put('kept', 'k');
    tx.oncomplete = function () {
      var g = db.transaction('s').objectStore('s').get('k');
      g.onsuccess = function () { if (g.result === 'kept') document.getElementById('idb').setAttribute('style', 'height:40px;background:#2a9d8f'); };
    };
  };
} catch (e) { console.log('indexedDB: ' + e); }
// (B3) page errors in the browser's log: console.error, and an uncaught one
console.error('rx-page-error-check');
setTimeout(function () { rxNoSuchFunction(); }, 700);
</script>
</body></html>
JS
cat > "$W/www/clip.html" <<'CLIP'
<!doctype html><html><head><title>Clipboard</title></head><body style="margin:0">
<div style="height:60px;background:#3c6e91"></div>
<input id="i" value="from netsurf" style="width:300px;height:30px">
<div id="ok" style="height:20px">not pasted</div>
<script>
setInterval(function () {
    var i = document.getElementById('i');
    if (i.value === 'from wintest') document.getElementById('ok').setAttribute('style', 'height:120px;background:#1a9a6a');
}, 200);
</script>
</body></html>
CLIP
cat > "$W/www/upload.html" <<'UP'
<!doctype html><html><head><title>Upload</title></head><body style="margin:0">
<div style="height:60px;background:#7a4e1c"></div>
<form method="post" action="/upload" enctype="multipart/form-data">
<div style="height:40px"><input type="file" name="f" style="width:300px;height:30px"></div>
<div style="height:40px"><input type="submit" value="Send" style="width:300px;height:30px"></div>
</form>
</body></html>
UP
# Saved passwords (2026-12-09): a sign-in page that fills itself in and
# is sent, the page after it; a second one that turns green when the
# browser has filled in what it kept
cat > "$W/www/login.html" <<'EOF'
<!doctype html><html style="background:#405060"><head><title>Sign in</title></head><body style="margin:0">
<form id="f" action="logged.html" method="get"><input id="u" type="text" name="user"> <input id="p" type="password" name="pw">
<input type="submit" value="Sign in"></form>
<script>setTimeout(function () { document.getElementById('u').value = 'ada'; document.getElementById('p').value = 's3cret';
var f = document.getElementById('f'); if (f.requestSubmit) f.requestSubmit(); else f.submit(); }, 2500);</script>
</body></html>
EOF
echo '<!doctype html><html style="background:#405060"><head><title>Signed in</title></head><body style="margin:0;height:100vh"></body></html>' > "$W/www/logged.html"
cat > "$W/www/login2.html" <<'EOF'
<!doctype html><html style="background:#777777"><head><title>Sign in again</title></head><body style="margin:0">
<form><input id="u" type="text" name="user"> <input id="p" type="password" name="pw"></form>
<script>function look() { if (document.getElementById('u').value === 'ada' && document.getElementById('p').value === 's3cret')
document.documentElement.style.background = '#30a060'; } setInterval(look, 500);</script>
</body></html>
EOF
SUM=$(sha256sum < "$W/www/big.zip" | cut -d' ' -f1)
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=Rustica browser test CA" \
    -keyout "$W/ca.key" -out "$W/www/ca.pem" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj "/CN=10.0.2.2" -keyout "$W/srv.key" -out "$W/srv.csr" 2>/dev/null
printf 'subjectAltName=IP:10.0.2.2\nbasicConstraints=CA:FALSE\n' > "$W/ext.cnf"
openssl x509 -req -in "$W/srv.csr" -CA "$W/www/ca.pem" -CAkey "$W/ca.key" -CAcreateserial -days 2 \
    -extfile "$W/ext.cnf" -out "$W/srv.pem" 2>/dev/null
python3 - "$W" > "$W/ports" 2>"$W/www.log" <<'PY' &
import functools, http.server, ssl, sys, threading
W = sys.argv[1]
class U(http.server.SimpleHTTPRequestHandler):
    # POST /upload: a form's file (section 11): purple if note.txt came,
    # with what it has, grey if not
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get('Content-Length', '0')))
        ok = b'filename="note.txt"' in body and b'uploaded note text' in body
        open(W + '/upload.txt', 'wb').write(body)
        page = ('<html><body style="margin:0"><div style="height:300px;background:#%s">%s</div></body></html>'
                % ('5a2d82' if ok else '888888', 'uploaded' if ok else 'not uploaded')).encode()
        self.send_response(200)
        self.send_header('Content-Type', 'text/html')
        self.send_header('Content-Length', str(len(page)))
        self.end_headers()
        self.wfile.write(page)
    # /setcookie gives a cookie that lasts an hour; /cookie is green-blue if
    # it came back (section 12: after the browser was closed and started)
    def do_GET(self):
        if self.path == '/member.png':
            # (B8) as a forum's attachments: 403 without the sign-in's cookie
            if 'rx=kept' not in self.headers.get('Cookie', ''):
                self.send_error(403, 'must be logged in')
                return
            body = open(W + '/member.png', 'rb').read()
            self.send_response(200)
            self.send_header('Content-Type', 'image/png')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path not in ('/setcookie', '/cookie'):
            return super().do_GET()
        back = 'rx=kept' in self.headers.get('Cookie', '')
        colour = 'b0b020' if self.path == '/setcookie' else '20a0b0' if back else '888888'
        page = ('<html><body style="margin:0"><div style="height:300px;background:#%s">cookie</div></body></html>' % colour).encode()
        self.send_response(200)
        if self.path == '/setcookie':
            self.send_header('Set-Cookie', 'rx=kept; Max-Age=3600; Path=/')
        self.send_header('Content-Type', 'text/html')
        self.send_header('Content-Length', str(len(page)))
        self.end_headers()
        self.wfile.write(page)
H = functools.partial(U, directory=W + '/www')
web = http.server.ThreadingHTTPServer(('127.0.0.1', 0), H)
webs = http.server.ThreadingHTTPServer(('127.0.0.1', 0), H)
class K(http.server.SimpleHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'   # connections kept open, as real sites do
    def log_message(self, *a): pass
webk = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(K, directory=W + '/www'))
hk = webk.server_address[1]
import os
NH = int(os.environ.get('HEAVY_HOSTS', '40'))
open(W + '/www/heavy.html', 'w').write('<html><body style="margin:0">' + ''.join(
    '<img src="http://h%d.rx.test:%d/img.png?%d" width=16 height=16>' % (i % NH, hk, i) for i in range(max(160, NH))) + '</body></html>')
threading.Thread(target=webk.serve_forever, daemon=True).start()
# A DNS server for *.rx.test, on a high port (the guest's relay asks
# 10.0.2.2 at that port, QEMU passes it here; port 53 would need root): A
# 10.0.2.2, no AAAA, anything else not found
import socket as so, struct
d = so.socket(so.AF_INET, so.SOCK_DGRAM)
d.bind(('127.0.0.1', 0))
def dns():
    while True:
        q, a = d.recvfrom(512)
        i, labels = 12, []
        while q[i]:
            labels.append(q[i + 1:i + 1 + q[i]].decode()); i += 1 + q[i]
        qtype = struct.unpack('>H', q[i + 1:i + 3])[0]
        qend = i + 5
        name = '.'.join(labels).lower()
        ok = name.endswith('.rx.test') or name == 'duckduckgo.com'
        an = 1 if ok and qtype == 1 else 0
        flags = 0x8180 if ok else 0x8183
        r = q[:2] + struct.pack('>HHHHH', flags, 1, an, 0, 0) + q[12:qend]
        if an:
            r += b'\xc0\x0c' + struct.pack('>HHIH', 1, 1, 60, 4) + bytes([10, 0, 2, 2])
        d.sendto(r, a)
threading.Thread(target=dns, daemon=True).start()
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(W + '/srv.pem', W + '/srv.key')
webs.socket = ctx.wrap_socket(webs.socket, server_side=True)
print(web.server_address[1], webs.server_address[1], hk, d.getsockname()[1], flush=True)
threading.Thread(target=webs.serve_forever, daemon=True).start()
web.serve_forever()
PY
SRV=$!
for _ in $(seq 50); do [ -s "$W/ports" ] && break; sleep 0.1; done
read -r HP HS HK HD < "$W/ports"
# A search result as DuckDuckGo's HTML page links it: through its redirect
# (duckduckgo.com, answered by the test's DNS, at the test's port), which
# the browser follows straight to the result (2026-12-04)
echo "<html><body style=\"margin:0\"><a href=\"http://duckduckgo.com:$HK/l/?uddg=http%3A%2F%2Fafter.rx.test%3A$HK%2Fafter.html&amp;rut=abc\" style=\"display:block;width:500px;height:300px;background:#c0ffee\">a result</a></body></html>" > "$W/www/ddg.html"

qemu-system-x86_64 -machine q35 -m 1536M -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw,if=none,id=u \
    -device qemu-xhci -device usb-storage,drive=u -device usb-tablet \
    -nic user,model=virtio-net-pci \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
    -qmp unix:"$W/qmp",server,nowait >/dev/null 2>&1 &
Q=$!
python3 - "$W" "$HP" "$HS" "$SUM" "$HK" "$HD" <<'PY'
import json, math, re, socket, sys, time
W_DIR, HP, HS, SUM, HK, HD = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5], sys.argv[6]
LOG, MON = W_DIR + '/console.log', W_DIR + '/mon'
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
    """A command at the console (Ctrl+Alt+F1); back to the desktop after it
    has echoed (the guest takes keys slower than QEMU sends them).
    Returns where its output starts in the log."""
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

def find(colour, box, tol=12, run=1):
    """The first pixel of a colour in a box (reading order), or None; with
    run, the first that starts a row of that many (a page's box, not a
    stray pixel of the wallpaper)"""
    w, h, data = screen()
    r0, g0, b0 = colour >> 16, (colour >> 8) & 255, colour & 255
    def same(x, y):
        p = 3 * (y * w + x)
        return abs(data[p] - r0) <= tol and abs(data[p + 1] - g0) <= tol and abs(data[p + 2] - b0) <= tol
    for y in range(box[1], box[3]):
        # (a row must fit: 2026-12-21, a pixel of the wallpaper at the
        # screen's right edge passed as a row of run)
        for x in range(box[0], min(box[2], w - run + 1)):
            if same(x, y) and all(same(x + i, y) for i in range(0, run, 4)):
                return x, y
    return None

def find_link():
    """The test page's link, under its green box: only there (2026-12-21:
    the BlackFox wallpaper has pixels of a link's blue)"""
    g = find(0x12AB34, (0, 0, SW, SH), 6, 40)
    if not g:
        return None
    b = (max(0, g[0] - 10), g[1] + 80, min(SW, g[0] + 500), min(SH, g[1] + 220))
    return find(0x0000EE, b, 40) or find(0x0000FF, b, 40)

if not wait(r'rustux.*:.*/root.* > ', 150):
    print('no shell prompt')
    print(log()[-3000:])
    sys.exit(1)
# The desktop's panel (the fox button) before anything else
end = time.time() + 120
while time.time() < end and count(0x6E89F8, (0, SH - 30, 50, SH)) < 40:  # the fox of BlackFox
    time.sleep(2)
time.sleep(10)

# 0. The browser is an app, installed as the system starts
n = console('for i in $(seq 120); do test -f /apps/org.rustica.browser/manifest && break; sleep 1; done; ls /apps; browser --which; echo APP-$((40+2))', 3)
wait(r'APP-42', 150, n)
out = log()[n:]
check('org.rustica.browser' in out.split('browser --which')[-1] and re.search(r'org\.rustica\.browser\s', out) is not None,
      'NetSurf is the app org.rustica.browser, installed at start, and the default browser')

# 5 first (the console only): libcurl refuses an unknown CA; then the test
# CA into the system's bundle
n = console('curltest https://10.0.2.2:%s/secure.html' % HS, 6)
check(wait(r'curltest: error 60', 30, n) is not None, 'libcurl refuses a certificate from an unknown CA')
n = console('curltest -o /tmp/ca.pem http://10.0.2.2:%s/ca.pem && cat /tmp/ca.pem >> /etc/ssl/certs/ca-certificates.crt && echo CA-$((40+2))' % HP, 6)
check(wait(r'CA-42', 30, n) is not None, 'the test CA added to /etc/ssl/certs/ca-certificates.crt')

# 1. A page over HTTP
console('browser http://10.0.2.2:%s/ > /tmp/ns.log 2>&1 &' % HP)
desktop()
green = wait_colour(0x12AB34, 9000, 90)
check(green >= 9000, 'NetSurf shows the page over HTTP: its box (%d pixels of #12ab34)' % green)
blue = count(0x3456CD)
check(blue >= 300, 'the heading in its colour and font (%d pixels of #3456cd)' % blue)
check(count(0x000000, (40, 100, 700, 380), 60) >= 60, 'the text (dark pixels under the heading)')

# 2. A click on the link downloads the file
link = find_link()
check(link is not None, 'the link is drawn in its colour (%s)' % (link,))
if link:
    # The pointer over it: the hand (its hot spot at the finger's tip; a
    # row of its palm: black, white, white at -5, -4, +3 of the pointer)
    px, py = link[0] + 20, link[1] + 6
    # (Servo follows the pointer once the page has had a click: one on
    # its empty part first; BROWSER.md, "Not yet with Servo")
    click(px + 400, py + 120)
    time.sleep(1)
    to(px - 3, py)
    time.sleep(1)
    to(px, py)
    time.sleep(2)
    w, h, data = screen()
    def pix(x, y):
        p = 3 * (y * w + x)
        return data[p] << 16 | data[p + 1] << 8 | data[p + 2]
    a, b, c = pix(px - 5, py + 9), pix(px - 4, py + 9), pix(px + 3, py + 9)
    check(a == 0x000000 and b == 0xFFFFFF and c == 0xFFFFFF, 'over the link the pointer is the hand (%06x %06x %06x)' % (a, b, c))
    click(link[0] + 20, link[1] + 6)
    time.sleep(15)
n = console('sha256sum /root/Downloads/big.zip; ls /root/Downloads', 5)
check(wait(SUM, 40, n) is not None, 'the link downloaded big.zip into ~/Downloads, the same bytes (sha256)')
check(re.search(r'big\.zip\.part', log()[n:]) is None, 'no .part file left')
desktop()

# 3. A URL typed into the address bar, over HTTPS (the test CA): Ctrl+L
# takes the keys to it, its text selected
mon('sendkey ctrl-l')
time.sleep(0.5)
type_('https://10.0.2.2:%s/secure.html\n' % HS)
purple = wait_colour(0xAB12CD, 50000, 90)
check(purple >= 50000, 'a URL typed into the address bar loads a page over HTTPS (%d pixels of #ab12cd)' % purple)
mon('sendkey alt-f4')
time.sleep(3)

# 4. A local file by its path
console('echo "<body style=background:#0a7f8c><h1>Local</h1>" > /root/t.html; browser /root/t.html > /tmp/ns2.log 2>&1 &')
desktop()
teal = wait_colour(0x0A7F8C, 50000, 90)
check(teal >= 50000, 'a local file opened by its path (%d pixels of #0a7f8c)' % teal)
mon('sendkey alt-f4')
time.sleep(2)

# 6. One scrollbar for a page whose body scrolls: from the page's colour
# to the window's orange border, no more than the window's own scrollbar
console('browser http://10.0.2.2:%s/scroll.html > /tmp/ns3.log 2>&1 &' % HP)
desktop()
wait_colour(0xAB12CD, 50000, 90)
w, h, data = screen()
gaps = []
for y in range(300, 600, 50):
    row = [(data[3 * (y * w + x)] << 16) | (data[3 * (y * w + x) + 1] << 8) | data[3 * (y * w + x) + 2] for x in range(w)]
    last = max([x for x in range(w) if row[x] == 0xAB12CD] or [0])
    border = next((x for x in range(last + 1, w) if abs((row[x] >> 16) - 0xBD) < 24 and abs(((row[x] >> 8) & 255) - 0x93) < 30 and abs((row[x] & 255) - 0xF9) < 24), None)  # the focused window's border: BlackFox's primary #BD93F9
    if last and border:
        gaps.append(border - last - 1)
check(gaps and max(gaps) <= 22, 'a page whose body scrolls has one scrollbar, the window\'s (%s px from the page to the border)' % gaps)
mon('sendkey alt-f4')
time.sleep(2)

# 13. Rustica's own window around NetSurf (2026-12-04, W2): the browser's
# lines ("browser: ...") on the console this time
n0 = len(log())
console('browser http://10.0.2.2:%s/ &' % HP)
desktop()
green0 = wait_colour(0x12AB34, 9000, 90)
check(wait(r'browser: loaded http://10\.0\.2\.2:\d+/ "Rustica browser test"', 30, n0) is not None,
      'the browser says the page loaded, with its title (%d pixels of its box)' % green0)
mon('sendkey ctrl-equal'); time.sleep(0.5)
mon('sendkey ctrl-equal'); time.sleep(4)
green1 = count(0x12AB34)
check(wait(r'browser: zoom 125%', 10, n0) is not None and green1 > green0 * 1.4,
      'zoom in, twice (Ctrl+=): 125%%, the box larger (%d to %d pixels)' % (green0, green1))
mon('sendkey ctrl-0'); time.sleep(4)
green2 = count(0x12AB34)
check(wait(r'browser: zoom 100%', 10, n0) is not None and abs(green2 - green0) < green0 * 0.1,
      'Ctrl+0: 100%% again (%d pixels)' % green2)
mon('sendkey ctrl-f'); time.sleep(1)
type_('bold')
check(wait(r'browser: find: found', 10, n0) is not None, 'find in page (Ctrl+F): "bold" found')
n1 = len(log())
type_('xyz')
check(wait(r'browser: find: not found', 10, n1) is not None, '"boldxyz" not found')
mon('sendkey esc'); time.sleep(1)
mon('sendkey ctrl-d')
check(wait(r'browser: bookmark added http://10\.0\.2\.2:%s/' % HP, 10, n0) is not None, 'Ctrl+D bookmarks the page')
n1 = len(log())
mon('sendkey ctrl-t')
check(wait(r'browser: tab new 2 of 2', 10, n1) is not None and wait(r'browser: loaded file:///\S+/start\.html "New tab"', 20, n1) is not None,
      'Ctrl+T: a second tab, the start page')
time.sleep(2)
# The new tab's address bar has the keys: part of an address visited in
# section 6 (by another run of the browser), then the third suggestion
# (after "Go to" and "Search"): that address
type_('10.0.2.2/scr')
time.sleep(2)
snap('suggest')
for _ in range(3):
    mon('sendkey down')
mon('sendkey ret')
check(wait(r'browser: load http://10\.0\.2\.2:%s/scroll\.html' % HP, 15, n1) is not None,
      'the address bar suggests an address visited in an earlier run, and loads it')
purple = wait_colour(0xAB12CD, 50000, 30)
check(purple >= 50000, 'that page shown (%d pixels of #ab12cd)' % purple)
n1 = len(log())
mon('sendkey ctrl-l'); time.sleep(0.5)
type_('rustica web\n')
check(wait(r'browser: load https://html\.duckduckgo\.com/html/\?q=rustica\+web', 10, n1) is not None,
      'words typed into the address bar are searched for (DuckDuckGo)')
time.sleep(2)
mon('sendkey ctrl-w')
check(wait(r'browser: tab closed, 1 left', 10, n1) is not None, 'Ctrl+W closes the tab')
green3 = wait_colour(0x12AB34, 9000, 20)
check(green3 >= 9000, 'the first tab shown again (%d pixels of its box)' % green3)
mon('sendkey f11'); time.sleep(4)
white = count(0xFFFFFF)
check(wait(r'browser: full screen on', 10, n1) is not None and white > SW * SH * 0.85,
      'F11: full screen, the page over the whole screen (%d white pixels)' % white)
mon('sendkey f11'); time.sleep(3)
check(wait(r'browser: full screen off', 10, n1) is not None, 'F11 again: a window again')
mon('sendkey alt-f4')
time.sleep(3)
n = console('cat /root/.local/share/apps/org.rustica.browser/bookmarks.tsv; echo BM-$((40+2))', 3)
wait(r'BM-42', 20, n)
check(re.search(r'Rustica browser test\thttp://10\.0\.2\.2:%s/' % HP, log()[n:]) is not None, 'the bookmark kept in bookmarks.tsv')

# 14. The rest of the window (2026-12-04, W2 step WF2): the right-click
# menu, a middle click, the library (history, downloads), reopening a
# closed tab, the page's source
def btn(x, y, name):
    to(x, y)
    qmp_events([{'type': 'btn', 'data': {'down': True, 'button': name}}])
    qmp_events([{'type': 'btn', 'data': {'down': False, 'button': name}}])
    time.sleep(0.5)
n0 = len(log())
console('rm -f /root/Downloads/big*.zip; browser http://10.0.2.2:%s/ &' % HP)
desktop()
wait_colour(0x12AB34, 9000, 90)
link = find_link()
check(link is not None, 'the page and its link (%s)' % (link,))
if link:
    btn(link[0] + 20, link[1] + 6, 'right')
    check(wait(r'browser: context menu link', 10, n0) is not None, 'a right click on the link opens the menu for links')
    snap('context')
    # Open in new tab, Open behind, Copy link address: the third
    mon('sendkey down'); mon('sendkey down'); mon('sendkey ret')
    time.sleep(1)
    n = console('wintest p -P -p 900,500')
    check(wait(r'wintest p: pasted "http://10\.0\.2\.2:%s/big\.zip"' % HP, 10, n) is not None, '"Copy link address" puts the address on the clipboard')
    desktop()
    n1 = len(log())
    btn(link[0] + 20, link[1] + 6, 'middle')
    check(wait(r'browser: tab behind 2 of 2', 10, n1) is not None, 'a middle click on the link opens it in a tab behind')
    check(wait(r'browser: downloaded big\.zip 2500000 ok', 60, n1) is not None and wait(r'browser: tab closed \(a download\), 1 left', 20, n1) is not None,
          'it was a download: done, and the empty tab closed')
    mon('sendkey ctrl-j'); time.sleep(2)
    snap('downloads')
    check(wait(r'browser: library downloads', 10, n1) is not None, 'Ctrl+J: the downloads in the library')
    mon('sendkey ctrl-h'); time.sleep(2)
    snap('history')
    check(wait(r'browser: library history', 10, n1) is not None, 'Ctrl+H: the history')
    mon('sendkey esc'); time.sleep(1)
    green = wait_colour(0x12AB34, 9000, 10)
    check(green >= 9000, 'Esc: the page again (%d pixels of its box)' % green)
    # A page in a new tab, closed, then reopened
    n1 = len(log())
    mon('sendkey ctrl-t'); time.sleep(2)
    type_('10.0.2.2:%s/scroll.html\n' % HP)
    wait(r'browser: loaded http://10\.0\.2\.2:\d+/scroll\.html', 30, n1)
    mon('sendkey ctrl-w'); time.sleep(1)
    mon('sendkey ctrl-shift-t')
    check(wait(r'browser: tab reopened http://10\.0\.2\.2:%s/scroll\.html' % HP, 10, n1) is not None, 'Ctrl+Shift+T reopens the tab closed')
    purple = wait_colour(0xAB12CD, 50000, 30)
    check(purple >= 50000, 'and shows its page (%d pixels of #ab12cd)' % purple)
    mon('sendkey ctrl-w'); time.sleep(1)
    n1 = len(log())
    mon('sendkey ctrl-u')
    check(wait(r'browser: loaded file:///\S+/source-1\.txt', 20, n1) is not None, 'Ctrl+U: the page\'s source in a new tab')
    time.sleep(2)
    snap('source')
    g = count(0x12AB34)
    check(g < 500 and count(0x000000) > 500, 'as text, not as the page (%d pixels of the box)' % g)
mon('sendkey alt-f4')
time.sleep(3)

# 14b. (B1, 2026-12-21) the right click goes to the page first: a page
# that cancels contextmenu (a site's own menu, as Google Drive's) gets the
# event, and the browser's menu does not open over it
n0 = len(log())
console('browser http://10.0.2.2:%s/ownmenu.html &' % HP)
desktop()
wait_colour(0x2468AC, 50000, 90)
btn(SW // 2, SH // 2, 'right')
purple = wait_colour(0xAB12CD, 50000, 15)
check(purple >= 50000, 'a right click: the page\'s contextmenu event (%d pixels of #ab12cd)' % purple)
check(re.search(r'browser: context menu', log()[n0:]) is None, 'the page cancelled it: no browser menu over the page\'s own')
mon('sendkey alt-f4')
time.sleep(3)

# 15. WF3 (2026-12-04): zoom kept per site, the site's menu, clearing
# browsing data in the settings, a private window, the tabs back after a
# crash
BD = '/root/.local/share/apps/org.rustica.browser'
n0 = len(log())
console('browser http://10.0.2.2:%s/ &' % HP)
desktop()
wait_colour(0x12AB34, 9000, 90)
mon('sendkey ctrl-equal')
check(wait(r'browser: site zoom 10\.0\.2\.2 110%', 10, n0) is not None, 'Ctrl+=: the zoom kept for the site')
mon('sendkey alt-f4')
time.sleep(3)
n1 = len(log())
console('browser http://10.0.2.2:%s/scroll.html &' % HP)
desktop()
check(wait(r'browser: zoom for 10\.0\.2\.2 110%', 30, n1) is not None, 'another page of the site, in a new window: its zoom again')
wait_colour(0xAB12CD, 50000, 30)
mon('sendkey ctrl-0')
check(wait(r'browser: zoom 100%', 10, n1) is not None, 'Ctrl+0: the default zoom')
n = console('cat %s/zoom.tsv; echo ZT-$((40+5))' % BD)
wait(r'ZT-45', 10, n)
check('10.0.2.2' not in log()[n:].split('ZT-45')[0].split('\n', 1)[-1], 'and the site has no zoom of its own any more')
desktop()
time.sleep(1)
# The site's icon, left of the address: 177 pixels right of the page's
# left edge and 53 above its top (the purple page fills the content area)
pg = find(0xAB12CD, (0, 0, SW, SH), run=400)
check(pg is not None, 'the page (%s)' % (pg,))
if pg:
    n2 = len(log())
    click(pg[0] + 177, pg[1] - 53)
    check(wait(r'browser: site info: Not secure: what you send can be read on the way', 10, n2) is not None, 'the site\'s icon: its menu says an http page is not secure')
    snap('siteinfo')
    mon('sendkey esc')
    time.sleep(1)
# The settings' Privacy tab: All time, Clear now
n2 = len(log())
mon('sendkey ctrl-shift-delete')
check(wait(r'browser: settings privacy', 10, n2) is not None, 'Ctrl+Shift+Delete: the settings at Privacy')
time.sleep(2)
cn = find(0xBD93F9, (0, pg[1] if pg else 0, SW, SH), run=100)
check(cn is not None, 'its Clear now button (%s)' % (cn,))
if cn:
    click(cn[0] + 494, cn[1] - 134)
    time.sleep(1)
    click(cn[0] + 50, cn[1] + 14)
    m = wait(r'browser: cleared since 0: Cleared (\d+) pages?, (\d+) cookies?, the cache', 10, n2)
    check(m is not None and int(m.group(1)) >= 2, 'All time, Clear now: the history (%s pages), cookies and cache cleared' % (m.group(1) if m else '?'))
    snap('settings')
mon('sendkey esc')
time.sleep(1)
# A private window: another start of the app, that keeps nothing
n2 = len(log())
mon('sendkey ctrl-shift-n')
check(wait(r'appctl: org\.rustica\.browser: another window \(--private\)', 20, n2) is not None and wait(r'browser: start \S+ \(private\)', 30, n2) is not None,
      'Ctrl+Shift+N: a private window (the app started again, --private)')
time.sleep(5)
mon('sendkey ctrl-l')
time.sleep(1)
type_('10.0.2.2:%s/scroll.html?private-visit\n' % HP)
check(wait(r'browser: loaded http://10\.0\.2\.2:\d+/scroll\.html\?private-visit', 30, n2) is not None, 'it loads a page')
snap('private')
mon('sendkey alt-f4')
time.sleep(3)
# The tabs back after a crash: two tabs, the browser killed, started again
n2 = len(log())
mon('sendkey ctrl-t'); time.sleep(2)
type_('10.0.2.2:%s/\n' % HP)
wait(r'browser: loaded http://10\.0\.2\.2:\d+/ ', 30, n2)
time.sleep(2)
console('for p in $(ps | grep netsurf | cut -c1-7); do kill $p; done; sleep 2', 8)
# (short lines, after a pause: keys typed while Servo was being killed
# were sometimes lost)
time.sleep(3)
console('cd %s' % BD, 2)
n3 = console('grep -c private-visit URLs session.tsv; cat session.tsv; echo SS-$((40+6))')
wait(r'SS-46', 10, n3)
out = log()[n3:]
check(re.search(r'session\.tsv:0', out) is not None and re.search(r'URLs:0|No such file', out) is not None and 'running' in out,
      'the private window kept nothing; the session file says the browser was running')
if not (re.search(r'session\.tsv:0', out) and 'running' in out):
    print(out[-800:])
console('cd /root', 2)
n3 = len(log())
console('browser &')
desktop()
check(wait(r'browser: restored 2 tabs after a crash', 30, n3) is not None, 'started again: the two tabs are back')
green = wait_colour(0x12AB34, 9000, 30)
check(green >= 9000, 'the current one shown (%d pixels of the box)' % green)
snap('restored')
mon('sendkey alt-f4')
time.sleep(3)

# 7. A heavy page, as a news portal's (160 pictures from 40 host names,
# each looked up by DNS, connections kept open), then another site in the
# same window, then Back: they must still load (2026-11-27: after a heavy
# site the browser could load nothing more)
# (the names from the test's DNS server, through the relay on the
# guest's port 53: the host's server is on a high port)
n = console('curltest -o /tmp/dnsrelay http://10.0.2.2:%s/dnsrelay && chmod 755 /tmp/dnsrelay && echo DR-$((40+1))' % HP, 4)
wait(r'DR-41', 30, n)
console('/tmp/dnsrelay 10.0.2.2 %s > /tmp/dnsrelay.log 2>&1 &' % HD)
n = console('sleep 1; cat /tmp/dnsrelay.log; echo DR-$((40+2))', 2)
wait(r'DR-42', 20, n)
check('dnsrelay: ready' in log()[n:], 'the test\'s DNS relay answers on the guest\'s port 53 (the host\'s server on port %s)' % HD)
console('cp /etc/resolv.conf /tmp/resolv.keep; echo "nameserver 127.0.0.1" > /etc/resolv.conf')
console('browser http://h0.rx.test:%s/heavy.html > /tmp/ns4.log 2>&1 &' % HK)
desktop()
orange = wait_colour(0xC87828, 30000, 120)
check(orange >= 30000, 'a heavy page: 160 pictures from 40 host names, each looked up (%d pixels of them)' % orange)
time.sleep(5)
snap('heavy1')
# The address bar by its shortcut (Ctrl+L), then another address
mon('sendkey ctrl-l')
time.sleep(0.5)
type_('http://after.rx.test:%s/after.html\n' % HK)
blue = wait_colour(0x2468AC, 50000, 60)
snap('heavy2')
check(blue >= 50000, 'after it, another site (looked up too) loads in the same window (%d pixels of #2468ac)' % blue)
# Back: Alt+Left
mon('sendkey alt-left')
back = wait_colour(0xC87828, 30000, 60)
snap('heavy3')
check(back >= 30000, 'Back shows the heavy page again (%d pixels of its pictures)' % back)
# A result through DuckDuckGo's redirect: straight to the result
mon('sendkey ctrl-l')
time.sleep(0.5)
type_('http://after.rx.test:%s/ddg.html\n' % HK)
res = None
if wait_colour(0xC0FFEE, 50000, 30) >= 50000:
    res = find(0xC0FFEE, (0, 0, SW, SH), run=200)
if res:
    click(res[0] + 100, res[1] + 50)
blue = wait_colour(0x2468AC, 50000, 30)
check(res is not None and blue >= 50000, 'a result linked through DuckDuckGo\'s redirect opens the result itself (%d pixels of #2468ac)' % blue)
n = console('ps | grep -E "PID|netsurf|netd"; free; echo SOCKETS; ss | wc -l', 3)
print(log()[n:][-1500:])
if blue < 50000 or back < 30000:
    n = console('tail -25 /tmp/ns4.log', 3)
    print(log()[n:][-3000:])
# (back to the desktop first: the console has the keys after the command
# above, and an Alt+F4 there left this browser open to the end, holding
# the sites' storage, so section 12's cookie was never written)
desktop()
time.sleep(2)
mon('sendkey alt-f4')
# (until the browser has ended: keys typed while Servo shuts down, busy on
# both CPUs, were sometimes lost, and the command below with them)
n = console('for i in $(seq 60); do grep -q ended /tmp/ns4.log && break; sleep 1; done; tail -3 /tmp/ns4.log', 3)
check(wait(r'org\.rustica\.browser ended', 90, n) is not None, 'the heavy page\'s browser closed (Alt+F4)')
time.sleep(2)

# 8. Hundreds of sockets open at once (a browser on a heavy site holds
# many): netd must still answer every program (2026-11-29: past about 510
# sockets its wait had more than the kernel's 1024 items and failed, so it
# read no request: every name lookup failed, "Couldn't resolve hostname")
t0 = time.time()
# (two short lines: keys typed past the terminal's width were sometimes
# lost while the line was redrawn)
console('sockhold 1000 10.0.2.2 %s 240 > /tmp/hold.log 2>&1 &' % HK, 2)
n = console('until grep -q open /tmp/hold.log; do sleep 1; done; cat /tmp/hold.log', 3)
held = wait(r'sockhold: \d+ open', 200, n)
print('  (opened in %d s)' % (time.time() - t0))
check(held is not None and held.group(0) == 'sockhold: 1000 open', 'a program holds 1000 sockets open (%s)' % (held.group(0) if held else 'no answer'))
n = console('host after.rx.test; echo HOST-$((40+3))', 3)
wait(r'HOST-43', 40, n)
out = log()[n:]
check(re.search(r'after\.rx\.test has address 10\.0\.2\.2', out) is not None, 'meanwhile (2000 handles in netd), a name is still looked up')
n = console('curl -s http://after.rx.test:%s/after.html | head -c 200; echo; echo CURL-$((40+4))' % HK, 3)
wait(r'CURL-44', 60, n)
check('2468ac' in log()[n:].lower(), 'and a web page is fetched')
n = console('ss | wc -l; ps | grep netd; dmesg | grep -i -E "fault|panic" | tail -5; logs -u netd | tail -8', 4)
print(log()[n:][-2500:])
time.sleep(3)
n = console('cp /tmp/resolv.keep /etc/resolv.conf; echo RS-$((40+8))')
wait(r'RS-48', 30, n)
time.sleep(2)

def browser_ended(logf):
    """Wait for the browser writing to logf to end (2026-12-10: since DG2 a
    browser started while another still shuts down keeps no storage on
    disk, so each section waits for the last browser to go)"""
    n = console('for i in $(seq 60); do grep -q ended %s && break; sleep 1; done; echo GONE-$((40+2))' % logf, 3)
    wait(r'GONE-42', 90, n)

# 9. JavaScript (2026-11-30, W2a: NetSurf's Duktape, on by default; the box
# tree rebuilt when a script changes the document after it was laid out)
console('browser http://10.0.2.2:%s/js.html > /tmp/ns5.log 2>&1 &' % HP)
desktop()
green = wait_colour(0x208040, 30000, 60)
check(green >= 30000, 'JavaScript: a script run as the page loads changes an element (%d pixels of #208040)' % green)
qsel = wait_colour(0x2050D0, 30000, 10)
check(qsel >= 30000, 'querySelector, querySelectorAll, getElementsByClassName, closest, matches, children, localStorage (%d pixels of #2050d0)' % qsel)
xhr = wait_colour(0xC08020, 30000, 20)
check(xhr >= 30000, 'XMLHttpRequest: a page fetched from its own origin (status, text, a header), another origin refused, location.protocol (%d pixels of #c08020)' % xhr)
purple = wait_colour(0x8020C0, 20000, 30)
check(purple >= 20000, 'a timer adds an element to the page (%d pixels of #8020c0)' % purple)
idb = wait_colour(0x2A9D8F, 15000, 20)
check(idb >= 15000, 'IndexedDB: a value stored and read back (%d pixels of #2a9d8f)' % idb)
at = find(0x208040, (0, 0, SW, SH), run=200)
if at:
    click(at[0] + 100, at[1] + 100)
red = wait_colour(0xC02040, 30000, 30)
check(red >= 30000, 'a click handler runs (%d pixels of #c02040)' % red)
mon('sendkey alt-f4')
time.sleep(2)
browser_ended('/tmp/ns5.log')
# (B3, 2026-12-22) the page's errors in the browser's log
n = console('grep "page error" /tmp/ns5.log; echo PE-$((40+2))', 3)
wait(r'PE-42', 20, n)
out = log()[n:]
check(re.search(r'browser: page error 10\.0\.2\.2: rx-page-error-check', out) is not None, "console.error in the browser's log (page error SITE: ...)")
check(re.search(r'browser: page error 10\.0\.2\.2: Error at \S*js\.html:\d+:\d+ .*rxNoSuchFunction', out) is not None, "an uncaught exception too, with its file and line")

# 9b. (2026-12-22) Reader view (Ctrl+Alt+R: the article alone, again: the
# page as it was) and the ad and tracker blocker (a host of the user's
# blocklist.txt, from another site, not fetched)
console('mkdir -p /root/.config/apps/org.rustica.browser; echo 10.0.2.3 > /root/.config/apps/org.rustica.browser/blocklist.txt')
n = len(log())
console('browser http://10.0.2.2:%s/article.html > /tmp/ns5b.log 2>&1 &' % HP)
desktop()
art = wait_colour(0x5B2A86, 60000, 60)
check(art >= 60000, 'the article page is shown (%d pixels of #5b2a86)' % art)
time.sleep(3)
mon('sendkey ctrl-alt-r')
rv = wait_colour(0xF7F4EE, 100000, 20)
check(rv >= 100000 and count(0x123456) < 500, "Ctrl+Alt+R: reader view, the article alone (%d pixels of its page, the site's menu gone)" % rv)
snap('reader')
mon('sendkey ctrl-alt-r')
back = wait_colour(0x123456, 5000, 20)
check(back >= 5000, 'Ctrl+Alt+R again: the page as it was (%d pixels of its menu)' % back)
mon('sendkey alt-f4')
time.sleep(2)
browser_ended('/tmp/ns5b.log')
n = console('grep -E "reader|blocker" /tmp/ns5b.log; echo RV-$((40+2))', 3)
wait(r'RV-42', 20, n)
out = log()[n:]
check('browser: reader view on' in out and 'browser: reader view off' in out, "the browser's log says reader view on, then off")
check(re.search(r'browser: blocker: 10\.0\.2\.3 blocked on 10\.0\.2\.2 \(1 so far\)', out) is not None, 'the blocker: the ad from a listed host of another site not fetched')
console('rm -f /root/.config/apps/org.rustica.browser/blocklist.txt')

# 10. The clipboard (2026-12-02, W2b: NetSurf's copy and paste go through
# the compositor's clipboard, so they reach other windows and come back).
# The other side is wintest, started from the console to paste (-P) or
# copy (-C) once (windows cascade: a window behind the browser's could not
# be clicked)
console('browser http://10.0.2.2:%s/clip.html > /tmp/ns6.log 2>&1 &' % HP)
desktop()
wait_colour(0x3C6E91, 20000, 60)
at = find(0x3C6E91, (0, 0, SW, SH), run=200)
check(at is not None, 'the clipboard page is shown')
if at:
    click(at[0] + 100, at[1] + 60 + 15)
    mon('sendkey ctrl-a'); time.sleep(0.3)
    mon('sendkey ctrl-c'); time.sleep(0.5)
    n = console('wintest p -P -p 900,500')
    check(wait(r'wintest p: pasted "from netsurf" \(12 bytes\)', 10, n) is not None,
          'text copied in the browser is pasted in another window')
    n = console('wintest c -C -t "from wintest" -p 900,500')
    check(wait(r'wintest c: copied "from wintest"\r?\n', 10, n) is not None, 'another window copies')
    desktop()
    click(at[0] + 100, at[1] + 60 + 15)
    mon('sendkey ctrl-a'); time.sleep(0.3)
    mon('sendkey ctrl-v')
    ok = wait_colour(0x1A9A6A, 30000, 20)
    check(ok >= 30000, 'and the browser pastes it into a text field (%d pixels of #1a9a6a)' % ok)
mon('sendkey alt-f4')
time.sleep(2)
browser_ended('/tmp/ns6.log')

# 11. A file upload (2026-12-02, W2b: a form's file field asks the system's
# file chooser; the browser, sandboxed, gets the file the user picks, and
# sends it)
console('mkdir -p /root/Documents; echo uploaded note text > /root/Documents/note.txt')
n0 = len(log())
console('browser http://10.0.2.2:%s/upload.html > /tmp/ns7.log 2>&1 &' % HP)
desktop()
wait_colour(0x7A4E1C, 20000, 60)
at = find(0x7A4E1C, (0, 0, SW, SH), run=200)
check(at is not None, 'the upload page is shown')
if at:
    click(at[0] + 100, at[1] + 60 + 20)
    time.sleep(5)
    type_('note.txt\n')
    time.sleep(1)
    click(at[0] + 100, at[1] + 60 + 40 + 20)
    up = wait_colour(0x5A2D82, 30000, 30)
    check(up >= 30000, 'the form sends the file: the server got note.txt and its text (%d pixels of #5a2d82)' % up)
mon('sendkey alt-f4')
time.sleep(2)
browser_ended('/tmp/ns7.log')

# 11b. (B7, 2026-12-22) a file dragged from the desktop onto a page: the
# chooser opens on it (the user's Open gives it), the page's drop event
# gets it and reads it
console('mkdir -p /root/Desktop; echo dropped note > /root/Desktop/dropped.txt')
console('browser http://10.0.2.2:%s/dropzone.html > /tmp/ns7b.log 2>&1 &' % HP)
desktop()
wait_colour(0x3A6EA5, 30000, 60)
time.sleep(3)
zat = find(0x3A6EA5, (200, 0, SW, SH), run=200)
check(zat is not None, 'the drop zone page is shown')
if zat:
    # the desktop's first icon after Home and Trash
    to(54, 225)
    time.sleep(0.3)
    qmp_events([{'type': 'btn', 'data': {'down': True, 'button': 'left'}}])
    time.sleep(0.3)
    tx, ty = zat[0] + 150, zat[1] + 150
    for i in range(1, 15):
        to(54 + (tx - 54) * i // 14, 225 + (ty - 225) * i // 14)
        time.sleep(0.12)
    time.sleep(0.5)
    qmp_events([{'type': 'btn', 'data': {'down': False, 'button': 'left'}}])
    time.sleep(6)
    snap('dropchooser')
    type_('\n')
    got = wait_colour(0xC86432, 30000, 30)
    check(got >= 30000, 'a file dropped on the page: its drop event reads it (%d pixels of #c86432)' % got)
mon('sendkey alt-f4')
time.sleep(2)
browser_ended('/tmp/ns7b.log')
n = console('grep -E "drop|upload" /tmp/ns7b.log; echo DZ-$((40+2))', 3)
wait(r'DZ-42', 20, n)
out = log()[n:]
check(re.search(r'browser: dropped on the page: dropped\.txt \(drop\)', out) is not None, "the browser says the page took it")
console('rm -f /root/Desktop/dropped.txt')

# 12. Cookies kept (W2b): a cookie that lasts is still sent after the
# browser is closed and started again (its jar in the app's data folder)
console('browser http://10.0.2.2:%s/setcookie > /tmp/ns8.log 2>&1 &' % HP)
desktop()
got = wait_colour(0xB0B020, 30000, 60)
check(got >= 30000, 'a page sets a cookie (%d pixels of #b0b020)' % got)
mon('sendkey alt-f4')
# (Servo writes its cookies as it shuts down: wait for it to end)
t1 = time.time()
n = console('for i in $(seq 60); do grep -q ended /tmp/ns8.log && break; sleep 1; done; tail -3 /tmp/ns8.log', 3)
wait(r'org\.rustica\.browser ended', 90, n)
print('  (the browser ended in %d s)' % (time.time() - t1))
console('browser http://10.0.2.2:%s/cookie > /tmp/ns9.log 2>&1 &' % HP)
desktop()
back = wait_colour(0x20A0B0, 30000, 60)
check(back >= 30000, 'the browser closed and started again sends it back (%d pixels of #20a0b0)' % back)
if back < 30000:
    print(console('grep -v WARN /tmp/ns8.log | tail; echo ==; grep -v WARN /tmp/ns9.log | tail; ls -l /root/.local/share/apps/org.rustica.browser/servo', 3)[-2500:])
mon('sendkey alt-f4')
time.sleep(2)
browser_ended('/tmp/ns9.log')
# (B8, 2026-12-22) a picture served only with the cookie (as rustux.com's
# forum attachments), after the restart
console('browser http://10.0.2.2:%s/memberimg.html > /tmp/ns9b.log 2>&1 &' % HP)
desktop()
mimg = wait_colour(0x3CB48C, 60000, 60)
check(mimg >= 60000, 'a picture that needs the sign-in cookie is shown (%d pixels of #3cb48c)' % mimg)
mon('sendkey alt-f4')
time.sleep(2)
browser_ended('/tmp/ns9b.log')

# 13. Saved passwords (2026-12-09): by default (0.3.0) a sign-in page sent
# is not offered; with Settings > Privacy > "Offer to save passwords" on
# (save_passwords=1), the bar under the page offers to save it, Save; the
# browser started again fills in the site's sign-in fields
console('browser https://10.0.2.2:%s/login.html > /tmp/ns10a.log 2>&1 &' % HS)
desktop()
wait_colour(0x405060, 30000, 60)
time.sleep(10)
mon('sendkey alt-f4')
n = console('for i in $(seq 60); do grep -q ended /tmp/ns10a.log && break; sleep 1; done; echo OFFERS-$(grep -c "passwords: offered" /tmp/ns10a.log)-END', 3)
m = wait(r'OFFERS-(\d+)-END', 90, n)
check(m is not None and m.group(1) == '0', 'by default a sign-in form sent is not offered to be saved (passwords unencrypted)')
console('mkdir -p /root/.config/apps/org.rustica.browser; echo save_passwords=1 >> /root/.config/apps/org.rustica.browser/browser.conf')
console('browser https://10.0.2.2:%s/login.html > /tmp/ns10.log 2>&1 &' % HS)
desktop()
wait_colour(0x405060, 30000, 60)
time.sleep(6)
# (maximized, Super+Up, so the bar under the page is on the screen
# wherever the window was placed; Save its rightmost button: tried again
# while the console says it was not kept)
mon('sendkey meta_l-up')
time.sleep(2)
for attempt in range(4):
    pg = find(0x405060, (0, 0, SW, SH), run=200)
    if pg:
        w, h, data = screen()
        def is_pg(x, y):
            p = 3 * (y * w + x)
            return abs(data[p] - 0x40) <= 12 and abs(data[p + 1] - 0x50) <= 12 and abs(data[p + 2] - 0x60) <= 12
        right, bottom = pg[0], pg[1] + 100
        while right + 1 < w and is_pg(right + 1, pg[1] + 100):
            right += 1
        while bottom + 1 < h and is_pg(pg[0] + 100, bottom + 1):
            bottom += 1
        click(right - 37, bottom + 21)
        time.sleep(2)
    n = console('grep -c "passwords: kept" /tmp/ns10.log; echo KEPT-$((40+2))', 2)
    m = wait(r'(\d+)\s+KEPT-42', 20, n)
    desktop()
    if m and m.group(1) != '0':
        break
    if os.environ.get('KEEP_SHOTS'):
        screen()
        import shutil; shutil.copy('%s/s%d.ppm' % (W_DIR, shot[0]), '%s/pw-%d.ppm' % (os.environ['KEEP_SHOTS'], attempt))
    time.sleep(3)
n = console('grep passwords /tmp/ns10.log; echo PW-$((40+2))', 2)
wait(r'PW-42', 20, n)
out = log()[n:]
check('passwords: offered' in out, 'a sign-in form sent: the browser offers to save its password')
check(re.search(r'passwords: kept for https://10\.0\.2\.2:\d+ \(ada\)', out) is not None, 'Save keeps it (for the site, user ada)')
desktop()
mon('sendkey alt-f4')
n = console('for i in $(seq 60); do grep -q ended /tmp/ns10.log && break; sleep 1; done; tail -1 /tmp/ns10.log', 3)
wait(r'org\.rustica\.browser ended', 90, n)
console('browser https://10.0.2.2:%s/login2.html > /tmp/ns11.log 2>&1 &' % HS)
desktop()
filled = wait_colour(0x30A060, 30000, 60)
check(filled >= 30000, 'started again, the browser fills in the saved user name and password (%d pixels of #30a060)' % filled)
mon('sendkey alt-f4')
time.sleep(2)

n = console("cat /tmp/ns.log /tmp/ns2.log /tmp/ns5.log /tmp/ns6.log /tmp/ns7.log | grep -v 'servo WARN' | grep -v 'servo ERROR' | head -60; grep 'upload:' /tmp/ns7.log; echo END-$((40+2))", 3)
wait(r'END-42', 30, n)
out = log()[n:]
check('appctl: org.rustica.browser: the user chose /root/Documents/note.txt (open)' in log()[n0:] and
      'browser: upload: note.txt' in out, 'the file field asked the file chooser, which gave the browser note.txt')
check(not re.search(r'FAULT|panic|Segmentation', out), 'nothing went wrong in NetSurf\'s output')
if fails:
    print(log()[-3000:])
sys.exit(1 if fails else 0)
PY
r=$?
[ $r = 0 ] && echo "run-browser-test: all checks passed" || echo "run-browser-test: some checks failed"
exit $r

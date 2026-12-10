#!/bin/bash
# The AP3 apps' test (2026-12-10, CHECKLIST item 5; docs/TESTS.md). Boots
# Rustux in QEMU with "desktop" (without nowelcome) and checks what came
# with AP3: Welcome opening by itself the first time; the Document Viewer
# on a three-page PDF; curl's FTP (listing, download, upload, a wrong
# password) and explicit FTPS (with --cacert, and refused without it)
# against a pyftpdlib server on the host; termscp in Terminal signing in
# to it. AP3_SHOTS=DIR keeps screendumps. Exit status 0 if all is well.
#
#   scripts/run-ap3-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, openssl, python3 with pyftpdlib
# and pyOpenSSL.
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy openssl python3; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
python3 -c 'import pyftpdlib, OpenSSL' 2>/dev/null || { echo "pyftpdlib and pyOpenSSL are needed (pip install pyftpdlib pyopenssl)"; exit 2; }
W=$(mktemp -d)
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
echo desktop > "$W/cmdline.txt"
mcopy -i "$W/boot.img" "$W/cmdline.txt" ::/EFI/BOOT/cmdline.txt
# A PDF and a certificate served to the guest (10.0.2.2) over HTTP, and an
# FTP server (explicit TLS allowed, not required) over the folder ftp
mkdir -p "$W/www" "$W/ftp/sub"
python3 - "$W/www/t.pdf" <<'PYPDF'
import sys
objs = ['<< /Type /Catalog /Pages 2 0 R >>', None, '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>']
kids = []
for p in range(3):
    text = 'BT /F1 36 Tf 72 700 Td (Rustica page %d) Tj ET 72 100 m 540 100 l S' % (p + 1)
    objs.append('<< /Length %d >>\nstream\n%s\nendstream' % (len(text), text))
    objs.append('<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents %d 0 R /Resources << /Font << /F1 3 0 R >> >> >>' % len(objs))
    kids.append('%d 0 R' % len(objs))
objs[1] = '<< /Type /Pages /Kids [%s] /Count 3 >>' % ' '.join(kids)
out = b'%PDF-1.4\n'
offs = []
for i, o in enumerate(objs):
    offs.append(len(out))
    out += ('%d 0 obj\n%s\nendobj\n' % (i + 1, o)).encode()
x = len(out)
out += ('xref\n0 %d\n0000000000 65535 f \n' % (len(objs) + 1)).encode()
for o in offs:
    out += ('%010d 00000 n \n' % o).encode()
out += ('trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n' % (len(objs) + 1, x)).encode()
open(sys.argv[1], 'wb').write(out)
PYPDF
# A CA (what the guest trusts with --cacert) and the server's certificate
# from it (a CA's own certificate is refused as a server's)
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=Rustux-Test-CA -keyout "$W/cakey.pem" -out "$W/www/ca.pem" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj /CN=10.0.2.2 -keyout "$W/key.pem" -out "$W/srv.csr" 2>/dev/null
printf 'subjectAltName=IP:10.0.2.2\nbasicConstraints=CA:FALSE\n' > "$W/ext.cnf"
openssl x509 -req -in "$W/srv.csr" -CA "$W/www/ca.pem" -CAkey "$W/cakey.pem" -CAcreateserial -days 2 \
    -extfile "$W/ext.cnf" -out "$W/srv.pem" 2>/dev/null
echo "hello over ftp" > "$W/ftp/hello.txt"
head -c 300000 /dev/urandom > "$W/ftp/big.bin"
cp "$W/ftp/big.bin" "$W/www/big.bin"
echo inside > "$W/ftp/sub/in.txt"
HP=$(python3 -c 'import socket; s=socket.socket(); s.bind(("",0)); print(s.getsockname()[1])')
FP=$(python3 -c 'import socket; s=socket.socket(); s.bind(("",0)); print(s.getsockname()[1])')
(cd "$W/www" && exec python3 -m http.server "$HP" >/dev/null 2>&1) &
HS=$!
python3 - "$W" "$FP" > "$W/ftp.log" 2>&1 <<'PYFTP' &
import logging, sys
from pyftpdlib.authorizers import DummyAuthorizer
from pyftpdlib.handlers import TLS_FTPHandler
from pyftpdlib.servers import FTPServer
W, port = sys.argv[1], int(sys.argv[2])
logging.basicConfig(level=logging.DEBUG, stream=sys.stdout)
a = DummyAuthorizer()
a.add_user('test', 'secret', W + '/ftp', perm='elradfmw')
a.add_anonymous(W + '/ftp')
h = TLS_FTPHandler
h.certfile, h.keyfile = W + '/srv.pem', W + '/key.pem'
h.authorizer = a
h.masquerade_address = '10.0.2.2'  # what PASV tells the guest (it reaches the host there)
h.passive_ports = range(port + 1, port + 40) if port < 65000 else range(port - 40, port - 1)
h.tls_control_required = h.tls_data_required = False
FTPServer(('0.0.0.0', port), h).serve_forever()
PYFTP
FS=$!
trap 'kill $Q $HS $FS 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
export HP FP
boot() { # name, extra QEMU arguments
    rm -f "$W/mon" "$W/qmp" "$W/console.log"
    qemu-system-x86_64 -machine q35 -m "${MEM:-1G}" -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw \
        -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
        -qmp unix:"$W/qmp",server,nowait "${@:2}" >/dev/null 2>&1 &
    Q=$!
    python3 - "$W" "$1" <<'PY'
import json, math, os, re, socket, sys, time
W_DIR = sys.argv[1]
LOG, MON = W_DIR + '/console.log', W_DIR + '/mon'
fails = 0

def check(ok, what):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what)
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
    c.sendall((cmd + '\n').encode())
    time.sleep(0.15)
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
    # The compositor maps 0..32767 onto 0..SW-1: the smallest value that lands on x
    qmp_events([{'type': 'abs', 'data': {'axis': 'x', 'value': math.ceil(x * 32767 / (SW - 1))}},
                {'type': 'abs', 'data': {'axis': 'y', 'value': math.ceil(y * 32767 / (SH - 1))}}])

def button(down):
    qmp_events([{'type': 'btn', 'data': {'down': down, 'button': 'left'}}])

def click(x, y, hold=0.0):
    to(x, y)
    button(True)
    time.sleep(hold)
    button(False)
    time.sleep(0.3)

def drag(x0, y0, x1, y1):
    to(x0, y0)
    button(True)
    for i in range(1, 5):
        to(x0 + (x1 - x0) * i // 4, y0 + (y1 - y0) * i // 4)
    button(False)
    time.sleep(0.5)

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
        time.sleep(0.2)
    return None

NAMES = {'+': 'shift-equal', '*': 'shift-8', '=': 'equal', '>': 'shift-dot', '<': 'shift-comma', '_': 'shift-minus', ' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', "'": 'apostrophe',
         '|': 'shift-backslash', '&': 'shift-7', '$': 'shift-4', '(': 'shift-9', ')': 'shift-0', ',': 'comma',
         '"': 'shift-apostrophe', '@': 'shift-2', ':': 'shift-semicolon', '>': 'shift-dot', '*': 'shift-8',
         '+': 'shift-equal', '=': 'equal', '_': 'shift-minus'}

def type_(text):
    for ch in text:
        if ch.isupper():
            mon('sendkey shift-' + ch.lower())
        else:
            mon('sendkey ' + (ch if ch.isalnum() else NAMES[ch]))

shot = [0]
def screen():
    shot[0] += 1
    f = '%s/s%d.ppm' % (W_DIR, shot[0])
    mon('screendump ' + f)
    for _ in range(50):
        if os.path.exists(f) and os.path.getsize(f) > 0:
            break
        time.sleep(0.1)
    time.sleep(0.5)
    d = open(f, 'rb').read()
    head = d.split(b'\n', 3)
    w, h = map(int, head[1].split())
    data = head[3]
    return lambda x, y: int.from_bytes(data[3 * (y * w + x):3 * (y * w + x) + 3], 'big')

def near(c, want, tol=40):
    return all(abs(((c >> s) & 255) - ((want >> s) & 255)) <= tol for s in (0, 8, 16))

def key(k):
    mon('sendkey ' + k)

ACCENT, LOCKBOX, TOAST = 0x6E89F8, 0x16141E, 0x16141E  # the BlackFox theme (ACCENT: the fox, magenta to cyan, at its middle)

def wait_pixel(x, y, want, t, tol=8):
    end = time.time() + t
    while time.time() < end:
        if near(screen()(x, y), want, tol):
            return True
        time.sleep(1)
    return False

if not wait(r'rustux.*:.*/root.* > ', 120):
    print('no shell prompt')
    print(log()[-3000:])
    sys.exit(1)
check(wait_pixel(25, 787, ACCENT, 90), 'the desktop starts at boot')
time.sleep(3)

def console(cmd, t=3):
    """A command at the console (Ctrl+Alt+F1), then back to graphics; its output"""
    key('ctrl-alt-f1')
    time.sleep(1)
    n = len(log())
    type_(cmd + '\n')
    time.sleep(t)
    key('ctrl-alt-f7')
    time.sleep(1.5)
    return log()[n:]

def keys(*ks, pause=0.6):
    for k in ks:
        key(k)
        time.sleep(pause)


def rclick(x, y):
    to(x, y)
    qmp_events([{'type': 'btn', 'data': {'down': True, 'button': 'right'}}])
    qmp_events([{'type': 'btn', 'data': {'down': False, 'button': 'right'}}])
    time.sleep(0.8)

def ctrl_click(x, y):
    to(x, y)
    qmp_events([{'type': 'key', 'data': {'down': True, 'key': {'type': 'qcode', 'data': 'ctrl'}}}])
    time.sleep(0.2)
    button(True)
    button(False)
    time.sleep(0.2)
    qmp_events([{'type': 'key', 'data': {'down': False, 'key': {'type': 'qcode', 'data': 'ctrl'}}}])
    time.sleep(0.5)

def saw(pat, start, t=8):
    return wait(pat, t, start) is not None

def logged(text):
    """Whether the system log has a line with text (letters, digits,
    spaces and dots only)"""
    out = console("logs | grep -c '%s'" % text, 3)
    m = re.search(r'\n(\d+)\s*\n', out)
    return m is not None and int(m.group(1)) > 0

NAMES.update({'?': 'shift-slash', '%': 'shift-5', '\\': 'backslash', '#': 'shift-3', '[': 'bracket_left', ']': 'bracket_right'})
SHOTS = os.environ.get('AP3_SHOTS')
HP, FP = os.environ['HP'], os.environ['FP']
FTPLOG = W_DIR + '/ftp.log'
def ftplog():
    try:
        return open(FTPLOG, errors='replace').read()
    except OSError:
        return ''
def keep(name):
    if SHOTS:
        mon('screendump %s/%s.ppm' % (SHOTS, name))
        time.sleep(1)

def last(out, pat):
    m = re.findall(pat, out)
    return m[-1] if m else None

# 1. Welcome opens by itself the first time (nowelcome is not on the
# command line), once the app is installed
n = len(log()); console('for i in $(seq 360); do test -f /root/.config/apps/org.rustica.welcome/seen && echo SEEN-$((40+2)) && break; sleep 1; done', 3)
check(wait(r'SEEN-42', 380, n) is not None, 'Welcome opens by itself the first time (and remembers it)')
time.sleep(4)
keep('welcome')
key('ctrl-q')
time.sleep(1)
out = console("logs | grep -c 'welcome: [0-9]* pages'", 3)
check(re.search(r'\n[1-9]\d*\s', out) is not None, 'Welcome found its help pages')

# 2. The Document Viewer: a three-page PDF, paged
console('mkdir -p /root/Documents; cd /root/Documents; curl -s -O http://10.0.2.2:%s/t.pdf; cd /root; curl -s -O http://10.0.2.2:%s/ca.pem; curl -s -O http://10.0.2.2:%s/big.bin' % (HP, HP, HP), 5)
n = len(log()); console('appctl open org.rustica.documents /root/Documents/t.pdf &', 2)
check(wait(r'docview: 3 pages in t\.pdf', 30, n) is not None, 'the Document Viewer opens a three-page PDF')
check(wait(r'docview: page 1 drawn', 30, n) is not None, 'it draws page 1')
time.sleep(2)
keep('docview')
n = len(log()); key('pgdn')
check(wait(r'docview: page 2 drawn', 15, n) is not None, 'Page Down draws page 2')
key('ctrl-q')
time.sleep(1)

# 3. curl's FTP and FTPS against the host's server
U = 'ftp://10.0.2.2:%s' % FP
out = console('curl -V | grep -c ftps', 3)
check(re.search(r'\n1\s', out) is not None, 'curl -V lists ftp and ftps')
out = console('curl -s -l %s/; echo RC=$?' % U, 6)
check('hello.txt' in out and 'big.bin' in out and 'sub' in out and 'RC=0' in out, 'curl lists an FTP folder (anonymous)')
if 'RC=0' not in out:
    print(out[-1500:])
out = console('curl -s -o /root/f.bin %s/big.bin; echo RC=$?; cmp /root/f.bin /root/big.bin && echo SAME-BIG' % U, 10)
check('SAME-BIG' in out, 'curl downloads 300 KB over FTP, the same as over HTTP')
out = console('cat /etc/hostname > /root/up.txt; echo up from rustica >> /root/up.txt; curl -s -u test:secret -T /root/up.txt %s/sub/up.txt; echo RC=$?' % U, 6)
time.sleep(1)
try:
    up = open(W_DIR + '/ftp/sub/up.txt').read()
except OSError:
    up = ''
check('RC=0' in out and 'up from rustica' in up, 'curl uploads with -T (signed in)')
out = console('curl -s -u test:wrong %s/hello.txt; echo RC=$?' % U, 6)
check('RC=67' in out, 'a wrong password: exit 67')
out = console('curl -s --ssl-reqd --cacert /root/ca.pem -u test:secret %s/hello.txt; echo RC=$?' % U, 8)
check('hello over ftp' in out and 'RC=0' in out and 'AUTH TLS' in ftplog(), 'explicit FTPS (--ssl-reqd) with the server\'s certificate')
if 'RC=0' not in out:
    print(out[-1500:])
out = console('curl -s --ssl-reqd -u test:secret %s/hello.txt; echo RC=$?' % U, 8)
check('hello over ftp' not in out and re.search(r'RC=(35|60)', out) is not None, 'FTPS refuses a certificate it does not trust')

# 4. termscp in Terminal, signed in to the server
before = len(ftplog())
n = len(log()); console('terminal -e termscp -P secret ftp://test@10.0.2.2:%s &' % FP, 2)
end = time.time() + 40
while time.time() < end and not re.search(r"USER 'test' logged in", ftplog()[before:]):
    time.sleep(1)
check(re.search(r"USER 'test' logged in", ftplog()[before:]) is not None, 'termscp signs in over FTP')
end = time.time() + 20
while time.time() < end and not re.search(r'(LIST|MLSD|NLST)', ftplog()[before:]):
    time.sleep(1)
check(re.search(r'(LIST|MLSD|NLST)', ftplog()[before:]) is not None, 'termscp lists the remote folder')
time.sleep(3)
keep('termscp')
if fails:
    print(ftplog()[-3000:])

if fails:
    print('run-ap3-test: %d checks failed' % fails)
    print(log()[-6000:])
    if os.environ.get('KEEP_SHOTS'):
        mon('screendump /tmp/claude-0/ap3-last.ppm')
    sys.exit(1)
PY
    r=$?
    kill $Q 2>/dev/null; wait $Q 2>/dev/null
    return $r
}
boot desktop -nic user,model=virtio-net-pci -device qemu-xhci,id=x -device usb-tablet,bus=x.0 ||
    { echo "run-ap3-test: some checks failed"; exit 1; }
echo "run-ap3-test: all checks passed"

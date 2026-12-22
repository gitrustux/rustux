#!/bin/bash
# The browser's B1 test (2026-12-17, docs/BROWSER.md "Rich editors" and
# "Popovers", docs/TESTS.md): Servo in the Rustica browser on the desktop
# in QEMU, against a server on the host (10.0.2.2). Checks:
#   1. a rich editor (a contenteditable box with an empty paragraph, as
#      Froala makes rustux.com's reply box): a click in it, typing, a
#      Backspace, Enter (a new paragraph), more typing: its text is
#      "hello world" and "again", the page told by input events;
#   3. container queries (B1c): a page laid out as Google's results (a
#      fixed rail at the left, the columns of a grid set only in
#      @container rules): the content starts right of the rail;
#   2. popovers: a panel marked popover is not drawn until it is opened
#      (Google's results had one over them); its button (popovertarget)
#      opens it, above the page; a click outside closes it; showPopover()
#      and :popover-open from the page's script.
# Exit status 0 if all is well.
#
#   scripts/run-browser-b1-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, python3.
# scripts/test-data/box.woff2 (made by make-box-font.py, fontTools).
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy python3 openssl; do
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

mkdir -p "$W/www"
cp scripts/test-data/box.woff2 "$W/www/box.woff2"
mkdir -p "$W/www"
# 1. A rich editor: white box, its text checked by the page every 0.3 s
cat > "$W/www/edit.html" <<'HTML'
<!doctype html><html><head><title>Edit</title><style>
html, body { margin: 0; background: #20304a; }
#ed { margin: 40px; width: 800px; min-height: 300px; background: #ffffff; color: #000; font: 28px sans-serif; padding: 10px; }
</style></head><body>
<div id="ed" contenteditable="true"><p><br></p></div>
<script>
const ed = document.getElementById('ed');
let inputs = 0, done = false;
ed.addEventListener('input', () => inputs++);
const text = () => ed.innerText.replace(/\s+/g, ' ').trim();
setInterval(() => {
  if (!done && text() === 'hello world again') {
    done = true;
    const paras = ed.querySelectorAll('p, div').length;
    // green: the text, input events and two paragraphs; orange: the text only
    document.documentElement.style.background = document.body.style.background = inputs >= 10 && paras >= 2 ? '#20c060' : '#e08020';
  }
}, 300);
</script></body></html>
HTML
# 2. Popovers: a red panel (popover) and its button (blue); amber once the
# page's script saw it open through showPopover() and :popover-open
# 3. Container queries: a green rail fixed at the left (64 px); the page's
# grid has its columns (64 px for the rail, then the content, blue) only
# in an @container rule, as Google's results
cat > "$W/www/cq.html" <<'HTML'
<!doctype html><html><head><title>Container</title><style>
html, body { margin: 0; background: #ffffff; }
body { container: srp / inline-size; }
#rail { position: fixed; inset-inline-start: 0; inset-block-start: 0; inline-size: 64px; block-size: 100%; background: #30c030; opacity: 0.5; }
#grid { display: grid; grid-template-columns: 1fr; }
#content { background: #2050d0; height: 400px; }
@container srp (min-width: 500px) {
  #grid { grid-template-columns: 64px 600px 1fr; }
  #content { grid-column: 2; }
}
@container srp (max-width: 499.98px) {
  #content { background: #d02050; }
}
#mark { width: 50cqi; height: 50px; background: #e0a000; }
</style></head><body>
<div id="rail"></div>
<div id="grid"><div id="content"></div></div>
<div id="mark"></div>
<!-- frames have their own viewport: a hidden one (0x0) and a small one
     must not change the page's containers (Google's results have both) -->
<iframe src="about:blank" style="width: 0; height: 0; border: 0"></iframe>
<iframe src="about:blank" style="width: 200px; height: 40px; border: 0"></iframe>
</body></html>
HTML
cat > "$W/www/pop.html" <<'HTML'
<!doctype html><html><head><title>Popover</title><style>
html, body { margin: 0; background: #20304a; }
#open { margin: 40px; width: 300px; height: 120px; background: #2040c0; border: 0; }
#panel { width: 500px; height: 300px; background: #c02020; border: 0; padding: 0; }
</style></head><body>
<button id="open" popovertarget="panel"></button>
<div id="api" style="margin: 40px; width: 300px; height: 100px; background: #404040"></div>
<div id="panel" popover></div>
<script>
const p = document.getElementById('panel');
const log = [];
p.addEventListener('toggle', e => log.push(e.newState));
if ('popover' in HTMLElement.prototype && typeof p.showPopover === 'function' && p.popover === 'auto') document.getElementById('api').style.background = '#30a0a0';
document.addEventListener('keydown', e => { if (e.key === 'k') scriptOpen(); });
window.scriptOpen = () => {
  p.showPopover();
  const m = p.matches(':popover-open'), q = document.querySelectorAll(':popover-open').length;
  setTimeout(() => {
    p.hidePopover();
    // amber: :popover-open matched it, and the toggle event came
    document.documentElement.style.background = document.body.style.background = m && q === 1 && log.includes('open') ? '#c0a040' : '#a020a0';
  }, 500);
};
</script></body></html>
HTML
python3 - "$W" > "$W/ports" 2>"$W/www.log" <<'SERVER' &
import base64, functools, hashlib, http.server, socket, struct, sys, threading, time
W = sys.argv[1]
DATA = bytes((i * 7 + i // 251) & 255 for i in range(3000000))
open(W + '/slow.sha', 'w').write(hashlib.sha256(DATA).hexdigest())
class H(http.server.SimpleHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, *a): pass
    def do_GET(self):
        if not self.path.startswith('/slow.bin'):
            return super().do_GET()
        start = 0
        r = self.headers.get('Range', '')
        if r.startswith('bytes='):
            start = int(r[6:].split('-')[0] or 0)
            open(W + '/ranges.txt', 'a').write('%d\n' % start)
            self.send_response(206)
            self.send_header('Content-Range', 'bytes %d-%d/%d' % (start, len(DATA) - 1, len(DATA)))
        else:
            self.send_response(200)
        self.send_header('Content-Type', 'application/octet-stream')
        self.send_header('Content-Length', str(len(DATA) - start))
        self.end_headers()
        try:
            for i in range(start, len(DATA), 30000):
                self.wfile.write(DATA[i:i + 30000])
                self.wfile.flush()
                time.sleep(0.1)
        except OSError:
            pass
web = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(H, directory=W + '/www'))
# The WebSocket echo server: text comes back as "echo:" and the text
def ws_conn(c):
    req = b''
    while b'\r\n\r\n' not in req:
        d = c.recv(1024)
        if not d:
            return
        req += d
    key = [l.split(b':', 1)[1].strip() for l in req.split(b'\r\n') if l.lower().startswith(b'sec-websocket-key:')][0]
    acc = base64.b64encode(hashlib.sha1(key + b'258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest())
    c.sendall(b'HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ' + acc + b'\r\n\r\n')
    f = c.makefile('rb')
    while True:
        h = f.read(2)
        if len(h) < 2:
            return
        op, n = h[0] & 15, h[1] & 127
        if n == 126:
            n = struct.unpack('>H', f.read(2))[0]
        elif n == 127:
            n = struct.unpack('>Q', f.read(8))[0]
        mask = f.read(4) if h[1] & 128 else b'\0\0\0\0'
        data = bytes(b ^ mask[i % 4] for i, b in enumerate(f.read(n)))
        if op == 8:
            c.sendall(b'\x88\x02' + data[:2])
            return
        if op in (1, 2):
            out = (b'echo:' if op == 1 else b'') + data
            hdr = bytes([0x80 | op]) + (bytes([len(out)]) if len(out) < 126 else b'\x7e' + struct.pack('>H', len(out)))
            c.sendall(hdr + out)
wss = socket.socket()
wss.bind(('127.0.0.1', 0))
wss.listen(8)
def ws_loop():
    while True:
        c, _ = wss.accept()
        threading.Thread(target=ws_conn, args=(c,), daemon=True).start()
threading.Thread(target=ws_loop, daemon=True).start()
print(web.server_address[1], wss.getsockname()[1], flush=True)
web.serve_forever()
SERVER
SRV=$!
for _ in $(seq 50); do [ -s "$W/ports" ] && break; sleep 0.1; done
read -r HP WSP < "$W/ports"

qemu-system-x86_64 -machine q35 -m 1536M -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw,if=none,id=u \
    -device qemu-xhci -device usb-storage,drive=u -device usb-tablet \
    -nic user,model=virtio-net-pci \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
    -qmp unix:"$W/qmp",server,nowait >/dev/null 2>&1 &
Q=$!
python3 - "$W" "$HP" "$WSP" <<'PY'
import json, math, re, socket, sys, time
W_DIR, HP, WSP = sys.argv[1], sys.argv[2], sys.argv[3]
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

if not wait(r'rustux.*:.*/root.* > ', 150):
    print('no shell prompt')
    print(log()[-3000:])
    sys.exit(1)
end = time.time() + 120
while time.time() < end and count(0x6E89F8, (0, SH - 30, 50, SH)) < 40:
    time.sleep(2)
time.sleep(10)
n = console('for i in $(seq 120); do test -f /apps/org.rustica.browser/manifest && break; sleep 1; done; echo APP-$((40+2))', 3)
wait(r'APP-42', 150, n)

# 1. A rich editor
n = console('browser http://10.0.2.2:%s/edit.html &' % HP, 2)
desktop()
time.sleep(5)
mon('sendkey meta_l-up')
time.sleep(8)
box = None
for _ in range(20):
    box = find(0xFFFFFF, (0, 100, SW, SH), tol=4, run=400)
    if box:
        break
    time.sleep(1)
snap('edit-0')
check(box is not None, 'the editor is drawn (its white box at %s)' % (box,))
if box:
    click(box[0] + 200, box[1] + 40)
    time.sleep(1)
    n = len(log())
    type_('hello worlx')
    mon('sendkey backspace'); time.sleep(0.3)
    type_('d')
    mon('sendkey ret'); time.sleep(0.5)
    type_('again')
    g = wait_colour(0x20C060, 100000, 40)
    o = count(0xE08020)
    snap('edit-1')
    check(g >= 100000, 'typing, Backspace and Enter in a contenteditable box: "hello world", then "again" in a new paragraph, the page told by input events (%d pixels of green; %d of orange: the text without the events)' % (g, o))

# 3. Container queries
mon('sendkey ctrl-l'); time.sleep(1)
type_('10.0.2.2:%s/cq.html\n' % HP)
b = wait_colour(0x2050D0, 50000, 30)
time.sleep(2)
snap('cq-0')
pg = find(0x2050D0, (0, 100, SW, SH), tol=8, run=100)
# the rail is half see-through: blue under it would show as a mix; the
# content's left edge is where its blue run starts
check(200000 <= b <= 260000 and pg is not None and pg[0] >= 60, 'the grid has its columns from @container rules: the content, 600 wide, starts right of the rail (at x=%s; %d pixels of blue)' % (pg[0] if pg else '?', b))
check(count(0xD02050) < 1000, 'a container query that should not match does not (%d pixels of red)' % count(0xD02050))
am = count(0xE0A000)
check(20000 <= am <= 45000, 'container query units: 50cqi is half the page (%d pixels of amber, 50 high)' % am)

# 2. Popovers
mon('sendkey ctrl-l'); time.sleep(1)
n = len(log())
type_('10.0.2.2:%s/pop.html\n' % HP)
b = wait_colour(0x2040C0, 20000, 30)
time.sleep(2)
t = count(0x30A0A0)
check(t >= 20000, 'the popover API is there: popover, showPopover() (%d pixels of teal)' % t)
r = count(0xC02020)
snap('pop-0')
check(b >= 20000 and r < 1000, 'a closed popover is not drawn (%d pixels of its red; the button %d)' % (r, b))
btn = find(0x2040C0, (0, 100, SW, SH), tol=8, run=200)
if btn:
    click(btn[0] + 100, btn[1] + 50)
    r = wait_colour(0xC02020, 100000, 10)
    snap('pop-1')
    check(r >= 100000, 'its button (popovertarget) opens it, drawn above the page (%d pixels of red)' % r)
    click(SW - 40, SH - 80)
    time.sleep(2)
    r = count(0xC02020)
    snap('pop-2')
    check(r < 1000, 'a click outside closes it (%d pixels of red)' % r)
n = len(log())
mon('sendkey k')
a = wait_colour(0xC0A040, 100000, 15)
snap('pop-3')
check(a >= 100000, 'showPopover() from the page: :popover-open matches it, the toggle event comes (%d pixels of amber; %d of purple: not)' % (a, count(0xA020A0)))


if fails:
    print('run-browser-b1-test: %d checks failed' % fails)
    print(log()[-6000:])
    sys.exit(1)
PY
r=$?
kill $Q 2>/dev/null; wait $Q 2>/dev/null
[ $r -eq 0 ] && echo "run-browser-b1-test: all checks passed" || echo "run-browser-b1-test: some checks failed"
exit $r

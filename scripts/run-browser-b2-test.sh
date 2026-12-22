#!/bin/bash
# The browser's B2 test (2026-12-17, docs/BROWSER.md "B2", docs/TESTS.md):
# Servo in the Rustica browser on the desktop in QEMU, against a server on
# the host (10.0.2.2). Checks:
#   1. a textarea's rows are lines (rows x line-height), not ems: Google's
#      search box (rows=1, 16px font, line-height 22px) is tall enough for
#      its words ("Ask anything" was cut off at the bottom);
#   2. Media Source Extensions as YouTube's player goes: a seek while
#      playing to where nothing is held gives 'waiting' (the page appends
#      the data only then), then 'canplay' and 'playing', and it plays on;
#      a seek while paused leaves readyState below HAVE_FUTURE_DATA until
#      the data comes ('canplay'), then play() plays on;
#   3. a page's uncaught error is kept for FoxLabs' browser report
#      (page-errors.txt), its address without the query;
#   4. cookies written while the browser runs: a cookie set, the browser
#      killed (kill -9) a while later, started again: the cookie is sent;
#   5. the desktop stopped (as at a restart: TERM) asks the windows to
#      close: the browser ends as when closed, and its next start is not
#      taken for a crash.
# Exit status 0 if all is well.
#
#   scripts/run-browser-b2-test.sh [KERNEL.efi]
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
cp -r scripts/test-data/dashfar "$W/www/dashfar"
# 1. Google's search box: green when the textarea is rows x line-height
cat > "$W/www/ta.html" <<'HTML'
<!doctype html><html><head><title>Textarea</title><style>
html, body { margin: 0; background: #808080; }
.box { display: flex; width: 600px; margin: 40px; background: #fff; }
textarea { font: 16px / 40px sans-serif; line-height: 22px; padding: 14px 0 0 0; border: 0; margin: 0; resize: none;
  width: 100%; overflow-y: auto; display: flex; }
</style></head><body>
<div class="box"><textarea id="t" rows="1" placeholder="Ask anything"></textarea></div>
<script>
const t = document.getElementById('t');
setTimeout(() => {
  const h = t.clientHeight;
  console.log('textarea: clientHeight ' + h);
  document.documentElement.style.background = document.body.style.background = h >= 35 && h <= 38 ? '#20c060' : '#c02020';
}, 1500);
</script></body></html>
HTML
# 2. YouTube's way with a seek: the far data appended only on 'waiting'
# (playing), or once 'seeked' saw readyState below HAVE_FUTURE_DATA
# (paused), play() on 'canplay'
for mode in playing paused; do
cat > "$W/www/wait-$mode.html" <<HTML
<!doctype html><html><head><title>Wait $mode</title></head><body style="margin:0;background:#808080">
<video id="v" width="320" height="240"></video>
<script>
const MODE = '$mode';
HTML
cat >> "$W/www/wait-$mode.html" <<'HTML'
const get = async n => new Uint8Array(await (await fetch('dashfar/' + n)).arrayBuffer());
const append = async (sb, names) => {
  for (const n of names) {
    const b = await get(n);
    await new Promise(done => { sb.addEventListener('updateend', done, { once: true }); sb.appendBuffer(b); });
  }
};
const seg = (r, a, b) => { const o = []; for (let n = a; n <= b; n++) o.push('s-' + r + '-' + n + '.m4s'); return o; };
const v = document.getElementById('v'), ms = new MediaSource();
let vb, ab, sought = false, far = false, rs = -1, log = [];
for (const e of ['waiting', 'playing', 'pause', 'canplay', 'seeked'])
  v.addEventListener(e, () => log.push(e + '@' + v.currentTime.toFixed(1)));
const appendFar = async () => {
  if (far) return;
  far = true;
  await append(ab, seg(1, 70, 75));
  await append(vb, seg(0, 72, 75));
};
v.addEventListener('waiting', () => { if (MODE === 'playing' && sought) appendFar(); });
v.addEventListener('seeked', () => {
  if (MODE === 'paused' && sought) { rs = v.readyState; appendFar(); }
});
v.addEventListener('canplay', () => { if (MODE === 'paused' && far) v.play(); });
v.src = URL.createObjectURL(ms);
v.muted = true;
ms.addEventListener('sourceopen', async () => {
  ms.duration = 160;
  vb = ms.addSourceBuffer('video/mp4; codecs="avc1.64000c"');
  ab = ms.addSourceBuffer('audio/mp4; codecs="mp4a.40.2"');
  await append(vb, ['i-0.mp4'].concat(seg(0, 1, 10)));
  await append(ab, ['i-1.mp4'].concat(seg(1, 1, 15)));
  v.play();
});
const t0 = Date.now();
const tick = setInterval(() => {
  if (!sought && v.currentTime > 1.5) {
    sought = true;
    if (MODE === 'paused') v.pause();
    v.currentTime = 146.11;
  }
  const ok = MODE === 'playing' ? log.some(e => e.startsWith('waiting@146')) : rs >= 0 && rs < 3 && log.some(e => e.startsWith('canplay@146'));
  if (sought && v.currentTime > 148.5) {
    clearInterval(tick);
    console.log('wait-' + MODE + ': ' + log.join(' ') + ' readyState at seeked ' + rs);
    document.body.style.background = ok ? '#2090e0' : '#a020a0';
  } else if (Date.now() - t0 > 45000) {
    clearInterval(tick);
    console.log('wait-' + MODE + ': stuck at ' + v.currentTime.toFixed(2) + ' readyState ' + v.readyState + ' at seeked ' + rs + ' ' + log.join(' '));
    document.body.style.background = '#e0a020';
  }
}, 200);
</script></body></html>
HTML
done
# 3. A page's uncaught error
cat > "$W/www/err.html" <<'HTML'
<!doctype html><html><head><title>Error</title></head><body style="margin:0;background:#30a0a0">
<script>setTimeout(() => { throw new Error('b2-marker-' + (6 * 7)); }, 500);</script></body></html>
HTML
cat > "$W/www/plain.html" <<'HTML'
<!doctype html><html><head><title>Plain</title></head><body style="margin:0;background:#c0a040"></body></html>
HTML
python3 - "$W" > "$W/ports" 2>"$W/www.log" <<'SERVER' &
import functools, http.server, sys
W = sys.argv[1]
class H(http.server.SimpleHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, *a): pass
    def do_GET(self):
        # /setcookie gives a cookie that lasts an hour; /cookie is
        # green-blue if it came back, grey if not
        if self.path not in ('/setcookie', '/cookie'):
            return super().do_GET()
        back = 'rx=kept' in self.headers.get('Cookie', '')
        colour = 'b0b020' if self.path == '/setcookie' else '20a0b0' if back else '888888'
        page = ('<html><body style="margin:0;background:#%s"><div style="height:300px">cookie</div></body></html>' % colour).encode()
        self.send_response(200)
        if self.path == '/setcookie':
            self.send_header('Set-Cookie', 'rx=kept; Max-Age=3600; Path=/')
        self.send_header('Content-Type', 'text/html')
        self.send_header('Content-Length', str(len(page)))
        self.end_headers()
        self.wfile.write(page)
web = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(H, directory=W + '/www'))
print(web.server_address[1], 0, flush=True)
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

# 1. Google's search box
n = console('browser http://10.0.2.2:%s/ta.html > /tmp/b2a.log 2>&1 &' % HP, 2)
desktop()
time.sleep(5)
mon('sendkey meta_l-up')
g = wait_colour(0x20C060, 200000, 60)
r = count(0xC02020)
snap('ta')
check(g >= 200000, "a textarea's rows are lines: rows=1 with line-height 22px and 14px above is 36 high (%d pixels of green; %d of red: not)" % (g, r))

# 2. Seeks as YouTube's player makes them
for mode in ('playing', 'paused'):
    mon('sendkey ctrl-l'); time.sleep(1)
    type_('10.0.2.2:%s/wait-%s.html\n' % (HP, mode))
    end = time.time() + 75
    b = a = p = 0
    while time.time() < end:
        b, a, p = count(0x2090E0), count(0xE0A020), count(0xA020A0)
        if b > 200000 or a > 200000 or p > 200000:
            break
        time.sleep(2)
    snap('wait-' + mode)
    if mode == 'playing':
        check(b > 200000, "a seek while playing to where nothing is held: 'waiting' (the page appends then), 'canplay', 'playing', and it plays on (%d pixels of blue; %d amber: stuck; %d purple: no 'waiting')" % (b, a, p))
    else:
        check(b > 200000, "a seek while paused: readyState below HAVE_FUTURE_DATA until the data comes, then 'canplay', and play() plays on (%d pixels of blue; %d amber: stuck; %d purple: not so)" % (b, a, p))

# 3. A page's uncaught error, kept for FoxLabs
mon('sendkey ctrl-l'); time.sleep(1)
type_('10.0.2.2:%s/err.html?secret=b2q\n' % HP)
wait_colour(0x30A0A0, 200000, 30)
time.sleep(3)
n = console('cat $HOME/.local/share/apps/org.rustica.browser/page-errors.txt; echo ERRS-$((6*7))', 2)
m = wait(r'ERRS-42', 30, n)
out = log()[n:]
check('b2-marker-42' in out and '10.0.2.2' in out and 'secret=b2q' not in out.split('ERRS-42')[0].split('page-errors.txt')[-1], "a page's uncaught error is kept (page-errors.txt: the site and the error, the address's query left out)")
desktop()

# 4. Cookies written while the browser runs
mon('sendkey ctrl-l'); time.sleep(1)
type_('10.0.2.2:%s/setcookie\n' % HP)
got = wait_colour(0xB0B020, 100000, 30)
check(got >= 100000, 'a page sets a cookie (%d pixels of #b0b020)' % got)
time.sleep(20)
mon('sendkey ctrl-l'); time.sleep(1)
type_('10.0.2.2:%s/plain.html\n' % HP)
wait_colour(0xC0A040, 100000, 30)
time.sleep(3)
n = console('for p in $(ps | grep netsurf | cut -c1-7); do kill -9 $p; done; sleep 1; echo KILLED-$((6*7))', 2)
wait(r'KILLED-42', 30, n)
console('browser http://10.0.2.2:%s/cookie > /tmp/b2b.log 2>&1 &' % HP, 2)
desktop()
back = wait_colour(0x20A0B0, 100000, 60)
snap('cookie')
check(back >= 100000, 'the browser killed 20 s after a cookie was set, started again at once: the cookie is sent (%d pixels of #20a0b0)' % back)
n = console('grep -c "taken over" /tmp/b2b.log; echo TAKEN-$((6*7))', 2)
m = wait(r'(\d+)\s+TAKEN-42', 30, n)
check(m is not None and m.group(1) == '1', "the killed browser's storage mark, stale, is taken over (%s)" % (m.group(1) if m else '?'))
desktop()

# 5. The desktop stopped (TERM, as at a restart): the windows asked to close
n = console('svc stop desktop; sleep 2; tail -12 /tmp/b2b.log; logs -u desktop | grep -c "closing the windows"; echo STOPPED-$((6*7))', 2)
m = wait(r'(\d+)\s+STOPPED-42', 60, n)
out = log()[n:]
check(m is not None and int(m.group(1)) >= 1, 'the desktop, stopped, asks the windows to close first (its log: %s)' % (m.group(1) if m else '?'))
check('window closed' in out and 'Servo shut down' in out and 'org.rustica.browser ended (0)' in out, 'the browser ends as when its window is closed (its log: window closed, Servo shut down, ended 0)')
n = console('svc start desktop; sleep 15; echo STARTED-$((6*7))', 2)
wait(r'STARTED-42', 60, n)
console('browser http://10.0.2.2:%s/plain.html > /tmp/b2c.log 2>&1 &' % HP, 2)
desktop()
wait_colour(0xC0A040, 100000, 60)
n = console('cat /tmp/b2c.log | grep -c "after a crash"; echo CRASH-$((6*7))', 2)
m = wait(r'(\d+)\s+CRASH-42', 30, n)
check(m is not None and m.group(1) == '0', 'its next start is not taken for a crash (%s lines "after a crash")' % (m.group(1) if m else '?'))

if fails:
    print('run-browser-b2-test: %d checks failed' % fails)
    print(log()[-6000:])
    sys.exit(1)
PY
r=$?
kill $Q 2>/dev/null; wait $Q 2>/dev/null
[ $r -eq 0 ] && echo "run-browser-b2-test: all checks passed" || echo "run-browser-b2-test: some checks failed"
exit $r

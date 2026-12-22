#!/bin/bash
# The browser's tabs test (0.2.62 group 1, 2026-12-22; docs/BROWSER.md,
# docs/TESTS.md): the Rustica browser (Servo) on the desktop in QEMU,
# against a server on the host (10.0.2.2). Checks:
#   1. pages' errors keep their stacks (G1): an error thrown three calls
#      deep and an unhandled rejection, each logged with its stack and the
#      script's address once ("[1]");
#   2. a second browser opened while one is (G6): it says so, restores
#      nothing and counts no crash;
#   3. a tab that plays sound shows it ("playing");
#   4. the tab's right-click menu (G2): its items; Mute tab mutes the
#      page's audio and its frame's (the page turns green), Unmute gives
#      it back; Duplicate; Close other tabs; Reopen closed tab.
# Exit status 0 if all is well.
#
#   scripts/run-browser-tabs-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, python3.
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy python3; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
W=$(mktemp -d)
trap 'kill $Q $SRV 2>/dev/null; [ -n "${SHOTS:-}" ] && cp "$W/console.log" "$SHOTS/" 2>/dev/null; rm -rf "$W"' EXIT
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
# 1. Errors: thrown three calls deep from a timer; a rejection nobody takes
cat > "$W/www/err.js" <<'JS'
function deep(v) { if (!Number.isFinite(v)) throw new Error('int64'); }
function middle() { deep(NaN); }
setTimeout(function outer() { middle(); }, 300);
setTimeout(function () { Promise.reject(new Error('rejected-here')); }, 600);
JS
cat > "$W/www/err.html" <<'HTML'
<!doctype html><html><head><title>Errors</title></head><body style="margin:0;background:#305070">
<script src="err.js"></script></body></html>
HTML
cat > "$W/www/plain.html" <<'HTML'
<!doctype html><html><head><title>Plain</title></head><body style="margin:0;background:#706030"></body></html>
HTML
# 3-4. Sound: a page and its frame each play a tone in a loop; the page is
# amber while both play, green while both are muted, red if one stops
python3 - "$W/www/tone.wav" <<'WAV'
import math, struct, sys, wave
w = wave.open(sys.argv[1], 'wb')
w.setnchannels(1); w.setsampwidth(2); w.setframerate(22050)
w.writeframes(b''.join(struct.pack('<h', int(3000 * math.sin(2 * math.pi * 440 * i / 22050))) for i in range(22050 * 2)))
w.close()
WAV
cat > "$W/www/frame.html" <<'HTML'
<!doctype html><html><body><audio id="a" src="tone.wav" autoplay loop></audio><script>
var a = document.getElementById('a');
setInterval(function () { parent.postMessage({ tone: a.muted ? 'muted' : a.paused ? 'paused' : 'playing' }, '*'); }, 300);
</script></body></html>
HTML
cat > "$W/www/sound.html" <<'HTML'
<!doctype html><html><head><title>Sound</title></head><body style="margin:0;background:#808080">
<audio id="a" src="tone.wav" autoplay loop></audio>
<iframe src="frame.html" style="width:10px;height:10px;border:0"></iframe>
<script>
var a = document.getElementById('a'), f = 'none';
addEventListener('message', function (e) { if (e.data && e.data.tone) f = e.data.tone; });
setInterval(function () {
  var me = a.muted ? 'muted' : a.paused ? 'paused' : 'playing';
  document.body.style.background = me == 'muted' && f == 'muted' ? '#20c060' : me == 'playing' && f == 'playing' ? '#c0a040' : me == 'muted' ? '#2040c0' : f == 'muted' ? '#c02020' : '#202020';
}, 250);
</script></body></html>
HTML
python3 - "$W" > "$W/ports" 2>"$W/www.log" <<'SERVER' &
import functools, http.server, sys
W = sys.argv[1]
class H(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a): pass
web = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(H, directory=W + '/www'))
print(web.server_address[1], flush=True)
web.serve_forever()
SERVER
SRV=$!
for _ in $(seq 50); do [ -s "$W/ports" ] && break; sleep 0.1; done
read -r HP < "$W/ports"

qemu-system-x86_64 -machine q35 -m 1536M -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw,if=none,id=u \
    -device qemu-xhci -device usb-storage,drive=u -device usb-tablet \
    -nic user,model=virtio-net-pci \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
    -qmp unix:"$W/qmp",server,nowait >/dev/null 2>&1 &
Q=$!
python3 - "$W" "$HP" <<'PY'
import json, math, os, re, socket, sys, time
W_DIR, HP = sys.argv[1], sys.argv[2]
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

def rclick(x, y):
    to(x, y)
    qmp_events([{'type': 'btn', 'data': {'down': True, 'button': 'right'}}])
    qmp_events([{'type': 'btn', 'data': {'down': False, 'button': 'right'}}])
    time.sleep(0.8)

def menu_pick(downs):
    """The open menu's item DOWNS rows below its first (separators skipped)"""
    to(640, 780)
    time.sleep(0.3)
    for _ in range(downs):
        mon('sendkey down')
    mon('sendkey ret')
    time.sleep(1.5)

# 1. Pages' errors with their stacks (G1)
n = console('browser http://10.0.2.2:%s/err.html &' % HP, 2)
desktop()
time.sleep(5)
mon('sendkey meta_l-up')
m = wait(r'page error 10\.0\.2\.2: error: [^\n]*int64[^\n]* \| stack: deep@\[1\]:1:\d+ < middle@\[1\]:2:\d+ < outer@\[1\]:3:\d+[^\n]*\| scripts: \[1\] http://10\.0\.2\.2:%s/err\.js' % HP, 60, n)
if not m:
    print('\n'.join('    ' + l for l in log()[n:].splitlines() if 'page error' in l))
check(m is not None, 'an uncaught error is logged with its stack, three calls deep, and its script once ([1])')
m = wait(r'page error 10\.0\.2\.2: rejection: Error: rejected-here \| stack: [^\n]*@\[1\]:4:\d+[^\n]*\| scripts: \[1\] http://10\.0\.2\.2:%s/err\.js' % HP, 30, n)
check(m is not None, 'an unhandled rejection is logged with its stack')
check(wait_colour(0x305070, 100000, 30) >= 100000, 'the page is shown')

# 2. A second browser while the first is open (G6)
n = console('browser http://10.0.2.2:%s/plain.html &' % HP, 2)
desktop()
second = wait(r'session: another browser is open; this one keeps no session', 60, n)
shown = wait_colour(0x706030, 100000, 60)
time.sleep(3)
out = log()[n:]
check(second is not None and shown >= 100000, 'a second browser starts, and knows another one is open')
check('after a crash' not in out and 'restored' not in out, 'it restores no tabs and counts no crash')
n = len(log())
mon('sendkey alt-f4')
check(wait(r'Servo shut down', 60, n) is not None, 'the second browser closes')
time.sleep(3)
check(wait_colour(0x305070, 100000, 30) >= 100000, 'the first is still there')

# 3. A tab that plays sound
n = len(log())
mon('sendkey ctrl-t')
time.sleep(2)
type_('10.0.2.2:%s/sound.html\n' % HP)
amber = wait_colour(0xC0A040, 100000, 60)
check(amber >= 100000, 'the page and its frame both play (%d pixels of amber)' % amber)
check(wait(r'browser: tab \d+: playing', 30, n) is not None, 'the tab is known to play')
snap('playing')

# 4. The tab's menu: the second tab (the sound page) right-clicked; its
# strip found from above the page
p = find(0xC0A040, (0, 0, SW, SH), run=40)
top = p[1] if p else 200
TX, TY = 360, None
for y in range(6, max(8, top - 20), 6):
    n = len(log())
    rclick(TX, y)
    if wait(r'tab menu: ', 2, n):
        TY = y
        break
    mon('sendkey esc')
    time.sleep(0.3)
m = re.search(r'tab menu: ([^\n]*)', log()[n:]) if TY else None
items = m.group(1).strip() if m else ''
check(items.startswith('New tab, Reload, Duplicate, Mute tab, Bookmark tab, Close tab, Close other tabs') and 'Reopen closed tab' not in items,
      'right-clicking a tab gives its menu (%s; at y=%s)' % (items, TY))
snap('menu')
if TY is None:
    TY = 20
n = len(log())
menu_pick(3)
check(wait(r'tab sound: muted', 20, n) is not None, 'Mute tab')
green = wait_colour(0x20C060, 100000, 30)
check(green >= 100000, 'the page\'s audio and its frame\'s are muted (%d pixels of green; %d blue: the frame not muted, %d red: the page not muted)' % (green, wait_colour(0x2040C0, 1, 1), wait_colour(0xC02020, 1, 1)))
snap('muted')
n = len(log())
rclick(TX, TY)
m = wait(r'tab menu: ([^\n]*)', 5, n)
check(m is not None and 'Unmute tab' in m.group(1), 'the menu now offers Unmute tab')
menu_pick(3)
check(wait(r'tab sound: unmuted', 20, n) is not None and wait_colour(0xC0A040, 100000, 30) >= 100000, 'Unmute tab: both play again')
n = len(log())
rclick(TX, TY)
menu_pick(2)
check(wait(r'tab duplicated \(from 2\), 3 tabs', 20, n) is not None, 'Duplicate: a third tab')
n = len(log())
rclick(TX, TY)
menu_pick(6)
closed = len(re.findall(r'tab closed, \d+ left', log()[n:] if wait(r'tab closed, 1 left', 20, n) else ''))
check(closed == 2, 'Close other tabs: the other two closed (%d)' % closed)
n = len(log())
rclick(150, TY)
m = wait(r'tab menu: ([^\n]*)', 5, n)
check(m is not None and m.group(1).strip().endswith('Close tab, Reopen closed tab'), 'with one tab: no Close other tabs, and Reopen closed tab (%s)' % (m.group(1) if m else '?'))
menu_pick(6)
check(wait(r'tab reopened http://10\.0\.2\.2:%s/' % HP, 20, n) is not None, 'Reopen closed tab')

print('run-browser-tabs-test: %s' % ('all checks passed' if fails == 0 else '%d checks failed' % fails))
sys.exit(1 if fails else 0)
PY
r=$?
kill $Q 2>/dev/null; wait $Q 2>/dev/null
exit $r

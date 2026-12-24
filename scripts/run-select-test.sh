#!/bin/bash
# The selection test (0.3.0, docs/TESTS.md): several items chosen at once
# on the desktop and in Files, as other desktops do. Boots the desktop in
# QEMU with four files in ~/Desktop and checks:
#   1. a rectangle drawn on the empty desktop chooses the icons it touches;
#   2. Ctrl+click adds one more;
#   3. a drag of one of them moves all four (to the fourth column);
#   4. Shift+click takes the icons between the last one clicked and this
#      one, in the order they stand down the columns;
#   5. Ctrl+A chooses all, Esc none;
#   6. Ctrl+C on the desktop, Ctrl+V in Files: the four copied there (the
#      clipboard Files and the desktop share);
#   7. in Files, a rectangle from below the rows chooses rows, Ctrl+C
#      copies them all;
#   8. Delete with two chosen on the desktop: both in the trash.
# Exit status 0 if all is well. SHOTS=DIR keeps the screen pictures.
#
#   scripts/run-select-test.sh [KERNEL.efi]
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
trap 'kill $Q 2>/dev/null; rm -rf "$W"' EXIT
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
echo desktop nowelcome > "$W/cmdline.txt"
mcopy -i "$W/boot.img" "$W/cmdline.txt" ::/EFI/BOOT/cmdline.txt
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

def click(x, y):
    to(x, y)
    button(True)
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

NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', "'": 'apostrophe',
         '|': 'shift-backslash', '&': 'shift-7', '$': 'shift-4', '(': 'shift-9', ')': 'shift-0', ',': 'comma',
         '"': 'shift-apostrophe', '@': 'shift-2', ':': 'shift-semicolon',
         '!': 'shift-1', '=': 'equal'}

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

ACCENT, LOCKBOX, TOAST = 0x6E89F8, 0x242428, 0x242428  # the BlackFox theme (ACCENT: the fox, magenta to cyan, at its middle)
PRIMARY = 0xBD93F9  # BlackFox's primary


def is_fox(c):
    # a point of BlackFox's fox anywhere on its gradient (magenta #E040FB to
    # cyan #29B6F6): blue high, green under it
    return (c & 255) > 0xE0 and (c >> 8 & 255) < 0xC8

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

def rbutton(down):
    qmp_events([{'type': 'btn', 'data': {'down': down, 'button': 'right'}}])

NAMES.update({'>': 'shift-dot', '\\': 'backslash', '=': 'equal', '?': 'shift-slash'})

def lbutton(down):
    qmp_events([{'type': 'btn', 'data': {'down': down, 'button': 'left'}}])

def drag(x0, y0, x1, y1, steps=12):
    to(x0, y0)
    time.sleep(0.3)
    lbutton(True)
    time.sleep(0.3)
    for i in range(1, steps + 1):
        to(x0 + (x1 - x0) * i // steps, y0 + (y1 - y0) * i // steps)
        time.sleep(0.12)
    time.sleep(0.5)
    lbutton(False)
    time.sleep(1.5)

def console(cmd, wait_s=3):
    key('ctrl-alt-f1')
    time.sleep(1)
    type_(cmd + '\n')
    time.sleep(wait_s)
    key('ctrl-alt-f7')
    time.sleep(3)

def region(px, x0, y0, x1, y1, step=2):
    return [px(x, y) for y in range(y0, y1, step) for x in range(x0, x1, step)]

def keyq(k, down):
    qmp_events([{'type': 'key', 'data': {'down': down, 'key': {'type': 'qcode', 'data': k}}}])

def mclick(x, y, mod=None):
    # a click, with a modifier key held
    to(x, y)
    time.sleep(0.3)
    if mod:
        keyq(mod, True)
    lbutton(True)
    lbutton(False)
    if mod:
        keyq(mod, False)
    time.sleep(1)

def keep(name):
    # the screen picture kept (SHOTS)
    d = os.environ.get('SHOTS')
    if d:
        screen()
        import shutil
        shutil.copy('%s/s%d.ppm' % (W_DIR, shot[0]), '%s/%s.ppm' % (d, name))

# The desktop writes to the system log, not the console: its lines are
# checked at the end, from logs
later = []
def expect(pat, what):
    later.append((pat, what))

# The desktop's cells: 96 x 92 from 8, 8; Home, Trash, a, b, c and d.txt
# down the first column
X = lambda col: 8 + col * 96 + 48
Y = lambda row: 8 + row * 92 + 44

check(wait_pixel(25, 787, ACCENT, 90), 'the panel\'s fox button')
time.sleep(4)
n0 = len(log())
console('mkdir -p /root/Desktop; for f in a b c d; do echo $f > /root/Desktop/$f.txt; done')
time.sleep(3)
keep('0-icons')

# 1. A rectangle from the empty desktop over a, b and c (rows 2-4)
to(240, 200)
time.sleep(0.3)
lbutton(True)
for i in range(1, 9):
    to(240 - 220 * i // 8, 200 + (Y(4) - 200) * i // 8)
    time.sleep(0.12)
keep('1-rectangle')
lbutton(False)
time.sleep(1)
expect(r'desk: rectangle: 3 chosen', 'a rectangle on the empty desktop chose a, b and c')

# 2. Ctrl+click adds d
mclick(X(0), Y(5), 'ctrl')
expect(r'desk: chosen d\.txt \(4\)', 'Ctrl+click added d.txt (four chosen)')
keep('2-four')

# 3. One of them dragged: all four to the fourth column
drag(X(0), Y(2), X(3), Y(2))
time.sleep(2)
expect(r'desk: drag /root/Desktop/a\.txt /root/Desktop/b\.txt /root/Desktop/c\.txt /root/Desktop/d\.txt', 'the drag took all four')
for f, r in (('a', 2), ('b', 3), ('c', 4), ('d', 5)):
    expect(r'desk: moved %s\.txt to 3 %d' % (f, r), '%s.txt moved to the fourth column, row %d' % (f, r))
keep('3-moved')

# 4. Shift+click: Home, then b: Home, Trash, a and b (down the columns)
mclick(X(0), Y(0))
time.sleep(0.5)
mclick(X(3), Y(3), 'shift')
expect(r'desk: chosen b\.txt \(4\)', 'Shift+click took Home to b.txt (four)')

# 5. Ctrl+A, Esc
key('ctrl-a')
time.sleep(1)
expect(r'desk: all chosen \(6\)', 'Ctrl+A chose all six')
key('esc')
time.sleep(1)

# 6. A rectangle over the four, Ctrl+C; Ctrl+V in Files
n6 = len(log())
drag(X(3) + 70, Y(2) - 60, X(3) - 30, Y(5) + 10, 8)
expect(r'desk: rectangle: 4 chosen', 'a rectangle over the fourth column chose the four')
key('ctrl-c')
time.sleep(1)
expect(r'desk: copied 4', 'Ctrl+C copied the four')
console('mkdir -p /root/Documents/dst; files /root/Documents/dst &', 6)
time.sleep(2)
key('ctrl-v')
time.sleep(3)
pasted = all(wait(r'files: copied /root/Desktop/%s\.txt -> /root/Documents/dst/%s\.txt' % (f, f), 5, n6) for f in 'abcd')
check(pasted, 'Ctrl+V in Files pasted the four the desktop copied')
keep('6-files')

# 7. In Files: a rectangle from below the rows up over the second and
# third rows, Ctrl+C
n7 = len(log())
FILES_ROWS = os.environ.get('FILES_ROWS')
if FILES_ROWS:
    x0, ybelow, yrow2 = map(int, FILES_ROWS.split(','))
else:
    x0, ybelow, yrow2 = 600, 400, 220
drag(x0, ybelow, x0 - 40, yrow2, 8)
keep('7-files-rectangle')
key('ctrl-c')
time.sleep(2)
n_copied = len(re.findall(r'files: copy /root/Documents/dst/', log()[n7:]))
check(n_copied >= 2, 'a rectangle from below the rows chose rows in Files, Ctrl+C copied them (%d)' % n_copied)
key('alt-f4')
time.sleep(2)

# 8. Two chosen on the desktop (c and d), Delete
n8 = len(log())
drag(X(3) + 70, Y(4) - 30, X(3) - 30, Y(5) + 10, 8)
key('delete')
time.sleep(2)
expect(r'desk: rectangle: 2 chosen', 'a rectangle over c and d chose them')
expect(r'desk: trash /root/Desktop/c\.txt', 'Delete put c.txt in the trash')
expect(r'desk: trash /root/Desktop/d\.txt', 'and d.txt')
keep('8-deleted')

key('ctrl-alt-f1')
time.sleep(1)
n = len(log())
type_('echo console works; logs | grep -E "desk: (rectangle|chosen|all chosen|drag|moved|copied|trash)" | tail -40; echo left: $(ls /root/Desktop); echo dst: $(ls /root/Documents/dst)\n')
wait(r'console works', 10, n)
time.sleep(5)
out = log()[n:]
for pat, what in later:
    check(re.search(pat, out) is not None, what)
check(re.search(r'left: a\.txt b\.txt\s', out) is not None, 'c.txt and d.txt gone from ~/Desktop, a.txt and b.txt left')
check(re.search(r'dst: a\.txt b\.txt c\.txt d\.txt', out) is not None, 'the four pasted into Files\' folder')
sys.exit(1 if fails else 0)
PY
    r=$?
    kill $Q 2>/dev/null; wait $Q 2>/dev/null
    return $r
}
boot desktop -device qemu-xhci,id=x -device usb-tablet,bus=x.0 || { echo "run-select-test: some checks failed"; exit 1; }
echo "run-select-test: all checks passed"

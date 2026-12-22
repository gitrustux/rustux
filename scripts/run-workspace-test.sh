#!/bin/bash
# The workspaces, tiling and overview test (0.2.60, V3 V4 V5 V6;
# docs/WINDOWS.md, docs/TESTS.md). Boots the desktop in QEMU and checks:
#   1. Super+T tiles automatically: one window fills the work area, a
#      second takes half of it; Super+T again: each back as it was;
#   2. Super+W shows the overview (the workspaces down the left), Esc
#      closes it;
#   3. Super+Shift+2 moves the window in focus to workspace 2 (gone from
#      the screen and from the window list); the panel's "2" shows it;
#      Ctrl+Alt+Left goes back to workspace 1;
#   4. tiling=auto written into ~/.config/rustica.conf tiles at once (the
#      window system reads it again), tiling=off untiles;
#   5. style=topbar in panel.conf: a bar at the top (the fox top left) and
#      the dock at the bottom; style=classic again: the dock stops.
# Exit status 0 if all is well.
#
#   scripts/run-workspace-test.sh [KERNEL.efi]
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

NAMES.update({'*': 'shift-8', '>': 'shift-dot', '\\': 'backslash', '=': 'equal', '?': 'shift-slash'})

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

def is_win(c, colours):
    return any(near(c, w, 10) for w in colours)

check(wait_pixel(25, 787, ACCENT, 90), 'the panel\'s fox button')
time.sleep(4)
n0 = len(log())
# The workspaces' buttons on the panel (0.2.60's default): "1" pressed
px = screen()
check(near(px(856, 775), 0x3D2C63, 24), 'the panel shows the workspaces, the first pressed (%06x)' % px(856, 775))

# 1. Automatic tiling
px = screen()
wall_l, wall_r, wall_b = px(60, 400), px(1220, 400), px(60, 640)
console('wintest One -s 520x360 &', 6)
time.sleep(2)
key('meta_l-t')
time.sleep(3)
px = screen()
c_one = px(60, 400)
check(near(px(1220, 400), c_one, 10) and not near(c_one, wall_l, 10) and not near(px(1220, 400), wall_r, 10),
      'Super+T: One fills the work area (%06x)' % c_one)
console('wintest Two -s 480x340 &', 6)
time.sleep(2)
px = screen()
a, b = px(300, 400), px(960, 400)
c_two = a if near(b, c_one, 10) else b
check(not near(a, b, 10) and is_win(a, [c_one, c_two]) and is_win(b, [c_one, c_two]) and not near(c_two, wall_l, 10),
      'a second window: each takes half (%06x, %06x)' % (a, b))
key('meta_l-t')
time.sleep(3)
px = screen()
# (the windows open cascaded from 40,64: below them and right of them is wallpaper)
check(near(px(60, 640), wall_b, 10) and near(px(1220, 400), wall_r, 10), 'Super+T again: both back to their sizes (%06x, %06x)' % (px(60, 640), px(1220, 400)))

# 2. The overview
before = px(80, 170)
key('meta_l-w')
time.sleep(3)
px = screen()
check(near(px(80, 170), 0x242428, 10) and near(px(21, 60), PRIMARY, 30), 'Super+W: the overview, the workspaces down the left (%06x)' % px(80, 170))
key('esc')
time.sleep(2)
px = screen()
check(not near(px(21, 60), PRIMARY, 30), 'Esc closes it')

# 3. Workspaces
key('meta_l-shift-2')
time.sleep(2)
click(895, 782)
time.sleep(2)
px = screen()
check(near(px(895, 775), 0x3D2C63, 24), 'the panel\'s "2": workspace 2 shown (%06x)' % px(895, 775))
key('ctrl-alt-left')
time.sleep(2)
px = screen()
check(near(px(856, 775), 0x3D2C63, 24), 'Ctrl+Alt+Left: workspace 1 again (%06x)' % px(856, 775))

# 4. The appearance's tiling=
console('mkdir -p /root/.config; echo tiling=auto >> /root/.config/rustica.conf', 4)
time.sleep(3)
px = screen()
check(is_win(px(60, 400), [c_one, c_two]) and is_win(px(1220, 400), [c_one, c_two]), 'tiling=auto in rustica.conf: the window fills the area')
console('echo tiling=off > /root/.config/rustica.conf', 4)
time.sleep(3)
px = screen()
check(near(px(60, 640), wall_b, 10) and near(px(1220, 400), wall_r, 10), 'tiling=off: back to its size (%06x)' % px(60, 640))

# 5. The top bar and the dock
console('mkdir -p /root/.config/rustica; echo style=topbar > /root/.config/rustica/panel.conf', 6)
time.sleep(4)
px = screen()
n = sum(1 for x in range(10, 40, 2) for y in range(4, 32, 2) if is_fox(px(x, y)))
check(n >= 20, 'style=topbar: the bar at the top (%d fox points)' % n)
console('echo style=classic > /root/.config/rustica/panel.conf', 6)
time.sleep(4)

key('ctrl-alt-f1')
time.sleep(1)
n = len(log())
type_('echo console works; logs | grep -E "compositor: (tiling|workspace|window .*(to workspace|untiled)|overview)|panel: (show workspace|workspace|the dock|tiling)" | tail -60\n')
wait(r'console works', 10, n)
time.sleep(5)
out = log()[n0:]
check('compositor: tiling automatic (Super+T)' in out and 'compositor: tiling off (Super+T)' in out, 'the compositor: tiling on and off by Super+T')
check(re.search(r'compositor: overview on \(\d+ windows\)', out) is not None and 'compositor: overview off' in out, 'the compositor: the overview on and off')
check(re.search(r'compositor: window "(One|Two)" to workspace 2', out) is not None, 'the compositor: a window to workspace 2')
check('panel: show workspace 2' in out and 'compositor: workspace 2' in out and 'compositor: workspace 1' in out, 'the panel asked for workspace 2; Ctrl+Alt+Left back to 1')
check('compositor: tiling automatic, gaps 8' in out and 'compositor: tiling off, gaps 8' in out, 'the compositor read tiling=auto, then tiling=off')
check('panel: the dock started' in out and 'panel: the dock of root' in out and 'panel: the dock stopped' in out, 'the panel started the dock and stopped it')
if fails:
    print('--- the log lines read:')
    print(out[-4000:])
sys.exit(1 if fails else 0)
PY
    r=$?
    kill $Q 2>/dev/null; wait $Q 2>/dev/null
    return $r
}
boot desktop -device qemu-xhci,id=x -device usb-tablet,bus=x.0 || { echo "run-workspace-test: some checks failed"; exit 1; }
echo "run-workspace-test: all checks passed"

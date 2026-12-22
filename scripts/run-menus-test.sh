#!/bin/bash
# The right-click menus test (2026-12-09, CHECKLIST "Next" item 3;
# docs/TESTS.md). Boots Rustux in QEMU with "desktop" and a USB tablet and
# checks the menus a right click opens:
#   1. Terminal's: Select all, Copy (the clipboard read with clip), Paste;
#   2. a window's title bar (the compositor's): Always on top, Close;
#   3. the panel's empty part: Panel settings, System Monitor;
#   4. a text field's (the toolkit's, in every app; Files' address bar):
#      Select all, Copy, Paste, and Ctrl+Z; Files with several rows chosen
#      (Ctrl+click): Copy the paths, Delete; Add to Places;
#   5. Files: Descending, and Choose another app... on a file (2026-12-21).
# Exit status 0 if all is well.
#
#   scripts/run-menus-test.sh [KERNEL.efi]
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
trap 'kill $Q 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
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

ACCENT, LOCKBOX, TOAST = 0x6E89F8, 0x242428, 0x242428  # the BlackFox theme (ACCENT: the fox, magenta to cyan, at its middle)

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

# 1. Terminal's menu (its rows: 28 high from 4 below the click, a
# separator 14): Select all, Copy; Paste
console('RUSTICA_WINDOW_AT=40,64 terminal &', 8)
type_('echo menu-$((40+2))\n')
time.sleep(2)
n = len(log())
rclick(300, 250)
click(320, 250 + 4 + 2 * 28 + 14)
rclick(300, 250)
click(320, 250 + 4 + 14)
out = console('clip | grep -c menu-42', 4)
check(re.search(r'\n[1-9]\d*\s*\n', out) is not None, 'Terminal: right click, Select all; again, Copy: the screen is on the clipboard (clip)')
console("clip 'echo pasted-$((6*7)) > /tmp/p.txt'", 3)
rclick(300, 250)
click(320, 250 + 4 + 28 + 14)
key('ret')
time.sleep(2)
out = console('cat /tmp/p.txt', 3)
check('pasted-42' in out, 'Terminal: right click, Paste: the pasted command ran (pasted-42)')

# 2. The title bar's menu (the compositor's: rows of 28 from 4 below the
# click): Always on top, then Close
n = len(log())
rclick(300, 50)
pass
click(320, 50 + 4 + 2 * 28 + 14)
pass
rclick(300, 50)
click(320, 50 + 4 + 3 * 28 + 14)
check(logged('window menu at'), 'a right click on the title bar opens the window menu')
check(logged('Always on top'), 'the window menu: Always on top')
check(logged(': Close'), 'the window menu: Close')
time.sleep(3)
out = console('ps | grep -c terminal', 3)
check(re.search(r'\n0\s*\n', out) is not None, 'the window menu: Close closed Terminal')

# 3. The panel's own menu (a right click on its empty part), closed by Esc
n = len(log())
rclick(900, 782)
check(logged('panel: menu Panel settings'), "the panel's menu: Panel settings, System Monitor")
time.sleep(2)
key('esc')
time.sleep(1)

# 4. Files: a text field's menu (the address bar: Select all, Copy;
# Paste; Undo), several rows chosen, Add to Places
console('mkdir -p /root/mt/docs; for f in a b c; do echo $f > /root/mt/$f.txt; done; RUSTICA_WINDOW_AT=40,64 files /root/mt &', 8)
RH = 31  # a menu row (the toolkit's row height at scale 1)
FX, FY = 640, 122  # the address bar
def field_menu(item):
    rows = [0, 1, 2, 3, 4]  # Undo, Cut, Copy, Paste, Delete; then a separator, Select all
    y = FY + 4 + (item * RH if item < 5 else 5 * RH + 15) + RH // 2
    rclick(FX, FY)
    click(FX + 20, y)
    time.sleep(0.5)
field_menu(6)   # Select all
field_menu(2)   # Copy
out = console('clip', 3)
check('/root/mt' in out, "a text field's menu: Select all, Copy (the clipboard: /root/mt)")
console('clip /tmp', 2)
field_menu(6)
field_menu(3)   # Paste
n = len(log())
key('ret')
check(saw(r'files: folder /tmp\b', n), "a text field's menu: Paste (/tmp in the address bar; Enter goes there)")
field_menu(6)
type_('x')
key('ctrl-z')
time.sleep(0.5)
n = len(log())
key('ret')
check(saw(r'files: folder /tmp\b', n), 'a text field: Ctrl+Z undoes typing over the selection')
field_menu(6)
type_('/root/mt')
key('ret')
time.sleep(2)
# The rows (dirs first): docs, a.txt, b.txt, c.txt; the header, then 27 a row
ROW0 = 186
def row(i):
    return ROW0 + i * 27
click(420, row(1))
ctrl_click(420, row(3))
n = len(log())
rclick(420, row(3))
check(saw(r'files: context menu item', n), 'Files: a right click on one of two chosen rows')
# "2 items chosen", separator, Cut, Copy, Copy the paths
click(440, row(3) + 4 + RH + 15 + 2 * RH + RH // 2)
out = console('clip', 3)
check('/root/mt/a.txt' in out and '/root/mt/c.txt' in out and '/root/mt/b.txt' not in out, 'Files: Ctrl+click chooses two rows; Copy the paths copies both')
n = len(log())
key('delete')
check(saw(r'files: trash /root/mt/a\.txt', n) and saw(r'files: trash /root/mt/c\.txt', n), 'Files: Delete moves both to the trash')
time.sleep(1)
out = console('ls /root/mt', 3)
check('b.txt' in out and 'a.txt' not in out and 'c.txt' not in out, 'Files: b.txt is left')
# The folder's menu: Open, Open in Terminal, -, Cut, Copy, Paste into, Copy the path, Add to Places
n = len(log())
rclick(420, row(0))
# (the menu is moved to fit the window: chosen with the keys) Down past
# Open in Terminal, Cut, Copy, Copy the path (Paste into is dimmed), Enter
for _ in range(5):
    key('down')
    time.sleep(0.3)
key('ret')
check(saw(r'files: add place /root/mt/docs', n), 'Files: Add to Places')
out = console('cat /root/.config/rustica/places', 3)
check('/root/mt/docs' in out, 'Files: the place is kept (~/.config/rustica/places)')

# 5. (2026-12-21) The folder's empty part (the menu opens on its first
# item): New folder, New file, (Paste dimmed), Sort by name, size,
# modified, Ascending, Descending
n = len(log())
rclick(600, row(6))
for _ in range(6):
    key('down')
    time.sleep(0.3)
key('ret')
check(saw(r'files: order descending', n), 'Files: Descending (the folder\'s menu)')
# A file's menu: Open, Open with (the other apps for .txt), Choose another
# app...; its list (the default first), Enter opens the file with it
# (no caret typed: the key map has none)
out = console("grep -h -i -E '(types=|Types:)' /usr/share/applications/*.app /apps/*/manifest", 3)
ntxt = sum(1 for l in out.splitlines() if re.search(r'^(types=|Types:).*\btxt\b', l.strip(), re.I))
n = len(log())
rclick(420, row(1))
for _ in range(ntxt):
    key('down')
    time.sleep(0.3)
key('ret')
check(saw(r'files: choose an app for /root/mt/b\.txt \(\d+ apps\)', n), 'Files: Choose another app... (%d apps for .txt)' % ntxt)
n = len(log())
key('ret')
check(saw(r'files: open /root/mt/b\.txt with ', n), 'Files: the app chosen opens the file')

if fails:
    print('run-menus-test: %d checks failed' % fails)
    print(log()[-6000:])
    if os.environ.get('KEEP_SHOTS'):
        mon('screendump /tmp/claude-0/menus-last.ppm')
    sys.exit(1)
PY
    r=$?
    kill $Q 2>/dev/null; wait $Q 2>/dev/null
    return $r
}
boot desktop -nic user,model=virtio-net-pci -device qemu-xhci,id=x -device usb-tablet,bus=x.0 ||
    { echo "run-menus-test: some checks failed"; exit 1; }
echo "run-menus-test: all checks passed"

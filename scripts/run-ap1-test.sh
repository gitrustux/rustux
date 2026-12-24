#!/bin/bash
# The AP1 apps' test (2026-12-10, CHECKLIST item 5; docs/TESTS.md). Boots
# Rustux in QEMU with "desktop" and a USB tablet and checks the apps that
# came with AP1: Screenshot (Print Screen; --now from the console is
# refused, 0.3.0), Notes (a note kept as
# typed), the Clock (an alarm due in the next minute rings) and the Log
# Viewer (root reads the log). AP1_SHOTS=DIR keeps screendumps.
# Exit status 0 if all is well.
#
#   scripts/run-ap1-test.sh [KERNEL.efi]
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

NAMES.update({'%': 'shift-5', '\\': 'backslash', '#': 'shift-3'})
SHOTS = os.environ.get('AP1_SHOTS')

def applog(pat, t):
    """A sandboxed app's line (its output goes to the system log): the match"""
    end = time.time() + t
    while time.time() < end:
        out = console("logs -n 60 | grep -E 'screenshot|notes|clock|appctl'", 3)
        m = re.search(pat, out)
        if m:
            return m
        time.sleep(2)
    print(out[-1500:])
    return None
def keep(name):
    """A screendump kept for looking at (AP1_SHOTS=DIR)"""
    if SHOTS:
        mon('screendump %s/%s.ppm' % (SHOTS, name))
        time.sleep(1)

# The apps that come with the system, put in at the first start
n = len(log()); console('for i in $(seq 120); do test -f /apps/org.rustica.screenshot/manifest && test -f /apps/org.rustica.notes/manifest && test -f /apps/org.rustica.clock/manifest && echo APPS-$((40+2)) && break; sleep 1; done', 3)
check(wait(r'APPS-42', 150, n) is not None, 'the Clock, Notes and Screenshot are installed with the system')
keep('desktop')

# 1. Screenshot without a window, started at the console: refused since
# 0.3.0 (an app in its sandbox takes the screen only while it has the
# focus, or just after Print Screen: WINDOWS.md); it says why
n = len(log()); console('appctl run org.rustica.screenshot --now', 6)
m = (wait(r'screenshot: [^\n]*not permitted', 20, n) or applog(r'screenshot: [^\n]*not permitted', 4))
check(m is not None, 'Screenshot --now from the console: refused (no Print Screen, no window of its own)')
# Print Screen: the compositor tells the panel, which starts it with --now
n = len(log())
key('print')
m = (wait(r'screenshot: saved to (/root/Pictures/Screenshots/Screenshot [^\n]*?\.png)', 20, n) or applog(r'screenshot: saved to (/root/Pictures/Screenshots/Screenshot [^\n]*?\.png)', 4))
check(m is not None, 'Print Screen: the whole screen saved in Pictures/Screenshots')
if m:
    out = console("od -A n -t x1 -N 8 '%s'; wc -c < '%s'" % (m.group(1), m.group(1)), 3)
    check('89 50 4e 47' in out, 'the screenshot is a PNG file')
out = console('ls /root/Pictures/Screenshots | wc -l', 2)
check(re.search(r'\n\s*1\s*\n', out) is not None, 'one screenshot in the folder')

# 2. Notes: a note typed is kept in its folder
n = len(log()); console('appctl run org.rustica.notes &', 2)
check((wait(r'notes: \d+ notes?', 20, n) or applog(r'notes: \d+ notes?', 4)) is not None, 'Notes starts')
time.sleep(3)
key('ctrl-n')
time.sleep(1)
type_('Groceries for Rustica\nmilk and bread')
time.sleep(3)
keep('notes')
key('ctrl-q')
time.sleep(2)
out = console('cat /root/.local/share/apps/org.rustica.notes/notes/*.txt', 3)
check('Groceries for Rustica' in out and 'milk and bread' in out, 'Notes: the note is saved as it is typed')

# 3. Clock: an alarm due in the next minute rings (with a notification)
out = console("date +%H:%M", 2)
mm = re.findall(r'\n(\d\d):(\d\d)\s', out)
if mm:
    h, mi = int(mm[-1][0]), int(mm[-1][1])
    t = (h * 60 + mi + 1) % 1440
    when = '%02d:%02d' % (t // 60, t % 60)
    console("mkdir -p /root/.config/apps/org.rustica.clock; printf 'zone Asia/Tokyo\\nalarm %s 0 on Test alarm\\n' > /root/.config/apps/org.rustica.clock/clock.conf" % when, 2)
n = len(log()); console('appctl run org.rustica.clock &', 2)
check((wait(r'clock: 1 world clock, 1 alarm', 20, n) or applog(r'clock: 1 world clock, 1 alarm', 4)) is not None, 'Clock starts with its world clock and alarm')
time.sleep(2)
keep('clock')
check((wait(r'clock: ringing: Test alarm', 130, n) or applog(r'clock: ringing: Test alarm', 4)) is not None, 'Clock: the alarm rings at its minute')
keep('clock-ringing')
key('esc')
time.sleep(1)
key('ctrl-q')
time.sleep(1)

# 4. The Log Viewer: root reads the log without a password
n = len(log()); console('logviewer &', 4)
m = wait(r'logviewer: (\d+) lines', 30, n)
check(m is not None and int(m.group(1)) > 20, 'the Log Viewer reads this boot\'s log (%s lines)' % (m.group(1) if m else 'no'))
time.sleep(3)
keep('logviewer')
key('ctrl-q')
time.sleep(1)

# 5. A screenshot of an area dragged, through the compositor
n = len(log())
console('appctl run org.rustica.screenshot &', 2)
time.sleep(4)
keep('screenshot-app')

if fails:
    print('run-ap1-test: %d checks failed' % fails)
    print(log()[-6000:])
    if os.environ.get('KEEP_SHOTS'):
        mon('screendump /tmp/claude-0/ap1-last.ppm')
    sys.exit(1)
PY
    r=$?
    kill $Q 2>/dev/null; wait $Q 2>/dev/null
    return $r
}
boot desktop -nic user,model=virtio-net-pci -device qemu-xhci,id=x -device usb-tablet,bus=x.0 ||
    { echo "run-ap1-test: some checks failed"; exit 1; }
echo "run-ap1-test: all checks passed"

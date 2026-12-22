#!/bin/bash
# The filesystem service under load (2026-12-21, docs/TESTS.md, plan
# 0.2.58 L1-L3): on the PC (boot 77) fsd ended during a FoxLabs report,
# after a folder was dropped on the browser, and every program after it
# failed with EIO. fsd had freed the boot image's top directory (in no
# directory, reached through /boot) when the last open /boot closed, and
# again at the next: a double free. Boots the desktop on an ext4 root
# (root=UUID) and checks:
#   1. the browser sandboxed, a desktop folder dragged onto it (the drop);
#   2. three "all" reports as a user through sudo (lsblk, bootctl and
#      efibootmgr look under /boot), and 200 opens of /boot: fsd lives,
#      programs still start;
#   3. fsd's connections filled (fshold): opens fail with EMFILE, fsd says
#      so in the kernel log, and serves again once they are closed;
#   3b. init's watchdog: fsd paused 25 s (a test hook), the warning and
#      the recovery in the kernel log;
#   4. no "filesystem service ended" and no bad free in the kernel log.
# Exit status 0 if all is well.
#
#   scripts/run-fsd-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, mkfs.ext4, python3.
#
# (made from run-shell-ui-test.sh: its helpers)
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy mkfs.ext4 python3; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
W=$(mktemp -d)
trap 'kill $Q 2>/dev/null; rm -rf "$W"' EXIT
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
truncate -s 1G "$W/root.img"
mkfs.ext4 -q -F -L rootfs -U 11111111-2222-4333-8444-555555555555 "$W/root.img"
echo desktop nowelcome root=UUID=11111111-2222-4333-8444-555555555555 > "$W/cmdline.txt"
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
         '!': 'shift-1', '=': 'equal', '*': 'shift-8', '>': 'shift-dot', '<': 'shift-comma',
         '+': 'shift-equal', '_': 'shift-minus'}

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

NAMES.update({'+': 'shift-equal', '>': 'shift-dot', '\\': 'backslash', '=': 'equal', '?': 'shift-slash'})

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


time.sleep(25)
def run(cmd, tag, t=60, wait_s=2):
    n = len(log())
    console(cmd + '; echo ' + tag + '-$((40+2))', wait_s)
    m = wait(tag + r'-42', t, n)
    return log()[n:] if m else None

out = run('mount | head -n 1; useradd -m -G sudo alice; echo alice:secret | chpasswd', 'U1')
check(out is not None and 'ext4' in out, 'the root filesystem is the ext4 disk')
n = console('for i in $(seq 120); do test -f /apps/org.rustica.browser/manifest && break; sleep 1; done; echo APP-$((40+2))', 3)
wait(r'APP-42', 150, n)
run('mkdir -p /root/Desktop/dropme/sub; for i in 1 2 3 4 5; do echo $i > /root/Desktop/dropme/f$i.txt; done', 'M1')

# 1. The browser, tiled right as on the PC, and a folder dropped on it
console('appctl run org.rustica.browser about:blank &', 2)
time.sleep(25)
key('meta_l-right')
time.sleep(4)
click(300, 300)
time.sleep(2)
drag(54, 225, 900, 420, 14)
time.sleep(5)
out = run('logs -n 400 | grep -c "compositor: drop on .*Browser"', 'D1')
check(out is not None and re.search(r'^[1-9]', out, re.M) is not None, 'the folder dropped on the browser')

# 2. Reports through sudo, /boot opened and closed
for k in range(3):
    out = run("su alice -c 'echo secret | diagreport all --admin-stdin' 2>&1 | grep -c 'files, topic all'", 'R%d' % k, 240, 5)
    check(out is not None and re.search(r'^1\s*$', out, re.M) is not None, 'report %d (all, through sudo) made' % (k + 1))
out = run('for i in $(seq 200); do ls /boot > /dev/null; done; ls /bin | grep -c .', 'B1', 300, 5)
check(out is not None and re.search(r'^2[0-9][0-9]\s*$', out, re.M) is not None, '/boot opened 200 times; programs still start')

# 3. All of fsd's connections in use, then free again
out = run('fshold 600 /usr 30 & sleep 3; fshold 600 /usr 30 & sleep 3; ls /bin > /dev/null; echo after-full $?', 'F1', 60, 8)
check(out is not None and 'Too many open files' in out, 'fsd full: an open fails with EMFILE')
check('fsd: warning: all 1000 connections in use' in log(), 'fsd full: said in the kernel log')
time.sleep(30)
out = run('ls /bin | grep -c .', 'F2', 60, 4)
check(out is not None and re.search(r'^2[0-9][0-9]\s*$', out, re.M) is not None, 'fsd serves again once they are closed')

# 3b. (2026-12-22) init's watchdog: fsd made to answer nothing for 25 s
# (root's mkdir /run/fsd-test-pause): init says so after 15 s, with fsd's
# CPU time, and says when it answers again
n = len(log())
console('mkdir /run/fsd-test-pause &', 2)
time.sleep(45)
w = log()[n:]
check(re.search(r'init: warning: the filesystem service has not answered for 1\d s \(its CPU time: \d+ ms\)', w) is not None, "fsd silent: init's watchdog says so in the kernel log")
check(re.search(r'init: the filesystem service answers again \(after \d+ s\)', w) is not None, 'and says when it answers again')
out = run('ls /bin | grep -c .', 'W1', 60, 4)
check(out is not None and re.search(r'^2[0-9][0-9]\s*$', out, re.M) is not None, 'programs start again after the pause')

# 4. Nothing of fsd's end, no bad free
check('filesystem service ended' not in log(), 'fsd did not end')
check('libc: free/realloc of a bad pointer' not in log(), 'no bad free')
if fails:
    print(log()[-3000:])
sys.exit(1 if fails else 0)
PY
}
MEM=1536M boot fsd -device qemu-xhci,id=x -device usb-tablet,bus=x.0 -drive file="$W/root.img",if=none,id=r,format=raw -device virtio-blk-pci,drive=r || { echo "run-fsd-test: some checks failed"; exit 1; }
echo "run-fsd-test: all checks passed"

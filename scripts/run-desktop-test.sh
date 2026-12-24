#!/bin/bash
# The desktop session test (DESKTOP.md step F6, docs/TESTS.md). Boots
# Rustux in QEMU with "desktop" on the kernel command line (the graphical
# target) and a USB tablet, and checks:
#   1. the desktop starts at boot: root's session (/etc/autologin) with the
#      panel at the bottom of the wallpaper;
#   2. Applications opens the launcher and closes it again; the Super key
#      alone opens it too; Enter starts the first application (its window
#      appears, the panel lists it);
#   3. a notification from the console (notify), shown top right;
#   4. Log out ends the session (its programs are killed) and the
#      graphical login comes; a wrong password is refused; alice (made at
#      the console) logs in; her panel runs as alice;
#   5. Lock: the lock screen; a wrong password is refused, hers unlocks;
#   6. the console works throughout (Ctrl+Alt+F1);
#   7. with SOAK=MINUTES, a long session: vmtest and threadtest over and
#      over from the console, the screen still drawn, no kernel panic.
# Exit status 0 if all is well.
#
#   scripts/run-desktop-test.sh [KERNEL.efi]
#   ARCH=aarch64 scripts/run-desktop-test.sh [KERNEL.efi]
#   ARCH=riscv64 scripts/run-desktop-test.sh [KERNEL.efi]
#   ARCH=aarch64|riscv64 GPU=ramfb scripts/run-desktop-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, python3. ARCH=aarch64 (PORTING.md
# A7): QEMU's virt machine with AAVMF instead, the kernel passed with
# -kernel and the command line with -append, virtio-gpu-pci for the screen
# (1280x800 as x86-64's), a USB keyboard (no PS/2), the serial console as
# the log; the checks are the same. ARCH=riscv64 (PORTING.md R7) the
# same on riscv64's virt with a device tree (acpi=off, as boards; Sv39
# harts without Svadu, as run-riscv64-test.sh) and EDK2's RISC-V firmware
# (qemu-efi-riscv64; RISCV64_FIRMWARE=DIR names another folder).
set -u
cd "$(dirname "$0")/.."
ARCH=${ARCH:-x86_64}
case $ARCH in x86_64|aarch64|riscv64) ;; *) echo "ARCH is x86_64, aarch64 or riscv64"; exit 2;; esac
# GPU=ramfb (aarch64, riscv64): the firmware's framebuffer (GOP on QEMU's
# ramfb) instead of virtio-gpu-pci: the kernel's console and the display
# service on it, at 1024x768 (video=; ramfb offers no 1280x800)
GPU=${GPU:-virtio}
case $GPU in
virtio) GPU_DEV=-device\ virtio-gpu-pci VIDEO="" ;;
ramfb) [ "$ARCH" != x86_64 ] || { echo "GPU=ramfb is for ARCH=aarch64 or riscv64"; exit 2; }
       GPU_DEV=-device\ ramfb VIDEO=" video=1024x768"; export SCREEN=1024x768 ;;
*) echo "GPU is virtio or ramfb"; exit 2 ;;
esac
if [ "$ARCH" = aarch64 ]; then
    EFI=${1:-target/aarch64-unknown-uefi/release/rustux.efi}
    [ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
    for t in qemu-system-aarch64 python3 socat; do
        command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
    done
    # (emulated: everything takes about three times as long)
    export TIME_SCALE=${TIME_SCALE:-3}
    W=$(mktemp -d)
    trap 'kill $Q 2>/dev/null; rm -rf "$W"' EXIT
    cp /usr/share/AAVMF/AAVMF_CODE.no-secboot.fd "$W/code.fd" || exit 2
    boot() { # name, extra QEMU arguments
        rm -f "$W/mon" "$W/qmp" "$W/console.log"
        cp /usr/share/AAVMF/AAVMF_VARS.fd "$W/vars.fd"
        qemu-system-aarch64 -machine virt,gic-version=3 -cpu cortex-a72 -m "${MEM:-1G}" -smp 2 \
            -drive if=pflash,format=raw,readonly=on,file="$W/code.fd" -drive if=pflash,format=raw,file="$W/vars.fd" \
            -kernel "$EFI" -append "desktop nowelcome$VIDEO" $GPU_DEV \
            -device qemu-xhci,id=kx -device usb-kbd,bus=kx.0 \
            -display none -serial file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
            -qmp unix:"$W/qmp",server,nowait "${@:2}" >/dev/null 2>&1 &
        Q=$!
        checks "$W" "$1"
    }
fi
if [ "$ARCH" = riscv64 ]; then
    EFI=${1:-target/riscv64gc-unknown-uefi-elf/release/rustux.efi}
    [ -f "$EFI" ] || { echo "no $EFI (build it first: scripts/run-riscv64-test.sh)"; exit 2; }
    for t in qemu-system-riscv64 python3 socat; do
        command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
    done
    FW=${RISCV64_FIRMWARE:-/usr/share/qemu-efi-riscv64}
    [ -f "$FW/RISCV_VIRT_CODE.fd" ] || { echo "no $FW/RISCV_VIRT_CODE.fd (qemu-efi-riscv64)"; exit 2; }
    export TIME_SCALE=${TIME_SCALE:-3}
    W=$(mktemp -d)
    trap 'kill $Q 2>/dev/null; rm -rf "$W"' EXIT
    boot() { # name, extra QEMU arguments
        rm -f "$W/mon" "$W/qmp" "$W/console.log"
        cp "$FW/RISCV_VIRT_VARS.fd" "$W/vars.fd"
        qemu-system-riscv64 -machine virt,acpi=off -cpu rv64,sv48=off,svadu=off -m "${MEM:-1G}" -smp 2 \
            -drive if=pflash,format=raw,unit=0,readonly=on,file="$FW/RISCV_VIRT_CODE.fd" \
            -drive if=pflash,format=raw,unit=1,file="$W/vars.fd" \
            -kernel "$EFI" -append "desktop nowelcome$VIDEO" $GPU_DEV \
            -device qemu-xhci,id=kx -device usb-kbd,bus=kx.0 \
            -display none -serial file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
            -qmp unix:"$W/qmp",server,nowait "${@:2}" >/dev/null 2>&1 &
        Q=$!
        checks "$W" "$1"
    }
fi
if [ "$ARCH" = x86_64 ]; then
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
    checks "$W" "$1"
}
fi
# The checks, on the machine boot() started (QEMU's pid in Q)
checks() { # work dir, name
    python3 - "$1" "$2" <<'PY'
import json, math, os, re, socket, sys, time
W_DIR = sys.argv[1]
# Slower machines (aarch64 emulated: TIME_SCALE=3) get proportionally
# longer pauses between steps and longer time limits
SCALE = float(os.environ.get('TIME_SCALE', '1'))

def pause(s):
    time.sleep(s * SCALE)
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

# The screen (SCREEN=WxH: ramfb's 1024x768); the panel's places are
# measured from the bottom and right of x86-64's 1280x800
SW, SH = map(int, os.environ.get('SCREEN', '1280x800').split('x'))
def R(x):
    return SW - (1280 - x)
def B(y):
    return SH - (800 - y)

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
    end = time.time() + t * SCALE
    while time.time() < end:
        m = re.search(pat, log()[start:])
        if m:
            return m
        time.sleep(0.2)
    return None

NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', "'": 'apostrophe',
         '|': 'shift-backslash', '&': 'shift-7', '$': 'shift-4', '(': 'shift-9', ')': 'shift-0', ',': 'comma',
         '"': 'shift-apostrophe', '@': 'shift-2', ':': 'shift-semicolon'}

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

def rclick_menu(x, y, t=10):
    """A right click that opens a popup menu above (x, y): waits until the
    pixels above the click change (the menu drawn), so that the keys sent
    next reach it rather than a fixed pause's guess"""
    before = screen()
    col = [(x + 20, yy) for yy in range(y - 120, y - 10, 10)]
    old = [before(*p) for p in col]
    rclick(x, y)
    end = time.time() + t * SCALE
    while time.time() < end:
        now = screen()
        if any(not near(now(*p), o, 12) for p, o in zip(col, old)):
            pause(0.5)
            return True
        time.sleep(0.5)
    return False

ACCENT, LOCKBOX, TOAST = 0x6E89F8, 0x242428, 0x242428  # the BlackFox theme (ACCENT: the fox, magenta to cyan, at its middle)

def wait_pixel(x, y, want, t, tol=8):
    end = time.time() + t * SCALE
    while time.time() < end:
        if near(screen()(x, y), want, tol):
            return True
        time.sleep(1)
    return False

if not wait(r'rustux.*:.*/root.* > ', 120):
    print('no shell prompt')
    print(log()[-3000:])
    sys.exit(1)

# 1. The desktop at boot
check(wait_pixel(25, B(787), ACCENT, 90), 'the desktop starts at boot: the panel (Applications)')
px = screen()
check(not near(px(SW // 2, 300), 0x1B1B1F, 2), 'the wallpaper (%06x)' % px(SW // 2, 300))

# 2. The launcher
click(25, B(782))
check(wait_pixel(160, 90, 0x242428, 20), 'Apps opens the menu (its Files favorite; %06x)' % screen()(160, 90))
click(25, B(782))
pause(3)
check(not near(screen()(160, 90), 0x242428, 2), 'Apps again closes the menu (%06x)' % screen()(160, 90))
key('meta_l')
check(wait_pixel(160, 90, 0x242428, 20), 'the Super key alone opens the menu (%06x)' % screen()(160, 90))
key('ret')
pause(4)
px = screen()
check(not near(px(160, 90), 0x242428, 2) or not near(px(160, 140), 0x1B1B1F, 30), 'Enter starts an application and closes the launcher')

# 2b. The panel's icons and pinning (2026-11-27): Files and Terminal
# pinned with their icons (FoxDen by its name); Settings started from the
# console gets a window button with its gear; a right click on it pins it
# (popmenu: Tab, Enter), a right click on the new launcher unpins it
def rclick(x, y):
    to(x, y)
    qmp_events([{'type': 'btn', 'data': {'down': True, 'button': 'right'}}])
    qmp_events([{'type': 'btn', 'data': {'down': False, 'button': 'right'}}])
    pause(0.5)

def find_in_panel(colour, tol=6, x0=40, x1=900):
    px = screen()
    for x in range(x0, x1):
        if near(px(x, B(782)), colour, tol):
            return x
    return None

FILES_TILE, GEAR_TILE = 0x3478D9, 0x5A6270
check(find_in_panel(FILES_TILE, 6, 40, 400) is not None, 'the panel: Files pinned with its icon')
key('ctrl-alt-f1')
pause(1)
n2 = len(log())
type_('settings about &\n')
pause(2)
key('ctrl-alt-f7')
pause(6)
gx = find_in_panel(GEAR_TILE)
check(gx is not None, "Settings' window button has its icon, the gear (x %s)" % gx)
if gx is not None:
    rclick_menu(gx + 4, B(782))
    # New window, Pin to taskbar, Close window (2026-12-09): the second
    key('tab')
    key('tab')
    key('ret')
    pause(3)
    gx2 = find_in_panel(GEAR_TILE, 6, 40, 400)
    check(gx2 is not None, 'a right click on its button, Pin to taskbar: Settings is a launcher (x %s)' % gx2)
    if gx2 is not None:
        rclick_menu(gx2 + 4, B(782))
        key('tab')
        key('tab')
        key('ret')
        pause(3)
key('alt-f4')
pause(2)
key('ctrl-alt-f1')
pause(1)
n3 = len(log())
type_('logs | grep -E "panel: (menu|pin|unpin)"; echo PIN-$((40-0))\n')
wait(r'PIN-40', 15, n3)
out = log()[n3:]
check('panel: pin settings' in out and 'panel: unpin settings' in out, 'the log: pinned, then unpinned')
check('panel: menu New window, Pin to taskbar, Close window (settings)' in out, "the window button's menu: New window, Pin to taskbar, Close window")
key('ctrl-alt-f7')
pause(2)

# 3. A notification from the console
key('ctrl-alt-f1')
pause(1)
n = len(log())
type_('notify Hello from the console\n')
pause(1)
key('ctrl-alt-f7')
# (watched for while it is shown: a toast goes after a few seconds, and
# the user made next takes long on a slow machine)
check(wait_pixel(SW - 16 - 320 + 200, 30, TOAST, 8, 4), 'the notification, top right')
key('ctrl-alt-f1')
pause(1)
type_('useradd -m alice; echo alice:secret | chpasswd\n')
pause(3)
key('ctrl-alt-f7')
pause(1)

# 4. Log out (the power button, its menu's Log out), the login, alice
click(R(1252), B(782))
pause(3)
click(R(1145), B(525))
# (waited for long: on a loaded host, with other tests running, the
# session's end took more than 15 s)
check(wait_pixel(SW // 2, 20, 0x1B1B1F, 45, 2), 'Log out: the graphical login, full screen')
pause(2)
type_('alice')
key('tab')
type_('wrong')
key('ret')
pause(3)
type_('secret')
key('ret')
check(wait_pixel(25, B(787), ACCENT, 30), 'alice logs in: her panel')
pause(2)

# 5. Lock
click(25, B(782))
pause(3)
key('ret')          # an application in her session, to be killed at logout
pause(3)
click(R(1252), B(782))    # the power button, its menu's Lock screen
pause(3)
click(R(1145), B(487))
check(wait_pixel(SW // 2, SH // 2 - 30, LOCKBOX, 30, 0), 'Lock: the lock screen')
type_('nope')
key('ret')
pause(3)
px = screen()
check(px(SW // 2, SH // 2 - 30) == LOCKBOX, 'a wrong password: still locked')
type_('secret')
key('ret')
pause(2)
px = screen()
# (the panel's fox shows again: the lock screen covers it; since 0.2.60 the
# box's colour is the theme's surface, which a window's controls at the
# middle of the screen can have too)
check(near(px(25, B(787)), ACCENT, 8), 'her password unlocks (the fox %06x, the middle %06x)' % (px(25, B(787)), px(SW // 2, SH // 2 - 30)))

# Log out again: her programs go
click(R(1252), B(782))
pause(3)
click(R(1145), B(525))
pause(4)

# 6. The console, and what happened
key('ctrl-alt-f1')
pause(1)
n = len(log())
type_('echo console works; ps; logs | grep -E "desktop: |launcher: started|panel: launcher|super: |notification|lock screen|unlocked"\n')
wait(r'console works', 10, n)
pause(5)
out = log()[n:]
# The end of her session can come later on a busy machine: ask again
for _ in range(4):
    if 'desktop: alice logged out' in out:
        break
    pause(5)
    m = len(log())
    type_('logs | grep "logged out"\n')
    wait(r'logged out', 10, m)
    pause(2)
    out = log()[n:]
check('\nconsole works' in out, 'the console works')
check(re.search(r'desktop: root logged in \(/etc/autologin\)', out) is not None, 'root\'s session from /etc/autologin')
check(re.search(r'launcher: started /bin/wintest Animation -a', out) is not None, 'the launcher started "Animation"')
check('panel: launcher closed' in out and 'super: launcher' in out, 'the log: the launcher closed, the Super key seen')
check(re.search(r'compositor: notification "Hello from the console"', out) is not None, 'the notification was shown')
check(re.search(r'desktop: root logged out', out) is not None, 'root logged out')
check(re.search(r'desktop: a failed login for alice', out) is not None, 'a wrong password at the login is refused')
check(re.search(r'desktop: alice logged in', out) is not None, 'alice logged in')
check(re.search(r'compositor: wrong password at the lock screen', out) is not None and re.search(r'compositor: unlocked', out) is not None,
      'the lock screen refused a wrong password and took hers')
check(re.search(r'desktop: alice logged out', out) is not None, 'alice logged out')
ps_out = out.split('console works', 1)[-1].split(' rustica ', 1)[0]
check(' wintest' not in ps_out and re.search(r'alice +\d+ +\d+ +\d+ +\d+ +[\d:.]+ panel', ps_out) is None,
      'no program of either session is left (ps)')

# 7. SOAK=MINUTES (2026-12-21, the boot services memory's long session):
# rounds of vmtest (demand paging) and threadtest (600 threads, stdio's
# locks) from the console for that long, the login screen looked at every
# fifth round, then the kernel's log (no panic or fault; the memory given
# to the page allocator at boot)
SOAK = float(os.environ.get('SOAK', '0'))
if SOAK > 0:
    end = time.time() + SOAK * 60
    rounds = bad = 0
    while time.time() < end:
        n = len(log())
        # (the marker upper-cased by tr: the typed line itself has it in lower case)
        # (threadtest's failures too, and what its stdio check saw)
        type_('vmtest | tail -n 1; threadtest | grep -E "FAIL|passed|stdio|line"; echo soak round | tr a-z A-Z\n')
        if not wait(r'SOAK ROUND', 900, n):
            bad += 1
            print('  (round %d: no answer)' % (rounds + 1))
            break
        out = log()[n:]
        rounds += 1
        if not ('vmtest: 16 passed, 0 failed' in out and 'threadtest: 21 passed, 0 failed' in out):
            bad += 1
            print('  (round %d: %s)' % (rounds, ' | '.join(l.strip() for l in out.splitlines() if 'passed' in l or 'FAIL' in l or '(' in l)))
        if rounds % 5 == 0:
            key('ctrl-alt-f7')
            pause(3)
            px = screen()
            lit = sum(1 for x in range(0, SW, 64) for y in range(0, SH, 64) if px(x, y) != 0)
            if lit == 0:
                bad += 1
                print('  (round %d: the screen is black)' % rounds)
            key('ctrl-alt-f1')
            pause(1)
    check(rounds > 0 and bad == 0, 'soak: %d rounds of vmtest and threadtest in %g minutes, the screen drawn' % (rounds, SOAK))
    n = len(log())
    # (a kernel panic would also have stopped the rounds; a program's
    # own fault is not the kernel's)
    type_('dmesg | grep -c PANIC | tr 0-9 A-J; dmesg | grep "given to the page allocator"\n')
    m = wait(r'\n\s*([A-J]+)\s', 30, n)
    check(m is not None and m.group(1) == 'A', 'soak: no kernel panic in the log')
    check(wait(r'boot services memory: \d+ KiB given to the page allocator', 30, n) is not None, 'soak: boot services memory was given to the page allocator')

if fails:
    print('run-desktop-test: %d checks failed' % fails)
    print(log()[-5000:])
    sys.exit(1)
PY
    r=$?
    kill $Q 2>/dev/null; wait $Q 2>/dev/null
    return $r
}
boot desktop -device qemu-xhci,id=x -device usb-tablet,bus=x.0 || { echo "run-desktop-test: some checks failed"; exit 1; }
echo "run-desktop-test: all checks passed"

#!/bin/bash
# The mod test (0.2.62, P1: docs/MODS.md, docs/TESTS.md): a mod package
# (Kind: mod, a theme and a wallpaper) made with rpg build on this
# computer, then the desktop in QEMU: rpg installs it into /mods/ID;
# `theme list` lists its theme; `theme --desktop` uses it (the panel in
# its colour on the screen); its wallpaper made the desktop's (`settings
# --wallpaper`, as Settings > Appearance's "From mods" does: the picture's
# green on the screen); `rpg remove` takes it away (its folder and its
# theme gone from the list). SHOTS=DIR keeps a screenshot.
#
#   scripts/run-mod-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, dosfstools, python3 and cargo
# (rpg for this computer).
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy mkfs.fat python3 cargo; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
if [ -z "${RPG:-}" ]; then
    HOSTT=$(rustc -vV | sed -n 's/^host: //p')
    (cd userspace/rust/rpg && cargo build -q --release --target "$HOSTT" --target-dir "$PWD/../../build/rpg-host") || exit 2
    RPG=$PWD/userspace/build/rpg-host/$HOSTT/release/rpg
fi
W=$(mktemp -d)
trap 'kill $Q 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
echo desktop nowelcome > "$W/cmdline.txt"
# The mod: the Test Night theme (BlackFox with a blue panel) and a green
# wallpaper
M=$W/mod
mkdir -p "$M/RPG" "$M/themes" "$M/wallpapers" "$W/d"
cat > "$M/RPG/control" <<'EOF2'
Package: org.rustica.test-night
Version: 1.0-1
Architecture: all
Kind: mod
Mod-Slots: theme wallpaper
Mod-Name: Test Night
Maintainer: The Rustux Authors
Description: A test mod: the Test Night theme and a green wallpaper
 For scripts/run-mod-test.sh.
EOF2
sed -e 's/^name=.*/name=Test Night/' -e 's/^taskbar=.*/taskbar=#05304A/' files/usr/share/rustica/themes/blackfox.theme > "$M/themes/testnight.theme"
python3 - "$M/wallpapers/green.png" <<'PY'
import struct, sys, zlib
w, h = 64, 48
raw = b''.join(b'\0' + bytes([0x20, 0xA0, 0x50]) * w for _ in range(h))
def chunk(t, d):
    return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
open(sys.argv[1], 'wb').write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b''))
PY
chmod -R u=rwX,go=rX "$M"
"$RPG" build "$M" -o "$W/d/mod.rpg" >/dev/null || exit 2
truncate -s 64M "$W/data.img"
mkfs.fat -F 32 -n MODTEST "$W/data.img" >/dev/null
mcopy -s -i "$W/data.img" "$W/d"/* ::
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

NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', "'": 'apostrophe',
         '|': 'shift-backslash', '&': 'shift-7', '$': 'shift-4', '(': 'shift-9', ')': 'shift-0', ',': 'comma',
         '"': 'shift-apostrophe', '@': 'shift-2', ':': 'shift-semicolon', '>': 'shift-dot', '*': 'shift-8',
         '+': 'shift-equal', '=': 'equal', '_': 'shift-minus', '?': 'shift-slash'}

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

# The mod installed (as root, from a package file)
out = console('mount LABEL=MODTEST /mnt && rpg install -y /mnt/mod.rpg; echo MI-$?; ls /mods/org.rustica.test-night/themes; echo LS-$((40+2))', 10)
out = log()[-4000:]
check('MI-0' in out, 'rpg installs the mod')
check('testnight.theme' in out, 'its files in /mods/org.rustica.test-night')
out = console('theme list; echo TL-$((40+2))', 4)
m = wait(r'TL-42', 20)
check(re.search(r'testnight \(from the mod org\.rustica\.test-night\)', log()[-3000:]) is not None, 'theme list: its theme, from the mod')
# Its theme on the desktop: the panel in #05304A
console('theme --desktop testnight; echo TD-$((40+2))', 4)
def panel_count(px, want, tol=6):
    return sum(1 for x in range(0, 1280, 2) if near(px(x, 795), want, tol))
end = time.time() + 30
n = 0
while time.time() < end:
    n = panel_count(screen(), 0x05304A)
    if n > 200:
        break
    time.sleep(1)
check(n > 200, 'the desktop in the mod\'s theme: the panel in its colour (%d of 640 pixels)' % n)
# Its wallpaper, as Settings > Appearance's "From mods" makes it
console('settings --wallpaper /mods/org.rustica.test-night/wallpapers/green.png; echo SW-$((40+2))', 6)
end = time.time() + 30
ok = False
while time.time() < end:
    px = screen()
    ok = all(near(px(x, y), 0x20A050, 12) for x, y in ((400, 300), (900, 500), (640, 200)))
    if ok:
        break
    time.sleep(1)
check(ok, 'the mod\'s wallpaper on the desktop (its green)')
if os.environ.get('SHOTS'):
    mon('screendump %s/mod.ppm' % os.environ['SHOTS'])
    time.sleep(1)
# Removed
console('rpg remove -y org.rustica.test-night; echo RM-$?; ls /mods/org.rustica.test-night; theme list; echo TL2-$((40+2))', 8)
wait(r'TL2-42', 20)
out = log()[-3000:]
check('RM-0' in out, 'rpg removes it')
check('testnight (from the mod' not in out[out.find('RM-0'):] if 'RM-0' in out else False, 'its theme gone from the list')
key('ctrl-alt-f1')
time.sleep(1)
type_('poweroff\n')
time.sleep(3)
sys.exit(1 if fails else 0)
PY
}
boot desktop -device qemu-xhci -device usb-tablet -drive file="$W/data.img",if=none,id=d,format=raw -device virtio-blk-pci,drive=d

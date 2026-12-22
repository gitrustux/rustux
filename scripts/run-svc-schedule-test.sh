#!/bin/bash
# Scheduled units (S5, 0.2.62: docs/SERVICES.md, docs/TESTS.md): units
# with schedule= made at the console in QEMU (scripts/svc-schedule-test.sh
# does the checks): not started when enabled; svc list and svc status show
# the next run; `every 10s` runs every 10 s, `* * * * *` at the start of the
# next minute; svc run runs one now and its schedule goes on; a schedule
# not understood is left out; a disabled unit runs no more; init logs each
# run. Not here: persistent= (it needs a restart with the disk kept) and a
# change of the clock (the schedule's maths are checked on the build
# machine, scripts/test-svc-schedule.sh).
#
#   scripts/run-svc-schedule-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, dosfstools and python3.
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy mkfs.fat python3; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
W=$(mktemp -d)
trap 'kill $Q 2>/dev/null; rm -rf "$W"' EXIT
mkdir -p "$W/d"
cp scripts/svc-schedule-test.sh "$W/d/t.sh"
truncate -s 64M "$W/data.img"
mkfs.fat -F 32 -n SCHEDTEST "$W/data.img" >/dev/null
mcopy -s -i "$W/data.img" "$W/d"/* ::
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
qemu-system-x86_64 -machine q35 -m 2G -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw \
    -drive file="$W/data.img",if=none,id=d,format=raw -device virtio-blk-pci,drive=d \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait >/dev/null 2>&1 &
Q=$!
python3 - "$W" <<'PY'
import re, socket, sys, time
W_DIR = sys.argv[1]
LOG, MON = W_DIR + '/console.log', W_DIR + '/mon'

def mon(cmd):
    for _ in range(100):
        try:
            c = socket.socket(socket.AF_UNIX)
            c.connect(MON)
            break
        except OSError:
            time.sleep(0.1)
    c.recv(4096)
    c.sendall((cmd + '\n').encode())
    time.sleep(0.15)
    c.close()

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

NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', '&': 'shift-7', '=': 'equal'}

def type_(text):
    for ch in text:
        mon('sendkey ' + ('shift-' + ch.lower() if ch.isupper() else ch if ch.isalnum() else NAMES[ch]))

if not wait(r'rustux.*:.*/root.* > ', 150):
    print('no shell prompt')
    print(log()[-3000:])
    sys.exit(1)
time.sleep(2)
n = len(log())
type_('mount LABEL=SCHEDTEST /mnt && sh /mnt/t.sh\n')
m = wait(r'SC done (\d+)', 240, n)
seg = log()[n:]
for line in re.findall(r'SC (?:ok|FAIL|info:) [^\r\n]*', seg):
    print('  ' + line[3:].replace('ok ', 'ok   ', 1).replace('FAIL ', 'FAIL ', 1))
fails = len(re.findall(r'SC FAIL', seg))
if not m:
    print('  FAIL the script did not finish')
    print(seg[-3000:])
    fails += 1
type_('poweroff\n')
time.sleep(3)
sys.exit(1 if fails else 0)
PY

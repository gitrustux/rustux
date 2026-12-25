#!/bin/bash
# MariaDB's upgrade (2026-12-24: 12.3.4-5, rebuilt from the release
# commit, over a computer's older one): Rustux booted in QEMU, then in the
# guest (scripts/mariadb-upgrade-test.sh) an older mariadb package
# installed, databases made in it (InnoDB, Aria and MyISAM tables, a user
# of their own), the new package installed over it; then: the data kept,
# root's password kept, the same socket (/run/mysqld/mysqld.sock), the
# service started again with the new mariadbd, a restart after it.
#
#   scripts/run-mariadb-upgrade-test.sh OLD.rpg [KERNEL.efi]
#
# OLD.rpg: the older package (the pool's, or one made from an older
# commit); the new one is made from this tree (make-server-packages.sh).
# Needs what run-server-test.sh needs.
set -u
cd "$(dirname "$0")/.."
OLD=${1:?usage: scripts/run-mariadb-upgrade-test.sh OLD.rpg [KERNEL.efi]}
EFI=${2:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$OLD" ] || { echo "no $OLD"; exit 2; }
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

mkdir -p "$W/d" "$W/p"
scripts/make-server-packages.sh "$W/p" mariadb | sed 's/^/  /' || exit 2
NEW=$(ls "$W"/p/mariadb_*.rpg)
echo "  $(basename "$OLD") -> $(basename "$NEW")"
cp "$OLD" "$W/d/old.rpg"
cp "$NEW" "$W/d/new.rpg"
cp scripts/mariadb-upgrade-test.sh "$W/d/u.sh"
truncate -s 128M "$W/data.img"
mkfs.fat -F 32 -n UPGTEST "$W/data.img" >/dev/null
mcopy -s -i "$W/data.img" "$W/d"/* ::
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI

qemu-system-x86_64 -machine q35 -m 2G -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw \
    -drive file="$W/data.img",if=none,id=d,format=raw -device virtio-blk-pci,drive=d \
    -netdev user,id=n0 -device virtio-net-pci,netdev=n0 \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait >/dev/null 2>&1 &
Q=$!
python3 - "$W" <<'PY'
import re, socket, sys, time
W_DIR = sys.argv[1]
LOG, MON = W_DIR + '/console.log', W_DIR + '/mon'
fails = 0

def check(ok, what):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what, flush=True)
    if not ok:
        fails += 1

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
type_('mount LABEL=UPGTEST /mnt && sh /mnt/u.sh\n')
m = wait(r'UPG-END', 900, n)
seg = log()[n:]
check(m is not None, 'the test ran to its end')
check('OLDPKG status=0' in seg and 'OLDREADY 0' in seg, 'the older package installed, its server ready')
check(re.search(r'BEFORE: 3\s+fox,owl,lynx\s+/run/mysqld/mysqld.sock', seg) is not None, 'databases made in it (over the socket)')
check('NEWPKG status=0' in seg, 'the new package installed over it')
vers = re.findall(r'(?m)^mariadb\s+(\d[\w.~+-]*)\s', seg)
check(len(vers) >= 2 and vers[0] != vers[-1], 'rpg list: the version changed (%s)' % ' -> '.join(vers))
check('NEWREADY 0' in seg and re.search(r'(?m)State: running', seg) is not None, 'the service started again after the upgrade')
check('BINARY-NEW' in seg, 'the running mariadbd is the new one')
check(re.search(r'AFTER: 3\s+fox,owl,lynx\s+/run/mysqld/mysqld.sock', seg) is not None, 'the data kept, the same socket')
check('ENGINES: 7,9,InnoDB' in seg, 'Aria, MyISAM and InnoDB tables kept')
check('APPUSER: 3' in seg, 'a user made before the upgrade still logs in')
check('PW-KEPT' in seg, "root's password kept")
check('RESTARTREADY 0' in seg and 'RESTARTED: 4' in seg, 'svc restart after the upgrade: the data there')
check('LOG-ERRORS 0' in seg, 'no [ERROR] in its log')
type_('poweroff\n')
time.sleep(3)
if fails:
    print(seg[-4000:])
sys.exit(1 if fails else 0)
PY
r=$?
[ $r -eq 0 ] && echo "run-mariadb-upgrade-test: all checks passed" || echo "run-mariadb-upgrade-test: some checks failed"
exit $r

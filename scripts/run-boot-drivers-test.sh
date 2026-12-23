#!/bin/bash
# Boot-critical driver packages in the image (FoxLabs AI9, docs/DRIVERS.md
# "Drivers needed to boot", docs/TESTS.md). On the build machine: a sample
# drivers checkout (test-edu-boot-driver-with-a-long-name, "Boot: yes";
# a long name: devctl shows whole paths: a copy of /bin/edu, "override")
# published with a throwaway key (repo1: 1.0; repo2: 1.1 too, whose driver
# ends at once: a copy of /bin/hello); scripts/boot-drivers.sh takes repo1's
# into a folder, and a kernel is built with it (RUSTUX_BOOT_DRIVERS, into
# $BOOT_TARGET, default target/boot-drivers-test). Boots it in QEMU (the
# console, an edu device), then:
#   - at boot, before any package: the image's copy drives the edu device
#     (/boot/drivers/test-edu-boot-driver-with-a-long-name/edu, "the image's copy")
#   - rpg install test-edu-boot-driver-with-a-long-name (1.0, the same version): devmgr reads the files
#     again and leaves the device as it was (the same driver process)
#   - rpg upgrade to 1.1: devctl restore gives the device to the package's
#     driver; it ends 5 times: devmgr falls back to the image's copy (not
#     /etc/drivers' /bin/edu)
#   - rpg remove test-edu-boot-driver-with-a-long-name: the image's copy again
# Exit status 0 if all is well.
#
#   scripts/run-boot-drivers-test.sh
set -u
cd "$(dirname "$0")/.."
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy mkfs.fat python3 openssl cargo; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
[ -x userspace/bin/edu ] && [ -x userspace/bin/hello ] || { echo "userspace/bin/edu and hello: build the userspace first"; exit 2; }
W=$(mktemp -d)
Q=""
HOSTT=$(rustc -vV | sed -n 's/^host: //p')
(cd userspace/rust/rpg && cargo build -q --target "$HOSTT" --target-dir "$PWD/../../build/rpg-host") || exit 2
export RPG=$PWD/userspace/build/rpg-host/$HOSTT/debug/rpg
K=$(mktemp -d)
trap 'kill $Q 2>/dev/null; rm -rf "$K"; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
(umask 077; openssl genpkey -algorithm ed25519 -out "$K/test.key")
echo "rpg-ed25519 $(openssl pkey -in "$K/test.key" -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n') test" > "$K/test.pub"
D=$W/disk
mkdir -p "$D"
openssl pkey -in "$K/test.key" -pubout -out "$D/archive.pem"
S=$W/src
sample() {  # sample VERSION PROGRAM
    rm -rf "$S"; mkdir -p "$S/drivers/test-edu-boot-driver-with-a-long-name/RPG"
    printf 'Package: test-edu-boot-driver-with-a-long-name\nVersion: %s\nArchitecture: any\nKind: driver\nBoot: yes\nSection: drivers\nMaintainer: The Rustux Authors\nDescription: the edu test device, needed to boot\n' "$1" > "$S/drivers/test-edu-boot-driver-with-a-long-name/RPG/control"
    echo "1234:11e8 /drivers/test-edu-boot-driver-with-a-long-name/edu override" > "$S/drivers/test-edu-boot-driver-with-a-long-name/drivers.conf"
    printf 'cp "%s" "$DEST/edu"\n' "$PWD/userspace/bin/$2" > "$S/drivers/test-edu-boot-driver-with-a-long-name/build.sh"
}
P=(--key "$K/test.key" --pub "$K/test.pub")
sample 1.0 edu
scripts/fetch-drivers.sh --arch x86_64 "$S" "$W/p1" > "$W/out" 2>&1 || { cat "$W/out"; exit 2; }
scripts/publish-drivers.sh "${P[@]}" --add "$W/p1" "$D/repo1" > "$W/out" 2>&1 || { cat "$W/out"; exit 2; }
cp -r "$D/repo1" "$D/repo2"
sample 1.1 hello
scripts/fetch-drivers.sh --arch x86_64 "$S" "$W/p2" > "$W/out" 2>&1 || { cat "$W/out"; exit 2; }
scripts/publish-drivers.sh "${P[@]}" --add "$W/p2" "$D/repo2" > "$W/out" 2>&1 || { cat "$W/out"; exit 2; }
truncate -s 32M "$W/repo.fat"; mkfs.fat -n DRVREPO "$W/repo.fat" >/dev/null
mcopy -s -i "$W/repo.fat" "$D"/* ::
# The image: repo1's boot drivers built in
scripts/boot-drivers.sh --pub "$K/test.pub" --arch x86_64 "$D/repo1" "$W/boot-drivers" || exit 2
BT=${BOOT_TARGET:-$PWD/target/boot-drivers-test}
RUSTUX_BOOT_DRIVERS=$W/boot-drivers cargo build -q --release --bin rustux --features uefi_kernel --target x86_64-unknown-uefi --target-dir "$BT" 2>&1 | grep -v "^warning: rustux@" || true
EFI=$BT/x86_64-unknown-uefi/release/rustux.efi
[ -f "$EFI" ] || { echo "the kernel did not build"; exit 2; }
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
qemu-system-x86_64 -machine q35 -m 1G -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw \
    -drive file="$W/repo.fat",if=none,id=r,format=raw -device virtio-blk-pci,drive=r -device edu \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
    >/dev/null 2>&1 &
Q=$!
python3 - "$W" <<'PY'
import re, socket, sys, time
W = sys.argv[1]
fails = 0
last = ['']
def check(ok, what):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what)
    if not ok:
        fails += 1
        print('    saw: ' + last[0][-1200:].replace('\n', '\n    '))

def log():
    try:
        return open(W + '/console.log', 'rb').read().decode('latin1')
    except OSError:
        return ''

def mon(c):
    for _ in range(100):
        try:
            s = socket.socket(socket.AF_UNIX)
            s.connect(W + '/mon')
            break
        except OSError:
            time.sleep(0.1)
    s.recv(4096)
    s.sendall((c + '\n').encode())
    time.sleep(0.04)
    s.close()

NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', '>': 'shift-dot', '<': 'shift-comma',
         '&': 'shift-7', '=': 'equal', '|': 'shift-backslash', '_': 'shift-minus', '"': 'shift-apostrophe', "'": 'apostrophe',
         ':': 'shift-semicolon', ',': 'comma', '$': 'shift-4', '*': 'shift-8', '(': 'shift-9', ')': 'shift-0', '+': 'shift-equal',
         '#': 'shift-3', '!': 'shift-1', '?': 'shift-slash', '@': 'shift-2', '%': 'shift-5', '\\': 'backslash', '^': 'shift-6'}

def type_(t):
    for ch in t:
        mon('sendkey ' + ('shift-' + ch.lower() if ch.isupper() else ch if ch.isalnum() else NAMES[ch]))

seq = [0]
def sh(cmd, t=60):
    seq[0] += 1
    mark = 'DONE%d' % seq[0]
    n = len(log())
    type_(cmd + '; echo ' + mark[:4] + '""' + mark[4:] + '\n')
    end = time.time() + t
    while time.time() < end:
        m = re.search(r'\n' + mark + r'\r?\n', log()[n:])
        if m:
            last[0] = log()[n:][:m.start()]
            return last[0]
        time.sleep(0.3)
    last[0] = log()[n:]
    return last[0]

end = time.time() + 180
while time.time() < end and not re.search(r'rustux.*:.*/root.* > ', log()):
    time.sleep(0.5)
time.sleep(5)
for _ in range(10):
    mon('sendkey ctrl-c')
    time.sleep(0.5)
    n = len(log())
    type_('echo READY""42\n')
    time.sleep(3)
    if 'READY42' in log()[n:]:
        break

N = 'test-edu-boot-driver-with-a-long-name'
out = sh('devctl')
EDU = re.search(r'\n(\S+)\s+edu\s', out)
EDU = EDU.group(1) if EDU else '00:00.0'
out = sh('devctl %s; ls /boot/drivers/test-edu-boot-driver-with-a-long-name; cat /boot/drivers/test-edu-boot-driver-with-a-long-name/drivers.conf /boot/drivers/test-edu-boot-driver-with-a-long-name/VERSION' % EDU)
check(re.search(r'edu\s+running', out) is not None and 'program: /boot/drivers/test-edu-boot-driver-with-a-long-name/edu' in out and "the image's copy" in out,
      'at boot: the image\'s copy of test-edu-boot-driver-with-a-long-name drives the edu device (%s)' % EDU)
check('from:    /boot/drivers/%s/drivers.conf (override)' % N in out, 'devctl shows the whole path of the file that named it (%d bytes: no cut at 48)' % len('/boot/drivers/%s/drivers.conf' % N))
check('1234:11e8 /boot/drivers/test-edu-boot-driver-with-a-long-name/edu override' in out and '\n1.0' in out, 'in the image: /boot/drivers/test-edu-boot-driver-with-a-long-name, its drivers.conf and VERSION 1.0')
pid1 = re.search(r'pid:\s+(\d+)', out)
pid1 = pid1.group(1) if pid1 else '?'

# 1. The same version installed: left as it was
out = sh('mount LABEL=DRVREPO /mnt; rpg key add /mnt/archive.pem drivers-test; '
         'echo "file:///mnt/repo1  testing  main" > /etc/rpg/sources.list.d/drivers.list; rpg update; rpg install -y test-edu-boot-driver-with-a-long-name', 90)
check('test-edu-boot-driver-with-a-long-name 1.0: installed' in out and 'devmgr:' in out, 'rpg install test-edu-boot-driver-with-a-long-name 1.0 (devmgr read the files again)')
out = sh('sleep 2; devctl %s' % EDU)
pid2 = re.search(r'pid:\s+(\d+)', out)
check('program: /boot/drivers/test-edu-boot-driver-with-a-long-name/edu' in out and pid2 is not None and pid2.group(1) == pid1,
      'the same version: the image\'s copy still drives it, the same process (%s, %s)' % (pid1, pid2.group(1) if pid2 else '?'))
out = sh('devctl restore %s; sleep 2; devctl %s' % (EDU, EDU))
check('program: /boot/drivers/test-edu-boot-driver-with-a-long-name/edu' in out and re.search(r'edu\s+running', out) is not None, 'devctl restore: still the image\'s copy')

# 2. 1.1 (it ends at once): the package's, then a fallback to the image's copy
out = sh('echo "file:///mnt/repo2  testing  main" > /etc/rpg/sources.list.d/drivers.list; rpg update; rpg upgrade -y', 90)
check('test-edu-boot-driver-with-a-long-name: 1.0 -> 1.1' in out, 'rpg upgrade: test-edu-boot-driver-with-a-long-name 1.1')
out = sh('devctl restore %s; sleep 5; devctl %s; devctl events -n 8' % (EDU, EDU), 40)
check('/drivers/test-edu-boot-driver-with-a-long-name/edu' in out and 'ended 5 times' in out, 'devctl restore: 1.1\'s driver (/drivers/test-edu-boot-driver-with-a-long-name/edu) runs and keeps ending')
check(re.search(r'edu\s+running', out) is not None and 'program: /boot/drivers/test-edu-boot-driver-with-a-long-name/edu' in out and 'a fallback' in out
      and 'falling back to /boot/drivers/test-edu-boot-driver-with-a-long-name/edu' in out, 'devmgr falls back to the image\'s copy (not /bin/edu)')

# 3. Removed: the image's copy again
out = sh('rpg remove -y test-edu-boot-driver-with-a-long-name; sleep 2; devctl restore %s; sleep 2; devctl %s' % (EDU, EDU), 60)
check('program: /boot/drivers/test-edu-boot-driver-with-a-long-name/edu' in out and 'a fallback' not in out and re.search(r'edu\s+running', out) is not None,
      'rpg remove test-edu-boot-driver-with-a-long-name: the image\'s copy drives it, no fallback')

if fails:
    print('run-boot-drivers-test: %d checks failed' % fails)
    print(log()[-3000:])
    sys.exit(1)
PY
r=$?
[ $r = 0 ] && echo "run-boot-drivers-test: all checks passed" || echo "run-boot-drivers-test: some checks failed"
exit $r

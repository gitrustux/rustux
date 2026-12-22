#!/bin/bash
# Driver packages on Rustux (FoxLabs AI9, 0.2.62 P2, docs/DRIVERS.md
# "Driver packages", docs/TESTS.md). On the build machine: a sample
# drivers checkout (test-edu: a copy of /bin/edu, "override"), made into
# packages by fetch-drivers.sh and published by publish-drivers.sh with a
# throwaway key: repo1 with test-edu 1.0 and the hwdb, repo2 with 1.1 too,
# whose driver ends at once (a copy of /bin/hello). Boots Rustux in QEMU
# (the console, an edu device) with them on a FAT disk, then:
#   - rpg update from repo1 (the image's drivers.list line pointed at it):
#     rpg list --kind driver --available lists test-edu and hwdb
#   - rpg install test-edu: rpg's rescan; devctl restore: the package's
#     driver runs the edu device (devctl: from /drivers/test-edu)
#   - rpg install hwdb: hwinfo reads its line
#   - repo2, rpg upgrade: 1.1; its driver ends 5 times: devmgr falls back
#     to the image's /bin/edu (devctl, an event)
#   - erin (group sudo) runs rpg rollback test-edu with her password (the
#     installer service); carol (not an administrator) is refused; 1.0 is
#     back, held, and devmgr's rescan gives the device to it again
#   - rpg upgrade leaves it (held); rpg install test-edu ends the hold
# Exit status 0 if all is well.
#
#   scripts/run-drivers-test.sh [KERNEL.efi]
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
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
trap 'kill $Q 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
HOSTT=$(rustc -vV | sed -n 's/^host: //p')
(cd userspace/rust/rpg && cargo build -q --target "$HOSTT" --target-dir "$PWD/../../build/rpg-host") || exit 2
export RPG=$PWD/userspace/build/rpg-host/$HOSTT/debug/rpg
# (the key outside the repositories' web root, as publish-drivers.sh wants)
K=$(mktemp -d)
trap 'kill $Q 2>/dev/null; rm -rf "$K"; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
(umask 077; openssl genpkey -algorithm ed25519 -out "$K/test.key")
echo "rpg-ed25519 $(openssl pkey -in "$K/test.key" -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n') test" > "$K/test.pub"
D=$W/disk
mkdir -p "$D"
openssl pkey -in "$K/test.key" -pubout -out "$D/archive.pem"
S=$W/src
sample() {  # sample VERSION PROGRAM
    rm -rf "$S"; mkdir -p "$S/drivers/test-edu/RPG" "$S/hwdb"
    printf 'Package: test-edu\nVersion: %s\nArchitecture: any\nKind: driver\nSection: drivers\nMaintainer: The Rustux Authors\nDescription: the edu test device, from a package\n' "$1" > "$S/drivers/test-edu/RPG/control"
    echo "1234:11e8 /drivers/test-edu/edu override" > "$S/drivers/test-edu/drivers.conf"
    printf 'cp "%s" "$DEST/edu"\n' "$PWD/userspace/bin/$2" > "$S/drivers/test-edu/build.sh"
    printf '# a newer line for the edu device (ID NAME FAMILY SUPPORT WORKS MISSING TESTED-ON)\n1234:11e8\tQEMU edu, from the hwdb package\ttest\tfull\tMSI, DMA\t\tQEMU\n' > "$S/hwdb/rustica.tsv"
    echo 2026.12.22 > "$S/hwdb/VERSION"
}
P=(--key "$K/test.key" --pub "$K/test.pub")
sample 1.0 edu
scripts/fetch-drivers.sh "$S" "$W/p1" > "$W/out" 2>&1 || { cat "$W/out"; exit 2; }
scripts/publish-drivers.sh "${P[@]}" --add "$W/p1" "$D/repo1" > "$W/out" 2>&1 || { cat "$W/out"; exit 2; }
cp -r "$D/repo1" "$D/repo2"
sample 1.1 hello
scripts/fetch-drivers.sh "$S" "$W/p2" > "$W/out" 2>&1 || { cat "$W/out"; exit 2; }
rm -f "$W"/p2/hwdb_*
scripts/publish-drivers.sh "${P[@]}" --add "$W/p2" "$D/repo2" > "$W/out" 2>&1 || { cat "$W/out"; exit 2; }
truncate -s 32M "$W/repo.fat"; mkfs.fat -n DRVREPO "$W/repo.fat" >/dev/null
mcopy -s -i "$W/repo.fat" "$D"/* ::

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

out = sh('devctl')
EDU = re.search(r'\n(\S+)\s+edu\s', out)
EDU = EDU.group(1) if EDU else '00:00.0'
check(re.search(r'edu\s+running', out) is not None, 'the image\'s edu driver runs the edu device (%s)' % EDU)

# 1. The source: the image's drivers.list line, pointed at repo1
out = sh('mount LABEL=DRVREPO /mnt; cat /etc/rpg/sources.list.d/drivers.list | grep -v "^#"; rpg key add /mnt/archive.pem drivers-test; '
         'rpg source remove 1; rpg source remove 1; echo "file:///mnt/repo1  testing  main" > /etc/rpg/sources.list.d/drivers.list; '
         'useradd -m carol; echo carol:pwc | chpasswd; useradd -m -G sudo erin; echo erin:pwe | chpasswd; rpg update', 90)
check('https://rustux.com/download/drivers  blackfox  main' in out, 'the image reads the drivers repository (sources.list.d/drivers.list)')
check(re.search(r'repo1 testing: 2 packages', out) is not None, 'rpg update: repo1 testing, 2 packages')
out = sh('rpg list --kind driver --available')
check('Package: test-edu' in out and 'Package: hwdb' in out, 'rpg list --kind driver --available: test-edu and hwdb')

# 2. Installed: the package's driver takes the device (override, restore)
out = sh('rpg install -y test-edu hwdb; ls -l /drivers/test-edu', 60)
check('test-edu 1.0: installed' in out and 'hwdb 2026.12.22: installed' in out and 'devmgr:' in out, 'rpg install test-edu hwdb (devmgr read the files again)')
out = sh('devctl restore %s; sleep 2; devctl %s' % (EDU, EDU))
check(re.search(r'edu\s+running', out) is not None and 'program: /drivers/test-edu/edu' in out and '(a driver package)' in out,
      'devctl restore: the package\'s driver runs the device')
out = sh('hwinfo --device %s' % EDU, 40)
check('from the hwdb package' in out, 'hwinfo reads the hwdb package\'s line')

# 3. 1.1, whose driver ends at once: devmgr falls back to the image's
out = sh('echo "file:///mnt/repo2  testing  main" > /etc/rpg/sources.list.d/drivers.list; rpg update; rpg upgrade -y', 90)
check('test-edu: 1.0 -> 1.1' in out, 'rpg upgrade: test-edu 1.1')
out = sh('devctl restore %s; sleep 5; devctl %s; devctl events -n 6' % (EDU, EDU), 40)
check(re.search(r'edu\s+running', out) is not None and 'program: /bin/edu' in out and 'a fallback' in out,
      'its driver ends 5 times in a row: the image\'s /bin/edu runs the device')
check('falling back to /bin/edu' in out, 'an event says so')

# 4. Rollback: an administrator's, through the installer service
out = sh("printf 'erin\\nwrong\\n' | su carol -c 'rpg rollback test-edu'; rpg list --installed | grep '^test-edu '", 60)
check(re.search(r'test-edu\s+1\.1', out) is not None and 'wrong password' in out, 'carol (not an administrator) with a wrong password: refused')
out = sh("echo pwe | su erin -c 'rpg rollback test-edu'; sleep 3; rpg list --installed | grep '^test-edu '; devctl %s; devctl events -n 4" % EDU, 90)
check('back from 1.1 to 1.0' in out and re.search(r'test-edu\s+1\.0', out) is not None, 'erin with her password: rpg rollback, 1.0 again')
check('program: /drivers/test-edu/edu' in out and 'a fallback' not in out and re.search(r'edu\s+running', out) is not None,
      'devmgr gives the device to the package\'s driver again (1.0\'s)')
out = sh('rpg policy test-edu; rpg upgrade -y; rpg list --installed | grep "^test-edu "', 60)
check('Held' in out and re.search(r'test-edu\s+1\.0', out) is not None, 'held: rpg upgrade leaves it at 1.0')
out = sh('rpg install -y test-edu; rpg policy test-edu', 60)
check('no longer held (it was held by rpg rollback)' in out and 'Held' not in out.split('rpg policy')[-1], 'rpg install test-edu: 1.1, the hold ended')
out = sh('logs -n 40 | grep -i rollback')
check('rollback test-edu, by erin' in out, 'the installer service\'s log says who rolled it back')

if fails:
    print('run-drivers-test: %d checks failed' % fails)
    print(log()[-3000:])
    sys.exit(1)
PY
r=$?
[ $r = 0 ] && echo "run-drivers-test: all checks passed" || echo "run-drivers-test: some checks failed"
exit $r

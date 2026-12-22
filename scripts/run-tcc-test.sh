#!/bin/bash
# The tcc test (0.2.62, P3: docs/TCC.md, docs/TESTS.md): the tcc package
# (scripts/make-server-packages.sh) on a disk, Rustux booted in QEMU, then
# in the guest (scripts/tcc-test.sh):
#   1. rpg installs it: /opt/bin/tcc, /opt/lib/tcc;
#   2. hello compiled and run;
#   3. scripts/tcc-test-prog.c: a constructor, the heap and qsort,
#      floating point and the maths functions, files, errno, four threads
#      with a mutex and thread-local variables, arguments, the environment,
#      the exit status;
#   4. two files compiled to objects and linked;
#   5. tcc -run of the same program (in tcc's own process: the C library's
#      functions are tcc's);
#   6. a compile error reported with its file and line.
# Exit status 0 if all is well.
#
#   scripts/run-tcc-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, dosfstools, python3, cargo (rpg).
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
scripts/make-server-packages.sh "$W/d/pkgs" tcc | sed 's/^/  /' || exit 2
cp scripts/tcc-test.sh "$W/d/t.sh"
cp scripts/tcc-test-prog.c "$W/d/prog.c"
truncate -s 64M "$W/data.img"
mkfs.fat -F 32 -n TCCTEST "$W/data.img" >/dev/null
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
type_('mount LABEL=TCCTEST /mnt && sh /mnt/t.sh\n')
done = wait(r'TCC-DONE', 300, n)
out = log()[n:]
check(done is not None, 'the guest part ran to its end')
check('TCCPKG status=0' in out, 'rpg installs the tcc package')
check(re.search(r'tcc version 0\.9\.28', out) is not None, 'tcc -v answers')
check('HELLO-CC status=0' in out, 'hello compiled')
check('hello from tcc, 3 args' in out and 'HELLO-RUN status=0' in out, 'hello runs')
check('PROG-CC status=0' in out, 'the test program compiled (-Wall -O2 -lm -lpthread)')
def prog(tag, arg, env):
    a, b = ('PROG-CC', 'PROG-RUN') if tag == 'PROG' else ('OBJS status', 'TRUN status')
    seg = out[out.find(a):out.find(b)] if a in out and b in out else ''
    check('constructor: 42' in seg, '%s: a constructor ran before main' % tag)
    check('qsort: sorted' in seg, '%s: 100000 numbers from the heap sorted' % tag)
    check('maths: 1.4142 1.50e-03 25' in seg, '%s: floating point, sqrt, pow, strtod, printf' % tag)
    check('file: 7' in seg, '%s: a file written and read back' % tag)
    check('errno: -1 ENOENT' in seg, '%s: errno' % tag)
    if tag == 'PROG':
        check("threads: total 400000, returned 100, main's own 5" in seg, '%s: four threads, a mutex, thread-local variables' % tag)
    else:
        # (without thread-local variables the threads share one: what they
        # return depends on the order they ran in)
        check(re.search(r"threads: total 400000, returned \d+, main's own 5", seg) is not None, '%s: four threads, a mutex' % tag)
    check('args: 2 %s' % arg in seg and 'env: %s' % env in seg, '%s: arguments and the environment' % tag)
prog('PROG', 'one', 'set')
check('PROG-RUN status=3' in out, 'PROG: its exit status')
check('twice: 42' in out and 'OBJS status=0' in out, 'two files compiled to objects and linked')
prog('TRUN', 'two', 'run')
check('TRUN status=3' in out, 'tcc -run: the program\'s exit status')
check(re.search(r"bad\.c:1: error: 'x' undeclared", out) is not None and re.search(r'BAD status=[1-9]', out) is not None,
      'a compile error: its file, line and message, a failing status')
if fails:
    print(out[-4000:])
type_('poweroff\n')
time.sleep(3)
sys.exit(1 if fails else 0)
PY

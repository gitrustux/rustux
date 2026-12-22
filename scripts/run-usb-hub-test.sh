#!/bin/bash
# USB hubs' port changes (0.2.62, S4: docs/USB.md, docs/TESTS.md): QEMU
# with an xHCI controller and a hub on root port 1, nothing behind it at
# boot. Through QEMU's monitor a keyboard is plugged into the hub's port 3
# after boot: the kernel sees the change on the hub's status-change
# endpoint (no polling of its own), enumerates the keyboard, and keys typed
# on it (QMP input-send-event, to that keyboard) reach the shell; lsusb
# lists it. Then it is unplugged (released, gone from lsusb) and plugged
# into port 5, where it works again. A halted endpoint's reset is not
# tested here (QEMU's keyboard cannot be made to halt one).
#
#   scripts/run-usb-hub-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools and python3.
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
qemu-system-x86_64 -machine q35 -m 1G -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
    -qmp unix:"$W/qmp",server,nowait -serial none -parallel none \
    -vga none -device VGA,id=video0 -device qemu-xhci,id=x -device usb-hub,bus=x.0,port=1,id=hub \
    >/dev/null 2>"$W/qemu.err" &
Q=$!
python3 - "$W" <<'PY'
import json, re, socket, sys, time
W = sys.argv[1]
LOG = W + '/console.log'
fails = 0

def check(ok, what, seg=''):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what, flush=True)
    if not ok:
        fails += 1
        if seg:
            print('    saw: ' + seg[-1200:].replace('\n', '\n    '))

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

def mon(cmd):
    for _ in range(100):
        try:
            c = socket.socket(socket.AF_UNIX)
            c.connect(W + '/mon')
            break
        except OSError:
            time.sleep(0.1)
    c.recv(4096)
    c.sendall((cmd + '\n').encode())
    time.sleep(0.3)
    c.close()

qmp = None
def qmp_cmd(obj):
    global qmp
    if qmp is None:
        qmp = socket.socket(socket.AF_UNIX)
        qmp.connect(W + '/qmp')
        qmp.recv(65536)
        qmp.sendall(b'{"execute": "qmp_capabilities"}\n')
        time.sleep(0.2)
        qmp.recv(65536)
    qmp.sendall((json.dumps(obj) + '\n').encode())
    time.sleep(0.05)
    try:
        qmp.settimeout(0.2)
        r = qmp.recv(65536).decode('latin1')
        if '"error"' in r:
            print('    QMP: ' + r.strip()[:300])
    except OSError:
        pass

KEYS = {' ': 'spc', '\n': 'ret', '+': ('shift', 'equal'), '-': 'minus'}
def key(dev, names):
    ev = lambda q, down: {'type': 'key', 'data': {'down': down, 'key': {'type': 'qcode', 'data': q}}}
    qmp_cmd({'execute': 'input-send-event', 'arguments': {'device': 'video0', 'events': [ev(q, True) for q in names]}})
    time.sleep(0.04)
    qmp_cmd({'execute': 'input-send-event', 'arguments': {'device': 'video0', 'events': [ev(q, False) for q in reversed(names)]}})
    time.sleep(0.08)

def type_on(dev, text):
    for ch in text:
        k = KEYS.get(ch, ch)
        key(dev, list(k) if isinstance(k, tuple) else [k])

# monitor typing (the boot keyboard) for lsusb
NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '|': 'shift-backslash'}
def type_(text):
    for ch in text:
        mon('sendkey ' + (ch if ch.isalnum() else NAMES[ch]))

if not wait(r'rustux.*:.*/root.* > ', 150):
    print('no shell prompt')
    print(log()[-3000:])
    sys.exit(1)
boot = log()
check(re.search(r'hub with \d+ ports', boot) is not None, 'the hub is set up at boot (%s)' % (re.search(r'hub with \d+ ports', boot) or [''])[0])
check('status endpoint could not' not in boot, 'with its status-change endpoint')
time.sleep(2)

def plug(port, kid, what):
    n = len(log())
    # (bound to the display: QMP's input-send-event to it reaches only this
    # keyboard, not the PS/2 one)
    mon('device_add usb-kbd,bus=x.0,port=1.%d,id=%s,display=video0' % (port, kid))
    m = wait(r'its port %d: connected' % port, 20, n)
    seg = log()[n:]
    check(m is not None, '%s: the hub reports its port %d connected' % (what, port), seg)
    k = wait(r'keyboard 0627:0001 ready', 20, n)
    check(k is not None, '%s: the keyboard behind it is set up' % what, log()[n:])
    time.sleep(1)
    n = len(log())
    type_on(kid, 'expr 41 + 1\n')
    m = wait(r'\n42\r?\n', 15, n)
    check(m is not None, '%s: keys typed on it reach the shell (expr 41 + 1 gives 42)' % what, log()[n:])

def lsusb_has_kbd():
    n = len(log())
    type_('lsusb\n')
    time.sleep(3)
    return '0627:0001' in log()[n:]

plug(3, 'k1', 'plugged in after boot')
check(lsusb_has_kbd(), 'lsusb lists it')
n = len(log())
mon('device_del k1')
m = wait(r'its port 3: disconnected \(1 devices', 20, n)
check(m is not None, 'unplugged: the hub reports it and it is released', log()[n:])
time.sleep(1)
check(not lsusb_has_kbd(), 'lsusb no longer lists it')
plug(5, 'k2', 'plugged into another port')
type_('poweroff\n')
time.sleep(3)
sys.exit(1 if fails else 0)
PY
R=$?
[ -s "$W/qemu.err" ] && { echo "QEMU said:"; tail -5 "$W/qemu.err"; }
[ $R = 0 ] && grep -q . "$W/qemu.err" && R=1
exit $R

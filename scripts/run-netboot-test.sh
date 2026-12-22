#!/bin/bash
# The network boot test (FoxLabs AI2b R6, 2026-12-22; docs/LAB.md "Booting
# a test build over the network", docs/TESTS.md): QEMU with OVMF's code and
# a copy of its variable store as flash, the kernel served from this
# computer by tools/rx-netboot-serve.sh (QEMU's user network: the guest
# reaches it at 10.0.2.2):
#   1. from the disk: efibootmgr -c -u URL --next makes a network entry
#      (not in BootOrder) and sets BootNext; the same URL again reuses it;
#      then reboot
#   2. the firmware boots over HTTP (the server's log has the kernel's
#      GET): "[boot] started over the network from URL", the system from
#      memory; then reboot
#   3. BootNext was for one start: from the disk again, no network line,
#      the server not asked; efibootmgr -B removes the entry
# Exit status 0 if all is well.
#
#   scripts/run-netboot-test.sh [KERNEL.efi]
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
CODE=""
VARS=""
for d in /usr/share/OVMF /usr/share/ovmf /usr/share/edk2/ovmf /usr/share/qemu; do
    [ -f "$d/OVMF_CODE_4M.fd" ] && [ -f "$d/OVMF_VARS_4M.fd" ] && CODE=$d/OVMF_CODE_4M.fd VARS=$d/OVMF_VARS_4M.fd && break
    [ -f "$d/OVMF_CODE.fd" ] && [ -f "$d/OVMF_VARS.fd" ] && CODE=$d/OVMF_CODE.fd VARS=$d/OVMF_VARS.fd && break
done
[ -n "$CODE" ] || { echo "OVMF's code and variable store (OVMF_CODE*.fd, OVMF_VARS*.fd) not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy python3; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
W=$(mktemp -d)
trap '[ -f "$W/qemu.pid" ] && kill $(cat "$W/qemu.pid") 2>/dev/null; [ -n "${SRV:-}" ] && kill $SRV 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
cp "$VARS" "$W/vars.fd"
chmod 644 "$W/vars.fd"
mkdir "$W/www"
cp "$EFI" "$W/www/BOOTX64.EFI"
PORT=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
# QEMU's user network connects from this computer's own address
tools/rx-netboot-serve.sh --allow 127.0.0.1 --bind 127.0.0.1 --port "$PORT" "$W/www" 2> "$W/server.log" &
SRV=$!
sleep 1

python3 - "$W" "$CODE" "$PORT" <<'PY'
import os, re, socket, subprocess, sys, time
W, CODE, PORT = sys.argv[1], sys.argv[2], sys.argv[3]
URL = 'http://10.0.2.2:%s/BOOTX64.EFI' % PORT
fails = 0
def check(ok, what, saw=''):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what)
    if not ok:
        fails += 1
        if saw:
            print('    saw: ' + saw[-1200:].replace('\n', '\n    '))

run = [0]
def start():
    """QEMU, its console in console-N.log"""
    run[0] += 1
    for f in ('mon',):
        try:
            os.unlink(W + '/' + f)
        except OSError:
            pass
    q = subprocess.Popen(['qemu-system-x86_64', '-machine', 'q35', '-m', '1G', '-smp', '2',
        '-drive', 'if=pflash,format=raw,readonly=on,file=' + CODE, '-drive', 'if=pflash,format=raw,file=%s/vars.fd' % W,
        '-drive', 'file=%s/boot.img,format=raw' % W, '-display', 'none',
        '-debugcon', 'file:%s/console-%d.log' % (W, run[0]), '-monitor', 'unix:%s/mon,server,nowait' % W,
        '-nic', 'user,model=virtio-net-pci', '-boot', 'menu=off'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    open(W + '/qemu.pid', 'w').write(str(q.pid))
    return q

def log():
    try:
        return open('%s/console-%d.log' % (W, run[0]), 'rb').read().decode('latin1')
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
         '#': 'shift-3', '!': 'shift-1', '?': 'shift-slash', '@': 'shift-2', '%': 'shift-5', '[': 'bracket_left',
         ']': 'bracket_right', '{': 'shift-bracket_left', '}': 'shift-bracket_right', '\\': 'backslash', '~': 'shift-grave_accent',
         '^': 'shift-6'}

def type_(t):
    for ch in t:
        mon('sendkey ' + ('shift-' + ch.lower() if ch.isupper() else ch if ch.isalnum() else NAMES[ch]))

seq = [0]
last = ['']
def sh(cmd, t=30):
    """A command at the console; its output (up to the end marker)"""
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

def booted(since, what):
    """The shell's prompt after position `since`: this boot's log"""
    end = time.time() + 240
    while time.time() < end and not re.search(r'rustux.*:.*/root.* > ', log()[since:]):
        time.sleep(0.5)
    ok = re.search(r'rustux.*:.*/root.* > ', log()[since:]) is not None
    check(ok, what + ': the shell is up', log()[since:][-800:])
    time.sleep(5)
    for _ in range(10):
        mon('sendkey ctrl-c')
        time.sleep(0.5)
        n = len(log())
        type_('echo READY""42\n')
        time.sleep(3)
        if 'READY42' in log()[n:]:
            break
    return log()[since:]

def boot_start(since):
    """Where the next boot's log starts (the kernel's first line again)"""
    end = time.time() + 300
    while time.time() < end:
        i = log().find('EBS OK', since)
        if i >= 0:
            return i
        time.sleep(0.3)
    return len(log())

def server_gets():
    try:
        return open(W + '/server.log').read().count('"GET /BOOTX64.EFI')
    except OSError:
        return 0

# 1. From the disk: the network entry
q = start()
b = booted(0, 'boot 1')
check('[boot] started over the network' not in b, 'boot 1 (the disk): no network line', b[-800:])
out = sh('efibootmgr -c -u %s --next' % URL)
m = re.search(r'Created (Boot[0-9A-F]{4}): Rustica test build \(network\) \(network boot; BootNext: the next start only\)', out)
check(m is not None, 'efibootmgr -c -u URL --next: an entry made, BootNext set', out)
entry = m.group(1) if m else 'Boot????'
out = sh('efibootmgr -v')
check(('BootNext: ' + entry[4:]) in out, 'efibootmgr -v: BootNext is the new entry', out)
check(('Uri(%s)' % URL) in out, 'efibootmgr -v: its path is Uri(URL)', out)
order = re.search(r'BootOrder: ([0-9A-F,]*)', out)
check(order is not None and entry[4:] not in order.group(1), 'the entry is not in BootOrder (a test build starts once)', out)
out = sh('efibootmgr -c -u %s --next' % URL)
check(('Updated %s' % entry) in out, 'the same URL again: the same entry (updated, not another)', out)
n = len(log())
type_('reboot\n')

# 2. Over the network
s = boot_start(n)
b = booted(s, 'boot 2')
check(server_gets() >= 1, 'the firmware fetched the kernel from the server (GET /BOOTX64.EFI)', open(W + '/server.log').read())
m = re.search(r'\[boot\] started over the network from (\S+)', b)
check(m is not None and m.group(1) == URL, 'boot 2: "[boot] started over the network from URL"', b[-1500:])
after2 = server_gets()
out = sh('efibootmgr')
check('BootNext' not in out, 'boot 2: BootNext was used up', out)
out = sh('dmesg | grep -c "started over the network"')
check(re.search(r'^1\s*$', out, re.M) is not None, 'boot 2: the line is in dmesg', out)
n = len(log())
type_('reboot\n')

# 3. From the disk again
s = boot_start(n)
b = booted(s, 'boot 3')
check('[boot] started over the network' not in b, 'boot 3: from the disk again (no network line)', b[-800:])
check(server_gets() == after2, 'boot 3 did not ask the server', open(W + '/server.log').read())
out = sh('efibootmgr -B -b %s; efibootmgr | grep -c "Rustica test build"' % entry[4:])
check(re.search(r'^0\s*$', out, re.M) is not None, 'efibootmgr -B removes the entry', out)
q.kill()
print('run-netboot-test: %s' % ('all passed' if fails == 0 else '%d failed' % fails))
sys.exit(1 if fails else 0)
PY

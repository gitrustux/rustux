#!/bin/bash
# The crash log test (FoxLabs AI2b R3, 2026-12-22; docs/LAB.md "The crash
# log", docs/TESTS.md): five boots in QEMU on the console, OVMF's code and
# a copy of its variable store as flash (so its variables are kept), the
# kernel's command line panic=1, without -no-reboot:
#   1. the first: "nothing from a previous boot", dmesg --previous has none;
#      reboot --test-panic refused to a user who is not root; as root: the
#      panic, kept in the firmware's variable too, and the restart
#   2. "ended in a kernel panic: ... a test panic", dmesg --previous holds
#      the [PANIC] line, the variable not told twice; diagreport --crash-scan
#      finds it; a boot report holds logs/previous-boot.txt; then reboot
#   3. "ended with a restart or power-off"; then QEMU's system_reset (as the
#      reset button after a hang)
#   4. "ended without a shutdown or a panic", its last lines; then another
#      test panic, and QEMU quit before its restart (the power gone)
#   5. QEMU started again (its memory new, the variable store kept): the
#      region holds nothing, the firmware's variable tells of the panic of
#      boot 4, dmesg --previous its text
# Exit status 0 if all is well.
#
#   scripts/run-pstore-test.sh [KERNEL.efi]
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
trap '[ -f "$W/qemu.pid" ] && kill $(cat "$W/qemu.pid") 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
printf 'panic=1\n' > "$W/cmdline.txt"
mcopy -i "$W/boot.img" "$W/cmdline.txt" ::/EFI/BOOT/cmdline.txt
cp "$VARS" "$W/vars.fd"
chmod 644 "$W/vars.fd"

python3 - "$W" "$CODE" <<'PY'
import os, re, socket, subprocess, sys, time
W, CODE = sys.argv[1], sys.argv[2]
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
        '-nic', 'user,model=virtio-net-pci'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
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

def pstore_lines(b, what):
    for l in re.findall(r'\[pstore\][^\n]*', b):
        print('    %s: %s' % (what, l))

def boot_start(since):
    """Where the next boot's log starts (the firmware's restart: the
    kernel's first line again)"""
    end = time.time() + 120
    while time.time() < end:
        i = log().find('EBS OK', since)
        if i >= 0:
            return i
        time.sleep(0.3)
    return len(log())

# 1. The first boot
q = start()
b = booted(0, 'boot 1')
pstore_lines(b, 'boot 1')
check('[pstore] the crash log at 0x' in b and 'nothing from a previous boot' in b, 'boot 1: "nothing from a previous boot"', b[-1500:])
out = sh('dmesg --previous; echo RC=$?')
check('no log of the previous boot' in out and 'RC=1' in out, 'boot 1: dmesg --previous has none', out)
out = sh('useradd -m dave; su dave -c "reboot --test-panic 2>&1; echo RC=\\\\$?"')
check('only root may make the kernel panic' in out, 'reboot --test-panic refused to a user who is not root', out)
n = len(log())
type_('reboot --test-panic\n')
end = time.time() + 60
while time.time() < end and 'Restarting in' not in log()[n:]:
    time.sleep(0.3)
p = log()[n:]
check('[PANIC]' in p and 'a test panic' in p, 'the test panic', p[-800:])
check('kept in the firmware variable RustuxPanic too' in p, 'the panic kept in the firmware\'s variable too', p[-800:])

# 2. After the panic
s = boot_start(n)
b = booted(s, 'boot 2')
pstore_lines(b, 'boot 2')
m = re.search(r'\[pstore\] the previous boot \((\d+)\) ended in a kernel panic: ([^\n]*)', b)
check(m is not None and 'a test panic' in m.group(2), 'boot 2: "the previous boot (1) ended in a kernel panic: ... a test panic"', b[-1500:])
check('the firmware kept a kernel panic' not in b, 'boot 2: the variable\'s copy of the same panic not told again', b[-1500:])
out = sh('dmesg --previous | grep -c "PANIC. panicked at"; dmesg --previous | grep -c "a test panic (system_powerctl 3"')
counts = [int(x) for x in re.findall(r'^(\d+)\s*$', out, re.M)]
check(len(counts) == 2 and min(counts) >= 1, 'boot 2: dmesg --previous holds the [PANIC] line and its message', out)
out = sh('diagreport --crash-scan; ls /root/Diagnostics', 60)
check('kernel panic (the previous boot)' in out or 'rustica-diag-crash-' in out, 'diagreport --crash-scan: a crash report of the previous boot\'s panic', out)
out = sh('rm -rf /tmp/d; diagreport boot --out /tmp/d >/dev/null; grep -c "a test panic" /tmp/d/*/logs/previous-boot.txt', 60)
check(re.search(r'^[1-9]\d*\s*$', out, re.M) is not None, 'diagreport boot: logs/previous-boot.txt', out)
n = len(log())
type_('reboot\n')

# 3. After a restart
s = boot_start(n + 10)
b = booted(s, 'boot 3')
pstore_lines(b, 'boot 3')
check(re.search(r'\[pstore\] the previous boot \(2\) ended with a restart or power-off', b) is not None, 'boot 3: "the previous boot (2) ended with a restart or power-off"', b[-1500:])
sh('echo the last line before the reset')
time.sleep(2)
n = len(log())
mon('system_reset')

# 4. After a reset (a hang, the reset button)
s = boot_start(n)
b = booted(s, 'boot 4')
pstore_lines(b, 'boot 4')
check(re.search(r'\[pstore\] the previous boot \(3\) ended without a shutdown or a panic', b) is not None, 'boot 4: "the previous boot (3) ended without a shutdown or a panic"', b[-1500:])
check(re.search(r'\[pstore\] \| ', b) is not None, 'boot 4: its last lines', b[-1500:])
out = sh('diagreport --crash-scan', 60)
check('stopped without a shutdown' in out or 'crash' in out, 'diagreport --crash-scan: the boot that stopped', out)
n = len(log())
type_('reboot --test-panic\n')
end = time.time() + 60
while time.time() < end and 'Restarting in' not in log()[n:]:
    time.sleep(0.1)
mon('quit')
q.wait(20)
check('kept in the firmware variable RustuxPanic too' in log()[n:], 'boot 4: a second panic, in the variable; QEMU quit before the restart')

# 5. QEMU again: new memory, the variable store kept
q = start()
b = booted(0, 'boot 5')
pstore_lines(b, 'boot 5')
check('nothing from a previous boot' in b, 'boot 5: the region holds nothing (the memory is new)', b[-1500:])
check(re.search(r'\[pstore\] the firmware kept a kernel panic of boot 4: [^\n]*a test panic', b) is not None, 'boot 5: "the firmware kept a kernel panic of boot 4"', b[-1500:])
out = sh('dmesg --previous | grep -c "a test panic"')
check(re.search(r'^[1-9]\d*\s*$', out, re.M) is not None, 'boot 5: dmesg --previous: the variable\'s text', out)
mon('quit')
q.wait(20)
print('run-pstore-test: %s' % ('all checks passed' if fails == 0 else '%d checks failed' % fails))
sys.exit(1 if fails else 0)
PY

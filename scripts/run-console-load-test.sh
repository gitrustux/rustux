#!/bin/bash
# Keys typed on the console while the system is busy (2026-12-22,
# CHECKLIST "Console keystrokes lost while the kernel is busy";
# docs/TESTS.md). QEMU's PS/2 keyboard, typed through the monitor:
#   - 20 lines typed with the system idle: each one's output there
#   - 20 lines typed while three loops run (ps of every process, reading
#     every program, a shell computing): each one's output there
#   - 20 lines typed fast (5 ms between keys, the queue of QEMU's
#     keyboard filled) while the loops run: each one's output there
# A line is "there" when its own output line comes back (echo K""N prints
# KN, which the echoed command line does not hold).
# Exit status 0 if all is well.
#
#   scripts/run-console-load-test.sh [KERNEL.efi]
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
trap '[ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
python3 -I - "$W" "$EFI" "$OVMF" <<'PY'
import os, re, socket, subprocess, sys, time
W, EFI, OVMF = sys.argv[1:4]
fails = 0

def check(ok, what, saw=''):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what)
    if not ok:
        fails += 1
        print('    saw: ' + saw[-700:].replace('\n', '\n    '))

NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', '>': 'shift-dot', '<': 'shift-comma',
         '&': 'shift-7', '=': 'equal', '|': 'shift-backslash', '_': 'shift-minus', '"': 'shift-apostrophe', "'": 'apostrophe',
         ':': 'shift-semicolon', ',': 'comma', '$': 'shift-4', '*': 'shift-8', '(': 'shift-9', ')': 'shift-0', '+': 'shift-equal'}

def key(ch):
    return 'sendkey ' + ('shift-' + ch.lower() if ch.isupper() else ch if ch.isalnum() else NAMES[ch])

img = W + '/boot.img'
subprocess.run(['dd', 'if=/dev/zero', 'of=' + img, 'bs=1M', 'count=256', 'status=none'], check=True)
subprocess.run(['mformat', '-i', img, '-F', '::'], check=True)
subprocess.run(['mmd', '-i', img, '::/EFI', '::/EFI/BOOT'], check=True)
subprocess.run(['mcopy', '-i', img, EFI, '::/EFI/BOOT/BOOTX64.EFI'], check=True)
q = subprocess.Popen(['qemu-system-x86_64', '-machine', 'q35', '-m', '1G', '-smp', '2', '-bios', OVMF,
                      '-drive', 'file=%s,format=raw' % img, '-display', 'none', '-debugcon', 'file:%s/c.log' % W,
                      '-no-reboot', '-monitor', 'unix:%s/mon,server,nowait' % W],
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

def log():
    try:
        return open(W + '/c.log', 'rb').read().decode('latin1')
    except OSError:
        return ''

def connect():
    for _ in range(100):
        try:
            s = socket.socket(socket.AF_UNIX)
            s.connect(W + '/mon')
            s.settimeout(2)
            s.recv(4096)
            return s
        except OSError:
            time.sleep(0.1)
    raise SystemExit('no monitor')

def type_(t, gap=0.04):
    """Each key a monitor command, gap seconds apart, on one connection"""
    s = connect()
    for ch in t:
        s.sendall((key(ch) + '\n').encode())
        time.sleep(gap)
    time.sleep(0.2)
    s.close()

def lines(tag, gap, wait=60):
    """Type 20 lines; which of them came back"""
    n = len(log())
    for i in range(20):
        type_('echo %s""%d\n' % (tag, i), gap)
    end = time.time() + wait
    got = set()
    while time.time() < end:
        got = set(int(m) for m in re.findall(r'\n%s(\d+)\r?\n' % tag, log()[n:]))
        if len(got) == 20:
            break
        time.sleep(0.5)
    return got, log()[n:]

try:
    end = time.time() + 180
    while time.time() < end and not re.search(r'rustux.*:.*/root.* > ', log()):
        time.sleep(0.5)
    time.sleep(4)
    for _ in range(8):
        type_('echo READY""42\n')
        time.sleep(2.5)
        if 'READY42' in log():
            break
    got, saw = lines('K', 0.04)
    check(len(got) == 20, 'idle: 20 lines typed, 20 came back (%d)' % len(got), saw)
    n = len(log())
    type_("sh -c 'while :; do ps > /dev/null; done' &\n")
    type_("sh -c 'while :; do cat /bin/* > /dev/null; done' &\n")
    type_("sh -c 'i=0; while :; do i=$((i+1)); done' &\n")
    time.sleep(3)
    type_('ps | grep -c sh; echo LOAD""UP\n')
    end = time.time() + 30
    while time.time() < end and 'LOADUP' not in log()[n:]:
        time.sleep(0.5)
    check('LOADUP' in log()[n:], 'the three loops started', log()[n:])
    got, saw = lines('B', 0.04, 120)
    check(len(got) == 20, 'busy: 20 lines typed, 20 came back (%d; missing %s)' % (len(got), sorted(set(range(20)) - got)), saw)
    got, saw = lines('F', 0.005, 120)
    check(len(got) == 20, 'busy, typed fast: 20 lines typed, 20 came back (%d; missing %s)' % (len(got), sorted(set(range(20)) - got)), saw)
finally:
    q.kill()
    q.wait()

if fails:
    print('run-console-load-test: %d checks failed' % fails)
    sys.exit(1)
PY
r=$?
[ $r = 0 ] && echo "run-console-load-test: all checks passed" || echo "run-console-load-test: some checks failed"
exit $r

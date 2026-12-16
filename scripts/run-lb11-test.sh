#!/bin/bash
# LB11's test (AI6, 2026-12-16, docs/LAB.md "AI6", docs/TESTS.md): the
# builder. On the host: an SDK of the kernel under test (make-sdk.sh),
# labbuildd without a container (--no-container; the container is the
# server's, checked by setup.sh --self-test there), the provider's
# stand-in. In QEMU: labd reaches the builder (builder_http=yes in
# /etc/lab.conf, root's):
#   - lab builder set: the token checked and kept (0600, lab's), the SDKs
#   - lab build of the e1000e driver: built, rx-checkbin good, its network
#     profile passed in a second QEMU on the builder, the system's driver
#     back; the candidate kept and signed with this computer's lab key
#   - a project that does not compile: the compiler's message with its
#     file and line
#   - the model's build tool in Development mode returns the results
#   - another user reads neither the builder's token nor the lab key
#
#   scripts/run-lb11-test.sh [KERNEL.efi]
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
PP=$(python3 -c 'import socket; s=socket.socket(); s.bind(("",0)); print(s.getsockname()[1])')
python3 scripts/lab-standin.py $PP "$W/req" >"$W/standin.log" 2>&1 &
SI=$!
# the builder, on the host
PB=$(python3 -c 'import socket; s=socket.socket(); s.bind(("",0)); print(s.getsockname()[1])')
export LABBUILD_HOME="$W/lb"
mkdir -p "$LABBUILD_HOME/sdk"
scripts/make-sdk.sh --version 0.1 --efi "$EFI" "$LABBUILD_HOME/sdk" >/dev/null || { echo "make-sdk failed"; exit 1; }
TOKEN=$(python3 scripts/lab-builder/labbuildd.py token new pc | tail -1)
python3 scripts/lab-builder/labbuildd.py serve --no-container --any-address --port $PB >"$W/labbuildd.log" 2>&1 &
LB=$!
trap 'kill $SI $LB 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
export PP PB TOKEN
python3 - "$W" "$EFI" "$OVMF" <<'PY'
import json, os, re, socket, subprocess, sys, time
W, EFI, OVMF = sys.argv[1:4]
fails = 0

def check(ok, what, saw=''):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what)
    if not ok:
        fails += 1
        print('    saw: ' + str(saw)[-900:].replace('\n', '\n    '))

NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', '>': 'shift-dot', '<': 'shift-comma',
         '&': 'shift-7', '=': 'equal', '|': 'shift-backslash', '_': 'shift-minus', '"': 'shift-apostrophe', "'": 'apostrophe',
         ':': 'shift-semicolon', ',': 'comma', '$': 'shift-4', '*': 'shift-8', '(': 'shift-9', ')': 'shift-0', '+': 'shift-equal',
         '#': 'shift-3', '!': 'shift-1', '?': 'shift-slash', '@': 'shift-2', '%': 'shift-5', '\\': 'backslash',
         '[': 'bracket_left', ']': 'bracket_right', '{': 'shift-bracket_left', '}': 'shift-bracket_right'}

def boot(cmdline, extra, cmds):
    """One boot with this kernel command line; each command's output"""
    img = W + '/boot.img'
    subprocess.run(['dd', 'if=/dev/zero', 'of=' + img, 'bs=1M', 'count=256', 'status=none'], check=True)
    subprocess.run(['mformat', '-i', img, '-F', '::'], check=True)
    subprocess.run(['mmd', '-i', img, '::/EFI', '::/EFI/BOOT'], check=True)
    subprocess.run(['mcopy', '-i', img, EFI, '::/EFI/BOOT/BOOTX64.EFI'], check=True)
    if cmdline:
        open(W + '/cmdline.txt', 'w').write(cmdline + '\n')
        subprocess.run(['mcopy', '-i', img, W + '/cmdline.txt', '::/EFI/BOOT/cmdline.txt'], check=True)
    for f in ('mon', 'c.log'):
        try:
            os.unlink(W + '/' + f)
        except OSError:
            pass
    q = subprocess.Popen(['qemu-system-x86_64', '-machine', 'q35', '-m', '1G', '-smp', '2', '-bios', OVMF,
                          '-drive', 'file=%s,format=raw' % img, '-display', 'none', '-debugcon', 'file:%s/c.log' % W,
                          '-no-reboot', '-monitor', 'unix:%s/mon,server,nowait' % W] + extra,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    def log():
        try:
            return open(W + '/c.log', 'rb').read().decode('latin1')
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
    def type_(t):
        for ch in t:
            mon('sendkey ' + ('shift-' + ch.lower() if ch.isupper() else ch if ch.isalnum() else NAMES[ch]))
    outs = []
    try:
        end = time.time() + 180
        while time.time() < end and not re.search(r'rustux.*:.*/root.* > ', log()):
            time.sleep(0.5)
        time.sleep(4)
        for _ in range(8):
            mon('sendkey ctrl-c')
            time.sleep(0.5)
            n = len(log())
            type_('echo READY""42\n')
            time.sleep(2.5)
            if 'READY42' in log()[n:]:
                break
        for i, c in enumerate(cmds):
            if callable(c):  # a step on the host, between two commands
                outs.append(c())
                continue
            limit = 90
            if isinstance(c, tuple):
                c, limit = c
            n = len(log())
            mark = 'DONE%d' % i
            type_(c + '; echo ' + mark[:4] + '""' + mark[4:] + '\n')
            end = time.time() + limit
            while time.time() < end and not re.search(r'\n' + mark + r'\r?\n', log()[n:]):
                time.sleep(0.3)
            m = re.search(r'\n' + mark + r'\r?\n', log()[n:])
            outs.append(log()[n:][:m.start()] if m else log()[n:])
    finally:
        q.kill()
        q.wait()
    return outs






PP, PB, TOKEN = os.environ['PP'], os.environ['PB'], os.environ['TOKEN']
GOOD = 'sk-ant-test-good-key-0123456789'
E = '/root/Lab/projects/e1/results/build-1'
o = boot('', [], [
    'printf "api=http://10.0.2.2:%s\\nbuilder_http=yes\\n" > /etc/lab.conf; echo %s | lab key; lab allow hardware drivers source project; echo %s | lab builder set http://10.0.2.2:%s; ls -l /var/lib/lab | grep builder; lab builder' % (PP, GOOD, TOKEN, PB),
    ('lab project new e1 --base e1000e; lab build e1', 900),
    'ls ' + E + '; sha256sum ' + E + '/candidate; cat ' + E + '/candidate.sig; ls -l /var/lib/lab/lab-key.pub /var/lib/lab/lab-key.pk8',
    ('lab project new b1 --base e1000e; echo "this is not C;" >> /root/Lab/projects/b1/src/e1000e.c; lab build b1', 600),
    ('lab ask --project e1 --accept "CALL build"', 900),
    'useradd -m bob1; sudo -u bob1 cat /var/lib/lab/builder-token /var/lib/lab/lab-key.pk8',
])
for i, x in enumerate(o):
    open('%s/out%02d.txt' % (W, i), 'w').write(x)
check('The builder answers; its SDKs: 0.1' in o[0] and re.search(r'-rw------- +1 lab +lab .* builder-token', o[0]) is not None and 'builder: http://10.0.2.2:' + PB in o[0] and TOKEN not in o[0].split('The key works')[-1],
      'lab builder set: checked, the token kept (0600, lab\'s)', o[0])
check('Built and checked (SDK 0.1)' in o[1] and re.search(r'Emulated test in QEMU: \d+ passed, 0 failed', o[1]) is not None and 'the system\'s driver came back' in o[1] and 'signed with this computer\'s lab key' in o[1],
      'lab build e1000e: built, checked, its profile passed in QEMU, the system driver back, signed', o[1])
sig = re.search(r'"sha256": "([0-9a-f]{64})"', o[2])
s2 = re.search(r'\n([0-9a-f]{64})  /root/Lab', o[2])
check(sig is not None and s2 is not None and sig.group(1) == s2.group(1) and '"ed25519"' in o[2] and 'result.json' in o[2] and 'build.log' in o[2] and re.search(r'-rw------- .*lab-key\.pk8', o[2]) is not None,
      'the candidate and its signature (its SHA-256) kept in results/build-1; the lab key 0600', o[2])
check('It did not build' in o[3] and re.search(r'src/e1000e\.c:\d+:\d+: error', o[3]) is not None, 'a project that does not compile: the compiler\'s message, file and line', o[3])
check(re.search(r'toolu_\d+_0 is_error=False\] Built and checked', o[4]) is not None and '[tool] build' in o[4], 'the model\'s build tool returns the results', o[4])
check(o[5].count('Permission denied') == 2 and TOKEN not in o[5], 'another user reads neither the builder\'s token nor the lab key', o[5])
lbl = open(W + '/labbuildd.log').read()
check(lbl.count('done (0)') >= 2 and 'done (1)' in lbl, 'the builder: three builds, two good, one that did not compile', lbl[-600:])

if fails:
    print('run-lb11-test: %d checks failed' % fails)
    sys.exit(1)
PY
r=$?
[ $r = 0 ] && echo "run-lb11-test: all checks passed" || echo "run-lb11-test: some checks failed"
exit $r

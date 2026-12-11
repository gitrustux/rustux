#!/bin/bash
# LB7's test (2026-12-11, docs/LAB.md "Crash reports", docs/TESTS.md):
# crash reports, the system log without the password, the GPU report in
# reports. rustux.com's inbox (web/diag) under the host's `php -S`.
#   - a program's fault (sigtest --crash), a panic and the browser's
#     "restored after a crash" (planted with logger): diagreport
#     --crash-scan makes one packed crash report each, with the crash in
#     the manifest; scanned again, nothing new; the same fault again is
#     counted, not reported again
#   - with "Send crash reports without asking" on, a new crash is sent at
#     once; the inbox's record names it; scripts/diag-inbox.sh groups it
#   - a user added to adm (as FoxLabs' switch does, through sudo -S): from
#     a new login their reports have the system log with no password
#   - diagreport display has FoxLabs' GPU report
# Exit status 0 if all is well.
#
#   scripts/run-lb7-test.sh [KERNEL.efi]
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy python3 php; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
W=$(mktemp -d)
mkdir -p "$W/inbox"
PP=$(python3 -c 'import socket; s=socket.socket(); s.bind(("",0)); print(s.getsockname()[1])')
RX_DIAG_INBOX="$W/inbox" php -S 0.0.0.0:$PP -t web >"$W/php.log" 2>&1 &
PHP=$!
trap 'kill $PHP 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
export PP
python3 - "$W" "$EFI" "$OVMF" <<'PY'
import json, os, re, socket, subprocess, sys, time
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
         ':': 'shift-semicolon', ',': 'comma', '$': 'shift-4', '*': 'shift-8', '(': 'shift-9', ')': 'shift-0', '+': 'shift-equal',
         '#': 'shift-3', '!': 'shift-1', '?': 'shift-slash', '@': 'shift-2', '%': 'shift-5'}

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
            n = len(log())
            mark = 'DONE%d' % i
            type_(c + '; echo ' + mark[:4] + '""' + mark[4:] + '\n')
            end = time.time() + 90
            while time.time() < end and not re.search(r'\n' + mark + r'\r?\n', log()[n:]):
                time.sleep(0.3)
            m = re.search(r'\n' + mark + r'\r?\n', log()[n:])
            outs.append(log()[n:][:m.start()] if m else log()[n:])
    finally:
        q.kill()
        q.wait()
    return outs




import glob, json
PP = os.environ['PP']
URL = 'http://10.0.2.2:%s/diag/upload.php' % PP
PW = 'labpw1234'
o = boot('', [], [
    'echo url=' + URL + ' > /etc/foxlabs/upload.conf; sigtest --crash; logger -t testprog "thread main panicked at src/x.rs:9:5: no such thing"; logger -t desktop "browser: restored 2 tabs after a crash"; sleep 1',
    'diagreport --crash-scan',
    'diagreport --crash-scan; echo SECOND-DONE; sigtest --crash; diagreport --crash-scan; echo THIRD-DONE; cat /tmp/foxlabs-crashes-0',
    'C=$(ls /root/Diagnostics/rustica-diag-crash-*.tar.gz | head -1); tar -tzf $C; mkdir -p /tmp/c; tar -xzf $C -C /tmp/c; cat /tmp/c/*/manifest.json; ls -d /root/Diagnostics/rustica-diag-crash-* | grep -vc tar.gz',
    'mkdir -p /root/.config/foxlabs; echo send_crashes=yes > /root/.config/foxlabs/settings; logger -t otherprog "thread main panicked at src/y.rs:3:1: oops"; diagreport --crash-scan',
    'useradd -m -G sudo alicetest; echo alicetest:' + PW + ' | chpasswd; sudo -u alicetest diagreport network --out /tmp/l1 2>&1 | tail -2; ls /tmp/l1/*/logs',
    'echo ' + PW + ' | sudo -u alicetest sudo -S /bin/usermod -a -G adm alicetest; sudo -u alicetest id -Gn; sudo -u alicetest diagreport network --out /tmp/l2 2>&1 | tail -1; ls /tmp/l2/*/logs',
    'D=$(diagreport display 2>/dev/null); head -5 $D/hardware/gpu.txt',
])
lines = [l for l in o[1].splitlines() if l.startswith('crash\t')]
progs = {(l.split('\t')[2], l.split('\t')[3]) for l in lines}
check(len(lines) == 3 and ('sigtest', 'page fault') in progs and ('testprog', 'panic') in progs and ('browser', 'ended unexpectedly (found at its next start)') in progs,
      'crash-scan: one report each for the fault, the panic, the browser after a crash', o[1])
check(re.search(r'crash\t', o[2].split('SECOND-DONE')[0].split('crash-scan')[-1]) is None and re.search(r'crash\t', o[2].split('SECOND-DONE')[1].split('THIRD-DONE')[0].split('crash-scan')[-1]) is None
      and re.search(r'(?m)^2\tsigtest\|', o[2]) is not None, 'scanned again: nothing new; the same fault again counted (2), not reported again', o[2])
check('crash.txt' in o[3] and '"crash": {"program": ' in o[3], 'a crash report: crash.txt, the crash in its manifest', o[3])
check(re.search(r'(?m)^0\s*$', o[3]) is not None, 'packed: no folder left beside it', o[3])
m = re.search(r'crash\t\S+\totherprog\tpanic\tsent (\d{8}-[0-9a-f]{16})', o[4])
check(m is not None, 'with "Send crash reports without asking" on, a new crash is sent at once', o[4])
rid = m.group(1) if m else 'x'
rec = {}
try:
    rec = json.load(open(W + '/inbox/' + rid + '.json'))
except Exception:
    pass
check((rec.get('crash') or {}).get('program') == 'otherprog' and (rec.get('crash') or {}).get('kind') == 'panic', "the inbox's record names the crash", json.dumps(rec))
r = subprocess.run(['bash', 'scripts/diag-inbox.sh', W + '/inbox'], capture_output=True, text=True)
check('1 x otherprog: panic' in r.stdout, 'scripts/diag-inbox.sh groups it', r.stdout + r.stderr)
check('system.txt' not in o[5] and 'kernel.txt' in o[5], 'a user not in adm: no system log', o[5])
check(re.search(r'\badm\b', o[6]) is not None and 'system.txt' in o[6], 'added to adm (as FoxLabs does): from a new login, the system log with no password', o[6])
check(re.search(r'(?i)gpu|display', o[7].split('gpu.txt')[-1]) is not None and 'No such file' not in o[7], 'diagreport display has the GPU report', o[7])

if fails:
    print('run-lb7-test: %d checks failed' % fails)
    sys.exit(1)
PY
r=$?
[ $r = 0 ] && echo "run-lb7-test: all checks passed" || echo "run-lb7-test: some checks failed"
exit $r

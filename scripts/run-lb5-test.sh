#!/bin/bash
# LB5's test (AI8-lite, 2026-12-10, docs/LAB.md "Sending a report",
# docs/TESTS.md): sending a reviewed report. rustux.com's inbox
# (web/diag/*.php) runs on the host under `php -S`, reached by the guest
# at 10.0.2.2 (QEMU's user network); /etc/foxlabs/upload.conf points there.
#   - `diagreport --send` says what goes where and asks: "n" sends nothing
#   - `--send --yes`: a receipt and a delete link; the host's inbox has the
#     very file (same SHA-256) and its record has no address; sent.tsv
#     (0600) and `diagreport --sent` list it
#   - the inbox refuses what is not a report (a plain .tar.gz)
#   - the delete link with a wrong token deletes nothing; with the right
#     one the report is gone from the inbox
# Exit status 0 if all is well.
#
#   scripts/run-lb5-test.sh [KERNEL.efi]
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



import glob, hashlib
PP = os.environ['PP']
URL = 'http://10.0.2.2:%s/diag/upload.php' % PP
o = boot('', [], [
    'echo url=' + URL + ' > /etc/foxlabs/upload.conf; P=$(diagreport usb --pack 2>/dev/null | tail -1); echo P=$P; sha256sum $P',
    'echo n | diagreport --send $P; echo SENT-$(ls /root/Diagnostics | grep -c sent.tsv)',
    'diagreport --send $P --yes',
    'ls -l /root/Diagnostics/sent.tsv; diagreport --sent',
    lambda: {f: open(W + '/inbox/' + f, 'rb').read() for f in os.listdir(W + '/inbox') if not f.startswith('.')},
    'mkdir -p /tmp/x/notareport; echo hi > /tmp/x/notareport/a; tar -czf /tmp/x/n.tar.gz -C /tmp/x notareport; diagreport --send /tmp/x/n.tar.gz --yes',
    'L=$(tail -1 /root/Diagnostics/sent.tsv | cut -f4); I=$(echo $L | cut -d= -f2 | cut -d"&" -f1); T=$(echo $L | cut -d= -f3); '
    + 'curl -s -H "Accept: application/json" -d "id=$I&token=0$T" http://10.0.2.2:' + PP + '/diag/delete.php; echo; '
    + 'curl -s -H "Accept: application/json" -d "id=$I&token=$T" http://10.0.2.2:' + PP + '/diag/delete.php; echo',
])
m = re.search(r'P=(/root/Diagnostics/rustica-diag-[\d-]+\.tar\.gz)', o[0])
sha = re.search(r'\n([0-9a-f]{64})\s', o[0])
check(m is not None and sha is not None, 'a packed report', o[0])
check('To:      ' + URL in o[1] and 'Send it? [y/N]' in o[1] and 'Not sent.' in o[1] and 'SENT-0' in o[1],
      '--send says what goes where and asks; "n" sends nothing', o[1])
r = re.search(r'Sent\. Receipt: (\d{8}-[0-9a-f]{16})', o[2])
check(r is not None and re.search(r'delete\.php\?id=\S+&token=[0-9a-f]{32}', o[2]) is not None, '--send --yes: a receipt and a delete link', o[2])
rid = r.group(1) if r else 'x'
inbox = W + '/inbox/'
snap = o[4]
o = o[:4] + o[5:]
got = snap.get(rid + '.tar.gz', b'')
check(sha is not None and hashlib.sha256(got).hexdigest() == sha.group(1), 'the inbox has the very file (the same SHA-256)', o[0])
meta = snap.get(rid + '.json', b'').decode()
check('"topic": "usb"' in meta and '10.0.2' not in meta and 'REMOTE' not in meta and 'token_sha256' in meta and re.search(r'"token": ', meta) is None,
      'its record: the topic, no address, the token only hashed', meta)
check(re.search(r'-rw-------.*sent\.tsv', o[3]) is not None and rid in o[3] and 'delete: http' in o[3], 'sent.tsv (0600) and --sent list it', o[3])
check('not sent: rustux.com said: not a Rustica diagnostic report' in o[4], 'the inbox refuses a .tar.gz that is not a report', o[4])
check('no such report' in o[5] and '"deleted":"' + rid + '"' in o[5], 'the delete link: a wrong token deletes nothing, the right one deletes', o[5])
check(not os.path.exists(inbox + rid + '.tar.gz') and not os.path.exists(inbox + rid + '.json'), 'the report is gone from the inbox', str(os.listdir(inbox)))

if fails:
    print('run-lb5-test: %d checks failed' % fails)
    sys.exit(1)
PY
r=$?
[ $r = 0 ] && echo "run-lb5-test: all checks passed" || echo "run-lb5-test: some checks failed"
exit $r

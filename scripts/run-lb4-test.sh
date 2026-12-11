#!/bin/bash
# LB4's test (AI2, 2026-12-10, docs/LAB.md, docs/TESTS.md): diagnostic
# reports by topic and their redaction. One console boot in QEMU (root's
# shell; the network as QEMU's user mode gives it):
#   - a host name, a user, an e-mail address and a public IP planted (the
#     last two in the system log with logger -t netd, a unit the topic reads); `diagreport network`: none
#     of them, nor the NIC's whole MAC, in any file; their placeholders
#     (host1, user1, mac1 with the maker's half, public-ip1, email1)
#     instead, the same in every file; private addresses kept
#   - manifest.json parses: topic, files, the kinds replaced with counts,
#     no values
#   - the private map in ~/.cache/foxlabs, mode 0600, with the values
#   - `diagreport usb --pack`: a .tar.gz that lists the report's files
#   - as a user without the password: no system log, and it says it needs
#     the administrator; with the password (--admin-stdin): the log is in it
#   - LB6: a warning logged 7 times kept 3 times and the rest counted;
#     usb@1-4.2 (a USB place) not taken for an e-mail; 1.1.1.1 kept; the
#     browser topic has the browser's lines only; the boots are listed
#     with the password
# Exit status 0 if all is well.
#
#   scripts/run-lb4-test.sh [KERNEL.efi]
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


PW = 'labpw1234'
D = '/root/Diagnostics'
o = boot('', [], [
    'useradd -m -G sudo alicetest; echo alicetest:' + PW + ' | chpasswd; echo labtest-host > /etc/hostname',
    'logger -t netd "mail alice.b@example.org from 203.0.113.77 on labtest-host"; ip addr | grep ether',
    'R=$(diagreport network --describe "labtest-host lost its network, alicetest says" 2>/dev/null); echo R=$R',
    'cat $R/*.txt $R/*/* | grep -c -e labtest-host -e alicetest -e 52:54:00:12:34:56 -e 203.0.113.77 -e alice.b@',
    'for p in host1 user1 52:54:00:mac1 public-ip1 email1 10.0.2.15; do echo $p $(cat $R/*.txt $R/*/* | grep -c $p); done',
    'cat $R/description.txt; grep -h email1 $R/logs/system.txt',
    'cat $R/manifest.json',
    'ls -l /root/.cache/foxlabs; cat /root/.cache/foxlabs/*.redactions',
    'P=$(diagreport usb --pack 2>/dev/null | tail -1); echo P=$P; tar -tzf $P',
    'sudo -u alicetest diagreport audio --out /tmp/lb4a; ls /tmp/lb4a/*/logs',
    'echo ' + PW + ' | sudo -u alicetest diagreport audio --admin-stdin --out /tmp/lb4b; ls /tmp/lb4b/*/logs',
    # LB6: a USB place is not an e-mail; public DNS servers stay; the same warning many times, counted
    'for i in 1 2 3 4 5 6 7; do logger -t netd "warning at x.js:71$i:15: unreachable code"; done; logger -t netd "seen usb@1-4.2 and dns 1.1.1.1"; '
    + 'N=$(diagreport network 2>/dev/null); grep -c "unreachable code" $N/logs/system.txt; grep "more  " $N/logs/system.txt; grep -h "usb@1-4.2" $N/logs/system.txt; grep -c "1.1.1.1" $N/tests/network.txt',
    # LB6: the browser topic: the browser's lines only, its package
    'logger -t desktop "browser: media: seek to 146.11: held 0.0-23.4"; logger -t desktop "compositor: focus Terminal"; '
    + 'B=$(diagreport browser 2>/dev/null); echo B=$B; cat $B/logs/system.txt; ls $B/services',
    # LB6: the boots, with the password
    'echo ' + PW + ' | sudo -u alicetest diagreport boot --admin-stdin --out /tmp/lb4c > /dev/null 2>&1; cat /tmp/lb4c/*/services/boots.txt',
])
check('52:54:00:12:34:56' in o[1], 'the NIC\'s MAC is on this machine (to be replaced)', o[1])
m = re.search(r'R=(/root/Diagnostics/rustica-diag-\d{8}-\d{4}-\d+)', o[2])
check(m is not None, 'diagreport network: a report folder', o[2])
check(re.search(r'(?m)^0\r?$', o[3]) is not None, 'none of the planted values (host, user, MAC, public IP, e-mail) is in it', o[3])
for p in ('host1', 'user1', '52:54:00:mac1', 'public-ip1', 'email1', '10.0.2.15'):
    mm = re.search(r'(?m)^' + re.escape(p) + r' (\d+)', o[4])
    check(mm is not None and int(mm.group(1)) > 0, 'kept or put in its place: ' + p, o[4])
check('host1 lost its network, user1 says' in o[5] and re.search(r'mail email1 from public-ip1 on host1', o[5]) is not None,
      'the same placeholders in the description and the system log', o[5])
j = None
try:
    t = o[6].replace('\r', '')
    j = json.loads(t[t.index('{'):t.rindex('}') + 1])
except Exception as e:
    print('    json: %s' % e)
check(j is not None and j.get('topic') == 'network' and any(f['path'] == 'logs/system.txt' for f in j.get('files', [])),
      'manifest.json parses: the topic and the files', o[6])
red = (j or {}).get('redacted') or {}
check(all(red.get(k, 0) > 0 for k in ('host', 'user', 'mac', 'public-ip', 'email')) and 'labtest-host' not in o[6],
      'the manifest counts each kind replaced, without the values (%s)' % red, o[6])
check(re.search(r'-rw-------.*rustica-diag-.*\.redactions', o[7]) is not None and re.search(r'host1\s+labtest-host', o[7]) is not None
      and re.search(r'mac1\s+52:54:00:12:34:56', o[7]) is not None, 'the private map: 0600, the values for the placeholders', o[7])
check(re.search(r'P=/root/Diagnostics/rustica-diag-.*\.tar\.gz', o[8]) is not None and re.search(r'rustica-diag-[\d-]+/manifest\.json', o[8]) is not None
      and 'hardware/lsusb.json' in o[8], 'diagreport usb --pack: a .tar.gz with the report', o[8])
check('needs the administrator' in o[9] and 'system.txt' not in o[9] and 'kernel.txt' in o[9],
      'a user without the password: no system log, and it says why', o[9])
check('system.txt' in o[10] and 'not in it' not in o[10], 'with the password (--admin-stdin): the system log is in it', o[10])
check(re.search(r'(?m)^3\s*$', o[11]) is not None and re.search(r'4 more .*unreachable code', o[11]) is not None,
      'a warning logged 7 times: the first 3 kept, the other 4 counted', o[11])
check('seen usb@1-4.2 and dns 1.1.1.1' in o[11] and re.search(r'(?m)^[1-9]\d*\s*$', o[11].split('dns 1.1.1.1')[-1]) is not None,
      'usb@1-4.2 is not taken for an e-mail; 1.1.1.1 (a public DNS server) stays', o[11])
b12 = o[12].split('B=/')[-1]
check('browser: media: seek to 146.11' in b12 and 'compositor: focus' not in b12 and 'browser-package.txt' in o[12] and 'browser-threads.txt' in o[12],
      "the browser topic: the browser's lines only, its package and threads", o[12])
check('Permission denied' not in o[13] and re.search(r'(?i)boot', o[13]) is not None, "the boots listed with the administrator's password", o[13])

if fails:
    print('run-lb4-test: %d checks failed' % fails)
    sys.exit(1)
PY
r=$?
[ $r = 0 ] && echo "run-lb4-test: all checks passed" || echo "run-lb4-test: some checks failed"
exit $r

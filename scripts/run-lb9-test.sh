#!/bin/bash
# LB9's test (AI3, 2026-12-11, docs/LAB.md "AI3: labd", docs/TESTS.md):
# labd, FoxLabs' AI service, against a stand-in for the provider
# (scripts/lab-standin.py on the host, reached by the guest at 10.0.2.2;
# /etc/lab.conf points labd there), so no key and no cost.
#   - init makes the system user lab (in adm) and /var/lib/lab (0700)
#   - a wrong key is refused (nothing kept); a good one is kept 0600, lab's
#   - with nothing allowed, no tools are offered and a tool asked for anyway
#     is refused; allowed kinds work; read_source stays in the bundle
#   - the model's thinking block goes back as it came; caching is asked for
#   - the log's private values are replaced before they leave
#   - a report is read only when reports are allowed and it is attached
#   - another user can read neither the key nor use the assistant
#   - the key is in no log, no file of root's or /tmp, no reply
#   - the budget stops a request before it is sent; off means off; forget
# Exit status 0 if all is well.
#
#   scripts/run-lb9-test.sh [KERNEL.efi]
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
trap 'kill $SI 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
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
        print('    saw: ' + str(saw)[-900:].replace('\n', '\n    '))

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




PP = os.environ['PP']
REQ = W + '/req'
def reqs():
    out = []
    for f in sorted(os.listdir(REQ)) if os.path.isdir(REQ) else []:
        out.append(json.load(open(REQ + '/' + f)))
    return out
GOOD = 'sk-ant-test-good-key-0123456789'
marks = {}
def mark(name):
    def f():
        marks[name] = len(reqs())
        return ''
    return f

o = boot('', [], [
    'echo api=http://10.0.2.2:' + PP + ' > /etc/lab.conf; grep lab /etc/passwd /etc/group; ls -ld /var/lib/lab; lab status',
    'echo sk-ant-wrong-key-000000000000 | lab key; ls /var/lib/lab | grep -c key',
    'echo ' + GOOD + ' | lab key; ls -l /var/lib/lab; lab status',
    mark('a'),
    'lab ask "CALL hw_inventory"',
    mark('b'),
    'lab allow hardware drivers source; lab ask --sent /tmp/sent "CALL hw_inventory CALL read_source path=../../etc/shadow CALL read_source path=drivers/hda.c from_line=1 to_line=5 CALL logs"',
    mark('c'),
    'logger -t labtest "mail alice@example.com from 203.0.113.9"; lab allow logs; lab ask "CALL logs unit=labtest"',
    'P=$(diagreport usb --pack 2>/dev/null | tail -1); N=$(basename $P .tar.gz); echo N=$N; lab ask -r $P "CALL read_report report=$N"',
    'lab allow reports; lab ask -r $P "CALL read_report report=$N CALL read_report report=rustica-diag-other"',
    'useradd -m alicet; sudo -u alicet cat /var/lib/lab/key; sudo -u alicet lab ask hello; sudo -u alicet lab status; sudo -u alicet lab forget',
    'echo HTTPWARN=$(logs | grep -c "is plain http://"); echo LOGKEY=$(logs | grep -c test-good-key); echo FILEKEY=$(grep -rl test-good-key /root /tmp /home 2>/dev/null | grep -v shell_history | wc -l); ls /tmp/sent; lab usage',
    mark('d'),
    'lab budget month 0.01; lab ask "hello again"',
    mark('e'),
    'lab budget month 5; lab off; lab ask hi; lab on; lab ask "one more"',
    'lab forget; ls /var/lib/lab; lab ask hi; lab status',
])
for i, x in enumerate(o):
    open('%s/out%02d.txt' % (W, i), 'w').write(x)
o = [x for x in o if x != '']
R = reqs()
check('lab:x:900:900' in o[0] and re.search(r'adm:x:4:\S*lab', o[0]) and 'drwx------' in o[0] and 'lab' in o[0].split('drwx------')[1][:30] and 'key:       none' in o[0],
      'init made the system user lab (in adm) and /var/lib/lab (0700, lab\'s); no key', o[0])
check('did not accept the key' in o[1] and re.search(r'\n0\r?(\n|$)', o[1]) is not None, 'a wrong key is refused and not kept', o[1])
check('The key works' in o[2] and re.search(r'-rw------- +1 lab +lab .* key', o[2]) is not None and 'assistant: on' in o[2] and GOOD not in o[2].split('\n', 1)[-1],
      'a good key is kept (0600, lab\'s) and the assistant is on', o[2])
ra = R[marks['a']:marks['b']]
check(len(ra) == 2 and 'tools' not in ra[0]['body'] and 'is_error=True' in o[3] and 'not allowed' in o[3] and 'refused' in o[3],
      'nothing allowed: no tools offered, a tool asked for anyway is refused', o[3] + str([r['body'].get('tools') for r in ra]))
rb = R[marks['b']:marks['c']]
names = [t.get('name') for t in rb[0]['body'].get('tools', [])] if rb else []
check('hw_inventory' in names and 'read_source' in names and 'logs' not in names and 'read_report' not in names,
      'allowed kinds\' tools offered, the others not', names)
res = o[4]
# (hwinfo's text: since 2026-12-22 the firmware's names come before the devices)
check(re.search(r'toolu_\d+_0 is_error=False\] .*(e1000e|virtio|Intel|Firmware +\S)', res) is not None, 'hw_inventory runs', res)
check(re.search(r'toolu_\d+_1 is_error=True\] .*only files of the source bundle', res) is not None, 'read_source cannot leave the bundle (../../etc/shadow)', res)
check(re.search(r'toolu_\d+_2 is_error=False\] .*Copyright 2026 The Rustux Authors', res) is not None, 'read_source reads drivers/hda.c', res)
check(re.search(r'toolu_\d+_3 is_error=True\] not allowed', res) is not None, 'logs, not allowed, refused', res)
if len(rb) == 2:
    am = rb[1]['body']['messages'][-2]
    t0 = am['content'][0] if am.get('content') else {}
    check(am['role'] == 'assistant' and t0.get('type') == 'thinking' and t0.get('thinking') == 'Looking first.' and t0.get('signature', '').startswith('sig-'),
          'the thinking block goes back as it came', am)
    b = rb[1]['body']
    check(b['system'][0].get('cache_control') == {'type': 'ephemeral'} and b['messages'][-1]['content'][-1].get('cache_control') == {'type': 'ephemeral'},
          'prompt caching asked for (the system text, the conversation so far)', b['system'][0].keys())
    h = rb[1]['headers']
    check(h.get('x-api-key') == GOOD and h.get('anthropic-version') == '2023-06-01', 'the key and the API version in the headers', h)
else:
    check(False, 'two requests for the tool round', len(rb))
check('email1' in o[5] and 'public-ip1' in o[5] and 'alice@example.com' not in o[5].split('RESULTS')[-1] and '203.0.113.9' not in o[5].split('RESULTS')[-1],
      'the log\'s private values are replaced before they leave', o[5])
check('reports are not allowed' in o[6], 'a report is refused while reports are not allowed', o[6])
check(re.search(r'toolu_\d+_0 is_error=False\] .*manifest\.json', o[7]) is not None and re.search(r'toolu_\d+_1 is_error=True\] no report rustica-diag-other is attached', o[7]) is not None,
      'an attached report is read; one not attached is not', o[7])
check('Permission denied' in o[8] and 'only they can ask it' in o[8] and 'only they may use it' in o[8] and 'only the assistant\'s owner or an administrator' in o[8] and GOOD not in o[8],
      'another user can neither read the key nor use or forget the assistant', o[8])
check('LOGKEY=0' in o[9] and 'FILEKEY=0' in o[9] and '01-request.json' in o[9] and re.search(r'\$0\.0[1-9]\d* of \$5\.00', o[9]) is not None,
      'the key is in no log or file; what was sent kept; the costs counted', o[9])
check('HTTPWARN=1' in o[9], "labd's log warns once that api= is plain http:// (0.3.0)", o[9])
check('[budget] the month budget is reached' in o[10] and 'stop: budget' in o[10] and marks['e'] == marks['d'], 'the budget stops a request before it is sent', o[10])
check('the assistant is turned off' in o[11] and 'ECHO: one more' in o[11], 'off means off; on again works', o[11])
check('The key is forgotten' in o[12] and 'not set up' in o[12] and 'key:       none' in o[12],
      'forget: the key is gone and the assistant with it', o[12])
check(all(r['headers'].get('x-api-key') in (GOOD, 'sk-ant-wrong-key-000000000000') for r in R) and not any(GOOD in json.dumps(r['body']) for r in R),
      'the key only ever in the header, never in a request\'s body', len(R))

if fails:
    print('run-lb9-test: %d checks failed' % fails)
    sys.exit(1)
PY
r=$?
[ $r = 0 ] && echo "run-lb9-test: all checks passed" || echo "run-lb9-test: some checks failed"
exit $r

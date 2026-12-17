#!/bin/bash
# LB10's test (AI5, 2026-12-16, docs/LAB.md "AI5", docs/TESTS.md): the
# driver workspace, in QEMU with the edu device, labd against the
# provider's stand-in (scripts/lab-standin.py):
#   - edu-rs (on rustica-driver) bound in place of edu passes its checks
#     through /svc/edu; devctl restore brings the C driver back
#   - the shipped test profiles pass `lab profile check`; one running a
#     command outside the test commands does not
#   - a project from hda: base/ read only, src/ a copy, the audio profile;
#     one from the pci-rust template named after the project
#   - Development mode needs the "project" consent; the model's edit_file
#     is shown as a diff, accepted, made and recorded; writes outside src/,
#     tests/, docs/ and paths out of the project (.., a link) are refused;
#     a rejected change is recorded and not made; undo restores the base
#   - the request carries the development text and project.toml
#
#   scripts/run-lb10-test.sh [KERNEL.efi]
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





import base64
PP = os.environ['PP']
REQ = W + '/req'
def reqs():
    return [json.load(open(REQ + '/' + f)) for f in sorted(os.listdir(REQ))] if os.path.isdir(REQ) else []
GOOD = 'sk-ant-test-good-key-0123456789'
def b64(d):
    return base64.b64encode(json.dumps(d).encode()).decode()
OLD = '// jacks are looked at twice a second.'
NEW = '// jacks are looked at twice a second (and on an unsolicited response).'
P = '/root/Lab/projects/alc298-hp'
o = boot('', ['-device', 'edu,dma_mask=0xffffffff'], [
    'A=$(devctl status | grep " edu " | cut -d" " -f1); devctl bind $A /bin/edu-rs; sleep 3; edutest; devctl status $A | tail -4; devctl restore $A; sleep 3; edutest | tail -1',
    'for f in /usr/share/lab/profiles/*.toml; do lab profile check $f; done; printf "class = \\"basic\\"\\ntime_limit = \\"5m\\"\\n[[step]]\\nid = \\"x\\"\\nname = \\"x\\"\\nkind = \\"command\\"\\nrun = \\"rm -rf /\\"\\n" > /tmp/bad.toml; lab profile check /tmp/bad.toml; echo EXIT=$?',
    'lab project new alc298-hp --base hda --device 00:1b.0 --goal "headphone switching on the ALC298"; ls ' + P + '; ls -l ' + P + '/base; echo SRC:; ls -l ' + P + '/src; lab profile check ' + P + '/tests/profile.toml; lab project new t1 --template pci-rust; grep name /root/Lab/projects/t1/src/Cargo.toml; ls /root/Lab/projects/t1/src/src; lab project new t1 --base hda',
    'echo api=http://10.0.2.2:' + PP + ' > /etc/lab.conf; echo ' + GOOD + ' | lab key; lab allow hardware drivers source; lab ask --project alc298-hp --accept "CALL list_files"',
    'lab allow project; ln -s /etc ' + P + '/src/etc; lab ask --project alc298-hp --accept "CALL edit_file b64=' + b64({'path': 'src/hda.c', 'old_text': OLD, 'new_text': NEW, 'reason': 'note the unsolicited response'}) +
      ' CALL write_file b64=' + b64({'path': '../../evil', 'content': 'x', 'reason': 'out'}) +
      ' CALL write_file b64=' + b64({'path': 'base/hda.c', 'content': 'x', 'reason': 'base'}) +
      ' CALL write_file b64=' + b64({'path': 'project.toml', 'content': 'x', 'reason': 'toml'}) +
      ' CALL read_file b64=' + b64({'path': 'src/etc/passwd'}) +
      ' CALL diff_base"',
    'lab project history alc298-hp; lab project diff alc298-hp | grep "jacks are looked"; ls /root/Lab/evil /root/evil 2>&1 | grep -c "No such"',
    'lab ask --project alc298-hp --reject "CALL write_file b64=' + b64({'path': 'docs/notes.md', 'content': 'notes\n', 'reason': 'a notes file'}) + '"; ls ' + P + '/docs; lab project history alc298-hp | tail -1',
    'lab project undo alc298-hp; lab project diff alc298-hp; lab project history alc298-hp | tail -1',
])
for i, x in enumerate(o):
    open('%s/out%02d.txt' % (W, i), 'w').write(x)
R = reqs()
check('edu-rs: 7 passed, 0 failed' in o[0] and 'edu-rs' in o[0] and 'ready (Rust, rustica-driver)' in o[0] and 'edu: 10 passed, 0 failed' in o[0],
      'edu-rs (rustica-driver) passes its checks; devctl restore brings edu back', o[0])
check(o[1].count(': good (') == 5 and 'rm is not one of the test commands' in o[1] and 'EXIT=1' in o[1], 'the shipped profiles are good; a command outside the list is refused', o[1])
check('project alc298-hp made' in o[2] and all(d in o[2] for d in ('base', 'src', 'tests', 'docs', 'history', 'project.toml')) and re.search(r'-r--r--r-- .* hda\.c', o[2]) and 'good (audio' in o[2],
      'a project from hda: base/ read only, the audio profile', o[2])
check(re.search(r'SRC:[\s\S]*-rw-r--r-- .* hda\.c', o[2]) is not None, 'src/ is the person\'s to change: writable (LB13b)', o[2])
check('name = "t1"' in o[2] and 'main.rs' in o[2] and 'already a project t1' in o[2], 'a project from the pci-rust template; names are not reused', o[2])
check('project\'s files are not allowed' in o[3], 'Development mode needs the "project" consent', o[3])
res = o[4].split('RESULTS')[-1]
check(re.search(r'toolu_\d+_0 is_error=False\] accepted by the user and made \(change 1\): src/hda\.c', res) is not None and '[change] edit_file src/hda.c' in o[4] and '+' + NEW in o[4],
      'edit_file: the diff shown, accepted, made', o[4])
check(re.search(r'toolu_\d+_1 is_error=True\] \.\./\.\./evil: a path inside the project', res) is not None, 'a path out of the project (..) is refused', res)
check(re.search(r'toolu_\d+_2 is_error=True\] base/hda\.c: changes go only in src/, tests/ or docs/', res) is not None and re.search(r'toolu_\d+_3 is_error=True\] project\.toml: changes go only', res) is not None,
      'base/ and project.toml cannot be written', res)
check(re.search(r'toolu_\d+_4 is_error=True\] src/etc/passwd: a link; not followed', res) is not None, 'a link out of the project is not followed', res)
check(re.search(r'toolu_\d+_5 is_error=False\] --- base/hda\.c', res) is not None, 'diff_base shows the change against the base', res)
check(re.search(r'1 +accepted +edit_file +src/hda\.c +note the unsolicited response', o[5]) is not None and '+' + NEW in o[5] and '-' + OLD in o[5] and o[5].strip().endswith('2'),
      'the history records it; diff_base and patches/ show it; nothing written outside', o[5])
check('rejected by the user (change 2)' in o[6] and 'notes.md' not in o[6].split('[done]')[-1].split('rejected  write_file')[0] and re.search(r'2 +rejected +write_file +docs/notes\.md', o[6]) is not None,
      'a rejected change is recorded and not made', o[6])
check('change 1 undone (src/hda.c)' in o[7] and 'no changes yet' in o[7] and re.search(r'3 +undone +undo', o[7]) is not None, 'undo restores the file; recorded', o[7])
dev = [r for r in R if any(t.get('name') == 'edit_file' for t in r['body'].get('tools', []))]
check(len(dev) >= 2 and any('Development mode' in b.get('text', '') and 'headphone switching on the ALC298' in b.get('text', '') for b in dev[0]['body']['system']),
      'the request carries the development text and project.toml', [b.get('text', '')[:80] for b in dev[0]['body']['system']] if dev else R[-1]['body'].get('tools'))

if fails:
    print('run-lb10-test: %d checks failed' % fails)
    sys.exit(1)
PY
r=$?
[ $r = 0 ] && echo "run-lb10-test: all checks passed" || echo "run-lb10-test: some checks failed"
exit $r

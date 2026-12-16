#!/bin/bash
# LB10's FoxLabs test (AI5, 2026-12-16, docs/LAB.md "AI5", docs/TESTS.md):
# the Projects tab and Development mode, on the desktop with a USB tablet,
# labd pointed at the provider's stand-in (scripts/lab-standin.py):
#   - a project made with the New project form, from the hda driver
#   - "Work on it with the assistant": the Assistant in Development mode
#   - the model's edit_file shown as a diff; "Make this change" makes it
#   - its write_file refused with "Don't" and a note: not made, the note
#     goes back to the model
#   - the Projects tab shows the history and the changes; undo
# LB10_SHOTS=DIR keeps screenshots; LB10_CALIBRATE=N stops at stage N.
#
#   scripts/run-lb10-gui-test.sh [KERNEL.efi]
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
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
echo desktop nowelcome > "$W/cmdline.txt"
mcopy -i "$W/boot.img" "$W/cmdline.txt" ::/EFI/BOOT/cmdline.txt
PP=$(python3 -c 'import socket; s=socket.socket(); s.bind(("",0)); print(s.getsockname()[1])')
python3 scripts/lab-standin.py $PP "$W/req" >"$W/standin.log" 2>&1 &
PHP=$!
export PP
trap 'kill $Q $PHP 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
boot() { # name, extra QEMU arguments
    rm -f "$W/mon" "$W/qmp" "$W/console.log"
    qemu-system-x86_64 -machine q35 -m "${MEM:-1G}" -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw \
        -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
        -qmp unix:"$W/qmp",server,nowait "${@:2}" >/dev/null 2>&1 &
    Q=$!
    python3 - "$W" "$1" <<'PY'
import json, math, os, re, socket, sys, time
W_DIR = sys.argv[1]
LOG, MON = W_DIR + '/console.log', W_DIR + '/mon'
fails = 0

def check(ok, what, saw=''):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what)
    if not ok:
        fails += 1
        if saw:
            print('    saw: ' + saw[-700:].replace('\n', '\n    '))

def connect(path):
    for _ in range(100):
        try:
            c = socket.socket(socket.AF_UNIX)
            c.connect(path)
            return c
        except OSError:
            time.sleep(0.1)
    raise SystemExit('no QEMU socket ' + path)

def mon(cmd):
    c = connect(MON)
    c.sendall((cmd + '\n').encode())
    time.sleep(0.15)
    c.close()

qmp = connect(W_DIR + '/qmp').makefile('rw')
qmp.readline()
qmp.write(json.dumps({'execute': 'qmp_capabilities'}) + '\n')
qmp.flush()
qmp.readline()

def qmp_events(events):
    qmp.write(json.dumps({'execute': 'input-send-event', 'arguments': {'events': events}}) + '\n')
    qmp.flush()
    qmp.readline()
    time.sleep(0.15)

SW, SH = 1280, 800

def to(x, y):
    # The compositor maps 0..32767 onto 0..SW-1: the smallest value that lands on x
    qmp_events([{'type': 'abs', 'data': {'axis': 'x', 'value': math.ceil(x * 32767 / (SW - 1))}},
                {'type': 'abs', 'data': {'axis': 'y', 'value': math.ceil(y * 32767 / (SH - 1))}}])

def button(down):
    qmp_events([{'type': 'btn', 'data': {'down': down, 'button': 'left'}}])

def click(x, y, hold=0.0):
    to(x, y)
    button(True)
    time.sleep(hold)
    button(False)
    time.sleep(0.3)

def drag(x0, y0, x1, y1):
    to(x0, y0)
    button(True)
    for i in range(1, 5):
        to(x0 + (x1 - x0) * i // 4, y0 + (y1 - y0) * i // 4)
    button(False)
    time.sleep(0.5)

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
        time.sleep(0.2)
    return None

NAMES = {'+': 'shift-equal', '*': 'shift-8', '=': 'equal', '>': 'shift-dot', '<': 'shift-comma', '_': 'shift-minus', ' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', "'": 'apostrophe',
         '|': 'shift-backslash', '&': 'shift-7', '$': 'shift-4', '(': 'shift-9', ')': 'shift-0', ',': 'comma',
         '"': 'shift-apostrophe', '@': 'shift-2', ':': 'shift-semicolon', '>': 'shift-dot', '*': 'shift-8',
         '+': 'shift-equal', '=': 'equal', '_': 'shift-minus'}

def type_(text):
    for ch in text:
        if ch.isupper():
            mon('sendkey shift-' + ch.lower())
        else:
            mon('sendkey ' + (ch if ch.isalnum() else NAMES[ch]))

shot = [0]
def screen():
    shot[0] += 1
    f = '%s/s%d.ppm' % (W_DIR, shot[0])
    mon('screendump ' + f)
    for _ in range(50):
        if os.path.exists(f) and os.path.getsize(f) > 0:
            break
        time.sleep(0.1)
    time.sleep(0.5)
    d = open(f, 'rb').read()
    head = d.split(b'\n', 3)
    w, h = map(int, head[1].split())
    data = head[3]
    return lambda x, y: int.from_bytes(data[3 * (y * w + x):3 * (y * w + x) + 3], 'big')

def near(c, want, tol=40):
    return all(abs(((c >> s) & 255) - ((want >> s) & 255)) <= tol for s in (0, 8, 16))

def key(k):
    mon('sendkey ' + k)

ACCENT, LOCKBOX, TOAST = 0x6E89F8, 0x16141E, 0x16141E  # the BlackFox theme (ACCENT: the fox, magenta to cyan, at its middle)

def wait_pixel(x, y, want, t, tol=8):
    end = time.time() + t
    while time.time() < end:
        if near(screen()(x, y), want, tol):
            return True
        time.sleep(1)
    return False

if not wait(r'rustux.*:.*/root.* > ', 120):
    print('no shell prompt')
    print(log()[-3000:])
    sys.exit(1)
check(wait_pixel(25, 787, ACCENT, 90), 'the desktop starts at boot')
time.sleep(3)

def console(cmd, t=3):
    """A command at the console (Ctrl+Alt+F1), then back to graphics; its output"""
    key('ctrl-alt-f1')
    time.sleep(1)
    n = len(log())
    type_(cmd + '\n')
    time.sleep(t)
    key('ctrl-alt-f7')
    time.sleep(1.5)
    return log()[n:]

def keys(*ks, pause=0.6):
    for k in ks:
        key(k)
        time.sleep(pause)


def rclick(x, y):
    to(x, y)
    qmp_events([{'type': 'btn', 'data': {'down': True, 'button': 'right'}}])
    qmp_events([{'type': 'btn', 'data': {'down': False, 'button': 'right'}}])
    time.sleep(0.8)

def ctrl_click(x, y):
    to(x, y)
    qmp_events([{'type': 'key', 'data': {'down': True, 'key': {'type': 'qcode', 'data': 'ctrl'}}}])
    time.sleep(0.2)
    button(True)
    button(False)
    time.sleep(0.2)
    qmp_events([{'type': 'key', 'data': {'down': False, 'key': {'type': 'qcode', 'data': 'ctrl'}}}])
    time.sleep(0.5)

def saw(pat, start, t=8):
    return wait(pat, t, start) is not None

def logged(text):
    """Whether the system log has a line with text (letters, digits,
    spaces and dots only)"""
    out = console("logs | grep -c '%s'" % text, 3)
    m = re.search(r'\n(\d+)\s*\n', out)
    return m is not None and int(m.group(1)) > 0

NAMES.update({'?': 'shift-slash', '%': 'shift-5', '\\': 'backslash', '#': 'shift-3', '[': 'bracket_left', ']': 'bracket_right'})
SHOTS = os.environ.get('LB10_SHOTS')
FTPLOG = W_DIR + '/ftp.log'
def ftplog():
    try:
        return open(FTPLOG, errors='replace').read()
    except OSError:
        return ''
def keep(name):
    if SHOTS:
        mon('screendump %s/%s.ppm' % (SHOTS, name))
        time.sleep(1)

def last(out, pat):
    m = re.findall(pat, out)
    return m[-1] if m else None

BEAKER = (70, 782)

def in_log(pattern, t):
    """A line of the system log matching pattern (grep -E) within t
    seconds: its text (the desktop's programs log there)"""
    end = time.time() + t
    while time.time() < end:
        out = console("logs | grep -E '%s' | tail -1" % pattern, 3)
        lines = [l for l in out.split('\n') if re.search(pattern, l) and 'grep' not in l]
        if lines:
            return lines[-1]
        time.sleep(4)
    return None
DANGER = 0xFF5555   # BlackFox's danger (Dracula's red)

def dot_present():
    px = screen()
    return any(near(px(x, y), DANGER, 60) for x in range(70, 90) for y in range(766, 784))



GOOD = 'sk-ant-test-good-key-0123456789'
PP = os.environ['PP']
REQ = W_DIR + '/req'
import base64
def b64(d):
    return base64.b64encode(json.dumps(d).encode()).decode()
STOP = int(os.environ.get('LB10_CALIBRATE', '99'))
def stage(k):
    if k >= STOP:
        print(log()[-3000:])
        sys.exit(0)
OLD = '// jacks are looked at twice a second.'
NEW = '// jacks are looked at twice a second (and on an unsolicited response).'

console('echo api=http://10.0.2.2:%s > /etc/lab.conf; echo %s | lab key; lab allow hardware drivers source project; foxlabs --tab projects &' % (PP, GOOD), 4)
time.sleep(4)
keep('projects')
stage(1)

# 1. The New project form
click(276, 142)
time.sleep(1.5)
keep('form')
stage(2)
n = len(log())
click(260, 308); type_('alc298-hp')
click(268, 386); type_('00:1b.0')
click(507, 466); type_('headphone switching on the ALC298')
click(128, 520)                 # Make the project
check(wait(r'foxlabs: project alc298-hp made in /root/Lab/projects/alc298-hp', 8, n) is not None, 'the New project form makes a project from hda')
time.sleep(1.5)
keep('made')
out = console('ls -l /root/Lab/projects/alc298-hp/base; grep goal /root/Lab/projects/alc298-hp/project.toml', 2)
check('hda.c' in out and 'headphone switching on the ALC298' in out, 'its base, its goal', out)
stage(3)

# 2. To the assistant: Development mode
n = len(log())
click(170, 492)                 # Work on it with the assistant
check(wait(r'foxlabs: assistant: development mode on alc298-hp', 5, n) is not None, 'Work on it with the assistant: the Assistant in Development mode')
time.sleep(2)
keep('dev')
stage(4)

# 3. A change proposed: the diff, accepted
n = len(log())
click(860, 600)                 # the question's field (its end)
key('ctrl-end')
type_(' CALL edit_file b64=' + b64({'path': 'src/hda.c', 'old_text': OLD, 'new_text': NEW, 'reason': 'note the unsolicited response'}))
click(907, 570)                 # Ask
time.sleep(6)
keep('review')
click(131, 653)                 # Make this change
check(wait(r'foxlabs: assistant: change to src/hda.c accepted', 5, n) is not None and wait(r'foxlabs: assistant: answered \(2 requests', 20, n) is not None,
      'the proposed change, shown as a diff, is accepted and the answer comes', log()[n:])
out = console('grep -c "unsolicited response" /root/Lab/projects/alc298-hp/src/hda.c; lab project history alc298-hp', 2)
check(re.search(r'1 +accepted +edit_file +src/hda\.c', out) is not None and re.search(r'\n1\s', out) is not None, 'made in src/, recorded in the history', out)
stage(6)

# 4. A change refused, with a note for the assistant
n = len(log())
click(460, 585)
key('ctrl-end')
type_(' CALL write_file b64=' + b64({'path': 'docs/notes.md', 'content': 'notes\n', 'reason': 'a notes file'}))
click(907, 570)
time.sleep(6)
click(770, 653)                 # the note
type_('keep notes in hardware.md')
click(498, 653)                 # Don't
check(wait(r'foxlabs: assistant: change to docs/notes.md rejected', 5, n) is not None and wait(r'foxlabs: assistant: answered', 20, n) is not None, 'Don\'t: refused', log()[n:])
last = json.load(open(REQ + '/' + sorted(os.listdir(REQ))[-1]))['body']['messages'][-1]
check('rejected by the user' in json.dumps(last) and 'keep notes in hardware.md' in json.dumps(last), 'the note goes back to the model', last)
out = console('ls /root/Lab/projects/alc298-hp/docs; lab project history alc298-hp | tail -1', 2)
check('notes.md' not in out.split('\n', 1)[-1].split('rejected')[0] and re.search(r'2 +rejected +write_file +docs/notes\.md', out) is not None, 'not made; recorded as refused', out)
time.sleep(1)
keep('refused')

# 5. The Projects tab: the history, the changes, undo
click(714, 91)
time.sleep(1.5)
keep('history')
click(378, 492)                 # Show the changes
time.sleep(1.5)
keep('changes')
n = len(log())
click(559, 492)                 # Undo the last change
check(wait(r'foxlabs: project alc298-hp: change 1 undone \(src/hda\.c\)', 5, n) is not None, 'Undo the last change', log()[n:])
out = console('lab project diff alc298-hp', 2)
check('no changes yet' in out, 'src/ is the base again', out)

if fails:
    print('run-lb10-gui-test: %d checks failed' % fails)
    print(log()[-5000:])
    sys.exit(1)
PY
    r=$?
    kill $Q 2>/dev/null; wait $Q 2>/dev/null
    return $r
}
boot desktop -device qemu-xhci,id=x -device usb-tablet,bus=x.0 ||
    { echo "run-lb10-gui-test: some checks failed"; exit 1; }
echo "run-lb10-gui-test: all checks passed"

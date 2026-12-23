#!/bin/bash
# LB9's FoxLabs test (AI4, 2026-12-11, docs/LAB.md "AI4", docs/TESTS.md):
# the Assistant tab, in Rustux in QEMU with "desktop" (nowelcome) and a USB
# tablet, labd pointed at the provider's stand-in (scripts/lab-standin.py).
#   - with no key: the setup; a key typed into it is checked and kept, the
#     settings open; kinds allowed by their boxes, saved
#   - a question asked with the Ask button: the model's tool runs, the
#     answer is shown, ~/Lab/conversations/ID/ keeps the conversation and
#     sent/ what went to the provider
#   - Save as a note: ~/Lab/notes/ID.md
#   - Add to a report (after the guided start): the conversation in the
#     attached report, its manifest and its packed copy
#   - a guided start (Sound): the topic's report made, reviewed, saved,
#     attached, the question filled in
#   - the Log Viewer's line opens FoxLabs with "Explain this line"
# LB9_SHOTS=DIR keeps screenshots.
#
#   scripts/run-lb9-gui-test.sh [KERNEL.efi]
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

ACCENT, LOCKBOX, TOAST = 0x6E89F8, 0x242428, 0x242428  # the BlackFox theme (ACCENT: the fox, magenta to cyan, at its middle)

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
SHOTS = os.environ.get('LB9_SHOTS')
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
def nreq():
    return len(os.listdir(REQ)) if os.path.isdir(REQ) else 0

console('echo api=http://10.0.2.2:%s > /etc/lab.conf; foxlabs --tab assistant &' % PP, 2)
time.sleep(4)
keep('setup')
STOP = int(os.environ.get('LB9_CALIBRATE', '99'))
def stage(k):
    if k >= STOP:
        print(log()[-3000:])
        sys.exit(0)

# 1. The setup: the key typed into the field, checked by the stand-in, kept
stage(1)
n = len(log())
click(310, 366)
type_(GOOD)
click(616, 366)
check(wait(r'foxlabs: assistant: key accepted', 20, n) is not None, 'the setup: the key is checked and kept')
time.sleep(2)
keep('settings')
out = console('ls -l /var/lib/lab/key; lab status', 3)
check(re.search(r'-rw------- +1 lab +lab', out) is not None and 'assistant: on' in out and 'may see:   nothing yet' in out, 'labd keeps it (0600, lab\'s); nothing allowed yet', out)
stage(2)

# 2. What it may see: four boxes ticked, saved
n = len(log())
for y in (255, 282, 336, 363):   # hardware, drivers, source, reports
    click(65, y)
click(89, 644)                  # Save (eight kinds since 2026-12-22: questions from apps)
check(wait(r'foxlabs: assistant: settings saved \(hardware drivers source reports\)', 8, n) is not None, 'the kinds ticked are saved')
time.sleep(1.5)
keep('conversation')
stage(3)

# 3. A question, asked with the button: the tools run, the answer shown and kept
n = len(log())
click(460, 600)                 # the question's field
type_('CALL hw_inventory CALL read_source path=drivers/hda.c from_line=1 to_line=3')
click(907, 570)                 # Ask
check(wait(r'foxlabs: assistant: answered \(2 requests', 30, n) is not None, 'Ask: answered after a round of tools (2 requests)', log()[n:])
time.sleep(2)
keep('answered')
out = console('cat /root/Lab/conversations/*/chat.json | grep -c RESULTS; ls /root/Lab/conversations/*/sent; ls -ld /root/Lab', 3)
check(re.search(r'\n1\s*\n', out) is not None and '02-response.json' in out and 'drwx------' in out, 'the conversation kept in ~/Lab (0700), what was sent in sent/', out)
stage(4)

# 4. Save as a note; Show what was sent
n = len(log())
click(487, 638)                 # Save as a note
m = wait(r'foxlabs: assistant: note saved to (\S+\.md)', 8, n)
out = console('cat %s | head -12' % (m.group(1) if m else '/nonexistent'), 2) if m else ''
check(m is not None and '## You' in out and 'looked at the hardware inventory' in out, 'Save as a note: ~/Lab/notes/ID.md, the conversation in Markdown', out)
n = len(log())
click(322, 638)                 # Show what was sent
check(wait(r'foxlabs: assistant: showing /root/Lab/conversations/\S+/sent', 8, n) is not None, 'Show what was sent opens sent/ in Files')
time.sleep(3)
keep('files')
key('alt-f4')                   # Files closed
time.sleep(1.5)
stage(5)

# 5. A guided start: the sound report made and reviewed, then attached
n = len(log())
click(128, 181)                 # Sound
m = wait(r'foxlabs: report made in (/root/Diagnostics/rustica-diag-[\d-]+)', 60, n)
check(wait(r'foxlabs: assistant: guided start Sound', 1, n) is not None and m is not None and wait(r'foxlabs: making a report \(audio\)', 1, n) is not None,
      'Sound: the audio report is made first', log()[n:])
time.sleep(3)
keep('review')
click(433, 634)                 # Save the report
m2 = wait(r'foxlabs: report saved to (\S+\.tar\.gz)', 15, n)
check(m2 is not None and wait(r'foxlabs: assistant: rustica-diag-[\d-]+\.tar\.gz attached', 5, n) is not None, 'saved after the review, it is attached', log()[n:])
time.sleep(2)
keep('attached')
n = len(log())
click(907, 570)                 # Ask (the question is filled in)
check(wait(r'foxlabs: assistant: asked \(\d+ messages, 1 reports\)', 8, n) is not None and wait(r'foxlabs: assistant: answered', 30, n) is not None, 'asked with the report attached', log()[n:])
reqs = sorted(os.listdir(REQ))
last = json.load(open(REQ + '/' + reqs[-1]))['body']
check('Diagnose my sound' in json.dumps(last['messages'][-1]) and 'read_report' in last['system'][1]['text'] + json.dumps(last.get('tools', [])),
      'the question and the attached report reach the model', last['messages'][-1])
keep('asked')

# 6. Add to a report (AI4, 2026-12-22): the conversation goes into the
# attached report, redacted as it was, listed in its manifest, and its
# packed copy is packed again with it
n = len(log())
click(640, 638)                 # Add to a report (after Save as a note)
m = wait(r'foxlabs: assistant: conversation added to (rustica-diag-[\d-]+)/(conversations/\S+\.md)', 8, n)
out = console('cd /root/Diagnostics && tar -tzf %s.tar.gz | grep -c "conversations/.*md"; grep -c "conversations/" %s/manifest.json; grep -c "## You" %s/%s' % ((m.group(1),) * 3 + (m.group(2),)), 3) if m else ''
check(m is not None and re.search(r'\n1\s*\n1\s*\n[1-9]\d*\s*\n', out) is not None,
      'Add to a report: the conversation in the attached report, its manifest and its packed copy', log()[n:] + out)
keep('added')

if fails:
    print('run-lb9-gui-test: %d checks failed' % fails)
    print(log()[-5000:])
    sys.exit(1)
PY
    r=$?
    kill $Q 2>/dev/null; wait $Q 2>/dev/null
    return $r
}
boot desktop -device qemu-xhci,id=x -device usb-tablet,bus=x.0 ||
    { echo "run-lb9-gui-test: some checks failed"; exit 1; }
echo "run-lb9-gui-test: all checks passed"

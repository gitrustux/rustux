#!/bin/bash
# LB4's review screen (AI2, 2026-12-10; docs/LAB.md, TESTS.md). Boots
# Rustux in QEMU with "desktop" (nowelcome) and a USB tablet, plants a
# host name, and opens FoxLabs with `foxlabs --make usb --describe ...`:
#   - the review opens with the report's files; the description's line
#     says host1, and choosing it shows "host1 = the name" (from the
#     private map, on the screen only)
#   - Remove this line, then Save the report: the .tar.gz is made, the
#     line is gone, the manifest records the removal and has no host name
#   - Send to Rustica's developers (AI8-lite, rustux.com's inbox from
#     web/diag under the host's `php -S`): asked first, Cancel sends
#     nothing, Send gives a receipt kept in sent.tsv and the inbox has it
#   - Delete this report (2026-12-17): asked first; Delete everywhere
#     takes it off rustux.com (its delete link) and off the computer
#   - Overview's "Report a bug" opens Reports; Discard throws a report away
#     (its folder and its private map)
#   - the panel notifies once when a driver gives up (edu killed 5 times)
#   - LB7: a program's crash (sigtest --crash): a crash report and a notification
# LB4_SHOTS=DIR keeps screendumps. Exit status 0 if all is well.
#
#   scripts/run-lb4-review-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, python3.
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
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
echo desktop nowelcome > "$W/cmdline.txt"
mcopy -i "$W/boot.img" "$W/cmdline.txt" ::/EFI/BOOT/cmdline.txt
mkdir -p "$W/inbox"
PP=$(python3 -c 'import socket; s=socket.socket(); s.bind(("",0)); print(s.getsockname()[1])')
RX_DIAG_INBOX="$W/inbox" php -S 0.0.0.0:$PP -t web >"$W/php.log" 2>&1 &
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
SHOTS = os.environ.get('LB4_SHOTS')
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


# 1. The review: the description's line says host1, its value shown apart
console('echo labtest-host > /etc/hostname; foxlabs --make usb --describe "labtest-host lost its mouse" &', 2)
m = wait(r'foxlabs: report made in (/root/Diagnostics/rustica-diag-[\d-]+)', 60)
check(m is not None, 'foxlabs --make usb: the report is made')
R = m.group(1) if m else ''
time.sleep(3)
keep('review')
FILES_X, LINE_X = 127, 400   # the file list and the lines (FoxLabs at 40,40)
click(FILES_X, 228)          # description.txt (the first file)
click(LINE_X, 256)           # its first line
time.sleep(1)
keep('line')
out = console('cat %s/description.txt' % R, 2)
check('host1 lost its mouse' in out and 'labtest-host' not in out.split('\n', 1)[1], 'the description says host1, not the name')
# 2. Remove this line, Save
n = len(log())
click(126, 634)              # Remove this line
check(wait(r'foxlabs: review: a line removed from description.txt', 8, n) is not None, 'Remove this line')
click(433, 634)              # Save the report
m2 = wait(r'foxlabs: report saved to (\S+\.tar\.gz)', 15, n)
check(m2 is not None, 'Save the report: packed as a .tar.gz')
T = m2.group(1) if m2 else 'x'
out = console('tar -tzf %s | grep -c manifest.json; echo LINES $(cat %s/description.txt | wc -l); echo NAME $(grep -c labtest-host %s/manifest.json)' % (T, R, R), 3)
check(re.search(r'\n1\s*\n', out) is not None and re.search(r'LINES 0', out) is not None and re.search(r'NAME 0', out) is not None,
      'the .tar.gz has the manifest; the line is gone; no host name in the manifest', out)
out = console('grep review %s/manifest.json' % R, 2)
check('"review": ["a line removed from description.txt"]' in out, 'the manifest records the removal')
# 2b. Send it (AI8-lite): asked first; Cancel sends nothing; Send: the receipt, the inbox has it
PP = os.environ['PP']
console('echo url=http://10.0.2.2:%s/diag/upload.php > /etc/foxlabs/upload.conf' % PP, 2)
time.sleep(1)
SEND = (184, 628)            # Send to Rustica's developers... (the new report chosen)
n = len(log())
click(*SEND)
time.sleep(1.5)
keep('ask')
key('esc')                   # Cancel
check(wait(r'foxlabs: not sent', 8, n) is not None and not [f for f in os.listdir(W_DIR + '/inbox') if f.endswith('.tar.gz')],
      'Send asks first; Cancel sends nothing')
n = len(log())
click(*SEND)
time.sleep(1.5)
key('ret')                   # Send (the dialog's first button)
ms = wait(r'foxlabs: report sent: (\S+) receipt (\d{8}-[0-9a-f]{16})', 30, n)
sent = [f for f in os.listdir(W_DIR + '/inbox') if f.endswith('.tar.gz')]
check(ms is not None and sent == [ms.group(2) + '.tar.gz'] and ms.group(1) == T, 'Send: the receipt, and rustux.com\'s inbox has the report')
time.sleep(1)
keep('sent')
out = console('cut -f2,3 /root/Diagnostics/sent.tsv', 2)
check(ms is not None and ms.group(2) in out, 'the receipt kept in ~/Diagnostics/sent.tsv')
out = console('ls -l /root/.cache/foxlabs; grep -h labtest-host /root/.cache/foxlabs/*', 2)
check(re.search(r'-rw-------', out) is not None and re.search(r'host1\s+labtest-host', out) is not None, 'the private map kept apart, 0600')
# 2c. (2026-12-17) Delete this report...: asked first; Delete everywhere
# deletes it on rustux.com (its delete link) and here (the file, its
# folder, its line in sent.tsv)
DELETE = (140, 667)          # Delete this report... (under Copy the delete link)
n = len(log())
click(*DELETE)
time.sleep(1.5)
keep('delete-ask')
key('ret')                   # Delete everywhere (the dialog's first button)
md = wait(r'foxlabs: reports deleted (\d+), from rustux.com (\d+), failed (\d+)', 30, n)
left = [f for f in os.listdir(W_DIR + '/inbox') if f.endswith('.tar.gz')]
check(md is not None and md.groups() == ('1', '1', '0') and not left, 'Delete this report, everywhere: gone from rustux.com\'s inbox and from here (%s; inbox %s)' % (md.groups() if md else '?', left))
out = console('echo T$(ls /root/Diagnostics/*.tar.gz 2>/dev/null | wc -l) S$(grep -c delete.php /root/Diagnostics/sent.tsv)', 2)
check('T0 S0' in out, 'no report left in ~/Diagnostics, its line gone from sent.tsv (%s)' % out.strip()[-12:])
# 3. Report a bug from Overview; Discard
click(99, 91)                # Overview
time.sleep(1.5)
keep('overview')
n = len(log())
click(113, 591)              # Report a bug
check(wait(r'foxlabs: report a bug', 8, n) is not None, 'Overview: Report a bug opens Reports')
time.sleep(1)
keep('bug')
click(99, 91)                # back to Overview
console('foxlabs --make boot --describe x &', 2)
m3 = wait(r'foxlabs: report made in (/root/Diagnostics/rustica-diag-[\d-]+)', 60, n)
time.sleep(3)
keep('second')
# the second FoxLabs window is in front, 32 pixels down and right
n = len(log())
click(555 + 32, 634 + 32)    # Discard
check(wait(r'foxlabs: report discarded', 8, n) is not None, 'Discard')
out = console('ls -d %s; ls /root/.cache/foxlabs | grep -c %s' % (m3.group(1) if m3 else 'x', (m3.group(1) if m3 else 'x').rsplit('/', 1)[-1]), 2)
check('No such file' in out or 'not found' in out.lower() or 'cannot access' in out, 'Discard removed the folder', )
check(re.search(r'\n0\s*\n', out) is not None, 'and its private map')
key('ctrl-q')                 # the second window closed
time.sleep(1.5)
# 4. The panel's notification when a driver gives up
n = len(log())
console('for i in 1 2 3 4 5 6; do kill $(ps | grep " edu" | grep -v grep | cut -c1-7) 2>/dev/null; sleep 0.5; done', 8)
check(in_log('panel: FoxLabs needs attention', 40) is not None, 'the beaker turns on')
keep('notified')
out = console("logs | grep -c 'panel: FoxLabs notified'", 3)
mm = re.search(r'\n(\d+)\s*\n', out)
check(mm is not None and int(mm.group(1)) == 1, 'the panel notifies once')
# LB7: a program's crash: the panel's scan makes a crash report and tells
# (the panel's lines are in the system log, not on the console)
console('sigtest --crash', 3)
told = ''
for _ in range(9):
    time.sleep(8)
    told = console("logs | grep -c 'panel: crash of sigtest told'; ls /root/Diagnostics | grep -c 'rustica-diag-crash-.*tar.gz'", 3)
    if re.search(r'(?m)^1\s*\n\s*1\s*$', told):
        break
keep('crash')
check(re.search(r'(?m)^1\s*\n\s*1\s*$', told) is not None, "a program's crash: the panel makes a crash report and tells (LB7)")
time.sleep(12)               # FoxLabs reloads every 10 s
keep('offer')
# 5. Overview offers a report about it: the device and what happened filled in
n = len(log())
click(146, 365)              # Make a report about it
check(wait(r'foxlabs: a report offered for 00:03\.0', 8, n) is not None, 'Overview offers a report about the driver that gave up')
time.sleep(1)
keep('offered')
click(134, 475)              # Create the report (a row lower: "For the device at ...")
m4 = wait(r'foxlabs: report made in (/root/Diagnostics/rustica-diag-[\d-]+)', 60, n)
check(wait(r'foxlabs: making a report \(all\) for 00:03\.0', 1, n) is not None and m4 is not None, 'the report is made for that device')
out = console('cat %s/description.txt; grep -c edu %s/hardware/device.txt %s/drivers/lines.txt' % ((m4.group(1) if m4 else 'x',) * 3), 2)
check('The driver edu for QEMU edu test device (00:03.0) gave up.' in out and re.search(r'device.txt:[1-9]', out) is not None
      and re.search(r'lines.txt:[1-9]', out) is not None, 'with what happened, the device and its driver\'s lines', out)
if fails:
    print('run-lb4-review-test: %d checks failed' % fails)
    print(log()[-6000:])
    if os.environ.get('KEEP_SHOTS'):
        mon('screendump /tmp/claude-0/lb4-last.ppm')
    sys.exit(1)
PY
    r=$?
    kill $Q 2>/dev/null; wait $Q 2>/dev/null
    return $r
}
boot desktop -device edu -device qemu-xhci,id=x -device usb-tablet,bus=x.0 ||
    { echo "run-lb4-review-test: some checks failed"; exit 1; }
echo "run-lb4-review-test: all checks passed"

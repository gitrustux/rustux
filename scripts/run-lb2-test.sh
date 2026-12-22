#!/bin/bash
# FoxLabs' app and the beaker (2026-12-10, LB2; docs/LAB.md, TESTS.md).
# Boots Rustux in QEMU with "desktop" (nowelcome), virtio-net, the edu test
# device and a USB tablet, and checks: the beaker on the panel opens
# FoxLabs; a driver that gives up puts a dot on the beaker (and devctl
# restore takes it away); `foxlabs --report hardware` saves the report's
# files with MAC addresses and the host name replaced; `foxlabs --report
# gpu` names the display; the browser suite opens two pages served from
# the host in Rustica's browser and writes a report with their load
# times and screenshots. LB2_SHOTS=DIR keeps screendumps. Exit status 0 if
# all is well.
#
#   scripts/run-lb2-test.sh [KERNEL.efi]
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
# Two pages served to the guest (10.0.2.2) for the browser suite
mkdir -p "$W/www"
cat > "$W/www/a.html" <<'HTML'
<!DOCTYPE html><html><head><title>Suite page A</title></head>
<body style="background:#12ab34;margin:0"><h1 style="color:white;font:48px sans-serif;padding:40px">Page A</h1></body></html>
HTML
cat > "$W/www/b.html" <<'HTML'
<!DOCTYPE html><html><head><title>Suite page B</title></head>
<body style="background:#3456c8;margin:0"><h1 style="color:white;font:48px sans-serif;padding:40px">Page B</h1>
<script>document.title = "Suite page B"; undefinedFunctionForTheSuite();</script></body></html>
HTML
HP=$(python3 -c 'import socket; s=socket.socket(); s.bind(("",0)); print(s.getsockname()[1])')
(cd "$W/www" && exec python3 -m http.server "$HP" >/dev/null 2>&1) &
HS=$!
trap 'kill $Q $HS 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
export HP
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

def check(ok, what):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what)
    if not ok:
        fails += 1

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
SHOTS = os.environ.get('LB2_SHOTS')
HP = os.environ['HP']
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

# 0. The browser (for the suite, section 4), installed with the system
n = len(log()); console('for i in $(seq 600); do test -f /apps/org.rustica.browser/manifest && echo BROWSER-$((40+2)) && break; sleep 1; done', 3)
check(wait(r'BROWSER-42', 620, n) is not None, 'the browser is installed')

# 1. The beaker opens FoxLabs
time.sleep(3)
keep('panel')
check(not dot_present(), 'the beaker shows no dot while all is well')
click(*BEAKER)
time.sleep(8)
keep('foxlabs')
check(in_log('panel: start /bin/foxlabs', 10) is not None, 'the beaker starts FoxLabs')
l = in_log('foxlabs: [0-9]+ devices', 20)
m = re.search(r'foxlabs: (\d+) devices', l or '')
check(m is not None and int(m.group(1)) >= 8, 'FoxLabs reads the inventory (%s devices)' % (m.group(1) if m else '?'))
key('ctrl-q')
time.sleep(1)

# 2. A driver that gives up puts a dot on the beaker
out = console('devctl | grep edu', 3)
mm = re.search(r'\n(\S+)\s+edu\s', out)
EDU = mm.group(1) if mm else '00:00.0'
console('for i in 1 2 3 4 5 6; do kill $(ps | grep " edu" | grep -v grep | cut -c1-7) 2>/dev/null; sleep 0.5; done', 8)
check(in_log('panel: FoxLabs needs attention', 40) is not None, 'the panel notices the driver gave up')
time.sleep(2)
keep('beaker-dot')
check(dot_present(), 'a red dot on the beaker')
console('devctl restore %s' % EDU, 3)
check(in_log('panel: FoxLabs all well', 40) is not None, 'devctl restore: the dot goes (the panel says so)')
time.sleep(2)
check(not dot_present(), 'and the beaker has no dot')

# 3. Reports without a window
console('echo labtest-host > /etc/hostname', 2)
out = console('foxlabs --report hardware; ls $(foxlabs --report hardware | tail -1)', 15)
check(all(f in out for f in ['hwinfo.txt', 'hwinfo.json', 'drivers.txt', 'events.txt', 'lspci.txt', 'lsusb.txt', 'driver-lines.txt']),
      'foxlabs --report hardware: its files')
D = 'd=$(ls -d /root/Diagnostics/hardware-* | tail -1)'
out = console(D + '; echo KEPT-$(grep -c "52:54:00:mac1" $d/driver-lines.txt)', 4)
check(re.search(r'KEPT-[1-9]', out) is not None, 'the report keeps the MAC address\'s maker half (52:54:00:mac1, LB4)')
out = console(D + '; echo MACS-$(cat $d/* | grep -c "52:54:00:12:34:56") HOSTS-$(cat $d/* | grep -c labtest-host)', 4)
check('MACS-0 ' in out and 'HOSTS-0' in out, 'and no whole MAC address or the host name anywhere in it')
out = console('cat $(foxlabs --report gpu | tail -1) | head -40', 10)
check('QEMU standard VGA' in out and 'GOP' in out, 'foxlabs --report gpu: the GPU and the display path')

# 4. The browser suite: two pages from the host
console('printf "# test\\nhttp://10.0.2.2:%s/a.html\\nhttp://10.0.2.2:%s/b.html\\n" > /root/sites.txt; cat /root/sites.txt' % (HP, HP), 3)
n = len(log())
console('foxlabs --run-suite --sites /root/sites.txt --secs 30 &', 3)
check(wait(r'foxlabs: browser suite: 2 sites into', 20, n) is not None, 'the suite starts with the two sites')
check(wait(r'foxlabs: site 1 \S+a\.html: loaded \d+ ms', 90, n) is not None, 'page A loaded (timed)')
time.sleep(1)
keep('suite')
m2 = wait(r'foxlabs: site 2 \S+b\.html: loaded \d+ ms, \d+ warnings, \d+ errors, (\d+) page errors', 90, n)
check(m2 is not None, 'page B loaded (timed)')
check(m2 is not None and int(m2.group(1)) >= 1, "page B's uncaught exception counted as a page error (B3)")
m = wait(r'foxlabs: browser suite done: (\S+)', 30, n)
check(m is not None, 'the suite writes its report')
time.sleep(2)
keep('suite-done')
out = console('d=$(ls -d /root/Diagnostics/browser-suite-* | tail -1); cat $d/report.txt; ls -l $d', 4)
print(out[-1800:])
check(len(re.findall(r'\bloaded\s+\d+\.\d s', out)) == 2, 'the report: both loaded, with their times')
check(re.search(r'browser: page error 10\.0\.2\.2: Error at \S*b\.html.*undefinedFunctionForTheSuite', out) is not None, "the report lists page B's error, its file and line")
check(re.search(r'01\.png', out) is not None and re.search(r'02\.png', out) is not None, 'a screenshot of each page')
key('ctrl-q')
time.sleep(1)

if fails:
    print(ftplog()[-3000:])

if fails:
    print('run-lb2-test: %d checks failed' % fails)
    print(log()[-6000:])
    if os.environ.get('KEEP_SHOTS'):
        mon('screendump /tmp/claude-0/lb2-last.ppm')
    sys.exit(1)
PY
    r=$?
    kill $Q 2>/dev/null; wait $Q 2>/dev/null
    return $r
}
boot desktop -nic user,model=virtio-net-pci -device edu -device qemu-xhci,id=x -device usb-tablet,bus=x.0 ||
    { echo "run-lb2-test: some checks failed"; exit 1; }
echo "run-lb2-test: all checks passed"

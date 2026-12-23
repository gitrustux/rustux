#!/bin/bash
# The overflow test (0.2.62 G4, 2026-12-22; docs/DESIGN.md, docs/TESTS.md):
# the apps that come with the system started on the desktop in QEMU with
# the toolkit's overflow check on (RX_UI_CHECK=overflow: text that runs
# past its column, card or window, and a dialog's button outside its box,
# each said once as "ui: overflow: PROGRAM: WHAT"), each at two sizes
# (tiled to half the screen, then maximized). Checks:
#   1. FoxLabs' "Clear every report?" with 24 reports sent (the owner's
#      photo: its three buttons ran out of the box): every button inside;
#   2. every section of Settings, every tab of FoxLabs, FoxDen's Home,
#      Updates and Drivers, Files, Terminal and the Log viewer: no
#      overflow; and FoxLabs' Compare with Linux with a comparison shown
#      (a diagreport --registers report of the edu device and a copy of
#      it as the Linux capture: AI2b R2).
# Exit status 0 if all is well; the overflows found are listed.
#
#   scripts/run-ui-overflow-test.sh [KERNEL.efi]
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
trap 'kill $Q $SRV 2>/dev/null; rm -rf "$W"' EXIT
Q=""
SRV=""

# The boot medium (the kernel holds the system and its apps: about 180 MB)
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
echo desktop nowelcome > "$W/cmdline.txt"
mcopy -i "$W/boot.img" "$W/cmdline.txt" ::/EFI/BOOT/cmdline.txt
HP=0
qemu-system-x86_64 -machine q35 -m 1536M -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw,if=none,id=u \
    -device qemu-xhci -device usb-storage,drive=u -device usb-tablet \
    -nic user,model=virtio-net-pci -device edu -device usb-ehci \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
    -qmp unix:"$W/qmp",server,nowait >/dev/null 2>&1 &
Q=$!
python3 - "$W" "$HP" <<'PY'
import json, math, os, re, socket, sys, time
W_DIR, HP = sys.argv[1], sys.argv[2]
LOG, MON = W_DIR + '/console.log', W_DIR + '/mon'
fails = 0

def check(ok, what):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what, flush=True)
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
    c.recv(4096)
    c.sendall((cmd + '\n').encode())
    time.sleep(0.2)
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
    qmp_events([{'type': 'abs', 'data': {'axis': 'x', 'value': math.ceil(x * 32767 / (SW - 1))}},
                {'type': 'abs', 'data': {'axis': 'y', 'value': math.ceil(y * 32767 / (SH - 1))}}])

def click(x, y):
    to(x, y)
    qmp_events([{'type': 'btn', 'data': {'down': True, 'button': 'left'}}])
    qmp_events([{'type': 'btn', 'data': {'down': False, 'button': 'left'}}])
    time.sleep(0.3)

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
        time.sleep(0.3)
    return None

NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', ':': 'shift-semicolon',
         '&': 'shift-7', '>': 'shift-dot', '<': 'shift-comma', '|': 'shift-backslash', '_': 'shift-minus', '=': 'equal',
         '"': 'shift-apostrophe', "'": 'apostrophe', '#': 'shift-3', '$': 'shift-4', '(': 'shift-9', ')': 'shift-0',
         ',': 'comma', '*': 'shift-8', '+': 'shift-equal', '?': 'shift-slash'}

NAMES.update({'\\': 'backslash', '%': 'shift-5', '!': 'shift-1', '{': 'shift-bracket_left', '}': 'shift-bracket_right', '@': 'shift-2', '^': 'shift-6', '[': 'bracket_left', ']': 'bracket_right'})

def type_(text):
    for ch in text:
        mon('sendkey ' + ('shift-' + ch.lower() if ch.isupper() else ch if ch.isalnum() else NAMES[ch]))

def console(cmd, settle=2):
    """A command at the console (Ctrl+Alt+F1); back to the desktop after it
    has echoed (the guest takes keys slower than QEMU sends them).
    Returns where its output starts in the log."""
    mon('sendkey ctrl-alt-f1')
    time.sleep(1.5)
    n = len(log())
    type_(cmd + '\n')
    wait(re.escape(cmd[-14:]), 120, n)
    time.sleep(settle)
    return n

def desktop():
    mon('sendkey ctrl-alt-f7')
    time.sleep(1.5)

shot = [0]
def screen():
    shot[0] += 1
    f = '%s/s%d.ppm' % (W_DIR, shot[0])
    mon('screendump ' + f)
    for _ in range(50):
        try:
            d = open(f, 'rb').read()
            if len(d) > SW * SH * 3:
                break
        except OSError:
            pass
        time.sleep(0.2)
    head = d.split(b'\n', 3)
    w, h = map(int, head[1].split())
    return w, h, head[3]

import os
def snap(name):
    if os.environ.get('SHOTS'):
        mon('screendump %s/%s.ppm' % (os.environ['SHOTS'], name)); time.sleep(1)

def count(colour, box=(0, 0, SW, SH), tol=6):
    w, h, data = screen()
    r0, g0, b0 = colour >> 16, (colour >> 8) & 255, colour & 255
    n = 0
    for y in range(box[1], box[3], 2):
        row = data[3 * y * w:3 * (y + 1) * w]
        for x in range(box[0], box[2], 2):
            r, g, b = row[3 * x], row[3 * x + 1], row[3 * x + 2]
            if abs(r - r0) <= tol and abs(g - g0) <= tol and abs(b - b0) <= tol:
                n += 1
    return n * 4

def wait_colour(colour, least, t, box=(0, 0, SW, SH)):
    end = time.time() + t
    n = 0
    while time.time() < end:
        n = count(colour, box)
        if n >= least:
            return n
        time.sleep(2)
    return n

def find(colour, box, tol=12, run=1):
    """The first pixel of a colour in a box (reading order), or None; with
    run, the first that starts a row of that many (a page's box, not a
    stray pixel of the wallpaper)"""
    w, h, data = screen()
    r0, g0, b0 = colour >> 16, (colour >> 8) & 255, colour & 255
    def same(x, y):
        p = 3 * (y * w + x)
        return abs(data[p] - r0) <= tol and abs(data[p + 1] - g0) <= tol and abs(data[p + 2] - b0) <= tol
    for y in range(box[1], box[3]):
        # (a row must fit: 2026-12-21, a pixel of the wallpaper at the
        # screen's right edge passed as a row of run)
        for x in range(box[0], min(box[2], w - run + 1)):
            if same(x, y) and all(same(x + i, y) for i in range(0, run, 4)):
                return x, y
    return None

if not wait(r'rustux.*:.*/root.* > ', 150):
    print('no shell prompt')
    print(log()[-3000:])
    sys.exit(1)
end = time.time() + 120
while time.time() < end and count(0x6E89F8, (0, SH - 30, 50, SH)) < 40:
    time.sleep(2)
time.sleep(10)
n = console('for i in $(seq 120); do test -f /apps/org.rustica.browser/manifest && break; sleep 1; done; echo APP-$((40+2))', 3)
wait(r'APP-42', 150, n)

OUT = '/tmp/ov.log'
def run_app(cmd, label):
    """CMD with the check on, tiled to half the screen, then maximized,
    then closed"""
    # (r: defined once below, so few keys are typed for each)
    n = console('r %s' % cmd, 1)
    desktop()
    time.sleep(6)
    mon('sendkey meta_l-left')
    time.sleep(3)
    mon('sendkey meta_l-up')
    time.sleep(3)
    mon('sendkey alt-f4')
    time.sleep(3)

# 1. FoxLabs' Clear every report? with 24 reports, all sent
n = console('mkdir -p /root/Diagnostics; for i in $(seq 10 33); do echo x > /root/Diagnostics/rustica-diag-20261217-10$i-1.tar.gz; printf "2026-12-17 10:%s\\trustica-diag-20261217-10$i-1.tar.gz\\t20261217-b4811c4615606ef$i\\thttps://rustux.com/rustica/diag/delete/x$i\\n" $i >> /root/Diagnostics/sent.tsv; done; ls /root/Diagnostics | wc -l; echo DG-$((40+2))', 2)
wait(r'DG-42', 30, n)
n = console('RX_UI_CHECK=overflow foxlabs --tab reports --confirm-clear > /tmp/clear.log 2>&1 &', 1)
desktop()
time.sleep(8)
snap('clear-max')
mon('sendkey meta_l-left')
time.sleep(4)
snap('clear-half')
mon('sendkey esc')
time.sleep(2)
mon('sendkey alt-f4')
time.sleep(3)
n = console('cat /tmp/clear.log; echo CL-$((40+2))', 2)
wait(r'CL-42', 20, n)
out = log()[n:]
bad = re.findall(r'ui: overflow: foxlabs: dialog[^\n]*', out)
check('foxlabs:' in out and not bad, 'FoxLabs\' "Clear every report?": every button inside its box, maximized and tiled (%s)' % (bad or 'none outside'))

# 2. The apps, each page
n = console('r() { echo "== $*" >> %s; RX_UI_CHECK=overflow "$@" >> %s 2>&1 & }; echo RF-$((40+2))' % (OUT, OUT), 1)
wait(r'RF-42', 20, n)
for sec in ['display', 'appearance', 'panel', 'desktop', 'keyboard', 'mouse', 'sound', 'power', 'network', 'date', 'users', 'disks', 'updates', 'apps', 'default', 'about']:
    run_app('settings %s' % sec, 'settings ' + sec)
# (AI2b R2: a report with the edu device's registers, and a copy of it as a
# Linux capture, so the Reports tab lists one and shows a comparison)
n = console('diagreport --registers --pack > /tmp/dr.log 2>&1; L=$(ls -t /root/Diagnostics/rustica-diag-*.tar.gz | head -n 1); '
            'cp $L /root/Diagnostics/rustica-linuxref-test-1.tar.gz; echo $L > /tmp/latest; tar -tzf $L | grep -c registers.json; echo DR-$((40+2))', 2)
wait(r'DR-42', 120, n)
check(re.search(r'^1\s*$', log()[n:], re.M) is not None, 'diagreport --registers: a report with hardware/registers.json (the edu device)')
for tab in ['overview', 'hardware', 'events', 'gpu', 'browser', 'reports', 'assistant', 'projects']:
    run_app('foxlabs --tab %s' % tab, 'foxlabs ' + tab)
run_app('foxlabs --tab reports --compare /root/Diagnostics/rustica-linuxref-test-1.tar.gz $(cat /tmp/latest)', 'foxlabs compare')
for arg in ['', '--updates', '--drivers']:
    run_app('foxden %s' % arg, 'foxden ' + arg)
for cmd in ['files /root', 'terminal', 'logviewer']:
    run_app(cmd, cmd)
n = console('grep -c "^== " %s; grep "ui: overflow" %s | sort | uniq; grep -c "foxlabs: compared rustica-linuxref-test-1.tar.gz with rustica-diag-.*: 1 devices in both" %s; echo OV-$((40+2))' % (OUT, OUT, OUT), 3)
wait(r'OV-42', 30, n)
out = log()[n:]
m = re.search(r'^(\d+)\s*$', out, re.M)
found = sorted(set(re.findall(r'ui: overflow: [^\n]*', out)))
for f in found:
    print('    ' + f)
check(m is not None and int(m.group(1)) >= 30, 'the apps were started (%s pages)' % (m.group(1) if m else '?'))
check(not found, 'no text past its column, card or window in any of them (%d found)' % len(found))
check(re.search(r'^1\s*$', out, re.M) is not None, 'FoxLabs --compare: the comparison shown (one device in both)')

# 3. Settings > About > Hardware (AI1's compatibility report, 2026-12-22):
# every device hwinfo lists, the EHCI controller (no driver) among those
# not fully supported, as hwinfo --plain says it
n = console('grep "settings: hardware report" %s | tail -n 1; hwinfo --json | grep -c \'"where"\'; hwinfo --plain; echo HW-$((40+2))' % OUT, 3)
wait(r'HW-42', 30, n)
out = log()[n:]
m = re.search(r'settings: hardware report: (\d+) devices, (\d+) not fully supported', out)
k = re.search(r'^(\d+)\s*$', out, re.M)
check(m is not None and k is not None and m.group(1) == k.group(1) and int(m.group(2)) >= 1,
      'Settings > About: the hardware report lists every device hwinfo has (%s of %s)' % (m.group(1) if m else '?', k.group(1) if k else '?'))
check(re.search(r'USB: USB 2\.0 controller \(EHCI\)( \([0-9a-f]{4}:[0-9a-f]{4}\))?: not supported yet \(missing: an EHCI driver', out) is not None,
      'hwinfo --plain: the EHCI controller not supported yet, in plain words')
if fails:
    print(out[-3000:])

print('run-ui-overflow-test: %s' % ('all checks passed' if fails == 0 else '%d checks failed' % fails))
sys.exit(1 if fails else 0)
PY
r=$?
kill $Q 2>/dev/null; wait $Q 2>/dev/null
exit $r

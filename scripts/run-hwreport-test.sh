#!/bin/bash
# The firmware's names and the compatibility report on the console
# (FoxLabs AI1, 2026-12-22; docs/LAB.md "The firmware's names and the
# compatibility report", docs/TESTS.md). QEMU with SMBIOS names of its own
# (a serial number among them), an EHCI controller (no driver) and an
# empty NVMe disk. Checks:
#   - hwinfo: the firmware's vendor (OVMF), the computer's maker, model and
#     version and the board's as QEMU was given them; the serial number
#     and the UUID nowhere (hwinfo, --json)
#   - hwinfo --json: "firmware" in "system", by its keys
#   - hwinfo --plain: the EHCI controller "not supported yet", in plain
#     words; nothing that works fully listed
#   - rustica-install --dry-run --yes: "Not fully supported on this
#     computer", the devices in its log
# Exit status 0 if all is well.
#
#   scripts/run-hwreport-test.sh [KERNEL.efi]
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 qemu-img mformat mmd mcopy python3; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
W=$(mktemp -d)
trap '[ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
python3 -I - "$W" "$EFI" "$OVMF" <<'PY'
import os, re, socket, subprocess, sys, time
W, EFI, OVMF = sys.argv[1:4]
fails = 0

def check(ok, what, saw=''):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what)
    if not ok:
        fails += 1
        print('    saw: ' + saw[-1500:].replace('\n', '\n    '))

NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', '>': 'shift-dot', '<': 'shift-comma',
         '&': 'shift-7', '=': 'equal', '|': 'shift-backslash', '_': 'shift-minus', '"': 'shift-apostrophe', "'": 'apostrophe',
         ':': 'shift-semicolon', ',': 'comma', '$': 'shift-4', '*': 'shift-8', '(': 'shift-9', ')': 'shift-0', '+': 'shift-equal'}

img = W + '/boot.img'
subprocess.run(['dd', 'if=/dev/zero', 'of=' + img, 'bs=1M', 'count=256', 'status=none'], check=True)
subprocess.run(['mformat', '-i', img, '-F', '::'], check=True)
subprocess.run(['mmd', '-i', img, '::/EFI', '::/EFI/BOOT'], check=True)
subprocess.run(['mcopy', '-i', img, EFI, '::/EFI/BOOT/BOOTX64.EFI'], check=True)
subprocess.run(['qemu-img', 'create', '-q', '-f', 'raw', W + '/nvme.img', '4G'], check=True)
SERIAL, UUID = 'SECRET-SERIAL-4242', '6a1f0c3e-77b2-4d1e-9a6b-1c2d3e4f5a6b'
q = subprocess.Popen(['qemu-system-x86_64', '-machine', 'q35', '-m', '1G', '-smp', '2', '-bios', OVMF,
                      '-drive', 'file=%s,format=raw' % img, '-display', 'none', '-debugcon', 'file:%s/c.log' % W,
                      '-no-reboot', '-monitor', 'unix:%s/mon,server,nowait' % W, '-uuid', UUID,
                      '-smbios', 'type=1,manufacturer=Rustux Lab,product=Test Box 9,version=rev B,serial=%s,family=Lab machines' % SERIAL,
                      '-smbios', 'type=2,manufacturer=Board Makers,product=BX-7,serial=BOARD-SERIAL-77',
                      '-device', 'usb-ehci',
                      '-drive', 'file=%s/nvme.img,if=none,id=nv,format=raw' % W, '-device', 'nvme,drive=nv,serial=nv1'],
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

def log():
    try:
        return open(W + '/c.log', 'rb').read().decode('latin1')
    except OSError:
        return ''

def type_(t):
    for _ in range(100):
        try:
            s = socket.socket(socket.AF_UNIX)
            s.connect(W + '/mon')
            break
        except OSError:
            time.sleep(0.1)
    s.recv(4096)
    s.setblocking(False)
    for ch in t:
        s.sendall(('sendkey ' + (ch if ch.startswith('ctrl-') else 'shift-' + ch.lower() if ch.isupper() else ch if ch.isalnum() else NAMES[ch]) + '\n').encode())
        time.sleep(0.06)
        # the monitor's replies read as they come, so that its output
        # never backs up (a key was lost now and then, 2026-12-23)
        try:
            while s.recv(4096):
                pass
        except OSError:
            pass
    time.sleep(0.2)
    s.close()

def run(cmd, secs=90):
    # typed again (after Ctrl+C) if a key was lost and DONE never came
    for attempt in range(3):
        n = len(log())
        type_(cmd + '; echo DO""NE\n')
        end = time.time() + (secs if attempt == 0 else secs / 2)
        while time.time() < end and not re.search(r'\nDONE\r?\n', log()[n:]):
            time.sleep(0.3)
        out = log()[n:]
        m = re.search(r'\nDONE\r?\n', out)
        if m:
            return out[:m.start()]
        type_(['ctrl-c'])
        time.sleep(1)
    return out

try:
    end = time.time() + 180
    while time.time() < end and not re.search(r'rustux.*:.*/root.* > ', log()):
        time.sleep(0.5)
    time.sleep(4)
    for _ in range(8):
        type_('echo READY""42\n')
        time.sleep(2.5)
        if 'READY42' in log():
            break
    o = run('hwinfo | head -n 8')
    check(re.search(r'Firmware +[^\r\n]*(EDK II|EFI Development Kit II)[^\r\n]* \(UEFI 2\.\d+\)', o) is not None, "hwinfo: the firmware's vendor (OVMF) and UEFI version", o)
    check('Computer   Rustux Lab Test Box 9 rev B (Lab machines)' in o, "hwinfo: the computer's maker, model, version and family as QEMU was given them", o)
    check('Board      Board Makers BX-7' in o, "hwinfo: the board's maker and model", o)
    j = run('hwinfo --json | head -n 3')
    check('"system.product": "Test Box 9"' in j and re.search(r'"firmware\.vendor": "[^"]*(EDK II|EFI Development Kit II)', j) is not None and '"smbios.version"' in j,
          'hwinfo --json: "firmware" in "system", by its keys', j)
    check(SERIAL not in o + j and 'BOARD-SERIAL' not in o + j and UUID.lower() not in (o + j).lower(),
          'the serial numbers and the UUID nowhere (hwinfo, hwinfo --json)', o + j)
    p = run('hwinfo --plain')
    check(re.search(r'USB: USB 2\.0 controller \(EHCI\)( \([0-9a-f]{4}:[0-9a-f]{4}\))?: not supported yet \(missing: an EHCI driver \(plug devices into a USB 3 port\)\)', p) is not None,
          'hwinfo --plain: the EHCI controller not supported yet, in plain words', p)
    check(re.search(r'(?m)^Wired network: ', p) is None,
          'hwinfo --plain: what works fully is not listed (the e1000e network card)', p)
    # two short lines: a long typed line has lost keys under console output
    i = run('rustica-install --dry-run --disk nvme0n1 --mode erase --user bob --password pw3 --yes', 120)
    # (a line typed under console output can lose a key: typed again)
    for _ in range(3):
        g = run('grep EHCI /var/log/install.log | tail -n 1')
        if re.search(r'hardware: USB: ', g):
            break
    i += g
    check(re.search(r'Not fully supported on this computer: \d+ devices? \(in /var/log/install\.log\)', i) is not None
          and re.search(r'hardware: USB: USB 2\.0 controller \(EHCI\)( \([0-9a-f]{4}:[0-9a-f]{4}\))?: not supported yet', i) is not None,
          'rustica-install --dry-run: "Not fully supported on this computer", the devices in its log', i)
finally:
    q.kill()
    q.wait()

if fails:
    print('run-hwreport-test: %d checks failed' % fails)
    sys.exit(1)
PY
r=$?
[ $r = 0 ] && echo "run-hwreport-test: all checks passed" || echo "run-hwreport-test: some checks failed"
exit $r

#!/bin/bash
# LB3's test (2026-12-10, docs/LAB.md, docs/BOOT.md, docs/TESTS.md): the
# screen's mode chosen at boot, and FoxLabs' finer hardware names. Three
# console boots in QEMU (OVMF's standard VGA offers 30 modes and no EDID):
#   1. no video=: the firmware's mode kept, said so ("no EDID"); nvme's and
#      usb-storage's status lines (an NVMe disk and a USB stick attached);
#      hwinfo names a device a general rule matched with its own IDs, and
#      the stick by its own line
#   2. video=1024x768: that mode (the framebuffer the system gets is 1024x768)
#   3. video=max: the largest offered (2048x2048 here)
# Exit status 0 if all is well.
#
#   scripts/run-lb3-test.sh [KERNEL.efi]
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
dd if=/dev/zero of="$W/nvme.img" bs=1M count=32 status=none
dd if=/dev/zero of="$W/stick.img" bs=1M count=16 status=none
python3 - "$W" "$EFI" "$OVMF" <<'PY'
import os, re, socket, subprocess, sys, time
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
            end = time.time() + 40
            while time.time() < end and not re.search(r'\n' + mark + r'\r?\n', log()[n:]):
                time.sleep(0.3)
            m = re.search(r'\n' + mark + r'\r?\n', log()[n:])
            outs.append(log()[n:][:m.start()] if m else log()[n:])
    finally:
        q.kill()
        q.wait()
    return outs

# 1. No video=: the firmware's mode; the status lines; hwinfo's names
o = boot('', ['-drive', 'if=none,id=nv,file=%s/nvme.img,format=raw' % W, '-device', 'nvme,drive=nv,serial=lb3',
              '-device', 'qemu-xhci,id=x', '-drive', 'if=none,id=st,file=%s/stick.img,format=raw' % W,
              '-device', 'usb-storage,bus=x.0,port=3,drive=st'],
         ['dmesg | grep gop', 'sleep 3; devctl', 'hwinfo'])
check(re.search(r'\[gop\] mode 1280x800: the firmware\'s \(no EDID from the screen', o[0]) is not None,
      'no EDID: the firmware\'s mode kept, and said so', o[0])
check(re.search(r'nvme\s+running\s+\d+\s+\S+ \S+\s+ready namespace=1 32 MiB read-only', o[1]) is not None,
      'nvme\'s status line', o[1])
check(re.search(r'usb-storage\s+running\s+\d+\s+\S+ \S+\s+ready .*rw', o[1]) is not None, 'usb-storage\'s status line', o[1])
check(re.search(r'NVMe disk \(1b36:0010\)', o[2]) is not None, 'hwinfo: a device named by its driver\'s rule shows its own IDs', o[2])
check(re.search(r'\n00:00\.0\s+full\s+Intel Q35 host bridge \(QEMU\)\s', o[2]) is not None, 'hwinfo: one named by its own line does not', o[2])

# 2. video=1024x768
o = boot('video=1024x768', [], ['dmesg | grep gop'])
check(re.search(r'#0: 1024x768,', o[0]) is not None and re.search(r'\[gop\] mode 1024x768 \(video= on the command line\); the firmware had 1280x800', o[0]) is not None,
      'video=1024x768: that mode, said so', o[0])

# 3. video=max
o = boot('video=max', [], ['dmesg | grep gop'])
m = re.search(r'\[gop\] mode (\d+)x(\d+), the largest offered \(video=max\)', o[0])
check(m is not None and int(m.group(1)) * int(m.group(2)) > 1280 * 800, 'video=max: the largest mode (%s)' % (m.group(0) if m else '?'), o[0])

if fails:
    print('run-lb3-test: %d checks failed' % fails)
    sys.exit(1)
PY
r=$?
[ $r = 0 ] && echo "run-lb3-test: all checks passed" || echo "run-lb3-test: some checks failed"
exit $r

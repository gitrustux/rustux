#!/bin/bash
# The AHCI driver's test (2026-12-11, LB6; docs/DRIVERS.md "AHCI",
# docs/TESTS.md): SATA disks on QEMU's ich9-ahci (the q35 machine's own).
# Port 0 is the boot medium, port 1 the GPT test disk of
# scripts/make-test-disk.py, port 2 QEMU's CD drive, port 3 an empty disk
# (4 KiB physical sectors; QEMU's AHCI disks have 512-byte logical ones
# only, so the driver's 4 KiB-sector path is untested). Checks:
#   - the driver: AHCI 1.0, the disks on ports 0, 1 and 3 as sata0-2, the
#     CD drive named and left alone; devctl: ready 3 disks
#   - sata1's partitions as Rustica reads the table; the whole disk read
#     is the host's file (md5)
#   - (its EFI partition is mounted at /boot/efi read-only at boot, as a
#     fixed disk's: unmounted first, or the table is not re-read)
#   - a partition added and written with gpt and blk, read back; then the
#     host finds the table sound (make-test-disk.py check)
#     and the bytes at the partition's place
#   - the second disk: mkfs.ext4, files copied, mounted again; Linux's e2fsck -fn finds it clean and debugfs reads a file back
# Exit status 0 if all is well.
#
#   scripts/run-ahci-test.sh [KERNEL.efi]
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy python3 e2fsck debugfs; do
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



import hashlib
disk = W + '/sata1.img'
subprocess.run(['python3', 'scripts/make-test-disk.py', 'make', disk], check=True, stdout=subprocess.DEVNULL)
md5 = hashlib.md5(open(disk, 'rb').read()).hexdigest()
k4 = W + '/sata4k.img'
subprocess.run(['dd', 'if=/dev/zero', 'of=' + k4, 'bs=1M', 'count=64', 'status=none'], check=True)
extra = ['-drive', 'file=%s,if=none,id=s1,format=raw' % disk, '-device', 'ide-hd,drive=s1,bus=ide.1',
         '-drive', 'if=none,id=cd,media=cdrom', '-device', 'ide-cd,drive=cd,bus=ide.2',
         '-drive', 'file=%s,if=none,id=s3,format=raw' % k4, '-device', 'ide-hd,drive=s3,bus=ide.3,physical_block_size=4096']
o = boot('', extra, [
    'dmesg | grep ahci; devctl status | grep ahci',
    'lsblk -n -l -o PARTN,PARTLABEL,PARTTYPENAME sata1 | tr -s " "',
    'blk read sata1 | md5sum',
    'grep -q "/dev/sata1p1 " /etc/mtab && umount /boot/efi; gpt add -t linux -l scratch sata1; seq 1 30000 > /tmp/w.txt; blk write sata1p5 < /tmp/w.txt; blk read sata1p5 -n $(wc -c < /tmp/w.txt) | md5sum; md5sum < /tmp/w.txt; gpt show sata1 | tail -1',
    'blk info sata2; mkfs.ext4 -L four sata2 > /dev/null; mkdir -p /mnt/f; mount sata2 /mnt/f; cp /bin/ahci /mnt/f/ahci; seq 1 50000 > /mnt/f/n.txt; md5sum /mnt/f/ahci; umount /mnt/f; mount sata2 /mnt/f; md5sum /mnt/f/ahci; wc -l < /mnt/f/n.txt; umount /mnt/f; sync',
])
check(re.search(r'ahci 00:1f\.2: AHCI 1\.0, 6 ports', o[0]) is not None and 'port 1: QEMU HARDDISK, 64 MiB (512-byte sectors, LBA48) as sata1' in o[0]
      and 'port 2: a CD/DVD drive (ATAPI): not supported yet' in o[0] and 'port 3: QEMU HARDDISK, 64 MiB (512-byte sectors, LBA48) as sata2' in o[0]
      and re.search(r'00:1f\.2 +ahci +running .*ready 3 disks', o[0]) is not None,
      'the driver: the disks on ports 0, 1 and 3 (sata0-2), the CD drive left alone, ready 3 disks', o[0])
want = ['EFI system partition EFI System', 'Microsoft reserved partition Microsoft reserved', 'Basic data partition Microsoft basic data', 'rustica Linux filesystem']
check(all(w in o[1] for w in want), "sata1's partitions as Rustica reads the GPT", o[1])
check(md5 in o[2], "the whole disk read through AHCI is the host's file (md5)", o[2])
sums = re.findall(r'\b([0-9a-f]{32})\b', o[3])
check('sata1: partition 5 added' in o[3] and len(sums) >= 2 and sums[0] == sums[1], 'a partition added (gpt), written and read back (blk)', o[3])
check(re.search(r'\b([0-9a-f]{32})\s+/mnt/f/ahci[\s\S]*\b\1\s+/mnt/f/ahci', o[4]) is not None and re.search(r'(?m)^\s*50000\s*$', o[4]) is not None,
      'the second disk: ext4 made, files copied, the same after mounting again', o[4])
time.sleep(3)
# On the host: the table (make-test-disk.py's own reader) and the written bytes
r = subprocess.run(['python3', 'scripts/make-test-disk.py', 'check', disk], capture_output=True, text=True)
check(r.returncode == 0 and 'scratch' in r.stdout, 'the host: both GPT copies sound, partition 5 "scratch" in them', r.stdout + r.stderr)
want_txt = ''.join('%d\n' % i for i in range(1, 30001)).encode()
data = open(disk, 'rb').read()
check(data[86016 * 512:86016 * 512 + len(want_txt)] == want_txt, "the host: the bytes written at partition 5's place (block 86016)")
r = subprocess.run(['e2fsck', '-fn', k4], capture_output=True, text=True)
check(r.returncode == 0, "the host: e2fsck -fn finds the second disk's ext4 clean", r.stdout[-600:] + r.stderr[-300:])
r = subprocess.run(['debugfs', '-R', 'cat /n.txt', k4], capture_output=True)
check(r.stdout == ''.join('%d\n' % i for i in range(1, 50001)).encode(), 'the host: debugfs reads n.txt back the same')

if fails:
    print('run-ahci-test: %d checks failed' % fails)
    sys.exit(1)
PY
r=$?
[ $r = 0 ] && echo "run-ahci-test: all checks passed" || echo "run-ahci-test: some checks failed"
exit $r

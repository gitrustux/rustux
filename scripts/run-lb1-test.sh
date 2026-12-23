#!/bin/bash
# FoxLabs AI0/AI1's test (2026-12-10, docs/LAB.md, docs/TESTS.md): driver
# plumbing and the hardware inventory. Boots Rustux in QEMU (the console,
# no desktop) with virtio-net, e1000e, the edu test device, HD Audio and an
# xHCI controller holding a hub (a mouse behind it: a USB keyboard
# would take QEMU's typed keys from the PS/2 one), a tablet and a USB
# stick, then checks:
#   devctl: each driver's state and status line; its last lines
#   lsusb -t: the hub, the mouse behind it, the tablet, the stick with
#     usb-storage
#   a driver killed three times: three restarts, three events; five
#     quick endings: it gives up (an event, lspci -k, hwinfo's note)
#   devctl unbind (the device reset between drivers: FLR or D3hot), bind
#   (a copy of the driver), restore; a program others
#     may change refused; a non-root user refused
#   a driver package's drivers.conf (/drivers/ID) with "override": taken
#     by devctl restore, given back when removed; one whose driver keeps
#     failing: the image's instead, until its file changes (FoxLabs AI9)
#   devctl dump: edu's ID register, the configuration space, e1000e's MAC
#     "(private)" unless --private, --json, root only; diagreport
#     --registers (FoxLabs AI2b, R1); diagcompare of two such reports (R2)
#   hwinfo: support levels from the hardware database, --unsupported,
#     --device, --json parses
#   the stick's usb-storage unbound, bound to a copy, restored (AI0)
#   the kernel's counts for a driver (AI7): edu's interrupts rise with
#     edutest; e1000e's pinned DMA; labtest stopped by a profile's
#     max_dma_kib, the system's driver back; a limit of 0 refused
# Exit status 0 if all is well.
#
#   scripts/run-lb1-test.sh [KERNEL.efi]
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
trap 'kill $Q 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
dd if=/dev/zero of="$W/stick.img" bs=1M count=16 status=none
qemu-system-x86_64 -machine q35 -m 1G -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
    -nic user,model=virtio-net-pci -device e1000e,netdev=n1 -netdev user,id=n1 -device edu \
    -device intel-hda -device hda-duplex,audiodev=snd -audiodev none,id=snd \
    -device qemu-xhci,id=x -device usb-hub,bus=x.0,port=1,id=hub -device usb-mouse,bus=x.0,port=1.2 \
    -device usb-tablet,bus=x.0,port=2 -drive if=none,id=st,file="$W/stick.img",format=raw -device usb-storage,bus=x.0,port=3,drive=st \
    >/dev/null 2>&1 &
Q=$!
python3 - "$W" <<'PY'
import json, re, socket, sys, time
W = sys.argv[1]
fails = 0

last = ['']
def check(ok, what, saw=None):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what)
    if not ok:
        fails += 1
        print('    saw: ' + (last[0] if saw is None else saw)[-900:].replace('\n', '\n    '))

def log():
    try:
        return open(W + '/console.log', 'rb').read().decode('latin1')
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

NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', '>': 'shift-dot', '<': 'shift-comma',
         '&': 'shift-7', '=': 'equal', '|': 'shift-backslash', '_': 'shift-minus', '"': 'shift-apostrophe', "'": 'apostrophe',
         ':': 'shift-semicolon', ',': 'comma', '$': 'shift-4', '*': 'shift-8', '(': 'shift-9', ')': 'shift-0', '+': 'shift-equal',
         '#': 'shift-3', '!': 'shift-1', '?': 'shift-slash', '@': 'shift-2', '%': 'shift-5', '[': 'bracket_left',
         ']': 'bracket_right', '{': 'shift-bracket_left', '}': 'shift-bracket_right', '\\': 'backslash', '~': 'shift-grave_accent', '^': 'shift-6'}

def type_(t):
    for ch in t:
        mon('sendkey ' + ('shift-' + ch.lower() if ch.isupper() else ch if ch.isalnum() else NAMES[ch]))

seq = [0]
def sh(cmd, t=30):
    """A command at the console; its output (up to the end marker)"""
    seq[0] += 1
    mark = 'DONE%d' % seq[0]
    n = len(log())
    type_(cmd + '; echo ' + mark[:4] + '""' + mark[4:] + '\n')
    end = time.time() + t
    while time.time() < end:
        m = re.search(r'\n' + mark + r'\r?\n', log()[n:])
        if m:
            last[0] = log()[n:][:m.start()]
            return last[0]
        time.sleep(0.3)
    last[0] = log()[n:]
    return last[0]

end = time.time() + 180
while time.time() < end and not re.search(r'rustux.*:.*/root.* > ', log()):
    time.sleep(0.5)
time.sleep(5)
# Keys typed while the boot still settles can be lost: until a line comes
# back whole (Ctrl+C first, in case a lost quote left the shell waiting)
for _ in range(10):
    mon('sendkey ctrl-c')
    time.sleep(0.5)
    n = len(log())
    type_('echo READY""42\n')
    time.sleep(3)
    if 'READY42' in log()[n:]:
        break

# 1. Each driver's state and status line
out = sh('devctl')
check(re.search(r'virtio-net\s+running', out) is not None and re.search(r'e1000e\s+running', out) is not None and
      re.search(r'edu\s+running', out) is not None and re.search(r'hda\s+running', out) is not None,
      'devctl: virtio-net, e1000e, edu and hda running')
check(re.search(r'edu\s+running\s+0\s+\S+ \S+\s+ready', out) is not None and re.search(r'ready (link|no-link)', out) is not None and
      'ready codec=' in out, 'their status lines (edu "ready", the network cards\' link, hda\'s codec)')
EDU = re.search(r'\n(\S+)\s+edu\s', out)
E1K = re.search(r'\n(\S+)\s+e1000e\s', out)
EDU = EDU.group(1) if EDU else '00:00.0'
E1K = E1K.group(1) if E1K else '00:00.0'
out = sh('devctl lines %s' % E1K)
check('e1000e %s:' % E1K in out and 'status: ready' in out, 'devctl lines: the driver\'s last lines')
print(out[-600:])

# 2. Every USB device
out = sh('lsusb -t')
print(out[-1200:])
# (QEMU's xHCI: ports 1-4 USB 3, 5-8 USB 2; the hub's keyboard is on its port 2)
check(re.search(r'^/: Bus \d+ Port (\d+): ID 0409:55aa, USB hub.*kernel \(hub\)', out, re.M) is not None, 'lsusb -t: the hub (0409:55aa)')
check(re.search(r'^\s{4,}/: Bus \d+ Port \d+\.2: ID 0627:0001.*HID pointer', out, re.M) is not None, 'lsusb -t: the mouse behind the hub (port N.2)')
check(re.search(r'^/: Bus \d+ Port \d+: ID 0627:0001.*HID pointer', out, re.M) is not None, 'lsusb -t: the tablet')
check(re.search(r'Port \d+: ID [0-9a-f]{4}:[0-9a-f]{4}.*usb-storage \(usb:\d+, running\)', out) is not None, 'lsusb -t: the stick, with usb-storage')
out = sh('lsusb --json')
try:
    js = json.loads(out[out.index('['):out.rindex(']') + 1])
    check(len(js) == 4 and all('kind' in d for d in js), 'lsusb --json: four devices')
except Exception as e:
    check(False, 'lsusb --json parses (%s)' % e)

# 3. A driver killed three times: three restarts, three events
for _ in range(3):
    sh('kill $(ps | grep " edu" | grep -v grep | cut -c1-7)')
    time.sleep(6)   # past devmgr's 5 s "quick" window
out = sh('devctl %s' % EDU)
check(re.search(r'edu\s+running\s+3\s', out) is not None, 'a driver killed three times: 3 restarts')
out = sh('devctl events')
check(len(re.findall(r'%s\s+edu\s+ended \(code -?\d+\); restarting' % re.escape(EDU), out)) == 3, 'three "ended; restarting" events')
check(re.search(r'USB device 0627:0001 appeared', out) is not None, 'USB devices appear in the events')

# 4. Five quick endings: it gives up
sh('for i in 1 2 3 4 5 6; do kill $(ps | grep " edu" | grep -v grep | cut -c1-7) 2>/dev/null; sleep 0.5; done', 30)
time.sleep(2)
out = sh('devctl %s; lspci -k -s %s; hwinfo --unsupported' % (EDU, EDU))
check(re.search(r'edu\s+gave up', out) is not None and 'gave up after ending 5 times' in out, 'five quick endings: it gave up (devctl, lspci -k)')
check('its driver gave up' in out, 'hwinfo --unsupported shows it')
out = sh('devctl events -n 5')
check('gave up: ended 5 times in a row' in out, 'and an event says so')

# 5. Unbind, bind a copy, restore
out = sh('devctl restore %s; sleep 1; devctl %s' % (EDU, EDU))
check(re.search(r'edu\s+running', out) is not None, 'devctl restore: a driver that gave up runs again')
out = sh('devctl unbind %s; sleep 1; devctl %s' % (E1K, E1K))
check(re.search(r'e1000e\s+unbound', out) is not None, 'devctl unbind: the driver stops, the device stays idle')
# (a function reset between drivers, AI0: QEMU's e1000e takes a D3hot
# reset, its edu device none, said once)
out = sh('devctl events -n 60 | grep reset')
check(re.search(r'%s\s+e1000e\s+reset \((FLR|D3hot)\) after its driver ended' % re.escape(E1K), out) is not None, 'unbind: e1000e reset between drivers (FLR or D3hot)')
check(len(re.findall(r'%s\s+edu\s+not reset: the device offers neither FLR nor a D3hot reset' % re.escape(EDU), out)) == 1, 'edu, which offers no reset: said once')
out = sh('cp /bin/e1000e /tmp/e1000e-test; chmod 777 /tmp/e1000e-test; devctl bind %s /tmp/e1000e-test; echo RC=$?' % E1K)
check('not writable by others' in out and 'RC=1' in out, 'devctl bind refuses a program others may change')
out = sh('chmod 755 /tmp/e1000e-test; devctl bind %s /tmp/e1000e-test; sleep 2; devctl %s' % (E1K, E1K))
check(re.search(r'e1000e-test\s+running', out) is not None and 'bound by hand' in out, 'devctl bind: a test build drives it')
out = sh('devctl lines %s' % E1K)
check('status: ready' in out, 'and it works (its status line)')
out = sh('devctl restore %s; sleep 2; devctl %s' % (E1K, E1K))
check(re.search(r'e1000e\s+running', out) is not None and 'program: /bin/e1000e' in out, 'devctl restore: back to /bin/e1000e')
# (an account with a shell: nobody's is /bin/false, which ran nothing)
out = sh('useradd -m dave; su dave -c "devctl unbind %s 2>&1; echo RC=\\$?"; devctl %s' % (E1K, E1K))
check('only root' in out and 'RC=1' in out and re.search(r'e1000e\s+running', out) is not None, 'a user who is not root cannot unbind')

# 6. A driver package (as rpg installs one): /drivers/ID/drivers.conf
out = sh('mkdir -p /drivers/test.edu; cp /bin/edu /drivers/test.edu/edu2; chmod 755 /drivers/test.edu/edu2; '
         'echo "1234:11e8 /drivers/test.edu/edu2 override" > /drivers/test.edu/drivers.conf; devctl rescan')
check('0 drivers started' in out, 'devctl rescan leaves a running driver alone')
out = sh('devctl restore %s; sleep 2; devctl %s' % (EDU, EDU))
check(re.search(r'edu2\s+running', out) is not None and '/drivers/test.edu/drivers.conf (override) (a driver package)' in out,
      'devctl restore: the package\'s driver (override) takes the device')
out = sh('rm -r /drivers/test.edu; devctl restore %s; sleep 2; devctl %s' % (EDU, EDU))
check(re.search(r'edu\s+running', out) is not None and 'program: /bin/edu' in out, 'the package gone: back to /bin/edu')

# 6b. A driver package's driver that keeps failing (FoxLabs AI9): the
# image's line instead (an event, devctl says so); devctl rescan with its
# file unchanged leaves the fallback; its file replaced (a new version,
# rpg rollback): tried again
out = sh('mkdir -p /drivers/test.bad; cp /bin/hello /drivers/test.bad/bad; chmod 755 /drivers/test.bad/bad; '
         'echo "1234:11e8 /drivers/test.bad/bad override" > /drivers/test.bad/drivers.conf; devctl restore %s; sleep 5; devctl %s; devctl events -n 8' % (EDU, EDU), 40)
check(re.search(r'edu\s+running', out) is not None and 'a fallback' in out and 'program: /bin/edu' in out,
      'a package\'s driver ending 5 times in a row: the image\'s /bin/edu instead')
check('falling back to /bin/edu' in out, 'an event says so')
out = sh('devctl rescan; sleep 1; devctl %s' % EDU)
check('a fallback' in out and 'program: /bin/edu' in out, 'devctl rescan, its file the same: still the fallback')
out = sh('cp /bin/edu /drivers/test.bad/bad.new; chmod 755 /drivers/test.bad/bad.new; mv /drivers/test.bad/bad.new /drivers/test.bad/bad; '
         'devctl rescan; sleep 2; devctl %s; devctl events -n 4' % EDU)
check(re.search(r'bad\s+running', out) is not None and 'a fallback' not in out and 'changed: trying it again' in out,
      'its file replaced, devctl rescan: the package\'s driver again')
out = sh('rm -r /drivers/test.bad; devctl restore %s; sleep 2; devctl %s' % (EDU, EDU))
check(re.search(r'edu\s+running', out) is not None and 'program: /bin/edu' in out, 'the package gone: /bin/edu')
out = sh('svc status drivers')
check(re.search(r'exited|inactive', out) is not None, 'the drivers unit ran at boot (devctl rescan)')

# 6c. devctl dump (FoxLabs AI2b, R1): the registers of
# /usr/share/hwdb/regs/edu.regs (QEMU's edu: ID 0x010000ed) and the
# configuration space; e1000e's MAC registers "(private)" unless --private;
# a user who is not root refused
out = sh('devctl dump %s' % EDU)
check(re.search(r'ID\s+bar0\+0x0000 32\s+0x010000ed', out) is not None, 'devctl dump: edu\'s ID register (0x010000ed)')
check(re.search(r'^000: 34 12 e8 11', out, re.M) is not None, 'devctl dump: its configuration space (1234:11e8)')
out = sh('devctl dump %s' % E1K)
print(out[-1800:])
check(re.search(r'RAL0\s+bar0\+0x5400 32\s+\(private\)', out) is not None and re.search(r'STATUS\s+bar0\+0x0008 32\s+0x[0-9a-f]{8}', out) is not None,
      'devctl dump: e1000e\'s STATUS read, its MAC "(private)"')
out = sh('devctl dump %s --json' % E1K)
check('"serial_hidden": true' in out, 'devctl dump: e1000e\'s PCIe serial number zeros without --private')
out = sh('devctl dump %s --private --json' % E1K)
try:
    js = json.loads(out[out.index('{'):out.rindex('}') + 1])
    ral = [r for r in js['registers'] if r['name'] == 'RAL0'][0]
    check(ral['value'] is not None and len(js['config']) >= 512 and js['driver'] == 'e1000e', 'devctl dump --private --json: the MAC read, 256+ config bytes')
except Exception as e:
    check(False, 'devctl dump --json parses (%s)' % e)
out = sh('rm -rf /tmp/rr; diagreport --device %s --registers --out /tmp/rr; cat /tmp/rr/*/hardware/registers.txt; '
         'grep -c RAL0 /tmp/rr/*/hardware/registers.json; grep -o \'"RAL0"[^}]*\' /tmp/rr/*/hardware/registers.json' % E1K, 60)
check(re.search(r'STATUS\s+bar0\+0x0008 32\s+0x[0-9a-f]{8}', out) is not None and '"value": null' in out,
      'diagreport --registers: hardware/registers.txt and .json, the MAC left out')
out = sh('rm -rf /tmp/rr2; diagreport --device %s --registers --out /tmp/rr2 --pack >/dev/null; diagcompare /tmp/rr/rustica-diag-*/ /tmp/rr2/*.tar.gz; echo RC=$?' % E1K, 60)
print(out[-1500:])
check('== 8086:10d3' in out and 'configuration space: 0 fields differ' in out and 'RC=0' in out,
      'diagcompare: two reports of e1000e, its configuration space the same')
out = sh('su dave -c "devctl dump %s 2>&1; echo RC=\\$?"' % EDU)
check('only root' in out and 'RC=1' in out, 'devctl dump: a user who is not root refused')

# 7. hwinfo
out = sh('hwinfo', 40)
print(out[-2500:])
check(re.search(r'%s\s+full\s+Intel 82574L \(QEMU e1000e\)\s+e1000e\s+running' % re.escape(E1K), out) is not None,
      'hwinfo: e1000e full, from the hardware database')
check(re.search(r'\s+none\s+Intel ICH9 SATA AHCI', out) is not None, 'hwinfo: the AHCI controller has no driver')
check(re.search(r'display\s+partial', out) is not None, 'hwinfo: the display is partial (the firmware\'s framebuffer)')
check('Processor' in out and 'Memory' in out and 'Disks' in out, 'hwinfo: processor, memory, disks')
out = sh('hwinfo --device %s' % E1K)
check('support   full' in out and 'its driver\'s last lines' in out, 'hwinfo --device: support and the driver\'s lines')
out = sh('hwinfo --json > /tmp/hw.json; wc -c /tmp/hw.json; cat /tmp/hw.json', 40)
try:
    js = json.loads(out[out.index('{'):out.rindex('}') + 1])
    check(len(js['devices']) >= 10 and js['system']['cpu']['cpus'] == 2, 'hwinfo --json parses (%d devices)' % len(js['devices']))
except Exception as e:
    check(False, 'hwinfo --json parses (%s)' % e)

# 8. The kernel's counts for a driver (AI7): its interrupts and DMA; the
# watchdog's limits on them (labtest, a profile's max_dma_kib)
out = sh('devctl %s; edutest -q; devctl %s' % (EDU, EDU), 30)
f = [int(x) for x in re.findall(r'device:\s+\d+ interrupts? \(fired (\d+) times\)', out)]
check(len(f) == 2 and f[1] > f[0], 'devctl: edu\'s interrupts counted (fired %s)' % f, out[-800:])
out = sh('devctl %s; devctl status --json | grep -c dma_bytes' % E1K)
m = re.search(r'device:\s+(\d+) interrupts? .* DMA (\d+) pinned ranges? \((\d+) KiB\)', out)
check(m is not None and int(m.group(1)) >= 1 and int(m.group(2)) >= 1 and int(m.group(3)) >= 1, 'devctl: e1000e\'s interrupts and pinned DMA (its rings)', out[-600:])
sh("printf '%s\\n' 'class = \"network\"' 'time_limit = \"5m\"' 'max_dma_kib = 1' '[[step]]' 'id = \"ready\"' 'name = \"Ready\"' 'kind = \"status\"' "
   "'pattern = \"ready\"' '[[step]]' 'id = \"steady\"' 'name = \"Steady\"' 'kind = \"watch\"' 'duration = \"10s\"' > /tmp/dma.toml; cp /bin/e1000e /tmp/e1000e-lim; chmod 755 /tmp/e1000e-lim")
out = sh('labtest --profile /tmp/dma.toml --device %s --candidate /tmp/e1000e-lim --emulated --json /tmp/lim.json; echo RC=$?; grep -A6 \'"counts": {\' /tmp/lim.json; grep -c \'"device": "%s"\' /tmp/lim.json' % (E1K, E1K), 60)
check(re.search(r'labtest: STOPPED: \d+ KiB of DMA pinned \(the profile\'s limit 1 KiB\)', out) is not None and 'labtest: skip steady' in out and 'RC=1' in out
      and 'is back: yes' in out and '"max_dma_kib": 1' in out and re.search(r'^1\r?$', out, re.M) is not None, 'labtest: over the profile\'s DMA limit, stopped, the system\'s driver back', out[-1200:])
out = sh("printf 'class = \"basic\"\\ntime_limit = \"1m\"\\nmax_interrupts_per_second = 0\\n[[step]]\\nid = \"a\"\\nname = \"A\"\\nkind = \"watch\"\\nduration = \"5s\"\\n' > /tmp/z.toml; "
         "labtest --profile /tmp/z.toml --device %s --candidate /tmp/e1000e-lim; echo RC=$?" % E1K)
check('max_interrupts_per_second: a whole number above 0' in out and 'RC=2' in out, 'labtest: a limit of 0 refused in the profile', out[-400:])

# 9. A USB device's driver by hand (AI0): the stick's usb-storage unbound,
# bound to a copy, restored
out = sh('lsusb -t')
U = re.search(r'usb-storage \((usb:\d+), running\)', out)
U = U.group(1) if U else 'usb:0'
out = sh('devctl unbind %s; sleep 2; devctl %s' % (U, U))
check(re.search(r'usb-storage\s+unbound', out) is not None, 'devctl unbind %s: the stick\'s driver stopped' % U)
out = sh('cp /bin/usb-storage /tmp/usbst-test; chmod 755 /tmp/usbst-test; devctl bind %s /tmp/usbst-test; sleep 3; devctl %s' % (U, U))
check(re.search(r'usbst-test\s+running', out) is not None and 'bound by hand' in out, 'devctl bind %s: a test build drives the stick' % U)
out = sh('devctl restore %s; sleep 4; devctl %s; lsblk' % (U, U))
check(re.search(r'usb-storage\s+running', out) is not None and 'program: /bin/usb-storage' in out and re.search(r'\bsda\b', out) is not None,
      'devctl restore %s: back to /bin/usb-storage, its disk there' % U)
out = sh('devctl events -n 12 | grep %s' % U)
check('unbound (stopped by hand)' in out and 'bound by hand to /tmp/usbst-test' in out and 'restored: /bin/usb-storage' in out, 'the USB binding\'s events')

if fails:
    print('run-lb1-test: %d checks failed' % fails)
    print(log()[-4000:])
    sys.exit(1)
PY
r=$?
[ $r = 0 ] && echo "run-lb1-test: all checks passed" || echo "run-lb1-test: some checks failed"
exit $r

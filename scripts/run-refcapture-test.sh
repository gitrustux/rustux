#!/bin/bash
# FoxLabs AI2b R1/R2's host test (docs/TESTS.md): tools/rx-refcapture.sh on
# a fake sysfs (RX_SYSFS, RX_PROC: an e1000e whose BAR 0 is a file, its
# configuration space with a PCIe serial number; an RTL8125 (r8169) whose
# BAR 2 cannot be opened, as CONFIG_IO_STRICT_DEVMEM refuses), then
# diagcompare between the capture and a Rustica report made the way
# diagreport --registers makes one. Checks:
#   the capture: registers.json with e1000e's STATUS read from the BAR, its
#     MAC "private" left out, the serial number zeros in its configuration
#     space; r8169's registers "blocked" and the note about iomem=relaxed;
#     a codec from /proc/asound; manifest.json lists the files; a .tar.gz
#   --no-redact: the MAC and the serial number kept
#   diagcompare: STATUS differs, the noise register apart, PCIe Link
#     Control differs (ASPM), a BAR as noise, the serial never compared;
#     the RTL8125 only in A; --json parses
# Needs python3 and cargo (diagcompare is built for the host). Exit 0 if all
# is well.
#
#   scripts/run-refcapture-test.sh
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
T=$(mktemp -d)
trap 'chmod -R u+rwx "$T" 2>/dev/null; rm -rf "$T"' EXIT
export PATH=$HOME/opt/bin:$PATH

(cd userspace/rust/rustica-apps && cargo build -q --target x86_64-unknown-linux-gnu --target-dir ../../build/apps-host --bin diagcompare)
DC=$ROOT/userspace/build/apps-host/x86_64-unknown-linux-gnu/debug/diagcompare

python3 - "$T" <<'EOF'
import os, struct, sys
T = sys.argv[1]
S = T + '/sys'
def cfg(vendor, device, lnkctl, serial):
    c = bytearray(4096)
    struct.pack_into('<HH', c, 0, vendor, device)
    c[6] = 0x10
    struct.pack_into('<I', c, 0x10, 0xfebc0000)
    c[0x34] = 0x40
    c[0x40], c[0x41] = 0x01, 0x50            # PM -> PCIe
    c[0x50], c[0x51] = 0x10, 0x00
    struct.pack_into('<H', c, 0x60, lnkctl)  # Link Control
    struct.pack_into('<I', c, 0x100, 0x00010003)   # the DSN, the last
    c[0x104:0x10c] = serial
    return bytes(c)
def dev(where, vendor, device, drv, c, bar, regs, net):
    d = '%s/devices/pci0000:00/%s' % (S, where)
    os.makedirs(d)
    os.makedirs('%s/bus/pci/devices' % S, exist_ok=True)
    os.symlink(d, '%s/bus/pci/devices/%s' % (S, where))
    os.makedirs('%s/bus/pci/drivers/%s' % (S, drv), exist_ok=True)
    os.symlink('%s/bus/pci/drivers/%s' % (S, drv), d + '/driver')
    open(d + '/vendor', 'w').write('0x%04x\n' % vendor)
    open(d + '/device', 'w').write('0x%04x\n' % device)
    open(d + '/config', 'wb').write(c)
    open(d + '/resource', 'w').write(''.join('0x%016x 0x%016x 0x%016x\n' % ((0xfebc0000, 0xfebdffff, 0x40200) if k == bar else (0, 0, 0)) for k in range(6)))
    b = bytearray(0x20000)
    for off, v in regs.items():
        struct.pack_into('<I', b, off, v)
    open('%s/resource%d' % (d, bar), 'wb').write(b)
    os.makedirs('%s/net/%s' % (d, net))
    return d
dev('0000:00:03.0', 0x8086, 0x10d3, 'e1000e', cfg(0x8086, 0x10d3, 0x0042, b'\x11\x22\x33\x44\x55\x66\x77\x88'), 0,
    {0x8: 0x80080783, 0x2818: 0x10, 0x5400: 0x12005452, 0x5404: 0x80005634}, 'eth7')
d = dev('0000:05:00.0', 0x10ec, 0x8125, 'r8169', cfg(0x10ec, 0x8125, 0x0040, bytes(8)), 2, {0x0: 0x12345678}, 'eth8')
os.chmod(d + '/resource2', 0)   # (as CONFIG_IO_STRICT_DEVMEM refuses a BAR its driver holds)
os.makedirs(T + '/proc/asound/card0')
open(T + '/proc/asound/card0/codec#0', 'w').write('Codec: Realtek ALC897\nVendor Id: 0x10ec0897\n')
open(T + '/proc/cmdline', 'w').write('quiet splash\n')
EOF

fails=0
check() { if eval "$2"; then echo "  ok   $1"; else echo "  FAIL $1"; fails=$((fails + 1)); fi; }

mkdir "$T/out" "$T/out2"
RX_SYSFS=$T/sys RX_PROC=$T/proc tools/rx-refcapture.sh --regs files/usr/share/hwdb/regs --out "$T/out" > "$T/log" 2>&1 || true
cat "$T/log"
D=$(ls -d "$T"/out/rustica-linuxref-*/ | head -n1)
J=$D/hardware/registers.json
py() { python3 -I -c "import json,sys; d=json.load(open('$J')); e=[x for x in d if x['driver']=='e1000e'][0]; r=[x for x in d if x['driver']=='r8169'][0]; reg=lambda dv,n:[x for x in dv['registers'] if x['name']==n][0]; sys.exit(0 if ($1) else 1)"; }
check 'the capture: a folder and its .tar.gz' '[ -f "$J" ] && ls "$T"/out/rustica-linuxref-*.tar.gz >/dev/null'
check 'e1000e: STATUS read from its BAR (0x80080783)' "py \"reg(e,'STATUS')['value']=='80080783'\""
check 'e1000e: RAL0 (private) left out' "py \"reg(e,'RAL0')['value'] is None\""
check 'e1000e: its serial number zeros in the configuration space' "py \"e['serial_hidden'] and e['config'][0x104*2:0x10c*2]=='0'*16 and e['rustica_driver']=='e1000e'\""
check 'r8169: its registers blocked, rtl8125.regs used' "py \"r['rustica_driver']=='rtl8125' and 'blocked' in reg(r,'MAC0').get('error','')\""
check 'the manifest notes iomem=relaxed' 'grep -q "iomem=relaxed" "$D/manifest.json"'
check 'the manifest lists the files (made_by rx-refcapture)' 'grep -q "\"hardware/registers.json\"" "$D/manifest.json" && grep -q "rx-refcapture" "$D/manifest.json"'
check 'audio/codecs.txt from /proc/asound' 'grep -q "ALC897" "$D/audio/codecs.txt"'
check 'the command line from /proc' 'grep -q "quiet splash" "$D/system/system.txt"'

RX_SYSFS=$T/sys RX_PROC=$T/proc tools/rx-refcapture.sh --regs files/usr/share/hwdb/regs --out "$T/out2" --no-redact --no-pack > /dev/null 2>&1 || true
J2=$(ls -d "$T"/out2/rustica-linuxref-*/)hardware/registers.json
check '--no-redact: the MAC and the serial number kept' "python3 -I -c \"import json,sys; e=json.load(open('$J2'))[0]; sys.exit(0 if [x for x in e['registers'] if x['name']=='RAL0'][0]['value']=='12005452' and e['config'][0x104*2:0x10c*2]=='1122334455667788' else 1)\""

# A Rustica report, as diagreport --registers writes it (devctl dump --json)
R=$T/rustica-diag-test-1
mkdir -p "$R/hardware"
python3 -I - "$J" "$R" <<'EOF'
import json, sys
d = [x for x in json.load(open(sys.argv[1])) if x['driver'] == 'e1000e'][0]
c = bytearray.fromhex(d['config'])
c[0x60] = 0x40                         # ASPM off (Link Control)
c[0x10:0x14] = bytes.fromhex('0000c0fe')   # another BAR address
c[0x104:0x10c] = bytes(8)
regs = []
for r in d['registers']:
    r = dict(r)
    r.pop('error', None)
    if r['name'] == 'STATUS':
        r['value'] = '80080780'
    if r['name'] == 'RDT':
        r['value'] = '00000099'
    regs.append(r)
out = [{'where': '00:03.0', 'vendor': '8086', 'device': '10d3', 'driver': 'e1000e', 'linux': 'e1000e', 'registers': regs, 'serial_hidden': True, 'config': c.hex()}]
json.dump(out, open(sys.argv[2] + '/hardware/registers.json', 'w'))
json.dump({'format': 1, 'made_by': 'diagreport (FoxLabs)', 'version': '0.2.63', 'notes': []}, open(sys.argv[2] + '/manifest.json', 'w'))
EOF
(cd "$T" && tar -czf rustica-diag-test-1.tar.gz rustica-diag-test-1)
TGZ=$(ls "$T"/out/rustica-linuxref-*.tar.gz)
"$DC" "$TGZ" "$T/rustica-diag-test-1.tar.gz" > "$T/cmp" 2>&1 || true
cat "$T/cmp"
check 'diagcompare: STATUS differs' 'grep -Eq "^    STATUS +bar0\+0x0008 +A 0x80080783 +B 0x80080780" "$T/cmp"'
check 'diagcompare: PCIe Link Control differs (0x0042 / 0x0040)' 'grep -Eq "PCI Express: Link Control .*A 0x0042 +B 0x0040" "$T/cmp"'
check 'diagcompare: RDT and BAR0 listed as noise' 'sed -n "/noise (differs/,\$p" "$T/cmp" | grep -q "RDT" && sed -n "/noise (differs/,\$p" "$T/cmp" | grep -q "BAR0"'
check 'diagcompare: the serial number never compared' '! grep -q "Device Serial Number" "$T/cmp"'
check 'diagcompare: the RTL8125 only in A' 'sed -n "/only in A/,\$p" "$T/cmp" | grep -q "10ec:8125"'
check 'diagcompare --json parses' "\"$DC\" --json \"$TGZ\" \"$R\" | python3 -I -c 'import json,sys; d=json.load(sys.stdin); sys.exit(0 if d[\"devices\"][0][\"id\"]==\"8086:10d3\" else 1)'"
"$DC" "$TGZ" "$T/nothing" > "$T/err" 2>&1 && rc=0 || rc=$?
check 'diagcompare: a report without registers.json: exit 1, says so' '[ $rc = 1 ] && grep -q "registers.json" "$T/err"'

if [ $fails = 0 ]; then echo "run-refcapture-test: all checks passed"; else echo "run-refcapture-test: $fails checks failed"; exit 1; fi

#!/bin/bash
# Copyright 2026 The Rustux Authors
#
# Use of this source code is governed by a MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT
#
# rx-refcapture.sh: the Linux reference capture (FoxLabs AI2b, R1;
# docs/LAB.md "Comparing with Linux"). Run as root on Linux (a live USB) on
# the computer whose devices Rustica gets wrong; it writes what Linux
# knows about them, in the format of Rustica's diagnostic reports, so that
# `diagcompare LINUX.tar.gz RUSTICA.tar.gz` can put the two side by side:
#
#   system/system.txt       uname, os-release, the command line, the board's
#                           names (/sys/class/dmi/id, never its serials)
#   hardware/lspci.txt      lspci -nnvvv -k
#   hardware/lspci-x.txt    lspci -xxxx (the configuration spaces)
#   hardware/registers.json the same registers devctl dump reads
#   hardware/registers.txt  (the lists in /usr/share/hwdb/regs, matched by
#                           the "linux" line to the Linux driver), as
#                           devctl dump --json writes them
#   hardware/lsusb.txt      lsusb -v
#   hardware/edid-NAME.txt  each connector's EDID in hex (edid-decode too)
#   hardware/firmware.txt   the firmware files the drivers ask for
#   drivers/ethtool-IF.txt  ethtool -i, -d, -S (and phytool) for each
#                           network card
#   audio/                  /proc/asound's codecs, alsa-info
#   acpi/acpidump.txt       acpidump
#   logs/dmesg.txt          dmesg
#   manifest.json           as diagreport's (made_by "rx-refcapture")
#
# then packed as rustica-linuxref-DATE.tar.gz. Before anything is written,
# the same values as diagreport's are replaced (MAC addresses keep their
# maker's half; public IPv4 and IPv6 addresses, the host name, people's
# account names and e-mail addresses become placeholders), and so are
# serial numbers: the PCIe Device Serial Number (lspci, the configuration
# space), USB iSerial, the EDID's serial; a register list's "private"
# registers are left out. Nothing is sent: you choose what to do with the
# file.
#
# Registers are read through /sys/bus/pci/devices/X/resourceN. A kernel
# built with CONFIG_IO_STRICT_DEVMEM (most are) refuses a BAR its driver
# holds: those registers say so, and the manifest's notes suggest booting
# with iomem=relaxed. For r8169 (RTL8125) the first 256 bytes then come from
# ethtool -d raw instead.
#
# Usage:
#   sudo tools/rx-refcapture.sh [--regs DIR] [--out DIR] [--no-redact] [--no-pack]
#
#   --regs DIR    the register lists (default: the first of
#                 ../files/usr/share/hwdb/regs next to this script, ./regs,
#                 /usr/share/hwdb/regs): copy that folder to the stick too
#   --out DIR     where the folder and the .tar.gz go (default: .)
#
# Needs python3. lspci, lsusb, ethtool, acpidump, edid-decode, alsa-info
# and phytool are used when installed (their absence is noted).
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
REGS=""
OUT=.
REDACT=1
PACK=1
while [ $# -gt 0 ]; do
    case "$1" in
        --regs) REGS="$2"; shift 2 ;;
        --out) OUT="$2"; shift 2 ;;
        --no-redact) REDACT=0; shift ;;
        --no-pack) PACK=0; shift ;;
        -h|--help) sed -n '/^# Usage:/,/^# Needs/p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "rx-refcapture: unknown: $1" >&2; exit 2 ;;
    esac
done
if [ -z "$REGS" ]; then
    for d in "$HERE/../files/usr/share/hwdb/regs" "$PWD/regs" /usr/share/hwdb/regs; do
        if [ -d "$d" ]; then REGS=$d; break; fi
    done
fi
# (RX_SYSFS, RX_PROC: a fake tree, for scripts/run-refcapture-test.sh)
if [ -z "${RX_SYSFS:-}" ] && [ "$(id -u)" != 0 ]; then
    echo "rx-refcapture: run it as root (sudo): the registers and most of the configuration space are root's" >&2
    exit 1
fi
command -v python3 >/dev/null || { echo "rx-refcapture: needs python3" >&2; exit 1; }
mkdir -p "$OUT"
exec python3 -I - "$REGS" "$OUT" "$REDACT" "$PACK" <<'PYEOF'
import glob, ipaddress, json, mmap, os, pwd, re, shutil, socket, struct, subprocess, sys, tarfile, time

REGS, OUT, REDACT, PACK = sys.argv[1], sys.argv[2], sys.argv[3] == '1', sys.argv[4] == '1'
SYS = os.environ.get('RX_SYSFS', '/sys')
PROC = os.environ.get('RX_PROC', '/proc')
date = time.strftime('%Y%m%d-%H%M')
n = 1
while os.path.exists(os.path.join(OUT, 'rustica-linuxref-%s-%d' % (date, n))):
    n += 1
NAME = 'rustica-linuxref-%s-%d' % (date, n)
DIR = os.path.join(OUT, NAME)
os.makedirs(DIR)
files, notes = [], []

# ---- redaction (diagreport's rules, rustica_apps::diag::Redactor) ----
class Redactor:
    def __init__(self):
        self.map, self.counts, self.names = {}, {}, []
        try:
            for p in pwd.getpwall():
                if p.pw_uid >= 1000 and p.pw_uid < 65534:
                    self.add(p.pw_name, 'user')
        except Exception:
            pass
        for u in (os.environ.get('SUDO_USER'), os.environ.get('USER')):
            if u:
                self.add(u, 'user')
        self.add(socket.gethostname().split('.')[0], 'host')
        self.names.sort(key=lambda x: -len(x[0]))
    def add(self, v, kind):
        if v and len(v) >= 3 and v not in ('root', 'rustica', 'localhost', 'ubuntu', 'live', 'user') and all(v != x for x, _ in self.names):
            self.names.append((v, kind))
    def ph(self, v, kind):
        if v not in self.map:
            self.counts[kind] = self.counts.get(kind, 0) + 1
            self.map[v] = '%s%d' % (kind if kind not in ('public-ip', 'ipv6', 'link-ipv6') else kind + ('' if kind == 'public-ip' else '-'), self.counts[kind])
        return self.map[v]
    def count(self, kind):
        self.counts[kind + '-seen'] = self.counts.get(kind + '-seen', 0) + 1
    def apply(self, t):
        def mac(m):
            s = m.group(0).lower()
            if s in ('00:00:00:00:00:00', 'ff:ff:ff:ff:ff:ff'):
                return m.group(0)
            return m.group(0)[:9] + self.ph(s, 'mac')
        t = re.sub(r'(?<![0-9A-Fa-f:.])(?:[0-9A-Fa-f]{2}:){5}[0-9A-Fa-f]{2}(?![0-9A-Fa-f:])', mac, t)
        def ip4(m):
            try:
                a = ipaddress.IPv4Address(m.group(0))
            except ValueError:
                return m.group(0)
            if a.is_private or a.is_loopback or a.is_link_local or a.is_multicast or a.is_unspecified or str(a) in ('1.1.1.1', '1.0.0.1', '8.8.8.8', '8.8.4.4', '9.9.9.9'):
                return m.group(0)
            return self.ph(m.group(0), 'public-ip')
        t = re.sub(r'(?<![0-9.])(?:\d{1,3}\.){3}\d{1,3}(?![0-9.])', ip4, t)
        def ip6(m):
            s = m.group(0)
            try:
                a = ipaddress.IPv6Address(s)
            except ValueError:
                return s
            if a.is_loopback or a.is_unspecified:
                return s
            return self.ph(s.lower(), 'link-ipv6' if a.is_link_local else 'ipv6')
        # (candidates with two colons or more, kept only if they parse:
        # not 00:1f.3, not a time of day)
        t = re.sub(r'(?<![0-9A-Za-z:.])[0-9A-Fa-f]*:[0-9A-Fa-f]*:[0-9A-Fa-f:]*(?![0-9A-Za-z:])', ip6, t)
        t = re.sub(r'[A-Za-z0-9._+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}', lambda m: self.ph(m.group(0), 'email'), t)
        # serials: the PCIe DSN as lspci shows it, USB iSerial, "Serial Number"
        t = re.sub(r'(Device Serial Number )([0-9a-fA-F-]+)', lambda m: m.group(1) + self.ph(m.group(2), 'serial'), t)
        t = re.sub(r'(iSerial\s+\d+ )(\S.*)', lambda m: m.group(1) + self.ph(m.group(2), 'serial'), t)
        t = re.sub(r'((?<!Device )(?:Serial Number|Serial number|serial number):?[ \t]*)(\S[^\n]*)', lambda m: m.group(1) + self.ph(m.group(2).strip(), 'serial'), t)
        for v, kind in self.names:
            t = re.sub(r'(?<![A-Za-z0-9_])' + re.escape(v) + r'(?![A-Za-z0-9_])', lambda m, v=v, kind=kind: self.ph(v, kind), t)
        return t

red = Redactor() if REDACT else None

def put(rel, text, binary=False):
    p = os.path.join(DIR, rel)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    if not binary and red:
        text = red.apply(text)
    with open(p, 'wb' if binary else 'w') as f:
        f.write(text)
    files.append(rel)

def run(*cmd, timeout=60):
    if not shutil.which(cmd[0]):
        return None
    try:
        r = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=timeout)
        return r.stdout.decode('utf-8', 'replace')
    except Exception as e:
        return '(%s: %s)\n' % (cmd[0], e)

missing = []
def put_cmd(rel, *cmd, timeout=60):
    t = run(*cmd, timeout=timeout)
    if t is None:
        missing.append(cmd[0])
        return None
    put(rel, t)
    return t

def read(p, default=''):
    try:
        with open(p) as f:
            return f.read()
    except OSError:
        return default

# ---- system ----
s = (run('uname', '-a') or '') + read('/etc/os-release') + 'command line: ' + read(PROC + '/cmdline')
for k in ('sys_vendor', 'product_name', 'board_vendor', 'board_name', 'bios_vendor', 'bios_version', 'bios_date'):
    v = read(SYS + '/class/dmi/id/' + k).strip()
    if v:
        s += '%s: %s\n' % (k, v)
put('system/system.txt', s)

# ---- PCI ----
put_cmd('hardware/lspci.txt', 'lspci', '-nnvvv', '-k')
lx = run('lspci', '-xxxx')
if lx is not None:
    put('hardware/lspci-x.txt', lx)   # (its DSN bytes: below, the same as devctl's)

def regs_lists():
    out = {}
    for f in sorted(glob.glob(os.path.join(REGS, '*.regs'))) if REGS else []:
        name = os.path.basename(f)[:-5]
        linux, regs = [], []
        for line in open(f):
            if line.startswith('#') or not line.strip():
                continue
            w = line.split()
            if w[0] == 'linux':
                linux = w[1:]
                continue
            if len(w) >= 4:
                regs.append({'bar': int(w[0]), 'offset': int(w[1], 16), 'width': int(w[2]), 'name': w[3], 'flags': ' '.join(w[4:])})
        for l in linux:
            out[l] = (name, linux, regs)
    return out

lists = regs_lists()
if not REGS:
    notes.append('no register lists (--regs DIR: files/usr/share/hwdb/regs): no registers read')

def hide_dsn(cfg):
    """The PCIe Device Serial Number (extended capability 3): zeros"""
    cfg, off, hidden = bytearray(cfg), 0x100, False
    for _ in range(64):
        if off + 12 > len(cfg) or off == 0:
            break
        h = struct.unpack_from('<I', cfg, off)[0]
        if h in (0, 0xffffffff):
            break
        if h & 0xffff == 3:
            cfg[off + 4:off + 12] = bytes(8)
            hidden = True
        nxt = h >> 20
        if nxt <= off:
            break
        off = nxt
    return bytes(cfg), hidden

def read_reg(dev, r):
    """A register through resourceN: (value, None) or (None, why)"""
    p = '%s/resource%d' % (dev, r['bar'])
    if not os.path.exists(p):
        return None, 'no such BAR'
    try:
        res = read(dev + '/resource').split('\n')[r['bar']].split()
        if res and int(res[2], 16) & 0x100:   # IORESOURCE_IO
            return None, 'an I/O BAR'
    except (IndexError, ValueError):
        pass
    size = os.path.getsize(p)
    if r['offset'] + r['width'] // 8 > size:
        return None, 'past its BAR'
    page = r['offset'] & ~(mmap.PAGESIZE - 1)
    try:
        fd = os.open(p, os.O_RDONLY | os.O_SYNC)
    except OSError as e:
        return None, 'blocked (%s): boot with iomem=relaxed' % e.strerror
    try:
        mm = mmap.mmap(fd, min(mmap.PAGESIZE, size - page), mmap.MAP_SHARED, mmap.PROT_READ, offset=page)
    except (OSError, ValueError) as e:
        os.close(fd)
        return None, 'blocked (%s): boot with iomem=relaxed' % (getattr(e, 'strerror', None) or e)
    try:
        o = r['offset'] - page
        mv = memoryview(mm)
        # one access of the register's width (an aligned load)
        fmt = {8: 'B', 16: 'H', 32: 'I'}[r['width']]
        v = mv.cast(fmt)[o // (r['width'] // 8)]
        mv.release()
        return v, None
    finally:
        mm.close()
        os.close(fd)

def ethtool_raw(ifname):
    """r8169: ethtool -d raw is its MMIO 0x00-0xff"""
    if not shutil.which('ethtool'):
        return None
    try:
        b = subprocess.run(['ethtool', '-d', ifname, 'raw', 'on'], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=20).stdout
        return b if len(b) >= 256 else None
    except Exception:
        return None

dumps, txt, blocked = [], '', False
for dev in sorted(glob.glob(SYS + '/bus/pci/devices/*')):
    where = os.path.basename(dev)
    short = where[5:] if where.startswith('0000:') else where
    drv = os.path.basename(os.path.realpath(dev + '/driver')) if os.path.exists(dev + '/driver') else ''
    if drv not in lists:
        continue
    name, linux, regs = lists[drv]
    vendor = read(dev + '/vendor').strip().replace('0x', '')
    device = read(dev + '/device').strip().replace('0x', '')
    try:
        with open(dev + '/config', 'rb') as f:
            cfg = f.read()
    except OSError:
        cfg = b''
    cfg, hidden = hide_dsn(cfg) if REDACT else (cfg, False)
    ifs = sorted(os.listdir(dev + '/net')) if os.path.isdir(dev + '/net') else []
    raw = None
    out = []
    for r in regs:
        priv = 'private' in r['flags'].split()
        v, why = read_reg(dev, r)
        if v is None and why and why.startswith('blocked') and drv == 'r8169' and r['bar'] in (0, 2) and r['offset'] + r['width'] // 8 <= 256 and ifs:
            raw = raw if raw is not None else ethtool_raw(ifs[0]) or b''
            if len(raw) >= 256:
                v, why = int.from_bytes(raw[r['offset']:r['offset'] + r['width'] // 8], 'little'), None
                r = dict(r, source='ethtool -d raw')
        if why and why.startswith('blocked'):
            blocked = True
        e = {'name': r['name'], 'bar': r['bar'], 'offset': '%x' % r['offset'], 'width': r['width'], 'flags': r['flags']}
        if 'source' in r:
            e['source'] = r['source']
        if why:
            e['error'] = why
        elif priv and REDACT:
            e['value'] = None
        else:
            e['value'] = '%0*x' % (r['width'] // 4, v)
        out.append(e)
    dumps.append({'where': short, 'vendor': vendor, 'device': device, 'driver': drv, 'rustica_driver': name,
                  'linux': ' '.join(linux), 'interfaces': ifs, 'registers': out, 'serial_hidden': hidden, 'config': cfg.hex()})
    txt += 'device %s %s:%s, Linux driver %s; registers from %s.regs\n' % (short, vendor, device, drv, name)
    for e in out:
        val = '(%s)' % e['error'] if 'error' in e else '(private)' if e.get('value') is None else '0x' + e['value']
        txt += '  %-22s bar%u+0x%04x %2u  %-12s %s%s\n' % (e['name'], e['bar'], int(e['offset'], 16), e['width'], val, e['flags'], ' (ethtool -d raw)' if 'source' in e else '')
    txt += 'configuration space (%d bytes%s)\n\n' % (len(cfg), '; its serial number zeros' if hidden else '')
if dumps:
    # (registers.json: not through the redactor; its values are hex, the
    # private ones already left out)
    p = os.path.join(DIR, 'hardware/registers.json')
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, 'w') as f:
        json.dump(dumps, f, indent=1)
        f.write('\n')
    files.append('hardware/registers.json')
    put('hardware/registers.txt', txt)
elif REGS:
    notes.append('no device here has a driver that a register list names (%s)' % ', '.join(sorted(lists)))
if blocked:
    notes.append('some registers were blocked (CONFIG_IO_STRICT_DEVMEM): boot Linux with iomem=relaxed and run it again')

if lx is not None and REDACT:
    # lspci -xxxx's DSN bytes, as above (the redactor saw only text)
    t = open(os.path.join(DIR, 'hardware/lspci-x.txt')).read()
    blocks = re.split(r'(?m)^(?=[0-9a-f]{2,4}:[0-9a-f]{2}\.[0-9a-f] )', t)
    outb = []
    for b in blocks:
        rows = re.findall(r'(?m)^([0-9a-f]{3}): ((?:[0-9a-f]{2} ?){16})$', b)
        if len(rows) >= 32:
            cfg = bytearray()
            for _, hx in rows:
                cfg += bytes.fromhex(hx.replace(' ', ''))
            new, hidden = hide_dsn(bytes(cfg))
            if hidden:
                for k, (o, hx) in enumerate(rows):
                    nh = ' '.join('%02x' % x for x in new[k * 16:k * 16 + 16])
                    b = b.replace('%s: %s' % (o, hx), '%s: %s' % (o, nh), 1)
        outb.append(b)
    with open(os.path.join(DIR, 'hardware/lspci-x.txt'), 'w') as f:
        f.write(''.join(outb))

# ---- network cards ----
for net in sorted(glob.glob(SYS + '/class/net/*')):
    ifn = os.path.basename(net)
    if not os.path.exists(net + '/device') or ifn == 'lo':
        continue
    t = ''
    for args in (['-i'], ['-d'], ['-S'], [], ['--show-eee'], ['-k']):
        o = run('ethtool', *args, ifn)
        if o is None:
            break
        t += '== ethtool %s %s ==\n%s\n' % (' '.join(args), ifn, o)
    if shutil.which('phytool'):
        for a in (0, 1):
            t += '== phytool print %s/%d ==\n%s\n' % (ifn, a, run('phytool', 'print', '%s/%d' % (ifn, a)))
    if t:
        put('drivers/ethtool-%s.txt' % ifn, t)
if not shutil.which('ethtool'):
    missing.append('ethtool')

# ---- firmware: what the drivers ask for ----
fw = ''
drivers = sorted({os.path.basename(os.path.realpath(d)) for d in glob.glob(SYS + '/bus/pci/devices/*/driver')})
for d in drivers:
    o = run('modinfo', '-F', 'firmware', d)
    if o and o.strip():
        fw += '%s:\n%s\n' % (d, ''.join('  ' + l + '\n' for l in o.split('\n') if l))
dm = run('dmesg') or ''
fw += 'the kernel log\'s lines about firmware:\n' + ''.join(l + '\n' for l in dm.split('\n') if 'firmware' in l.lower())
put('hardware/firmware.txt', fw)

# ---- USB, displays, audio, ACPI, the log ----
put_cmd('hardware/lsusb.txt', 'lsusb', '-v', timeout=60)
for e in sorted(glob.glob(SYS + '/class/drm/*/edid')):
    try:
        b = bytearray(open(e, 'rb').read())
    except OSError:
        continue
    if not b:
        continue
    conn = os.path.basename(os.path.dirname(e))
    if REDACT and len(b) >= 128:
        b[12:16] = bytes(4)                  # the serial number
        for d in range(54, 126, 18):         # a descriptor 0xff: its serial string
            if b[d:d + 3] == b'\0\0\0' and b[d + 3] == 0xff:
                b[d + 5:d + 18] = b'\n' + b' ' * 12
        # (its checksum: made right again)
        b[127] = (256 - sum(b[:127]) % 256) % 256
        red.count('edid-serial')
    t = ''.join('%04x: %s\n' % (k, ' '.join('%02x' % x for x in b[k:k + 16])) for k in range(0, len(b), 16))
    dec = None
    if shutil.which('edid-decode'):
        try:
            dec = subprocess.run(['edid-decode'], input=bytes(b), stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=20).stdout.decode('utf-8', 'replace')
        except Exception:
            dec = None
    put('hardware/edid-%s.txt' % conn, t + ('\n' + dec if dec else ''))
codecs = ''
for c in sorted(glob.glob(PROC + '/asound/card*/codec#*')):
    codecs += '== %s ==\n%s\n' % (c[len(PROC):], read(c))
if codecs:
    put('audio/codecs.txt', codecs)
for a in ('alsa-info', 'alsa-info.sh'):
    if shutil.which(a):
        put_cmd('audio/alsa-info.txt', a, '--stdout', '--no-upload', timeout=120)
        break
else:
    missing.append('alsa-info')
put_cmd('acpi/acpidump.txt', 'acpidump', timeout=120)
put('logs/dmesg.txt', dm)

if missing:
    notes.append('not installed, so left out: ' + ', '.join(sorted(set(missing))))

# ---- manifest ----
man = {'format': 1, 'made_by': 'rx-refcapture (Linux)', 'topic': 'all', 'device': '', 'date': date,
       'version': 'Linux ' + (run('uname', '-r') or '').strip(),
       'files': [{'path': f, 'bytes': os.path.getsize(os.path.join(DIR, f))} for f in sorted(set(files))],
       'redacted': {k: v for k, v in red.counts.items()} if red else False,
       'redaction_rules': "MAC addresses keep their maker's half; public IPv4 and all IPv6 addresses, user and host names, e-mail addresses and serial numbers are replaced, the same value by the same placeholder; private IPv4 addresses stay; private registers left out",
       'notes': notes, 'review': []}
with open(os.path.join(DIR, 'manifest.json'), 'w') as f:
    json.dump(man, f, indent=2)
    f.write('\n')
print(DIR)
if PACK:
    t = DIR + '.tar.gz'
    with tarfile.open(t, 'w:gz') as tf:
        tf.add(DIR, arcname=NAME)
    print(t)
for n_ in notes:
    print('note: ' + n_, file=sys.stderr)
PYEOF

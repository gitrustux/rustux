#!/bin/bash
# The site suite every night (FoxLabs AI2b R5, 2026-12-22; docs/LAB.md "The
# site suite every night"): the build's browser opens the suite's sites in
# QEMU (the desktop, `foxlabs --run-suite`), and what it found is compared
# with the last run's:
#   - each screenshot, in a grid of 4 x 4 regions: a region where more than
#     5% of the pixels changed (by more than 48 of 255) is named;
#   - the page's own errors (`browser: page error` lines, numbers aside)
#     that were not there before;
#   - a load more than 1.5 times and 2 s slower, a page that stopped
#     loading, a crash.
# OUT/baseline holds the last run whole (report, logs, screenshots, the
# results as JSON); OUT/DATE/summary.txt the differences, with only the
# sites that differ kept beside it (NN.png, NN-before.png, NN.log); then
# tonight's run becomes the baseline. The first run only makes the baseline.
#
# With --rules FILE, each site may have rules of its own, checked on every
# run, the first one too (2026-12-22, FoxLabs AI2):
#   # a comment
#   URL  RULE...            (a URL ending in * is every address it starts)
# RULE is: loads (it must load); load<=SECS; no-crash; page-errors<=N
# (no-page-errors is page-errors<=0); ignore-errors=REGEX (page errors it
# matches count for nothing, here and in the comparison); ignore-screen=
# REGION,... (regions such as top-right or lower-centre-left that change
# by themselves, an advert's or a clock's: left out of the comparison). A
# rule that fails is named in the summary as "fails its rule".
#
# Usage:
#   scripts/run-site-suite.sh [--kernel KERNEL.efi] [--sites FILE] [--secs N]
#                             [--out DIR] [--pixels PERCENT] [--rules FILE]
#
#   --kernel   the build to test (default target/x86_64-unknown-uefi/release/rustux.efi)
#   --sites    one address a line (default: FoxLabs' own list, the sites
#              the owner uses: it needs the internet)
#   --secs     each site's time (default 40)
#   --out      where the runs go (default ~/site-suite)
#   --rules    each site's own rules (above)
#
# Exit status: 0 nothing differs (or the first run), 1 something differs
# (cron mails the output), 2 the run itself failed. On the rxdev account,
# every night (crontab -e; the build made before it, e.g. by release.sh):
#   17 4 * * * cd ~/work/rustux && scripts/run-site-suite.sh --kernel PATH >> ~/site-suite/cron.log 2>&1
#
# Needs qemu-system-x86_64, OVMF, mtools, python3.
set -u
cd "$(dirname "$0")/.."
EFI=target/x86_64-unknown-uefi/release/rustux.efi
SITES=""
SECS=40
OUT=$HOME/site-suite
PIXELS=5
RULES=/dev/null
while [ $# -gt 0 ]; do
    case "$1" in
        --kernel) EFI=$2; shift 2 ;;
        --sites) SITES=$2; shift 2 ;;
        --secs) SECS=$2; shift 2 ;;
        --out) OUT=$2; shift 2 ;;
        --pixels) PIXELS=$2; shift 2 ;;
        --rules) RULES=$2; shift 2 ;;
        -h|--help) sed -n '/^# Usage:/,/^# Needs/p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "run-site-suite: unknown: $1" >&2; exit 2 ;;
    esac
done
[ -f "$EFI" ] || { echo "run-site-suite: no $EFI (build it first)"; exit 2; }
HERE=$PWD/scripts
python3 -I "$HERE/site-suite-rules.py" "$RULES" || exit 2
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "run-site-suite: OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy mkfs.fat python3; do
    command -v $t >/dev/null || { echo "run-site-suite: $t is needed"; exit 2; }
done
mkdir -p "$OUT"
W=$(mktemp -d)
trap '[ -f "$W/qemu.pid" ] && kill $(cat "$W/qemu.pid") 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
echo desktop nowelcome > "$W/cmdline.txt"
mcopy -i "$W/boot.img" "$W/cmdline.txt" ::/EFI/BOOT/cmdline.txt
# The disk the results come back on (and the list goes in on)
truncate -s 64M "$W/out.img"; mkfs.fat -n SUITEOUT "$W/out.img" >/dev/null
NSITES=12
if [ -n "$SITES" ]; then
    [ -f "$SITES" ] || { echo "run-site-suite: no $SITES"; exit 2; }
    mcopy -i "$W/out.img" "$SITES" ::/sites.txt
    NSITES=$(grep -cv '^\s*\(#\|$\)' "$SITES")
fi

qemu-system-x86_64 -machine q35 -m 2G -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw \
    -drive file="$W/out.img",format=raw,if=virtio -display none -debugcon file:"$W/console.log" -no-reboot \
    -monitor unix:"$W/mon",server,nowait -nic user,model=virtio-net-pci \
    >/dev/null 2>&1 &
echo $! > "$W/qemu.pid"
python3 - "$W" "$SECS" "$NSITES" "$([ -n "$SITES" ] && echo given)" <<'PY'
import re, socket, sys, time
W, SECS, N, GIVEN = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4] == 'given'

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
    time.sleep(0.05)
    s.close()

NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', '>': 'shift-dot', '<': 'shift-comma',
         '&': 'shift-7', '=': 'equal', '|': 'shift-backslash', '_': 'shift-minus', '"': 'shift-apostrophe', "'": 'apostrophe',
         ':': 'shift-semicolon', ',': 'comma', '$': 'shift-4', '*': 'shift-8', '(': 'shift-9', ')': 'shift-0', '+': 'shift-equal'}

def type_(t):
    for ch in t:
        mon('sendkey ' + ('shift-' + ch.lower() if ch.isupper() else ch if ch.isalnum() else NAMES[ch]))

def wait(pat, t, start=0):
    end = time.time() + t
    while time.time() < end:
        m = re.search(pat, log()[start:])
        if m:
            return m
        time.sleep(0.5)
    return None

def console(cmd):
    """At the console (Ctrl+Alt+F1), then back to the desktop"""
    mon('sendkey ctrl-alt-f1')
    time.sleep(1)
    type_(cmd + '\n')
    time.sleep(2)
    mon('sendkey ctrl-alt-f7')
    time.sleep(1)

if not wait(r'rustux.*:.*/root.* > ', 180):
    print('run-site-suite: the system did not start')
    print(log()[-2000:])
    sys.exit(2)
time.sleep(25)   # (the desktop's start)
# The browser is installed in the background after the first start
n = len(log())
console('for i in $(seq 600); do test -f /apps/org.rustica.browser/manifest && break; sleep 1; done; '
        'test -f /apps/org.rustica.browser/manifest && echo BROWSER""-OK; mount LABEL=SUITEOUT /mnt && echo MOUNTED""-OK; echo READY""-NOW')
if not wait(r'READY-NOW', 660, n):
    print('run-site-suite: the console did not answer')
    sys.exit(2)
out = log()[n:]
if 'BROWSER-OK' not in out:
    print('run-site-suite: the browser was not installed in 10 minutes')
    sys.exit(2)
if 'MOUNTED-OK' not in out:
    print('run-site-suite: the results disk (LABEL=SUITEOUT) could not be mounted')
    print(out[-1500:])
    sys.exit(2)
n = len(log())
console(('cp /mnt/sites.txt /root/sites.txt; foxlabs --run-suite --sites /root/sites.txt' if GIVEN else 'foxlabs --run-suite') + ' --secs %d &' % SECS)
if not wait(r'foxlabs: browser suite: \d+ sites into', 60, n):
    print('run-site-suite: the suite did not start')
    print(log()[n:][-2000:])
    sys.exit(2)
m = wait(r'foxlabs: browser suite done: (\S+)', N * (SECS + 30) + 120, n)
if not m:
    print('run-site-suite: the suite did not finish')
    print(log()[n:][-2000:])
    sys.exit(2)
folder = m.group(1).rsplit('/', 1)[0] if m.group(1).endswith('.txt') else m.group(1)
for l in re.findall(r'foxlabs: site \d+[ :][^\n\r]*', log()[n:]):
    print('  ' + l)
k = len(log())
console('rm -rf /mnt/suite; cp -r %s /mnt/suite && sync && umount /mnt && echo COPIED""-OK' % folder)
if not wait(r'COPIED-OK', 120, k):
    print('run-site-suite: the results were not copied out')
    sys.exit(2)
time.sleep(2)
mon('quit')
PY
r=$?
[ $r = 0 ] || exit 2
sleep 2
mkdir "$W/tonight"
mcopy -s -n -i "$W/out.img" ::/suite/* "$W/tonight/" || { echo "run-site-suite: the results could not be read from the disk"; exit 2; }
exec python3 -I - "$W/tonight" "$OUT" "$PIXELS" "$RULES" "$HERE" <<'PY'
import json, os, re, shutil, struct, sys, time, zlib
T, OUT, PIX, RULES, HERE = sys.argv[1], sys.argv[2], float(sys.argv[3]), sys.argv[4], sys.argv[5]

# (in a namespace of its own: in this one its __main__ part would run)
RM = {'__name__': 'site_suite_rules'}
exec(open(os.path.join(HERE, 'site-suite-rules.py')).read(), RM)
RM['RULE_LINES'] = RULE_LINES = RM['read_rules'](RULES)
rules_for, ignored, broken_rules, screen_ignored = (RM[k] for k in ('rules_for', 'ignored', 'broken_rules', 'screen_ignored'))

def png(path):
    """(width, height, rows of RGB bytes) of an 8-bit RGB or RGBA PNG"""
    d = open(path, 'rb').read()
    if d[:8] != b'\x89PNG\r\n\x1a\n':
        raise ValueError('not a PNG')
    i, idat, w = 8, b'', 0
    while i < len(d):
        n, t = struct.unpack('>I4s', d[i:i + 8])
        body = d[i + 8:i + 8 + n]
        if t == b'IHDR':
            w, h, depth, ctype, _, _, inter = struct.unpack('>IIBBBBB', body)
            if depth != 8 or ctype not in (2, 6) or inter:
                raise ValueError('a PNG of a kind not read here (depth %d, colour type %d)' % (depth, ctype))
            bpp = 3 if ctype == 2 else 4
        elif t == b'IDAT':
            idat += body
        i += 12 + n
    raw = zlib.decompress(idat)
    stride = w * bpp
    rows, prev, p = [], bytearray(stride), 0
    for _ in range(h):
        f, line = raw[p], bytearray(raw[p + 1:p + 1 + stride])
        p += 1 + stride
        for x in range(stride):
            a = line[x - bpp] if x >= bpp else 0
            b = prev[x]
            c = prev[x - bpp] if x >= bpp else 0
            if f == 1:
                line[x] = (line[x] + a) & 255
            elif f == 2:
                line[x] = (line[x] + b) & 255
            elif f == 3:
                line[x] = (line[x] + (a + b) // 2) & 255
            elif f == 4:
                pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(bytes(line) if bpp == 3 else bytes(line[k] for k in range(stride) if k % 4 != 3))
        prev = line
    return w, h, rows

REGION = ['top', 'upper', 'lower', 'bottom']
COL = ['left', 'centre-left', 'centre-right', 'right']

def regions(a, b):
    """The regions (of 4 x 4) where more than PIX % of the pixels changed"""
    wa, ha, ra = a
    wb, hb, rb = b
    if (wa, ha) != (wb, hb):
        return ['the whole screen (its size changed: %dx%d, was %dx%d)' % (wb, hb, wa, ha)]
    cnt = [[0] * 4 for _ in range(4)]
    for y in range(0, ha, 2):          # (every other row and column: enough)
        la, lb = ra[y], rb[y]
        gy = y * 4 // ha
        for x in range(0, wa, 2):
            o = 3 * x
            if abs(la[o] - lb[o]) + abs(la[o + 1] - lb[o + 1]) + abs(la[o + 2] - lb[o + 2]) > 3 * 48:
                cnt[gy][x * 4 // wa] += 1
    per = (wa // 8) * (ha // 8)
    out = []
    for gy in range(4):
        for gx in range(4):
            pc = 100.0 * cnt[gy][gx] / max(per, 1)
            if pc > PIX:
                out.append('%s %s (%.0f%%)' % (REGION[gy], COL[gx], pc))
    return out

def results(folder):
    """The report's table: url -> its numbers, the page errors from its log"""
    r = {}
    try:
        rep = open(os.path.join(folder, 'report.txt')).read()
    except OSError:
        return r
    for l in rep.split('\n'):
        m = re.match(r'^(\d+)\s+(.+?)\s+(-|\d+\.\d s)\s+(\d+)\s+(\d+)\s+(\d+)\s+(\d+)\s+(\d+)\s+(\S+)\s*$', l)
        if not m:
            continue
        n = int(m.group(1))
        load = m.group(3)
        e = {'n': n, 'outcome': m.group(2).strip(), 'load': float(load[:-2]) if load.endswith(' s') else None,
             'warnings': int(m.group(4)), 'errors': int(m.group(5)), 'page_errors': int(m.group(6)), 'crashes': int(m.group(7))}
        lg = os.path.join(folder, '%02d.log' % n)
        errs = set()
        if os.path.exists(lg):
            for x in open(lg, errors='replace'):
                if 'browser: page error ' in x:
                    errs.add(re.sub(r'\d+', '#', x.split('browser: page error ', 1)[1].strip())[:200])
        e['page_error_lines'] = sorted(errs)
        r[m.group(9)] = e
    return r

base = os.path.join(OUT, 'baseline')
now = results(T)
if not now:
    print('run-site-suite: no results in the report')
    sys.exit(2)
night = time.strftime('%Y%m%d-%H%M%S')
dest = os.path.join(OUT, night)
os.makedirs(dest, exist_ok=True)
summary = ['Site suite, %s: %d sites' % (night, len(now))]
differ = 0
if not os.path.isdir(base):
    summary.append('The first run: kept as the baseline, nothing to compare with.')
    for u, e in sorted(now.items(), key=lambda x: x[1]['n']):
        summary.append('  %2d %-11s %6s  %s' % (e['n'], e['outcome'], '%.1f s' % e['load'] if e['load'] is not None else '-', u))
        bad = broken_rules(u, e)
        if bad:
            differ += 1
            summary += ['     - fails its rule ' + b for b in bad]
            for src, name in ((os.path.join(T, '%02d.png' % e['n']), '%02d.png' % e['n']), (os.path.join(T, '%02d.log' % e['n']), '%02d.log' % e['n'])):
                if os.path.exists(src):
                    shutil.copy(src, os.path.join(dest, name))
    if differ:
        summary.append('\n%s its rules: %s beside this summary.' % ('1 site fails' if differ == 1 else '%d sites fail' % differ, 'its screenshot and log are' if differ == 1 else 'their screenshots and logs are'))
else:
    old = results(base)
    summary.append('Compared with the run of %s.' % open(os.path.join(base, 'when')).read().strip() if os.path.exists(os.path.join(base, 'when')) else 'Compared with the baseline.')
    for u, e in sorted(now.items(), key=lambda x: x[1]['n']):
        o = old.get(u)
        found = ['fails its rule ' + b for b in broken_rules(u, e)]
        if o is None:
            summary.append('\n%2d %s: new in the list' % (e['n'], u))
            if found:
                differ += 1
                summary += ['   - ' + f for f in found]
            continue
        if e['crashes'] > o['crashes']:
            found.append('it crashed (%d crashes, %d before)' % (e['crashes'], o['crashes']))
        if e['load'] is None and o['load'] is not None:
            found.append('it did not load (%s; it loaded in %.1f s)' % (e['outcome'], o['load']))
        elif e['load'] is not None and o['load'] is not None and e['load'] > 1.5 * o['load'] and e['load'] - o['load'] > 2:
            found.append('slower: %.1f s (%.1f s before)' % (e['load'], o['load']))
        new = [x for x in e['page_error_lines'] if x not in o['page_error_lines'] and not ignored(u, x)]
        for x in new[:8]:
            found.append('a new page error: ' + x)
        if len(new) > 8:
            found.append('and %d more new page errors' % (len(new) - 8))
        a, b = os.path.join(base, '%02d.png' % o['n']), os.path.join(T, '%02d.png' % e['n'])
        if os.path.exists(a) and os.path.exists(b):
            try:
                skip = screen_ignored(u)
                reg = [x for x in regions(png(a), png(b)) if x.split(' (')[0].replace(' ', '-') not in skip]
                if reg:
                    found.append('the screen differs: ' + ', '.join(reg))
            except Exception as ex:
                found.append('the screenshots could not be compared (%s)' % ex)
        elif os.path.exists(a) != os.path.exists(b):
            found.append('a screenshot %s' % ('missing' if os.path.exists(a) else 'new'))
        if found:
            differ += 1
            summary.append('\n%2d %s:' % (e['n'], u))
            summary += ['   - ' + f for f in found]
            for src, name in ((b, '%02d.png' % e['n']), (a, '%02d-before.png' % e['n']), (os.path.join(T, '%02d.log' % e['n']), '%02d.log' % e['n'])):
                if os.path.exists(src):
                    shutil.copy(src, os.path.join(dest, name))
    gone = [u for u in old if u not in now]
    for u in gone:
        summary.append('\n%s: no longer in the list' % u)
    summary.append('\n%s' % (('1 site differs: its' if differ == 1 else '%d sites differ: their' % differ) + ' screenshots (before and now) and logs are beside this summary.' if differ else 'Nothing differs.'))
open(os.path.join(dest, 'summary.txt'), 'w').write('\n'.join(summary) + '\n')
shutil.copy(os.path.join(T, 'report.txt'), os.path.join(dest, 'report.txt'))
# tonight's run: the next baseline
if os.path.isdir(base):
    shutil.rmtree(base)
shutil.copytree(T, base)
open(os.path.join(base, 'when'), 'w').write(night + '\n')
json.dump(now, open(os.path.join(base, 'results.json'), 'w'), indent=1)
print('\n'.join(summary))
print('run-site-suite: %s' % os.path.join(dest, 'summary.txt'))
sys.exit(1 if differ else 0)
PY

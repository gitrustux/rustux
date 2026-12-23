#!/bin/bash
# The Helix test (0.2.63, T2, 2026-12-22; userspace/rust/helix/RUSTICA.md,
# docs/TESTS.md):
# hx at the console in QEMU.
#   1. hx --version; --grammar fetch says the grammars are built in
#   2. hx --health NAME for each grammar of grammars.list: its parser and
#      its highlight queries found (the runtime in /usr/share/helix)
#   3. a Rust file opened: the screen shows several colours (highlighted),
#      the status line, then :q back to the shell
#   4. a new file: i, text, Esc, :wq; the file holds the text; opened
#      again, its line deleted (x d) and :wq: empty
#   5. no panic in Helix's log
#   6. booted again into the desktop: hx in Terminal (terminal -e), the
#      file highlighted in the default theme's own colours (24-bit: Terminal
#      says COLORTERM=truecolor); a line copied with Space y reaches the
#      desktop's clipboard (OSC 52); :q ends it
# Exit status 0 if all is well.
#
#   scripts/run-helix-test.sh [KERNEL.efi]
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy python3; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
W=$(mktemp -d)
trap '[ -f "$W/qemu.pid" ] && kill $(cat "$W/qemu.pid") 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
dd if=/dev/zero of="$W/boot.img" bs=1M count=300 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
GRAMMARS=$(grep -v '^\s*\(#\|$\)' userspace/rust/helix/grammars.list | cut -d' ' -f1 | tr '\n' ' ')

python3 - "$W" "$OVMF" "$GRAMMARS" <<'PY'
import os, re, socket, subprocess, sys, time
W, OVMF, GRAMMARS = sys.argv[1], sys.argv[2], sys.argv[3].split()
OK = '\u2713'.encode().decode('latin1')   # the console log is read as Latin-1
fails = 0
def check(ok, what, saw=''):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what)
    if not ok:
        fails += 1
        if saw:
            print('    saw: ' + saw[-1200:].replace('\n', '\n    '))

run = [0]
def start():
    """QEMU, its console in console-N.log"""
    run[0] += 1
    for f in ('mon',):
        try:
            os.unlink(W + '/' + f)
        except OSError:
            pass
    q = subprocess.Popen(['qemu-system-x86_64', '-machine', 'q35', '-m', '2G', '-smp', '2', '-bios', OVMF,
        '-drive', 'file=%s/boot.img,format=raw' % W, '-display', 'none', '-no-reboot',
        '-debugcon', 'file:%s/console-%d.log' % (W, run[0]), '-monitor', 'unix:%s/mon,server,nowait' % W,
        '-nic', 'user,model=virtio-net-pci'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    open(W + '/qemu.pid', 'w').write(str(q.pid))
    return q

def log():
    try:
        return open('%s/console-%d.log' % (W, run[0]), 'rb').read().decode('latin1')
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
         ']': 'bracket_right', '{': 'shift-bracket_left', '}': 'shift-bracket_right', '\\': 'backslash', '~': 'shift-grave_accent',
         '^': 'shift-6'}

def type_(t):
    for ch in t:
        mon('sendkey ' + ('shift-' + ch.lower() if ch.isupper() else ch if ch.isalnum() else NAMES[ch]))

seq = [0]
last = ['']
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

def booted(since, what):
    """The shell's prompt after position `since`: this boot's log"""
    end = time.time() + 240
    while time.time() < end and not re.search(r'rustux.*:.*/root.* > ', log()[since:]):
        time.sleep(0.5)
    ok = re.search(r'rustux.*:.*/root.* > ', log()[since:]) is not None
    check(ok, what + ': the shell is up', log()[since:][-800:])
    time.sleep(5)
    for _ in range(10):
        mon('sendkey ctrl-c')
        time.sleep(0.5)
        n = len(log())
        type_('echo READY""42\n')
        time.sleep(3)
        if 'READY42' in log()[n:]:
            break
    return log()[since:]

def screen_colours(name, rows):
    """The distinct colours of the screen's first `rows` text rows (16 px
    each), the background left out"""
    mon('screendump %s/%s.ppm' % (W, name))
    time.sleep(1.5)
    d = open('%s/%s.ppm' % (W, name), 'rb').read()
    parts = d.split(b'\n', 3)
    w, h = map(int, parts[1].split())
    px = parts[3]
    seen = {}
    for y in range(0, min(h, rows * 16)):
        row = px[y * w * 3:(y + 1) * w * 3]
        for x in range(0, w * 3, 3):
            c = row[x:x + 3]
            seen[c] = seen.get(c, 0) + 1
    bg = max(seen, key=seen.get)
    return {c for c, n in seen.items() if c != bg and n >= 20}

def status_line(name):
    """Whether the row above the last (Helix's status line) is drawn: less
    than half of it the editor's background"""
    d = open('%s/%s.ppm' % (W, name), 'rb').read()
    parts = d.split(b'\n', 3)
    w, h = map(int, parts[1].split())
    px = parts[3]
    at = lambda x, y: px[(y * w + x) * 3:(y * w + x) * 3 + 3]
    counts = {}
    for y in range(100, 200):
        for x in range(0, w, 4):
            counts[at(x, y)] = counts.get(at(x, y), 0) + 1
    bg = max(counts, key=counts.get)
    band = [at(x, y) for y in range(h - 32, h - 16) for x in range(0, w, 2)]
    return sum(1 for c in band if c == bg) < len(band) / 2

# 1.
q = start()
b = booted(0, 'boot')
out = sh('hx --version')
check(re.search(r'^helix 25\.07\.1', out, re.M) is not None, 'hx --version: helix 25.07.1', out)
out = sh('hx --grammar fetch')
check('the grammars are built into hx' in out, 'hx --grammar fetch: the grammars are built in', out)

# 2.
bad = []
for g in GRAMMARS:
    lang = {'markdown_inline': 'markdown.inline'}.get(g, g)
    out = sh('hx --health %s 2>&1 | grep -E "Tree-sitter parser|Highlight queries"' % lang, 20)
    text = re.sub(r'\x1b\[[0-9;]*m', '', out)
    lines = [l for l in text.split('\n') if re.match(r'\s*(Tree-sitter parser|Highlight queries):', l)]
    if len(lines) < 2 or not all(OK in l for l in lines):
        bad.append('%s: %s' % (lang, ' / '.join(l.strip() for l in lines) or out[-200:]))
check(not bad, 'hx --health: the parser and highlight queries of all %d grammars' % len(GRAMMARS), '\n'.join(bad))

# 3.
sh("echo '// a test' > /root/t.rs; echo 'fn main() { let x = 42; println!(\"{}\", x); }' >> /root/t.rs")
n = len(log())
type_('hx /root/t.rs\n')
time.sleep(8)
colours = screen_colours('rust', 2)
check(len(colours) >= 5, 'a Rust file highlighted: %d colours in its two lines' % len(colours))
check(status_line('rust'), 'the status line drawn (the row above the last, not the background)')
type_(':q\n')
time.sleep(3)
out = sh('echo RC=$?')
check('RC=0' in out, ':q: back to the shell, status 0', log()[n:][-600:])

# 4.
type_('hx /root/new.txt\n')
time.sleep(6)
type_('i')
time.sleep(0.5)
type_('hello from helix')
mon('sendkey esc')
time.sleep(0.5)
type_(':wq\n')
time.sleep(3)
out = sh('cat /root/new.txt; echo END')
check(re.search(r'^hello from helix\r?\n', out, re.M) is not None, 'i, text, Esc, :wq: the file holds the text', out)
type_('hx /root/new.txt\n')
time.sleep(6)
type_('xd')
time.sleep(0.5)
type_(':wq\n')
time.sleep(3)
out = sh('wc -c < /root/new.txt')
check(re.search(r'^\s*[01]\s*$', out, re.M) is not None, 'x d, :wq: the line deleted', out)

# 5.
out = sh('grep -ciE "panicked|error" /root/.cache/helix/helix.log; true')
check(re.search(r'^0\s*$', out, re.M) is not None, 'Helix\'s log has no panic or error', sh('tail -5 /root/.cache/helix/helix.log'))
q.kill()
q.wait()

# 6. In Terminal, on the desktop
open(W + '/cmdline.txt', 'w').write('desktop nowelcome\n')
subprocess.run(['mcopy', '-o', '-i', W + '/boot.img', W + '/cmdline.txt', '::/EFI/BOOT/cmdline.txt'], check=True)
q = start()
end = time.time() + 180
while time.time() < end and not re.search(r'rustux.*:.*/root.* > ', log()):
    time.sleep(0.5)
time.sleep(30)   # (the desktop's start)
def console(cmd, t=3):
    mon('sendkey ctrl-alt-f1')
    time.sleep(1)
    n = len(log())
    type_(cmd + '\n')
    time.sleep(t)
    mon('sendkey ctrl-alt-f7')
    time.sleep(2)
    return log()[n:]
console("echo '// a test' > /root/t.rs; echo 'fn main() { let x = 42; println!(\"{}\", x); }' >> /root/t.rs; RUSTICA_WINDOW_AT=100,100 terminal -e hx /root/t.rs &", 3)
time.sleep(10)
mon('screendump %s/term.ppm' % W)
time.sleep(1.5)
d = open('%s/term.ppm' % W, 'rb').read()
parts = d.split(b'\n', 3)
w, h = map(int, parts[1].split())
px = parts[3]
seen = {}
for y in range(130, 190):
    for x in range(100, min(w, 900)):
        c = px[(y * w + x) * 3:(y * w + x) * 3 + 3]
        seen[c] = seen.get(c, 0) + 1
# Helix's default theme in true colour (Terminal sets COLORTERM=truecolor):
# the background (midnight), a comment (sirocco), a keyword (almond), a
# number (chamois), a string (silver)
THEME = {'background': b'\x3b\x22\x4c', 'comment': b'\x69\x7c\x81', 'keyword': b'\xec\xcd\xba',
         'number': b'\xe8\xdc\xa0', 'string': b'\xcc\xcc\xcc'}
missing = [k for k, c in THEME.items() if seen.get(c, 0) < 5]
check(not missing, 'hx in Terminal: highlighted in its theme\'s own colours (24-bit)%s' % (': missing ' + ', '.join(missing) if missing else ''))
out = console('ps | grep -c " hx$"; true', 2)
check(re.search(r'^1\s*$', out, re.M) is not None, 'hx runs in Terminal', out)
# The first line selected (x) and copied to the system clipboard (Space y:
# Helix's OSC 52, which Terminal takes)
type_('x')
time.sleep(0.5)
type_(' y')
time.sleep(1.5)
type_(':q\n')
time.sleep(3)
out = console('ps | grep -c " hx$"; true', 2)
check(re.search(r'^0\s*$', out, re.M) is not None, ':q in Terminal ends hx', out)
n = len(log())
console('wintest p -P -p 900,500 &', 4)
end = time.time() + 15
while time.time() < end and 'wintest p: pasted' not in log()[n:]:
    time.sleep(0.5)
m = re.search(r'wintest p: pasted "([^"]*)"', log()[n:])
check(m is not None and m.group(1).startswith('// a test'), 'Space y in hx: the line on the desktop\'s clipboard (OSC 52 through Terminal)', log()[n:][-400:])
q.kill()
print('run-helix-test: %s' % ('all passed' if fails == 0 else '%d failed' % fails))
sys.exit(1 if fails else 0)
PY

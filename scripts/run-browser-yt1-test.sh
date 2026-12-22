#!/bin/bash
# The browser's YT1 test (2026-12-19, docs/BROWSER.md "YT1", docs/TESTS.md):
# IntersectionObserver, which YouTube's pages need (they throw without it,
# and their thumbnails, related videos and comments never come). Servo in
# the Rustica browser on the desktop in QEMU; the guest's network cut off
# (restrict=on): it reaches only this script's servers, at 10.0.2.100.
# Checks:
#   A. IntersectionObserver itself: the first callback (in view and not),
#      a scroll into view, rootMargin, thresholds, unobserve, disconnect,
#      an observed element removed from the page, 300 observers at once;
#   B. YouTube's pattern (a part that throws without IntersectionObserver
#      as it is attached, its pictures added when it comes into view): the
#      pictures come; with browser.conf's intersection_observer=0 (the way
#      back) they do not, and the page's error is kept (page-errors.txt);
#   C. with YT_REPLAY=DIR, a YouTube watch page recorded in DIR, served
#      from it (scripts/web-replay.py: YouTube's names in the guest's
#      /etc/hosts, a certificate for them from the test's CA): the related
#      videos' thumbnails show at the right and the page has no error;
#      with intersection_observer=0, no thumbnails there. YT_RECORD=DIR
#      records it first (needs the internet on this machine; the guest is
#      still cut off). A recording is a copy of YouTube's pages and
#      pictures: it is kept out of git.
# Exit status 0 if all is well.
#
#   scripts/run-browser-yt1-test.sh [KERNEL.efi]
#   YT_RECORD=~/work/yt-watch scripts/run-browser-yt1-test.sh      # record, then check
#   YT_REPLAY=~/work/yt-watch scripts/run-browser-yt1-test.sh      # check from the recording
#
# Needs qemu-system-x86_64 (8.2: guestfwd with cmd:), OVMF, mtools,
# python3, openssl, socat.
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy python3 openssl socat; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
YT_DIR=${YT_RECORD:-${YT_REPLAY:-}}
YT_MODE=""
[ -n "${YT_RECORD:-}" ] && YT_MODE=record
[ -z "$YT_MODE" ] && [ -n "${YT_REPLAY:-}" ] && { [ -f "$YT_REPLAY/index.json" ] || { echo "no recording in $YT_REPLAY (YT_RECORD= makes one)"; exit 2; }; YT_MODE=replay; }
W=$(mktemp -d)
trap 'kill $Q $SRV $RP 2>/dev/null; rm -rf "$W"' EXIT
Q=""; SRV=""; RP=""

dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
echo desktop nowelcome > "$W/cmdline.txt"
mcopy -i "$W/boot.img" "$W/cmdline.txt" ::/EFI/BOOT/cmdline.txt

mkdir -p "$W/www"
# A. IntersectionObserver: green when every case holds, red otherwise (the
# failures in the browser's log: "io: FAIL ...")
cat > "$W/www/io.html" <<'HTML'
<!doctype html><html><head><title>IO</title><style>
html, body { margin: 0; background: #808080; }
.b { width: 200px; height: 100px; background: #444; margin: 0 0 0 20px; }
</style></head><body>
<div id="top" class="b"></div>
<div style="height: 1500px"></div>
<div id="far" class="b"></div>
<div style="height: 200px"></div>
<div id="near" class="b"></div>
<div style="height: 3000px"></div>
<div id="many"></div>
<script>
const fails = [], seen = {};
const note = (k, e) => { (seen[k] = seen[k] || []).push(e ? [e.isIntersecting, Math.round(e.intersectionRatio * 100)] : null); };
const H = innerHeight;
if (!window.IntersectionObserver) { fails.push('no IntersectionObserver'); }
else {
  // 1. the first callback: one in view (top), one not (far)
  const o1 = new IntersectionObserver(es => es.forEach(e => note(e.target.id, e)));
  o1.observe(document.getElementById('top'));
  o1.observe(document.getElementById('far'));
  // 2. rootMargin: 'near' is 1500+100+200 px down; a bottom margin of 3000px takes it in
  const o2 = new IntersectionObserver(es => es.forEach(e => note('margin', e)), { rootMargin: '0px 0px 3000px 0px' });
  o2.observe(document.getElementById('near'));
  // 3. thresholds: 'top' scrolled half out
  const o3 = new IntersectionObserver(es => es.forEach(e => note('thr', e)), { threshold: [0, 0.5, 1] });
  o3.observe(document.getElementById('top'));
  // 4. unobserve: no callback after it
  const o4 = new IntersectionObserver(es => es.forEach(e => note('unob', e)));
  o4.observe(document.getElementById('far'));
  // 5. disconnect
  const o5 = new IntersectionObserver(es => es.forEach(e => note('disc', e)));
  o5.observe(document.getElementById('far'));
  // 6. an observed element taken out of the page
  const gone = document.createElement('div'); gone.className = 'b'; document.body.appendChild(gone);
  const o6 = new IntersectionObserver(es => es.forEach(e => note('gone', e)));
  o6.observe(gone);
  // 7. 300 observers, one element each
  let manyCount = 0;
  const many = document.getElementById('many');
  for (let i = 0; i < 300; i++) {
    const d = document.createElement('div'); d.style.height = '2px'; many.appendChild(d);
    new IntersectionObserver(() => { manyCount++; }).observe(d);
  }
  // each step waits until what it checks has come, or 20 s (2026-12-19:
  // a fixed 1.5 s was too short at times under QEMU's emulation, where
  // the callbacks come with the next rendering)
  const step = (ready, f) => new Promise(r => { const t0 = Date.now();
    const poll = () => { if (ready() || Date.now() - t0 > 20000) { waited.push(Date.now() - t0); setTimeout(() => { f(); r(); }, 300); } else setTimeout(poll, 100); }; poll(); });
  const waited = [];
  const last = k => { const a = seen[k] || []; return a.length ? a[a.length - 1] : null; };
  (async () => {
    await step(() => seen.top && seen.far && seen.margin && manyCount >= 300, () => {
      const t = seen.top || [], f = seen.far || [], m = seen.margin || [];
      if (!(t.length >= 1 && t[0][0] === true && t[0][1] === 100)) fails.push('first callback, in view: ' + JSON.stringify(t));
      if (!(f.length >= 1 && f[0][0] === false)) fails.push('first callback, out of view: ' + JSON.stringify(f));
      if (!(m.length >= 1 && m[0][0] === true)) fails.push('rootMargin: ' + JSON.stringify(m));
      if (manyCount !== 300) fails.push('300 observers: ' + manyCount + ' first callbacks');
      o4.unobserve(document.getElementById('far'));
      o5.disconnect();
      gone.remove();
      window.scrollTo(0, 1500 + 100 - H + 50);   // far comes into view
    });
    await step(() => (seen.far || []).length >= 2, () => {
      const f = seen.far || [];
      if (!(f.length >= 2 && f[f.length - 1][0] === true)) fails.push('scrolled into view: ' + JSON.stringify(f));
      if ((seen.unob || []).length !== 1) fails.push('unobserve: ' + JSON.stringify(seen.unob));
      if ((seen.disc || []).length !== 1) fails.push('disconnect: ' + JSON.stringify(seen.disc));
      window.scrollTo(0, 50);   // top: 50 of its 100 px out
    });
    await step(() => last('thr') && last('thr')[1] === 50, () => {
      const r = (seen.thr || []).map(x => x[1]);
      if (!(r.length >= 2 && r[0] === 100 && r[r.length - 1] === 50)) fails.push('thresholds 0, 0.5, 1 (top half out): ' + JSON.stringify(r));
      window.scrollTo(0, 0);
      const msg = 'io: ' + (fails.length ? 'FAIL ' + fails.join('; ') : 'all ' + 7 + ' cases hold') + ' (gone: ' + JSON.stringify(seen.gone) + '; ms waited per step: ' + waited.join(', ') + ')';
      // (to the test's server: a page's console does not reach the browser's log)
      new Image().src = '/report?' + encodeURIComponent(msg);
      document.documentElement.style.background = document.body.style.background = fails.length ? '#c02020' : '#20c060';
      document.querySelectorAll('.b').forEach(b => b.style.background = fails.length ? '#c02020' : '#20c060');
    });
  })();
}
if (fails.length) { new Image().src = '/report?' + encodeURIComponent('io: FAIL ' + fails.join('; ')); document.body.style.background = '#c02020'; }
</script></body></html>
HTML
# B. YouTube's pattern: as YouTube's ytmainappweb ("aR6"), a part's
# attaching throws without IntersectionObserver; its pictures (green) come
# when it is in view
cat > "$W/www/ytlike.html" <<'HTML'
<!doctype html><html><head><title>YT-like</title><style>
html, body { margin: 0; background: #ffffff; }
#related { display: grid; grid-template-columns: repeat(4, 240px); gap: 12px; padding: 12px; }
.thumb { width: 240px; height: 135px; background: #20c060; }
</style></head><body>
<div id="related"></div>
<script>
const visibilityRoot = el => {
  if (window.IntersectionObserver) return new IntersectionObserver(es => es.forEach(e => {
    if (!e.isIntersecting) return;
    for (let i = 0; i < 12; i++) { const t = document.createElement('div'); t.className = 'thumb'; el.appendChild(t); }
    console.log('ytlike: thumbnails added');
  }));
  throw new TypeError('ki-ytlike');
};
customElements.define('yt-part', class extends HTMLElement {
  connectedCallback() { visibilityRoot(this.parentNode).observe(this.parentNode); }
});
setTimeout(() => document.getElementById('related').appendChild(document.createElement('yt-part')), 300);
</script></body></html>
HTML
cat > "$W/www/plain.html" <<'HTML'
<!doctype html><html><head><title>Plain</title></head><body style="margin:0;background:#c0a040"></body></html>
HTML

# The test's CA, and a certificate for YouTube's names (C)
YT_NAMES="www.youtube.com youtube.com m.youtube.com i.ytimg.com i1.ytimg.com i2.ytimg.com i3.ytimg.com i4.ytimg.com i9.ytimg.com s.ytimg.com yt3.ggpht.com yt3.googleusercontent.com fonts.googleapis.com fonts.gstatic.com www.gstatic.com ssl.gstatic.com www.google.com accounts.google.com apis.google.com play.google.com jnn-pa.googleapis.com youtubei.googleapis.com googleads.g.doubleclick.net static.doubleclick.net www.googletagmanager.com consent.youtube.com"
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=Rustica browser YT1 test CA" -keyout "$W/ca.key" -out "$W/www/ca.pem" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj "/CN=www.youtube.com" -keyout "$W/yt.key" -out "$W/yt.csr" 2>/dev/null
printf 'subjectAltName=%s\n' "$(for n in $YT_NAMES; do printf 'DNS:%s,' $n; done | sed 's/,$//')" > "$W/yt.ext"
openssl x509 -req -in "$W/yt.csr" -CA "$W/www/ca.pem" -CAkey "$W/ca.key" -CAcreateserial -days 2 -extfile "$W/yt.ext" -out "$W/yt.pem" 2>/dev/null
echo "10.0.2.100 rx-test $YT_NAMES" > "$W/www/hosts"

python3 - "$W" > "$W/ports" 2>"$W/www.log" <<'SERVER' &
import functools, http.server, sys
W = sys.argv[1]
class H(http.server.SimpleHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, *a): pass
    def do_GET(self):
        # /report?TEXT: a page's result, into reports.txt (io.html's)
        if self.path.startswith('/report?'):
            import urllib.parse
            with open(W + '/reports.txt', 'a') as f:
                f.write(urllib.parse.unquote(self.path[8:]) + '\n')
            self.send_response(204); self.send_header('Content-Length', '0'); self.end_headers()
            return
        super().do_GET()
web = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(H, directory=W + '/www'))
print(web.server_address[1], flush=True)
web.serve_forever()
SERVER
SRV=$!
for _ in $(seq 50); do [ -s "$W/ports" ] && break; sleep 0.1; done
read -r HP < "$W/ports"
YP=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
if [ -n "$YT_MODE" ]; then
    mkdir -p "$YT_DIR"
    python3 scripts/web-replay.py $YT_MODE "$YT_DIR" "$W/yt.pem" "$W/yt.key" $YP > "$W/replay.log" 2>&1 &
    RP=$!
    sleep 1
fi

# The guest reaches nothing but these: 10.0.2.100:80 (the pages, the CA,
# its hosts lines) and :443 (the recording), one socat for each connection
qemu-system-x86_64 -machine q35 -m 3G -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw,if=none,id=u \
    -device qemu-xhci -device usb-storage,drive=u -device usb-tablet \
    -nic "user,model=virtio-net-pci,restrict=on,guestfwd=tcp:10.0.2.100:80-cmd:socat STDIO TCP:127.0.0.1:$HP,guestfwd=tcp:10.0.2.100:443-cmd:socat STDIO TCP:127.0.0.1:$YP" \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
    -qmp unix:"$W/qmp",server,nowait >/dev/null 2>&1 &
Q=$!
python3 - "$W" "$HP" "$YT_MODE" <<'PY'
import json, math, re, socket, sys, time
W_DIR, HP, YT_MODE = sys.argv[1], sys.argv[2], sys.argv[3]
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

CONF = '/root/.config/apps/org.rustica.browser/browser.conf'
ERRS = '/root/.local/share/apps/org.rustica.browser/page-errors.txt'
n = console('curltest -o /tmp/ca.pem http://10.0.2.100/ca.pem && cat /tmp/ca.pem >> /etc/ssl/certs/ca-certificates.crt && curltest -o /tmp/h http://10.0.2.100/hosts && cat /tmp/h >> /etc/hosts && echo NET-$((40+2))', 6)
check(wait(r'NET-42', 60, n) is not None, "the test's CA and YouTube's names (10.0.2.100) in the guest")

def close_browser():
    console('kill $(ps | grep netsurf | grep -v grep | tr -s " " | cut -d" " -f2) 2>/dev/null; for i in $(seq 60); do ps | grep netsurf | grep -qv grep || break; sleep 1; done; echo CLOSED-$((40+2))', 2)
    wait(r'CLOSED-42', 90, len(log()) - 400)

def start(url, logname, io=True, fresh=True):
    """The browser on url, maximized; IntersectionObserver as io (browser.conf)"""
    close_browser()
    cmd = 'rm -rf /root/.local/share/apps/org.rustica.browser /root/.config/apps/org.rustica.browser; ' if fresh else ''
    cmd += 'mkdir -p /root/.config/apps/org.rustica.browser; echo intersection_observer=%d > %s; ' % (int(io), CONF)
    console(cmd + 'browser %s > /tmp/%s.log 2>&1 &' % (url, logname), 2)
    desktop()
    time.sleep(8)
    mon('sendkey meta_l-up')

def browser_log(logname, pat):
    n = console('grep -c "%s" /tmp/%s.log; echo GREP-$((40+2))' % (pat, logname), 2)
    m = wait(r'(\d+)\s+GREP-42', 30, n)
    desktop()
    return int(m.group(1)) if m else -1

def page_errors(pat):
    n = console('cat %s 2>/dev/null | grep -c "%s"; echo PERR-$((40+2))' % (ERRS, pat), 2)
    m = wait(r'(\d+)\s+PERR-42', 30, n)
    desktop()
    return int(m.group(1)) if m else -1

# A. IntersectionObserver itself
start('http://10.0.2.100/io.html', 'yt1a')
g = wait_colour(0x20C060, 150000, 120)
r = count(0xC02020)
try:
    print('  (the page says: %s)' % open(W_DIR + '/reports.txt').read().strip())
except OSError:
    print('  (the page reported nothing)')
snap('io')
check(browser_log('yt1a', 'IntersectionObserver on') == 1, 'the browser starts with IntersectionObserver on (its log)')
check(g >= 150000, 'IntersectionObserver: the first callbacks (in view, out of view), rootMargin, a scroll into view, thresholds, unobserve, disconnect, an observed element removed, 300 observers (%d green; %d red)' % (g, r))

# B. YouTube's pattern, on and off
start('http://10.0.2.100/ytlike.html', 'yt1b')
g = wait_colour(0x20C060, 200000, 60)
snap('ytlike-on')
check(g >= 200000, "YouTube's pattern: a part that needs IntersectionObserver is attached, its pictures come (%d green)" % g)
check(page_errors('ki-ytlike') == 0, '... and the page has no error')
start('http://10.0.2.100/ytlike.html', 'yt1c', io=False)
time.sleep(30)
g = count(0x20C060)
snap('ytlike-off')
check(browser_log('yt1c', 'IntersectionObserver off (browser.conf)') == 1, 'intersection_observer=0 in browser.conf: the browser starts with it off (its log)')
check(g < 20000 and page_errors('ki-ytlike') >= 1, "... and the pattern fails as YouTube's did: no pictures (%d green), the page's TypeError kept" % g)

# C. A recorded YouTube watch page
def colourful(box):
    """Pixels in box (sampled every other one): coloured ones, and those not
    white (a photo's greys too); YouTube's empty column is all white"""
    w, h, data = screen()
    n = nw = 0
    for y in range(box[1], box[3], 2):
        row = data[3 * y * w:3 * (y + 1) * w]
        for x in range(box[0], box[2], 2):
            r, g, b = row[3 * x], row[3 * x + 1], row[3 * x + 2]
            if max(r, g, b) - min(r, g, b) > 40:
                n += 1
            if min(r, g, b) < 200:
                nw += 1
    return n * 4, nw * 4
if YT_MODE:
    URL = 'https://www.youtube.com/watch?v=jNQXAC9IVRw'
    RIGHT = (int(SW * 0.60), 260, SW - 20, SH - 40)   # the related videos' column
    for io in (True, False):
        start(URL, 'yt1yt%d' % io, io=io)
        # Up to 10 minutes (under QEMU's emulation the page keeps both
        # processors busy: its thumbnails came after 170 s), until they
        # show in two looks in a row, 10 s apart (2026-12-20: one look
        # stopped the wait early on a passing frame, at times about 30 s in,
        # before the browser's window covered the column, and the page,
        # still loading, then failed: 0 there; the first such frame is kept
        # as youtube-on-first with SHOTS=)
        t0 = time.time(); end = t0 + (600 if io else 240)
        c = nw = 0
        hits = 0
        while time.time() < end:
            c, nw = colourful(RIGHT)
            hits = hits + 1 if io and c > 15000 and nw > 50000 else 0
            if hits == 1:
                snap('youtube-on-first')
            if hits >= 2:
                break
            time.sleep(10)
        time.sleep(5)
        c, nw = colourful(RIGHT)
        snap('youtube-' + ('on' if io else 'off'))
        e = page_errors('late,app')
        if io:
            check(c > 15000 and nw > 50000, "YouTube's watch page (%s): the related videos' thumbnails at the right (%d coloured pixels there, %d not white; %d s)" % (YT_MODE, c, nw, time.time() - t0))
            if not (c > 15000 and nw > 50000):
                # (why: the whole screen, the browser alive, its log's end, the replay's answers)
                ac, anw = colourful((0, 0, SW, SH))
                print('  (the whole screen: %d coloured, %d not white)' % (ac, anw))
                n = console('ps | grep -c netsurf; tail -15 /tmp/yt1yt1.log; echo DIAG-$((40+2))', 3)
                wait(r'DIAG-42', 30, n); print(log()[n:n + 4000])
                try:
                    rl = open(W_DIR + '/replay.log').read()
                    print('  (the replay: %d lines, %d not recorded)' % (rl.count('\n'), rl.count('not recorded')))
                except OSError:
                    pass
            check(e == 0, "... and no page error (%d)" % e)
        else:
            check(nw < 10000, "... with intersection_observer=0, as before the fix: none there (%d pixels not white, %d coloured)" % (nw, c))
    close_browser()
else:
    print('  (C. skipped: no YT_REPLAY or YT_RECORD)')

if fails:
    print('run-browser-yt1-test: %d checks failed' % fails)
    print(log()[-6000:])
    sys.exit(1)
PY
r=$?
kill $Q 2>/dev/null; wait $Q 2>/dev/null
# (SHOTS=DIR: the replay's log kept there too, which requests came)
[ -n "$YT_MODE" ] && [ -n "${SHOTS:-}" ] && cp "$W/replay.log" "$SHOTS/replay.log"
[ -n "$YT_MODE" ] && { echo "web-replay: $(grep -c 'not recorded' "$W/replay.log") requests not in the recording, $(grep -c 'no TLS' "$W/replay.log") connections without TLS (closed after 30 s)"; [ "$YT_MODE" = record ] && echo "recorded: $YT_DIR ($(ls "$YT_DIR/b" | wc -l) answers, $(du -sh "$YT_DIR" | cut -f1))"; }
[ $r -eq 0 ] && echo "run-browser-yt1-test: all checks passed" || echo "run-browser-yt1-test: some checks failed"
exit $r

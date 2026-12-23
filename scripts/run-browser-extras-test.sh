#!/bin/bash
# The browser's extras test (2026-12-09, CHECKLIST "Next" item 4;
# docs/BROWSER.md, docs/TESTS.md): Servo in the Rustica browser on the
# desktop in QEMU, against servers on the host (10.0.2.2). Checks:
#   1. a WOFF2 web font (its "A" a solid square) is loaded and drawn;
#   2. WebSocket: a page talks to an echo server (text, binary, a long
#      message, close);
#   3. local storage kept on disk: set, the browser closed and started
#      again, still there;
#   4. a download paused and resumed (Downloads in the library): the part
#      kept, the rest asked for with a range, the file whole (sha256);
#      NETSURF=1 runs only this, in NetSurf (appctl run ... --netsurf),
#      then over HTTPS (a test CA; the cookie the server asks for sent
#      again with the range) and a pause as the download finishes;
#   5. a video (H.264) plays;
#   6. Media Source Extensions fed in small pieces, a seek whose data comes
#      after it began (as YouTube does);
#   7. a far seek as on the PC (2026-12-11, LB6): 0-20 s held and playing,
#      a seek to 146.11 s where nothing is, the page appending the rest of
#      the old range, then the far audio (from 138 s) and video (from
#      142 s) 0.8 s later: it plays on past 148.5 s; a right click on the
#      video gives the video's menu, and its first item opens the page at
#      the video's time in a new tab (LB7);
#   8. a page asking for video.buffered all the time while the sound plays
#      and it seeks every 0.7 s: 20 s on without a stuck player (LB8: the
#      deadlock between the page's thread and the audio reader).
# Exit status 0 if all is well.
#
#   scripts/run-browser-extras-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, python3. The font is
# scripts/test-data/box.woff2 (made by make-box-font.py, fontTools).
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy python3 openssl; do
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

mkdir -p "$W/www"
cp scripts/test-data/box.woff2 "$W/www/box.woff2"
# 1. The font: "AAAA" in it, green on dark, 120 px (squares)
cat > "$W/www/font.html" <<'HTML'
<!doctype html><html><head><title>Font</title><style>
@font-face { font-family: Box; src: url(box.woff2) format('woff2'); }
html, body { margin: 0; background: #20304a; }
p { margin: 20px; font: 120px/1 Box, sans-serif; color: #12ab34; }
</style></head><body><p>AAAA</p></body></html>
HTML
# 5. Video: an H.264 clip (a second red, a second blue), large
cp scripts/test-data/h264-aac.mp4 "$W/www/clip.mp4"
cat > "$W/www/video.html" <<'HTML'
<!doctype html><html><head><title>Video</title></head><body style="margin:0;background:#000">
<video id="v" src="clip.mp4" muted autoplay loop style="width:640px;height:480px"></video>
</body></html>
HTML
# 6. Media Source Extensions as YouTube uses them: the segments appended in
# small pieces, played, a seek to 4.4 s whose data is appended only once
# it began; green when the time then goes past 6 s, red after 30 s
mkdir -p "$W/www/dash8"
cp scripts/test-data/dash8/* "$W/www/dash8/"
cat > "$W/www/mse.html" <<'HTML'
<!doctype html><html><head><title>MSE</title></head><body style="margin:0;background:#808080">
<video id="v" width="320" height="240"></video>
<script>
const get = async n => new Uint8Array(await (await fetch('dash8/' + n)).arrayBuffer());
// Each segment in pieces of 600 bytes, one append each
const append = async (sb, names) => {
  for (const n of names) {
    const b = await get(n);
    for (let i = 0; i < b.length; i += 600) {
      await new Promise(done => { sb.addEventListener('updateend', done, { once: true }); sb.appendBuffer(b.subarray(i, i + 600)); });
    }
  }
};
const v = document.getElementById('v'), ms = new MediaSource();
let vb, ab, sought = false, log = [];
v.src = URL.createObjectURL(ms);
v.muted = true;
v.addEventListener('seeking', async () => {
  log.push('seeking');
  await append(vb, ['s-0-5.m4s', 's-0-6.m4s', 's-0-7.m4s']);
  await append(ab, ['s-1-6.m4s', 's-1-7.m4s']);
});
v.addEventListener('seeked', () => log.push('seeked'));
ms.addEventListener('sourceopen', async () => {
  ms.duration = 8;
  vb = ms.addSourceBuffer('video/mp4; codecs="avc1.64000c"');
  ab = ms.addSourceBuffer('audio/mp4; codecs="mp4a.40.2"');
  await append(vb, ['i-0.mp4', 's-0-1.m4s', 's-0-2.m4s']);
  await append(ab, ['i-1.mp4', 's-1-1.m4s', 's-1-2.m4s']);
  v.play();
});
const t0 = Date.now();
const tick = setInterval(() => {
  if (!sought && v.currentTime > 0.5) { sought = true; v.currentTime = 4.4; }
  if (sought && v.currentTime > 6.0) { clearInterval(tick); console.log('mse: ' + log.join(' ') + ' at ' + v.currentTime.toFixed(1)); document.body.style.background = '#20c060'; }
  else if (Date.now() - t0 > 30000) { clearInterval(tick); console.log('mse: stuck at ' + v.currentTime.toFixed(2) + ' ' + log.join(' ')); document.body.style.background = '#c02020'; }
}, 200);
</script></body></html>
HTML
# 7. A far seek (LB6): what the PC's YouTube log showed
mkdir -p "$W/www/dashfar"
cp scripts/test-data/dashfar/* "$W/www/dashfar/"
cat > "$W/www/far.html" <<'HTML'
<!doctype html><html><head><title>Far seek</title></head><body style="margin:0;background:#808080">
<video id="v" width="320" height="240"></video>
<script>
const get = async n => new Uint8Array(await (await fetch('dashfar/' + n)).arrayBuffer());
const append = async (sb, names) => {
  for (const n of names) {
    const b = await get(n);
    for (let i = 0; i < b.length; i += 16384) {
      await new Promise(done => { sb.addEventListener('updateend', done, { once: true }); sb.appendBuffer(b.subarray(i, i + 16384)); });
    }
  }
};
const seg = (r, a, b) => { const o = []; for (let n = a; n <= b; n++) o.push('s-' + r + '-' + n + '.m4s'); return o; };
const v = document.getElementById('v'), ms = new MediaSource();
let vb, ab, sought = false, log = [];
for (const e of ['waiting', 'playing', 'pause', 'canplay', 'seeked', 'stalled'])
  v.addEventListener(e, () => log.push(e + '@' + v.currentTime.toFixed(1)));
v.src = URL.createObjectURL(ms);
v.muted = true;
v.addEventListener('seeking', async () => {
  log.push('seeking@' + v.currentTime.toFixed(1));
  if (v.currentTime < 100) return;
  await append(vb, seg(0, 11, 12));
  await new Promise(r => setTimeout(r, 800));
  await append(ab, seg(1, 70, 75));
  await append(vb, seg(0, 72, 75));
});
ms.addEventListener('sourceopen', async () => {
  ms.duration = 160;
  vb = ms.addSourceBuffer('video/mp4; codecs="avc1.64000c"');
  ab = ms.addSourceBuffer('audio/mp4; codecs="mp4a.40.2"');
  await append(vb, ['i-0.mp4'].concat(seg(0, 1, 10)));
  await append(ab, ['i-1.mp4'].concat(seg(1, 1, 15)));
  v.play();
});
const t0 = Date.now();
const tick = setInterval(() => {
  if (!sought && v.currentTime > 1.5) { sought = true; v.currentTime = 146.11; }
  if (sought && v.currentTime > 148.5) { clearInterval(tick); console.log('far: ' + log.join(' ') + ' at ' + v.currentTime.toFixed(1)); document.body.style.background = '#2090e0'; }
  else if (Date.now() - t0 > 40000) { clearInterval(tick); console.log('far: stuck at ' + v.currentTime.toFixed(2) + ' paused=' + v.paused + ' ' + log.join(' ')); document.body.style.background = '#e0a020'; }
}, 200);
</script></body></html>
HTML
# 8. The page asking for buffered all the time while the sound plays and
# seeks come (LB8: the page's thread and the audio reader took the
# player's and the store's locks in opposite orders and stuck for good)
cat > "$W/www/busy.html" <<'HTML'
<!doctype html><html><head><title>Busy</title></head><body style="margin:0;background:#808080">
<video id="v" width="320" height="240"></video>
<script>
const get = async n => new Uint8Array(await (await fetch('dashfar/' + n)).arrayBuffer());
const append = async (sb, names) => {
  for (const n of names) {
    const b = await get(n);
    await new Promise(done => { sb.addEventListener('updateend', done, { once: true }); sb.appendBuffer(b); });
  }
};
const seg = (r, a, b) => { const o = []; for (let n = a; n <= b; n++) o.push('s-' + r + '-' + n + '.m4s'); return o; };
const v = document.getElementById('v'), ms = new MediaSource();
v.src = URL.createObjectURL(ms);
let asks = 0, seeks = 0, started = 0;
ms.addEventListener('sourceopen', async () => {
  ms.duration = 160;
  const vb = ms.addSourceBuffer('video/mp4; codecs="avc1.64000c"');
  const ab = ms.addSourceBuffer('audio/mp4; codecs="mp4a.40.2"');
  await append(vb, ['i-0.mp4'].concat(seg(0, 1, 12)));
  await append(ab, ['i-1.mp4'].concat(seg(1, 1, 15)));
  v.play();
  started = Date.now();
});
// as YouTube's player does, many times a second
setInterval(() => { for (let i = 0; i < 50; i++) asks += v.buffered.length; }, 1);
setInterval(() => { if (started) { v.currentTime = (seeks % 9) * 2 + 0.5; seeks++; } }, 700);
const t0 = Date.now();
const tick = setInterval(() => {
  if (started && Date.now() - started > 20000) {
    clearInterval(tick);
    document.body.style.background = asks > 1000 && seeks > 15 ? '#2090e0' : '#e0a020';
  } else if (Date.now() - t0 > 60000) {
    clearInterval(tick);
    document.body.style.background = '#e0a020';
  }
}, 200);
</script></body></html>
HTML
# 2. WebSocket: green when everything came back, red on an error
cat > "$W/www/ws.html" <<'HTML'
<!doctype html><html><head><title>WebSocket</title></head><body style="margin:0">
<div id="b" style="height:400px;background:#808080">websocket</div>
<script>
var log = [], b = document.getElementById('b');
var ws = new WebSocket('ws://10.0.2.2:' + location.search.slice(1) + '/');
ws.binaryType = 'arraybuffer';
ws.onopen = function () { log.push('open'); ws.send('ping'); ws.send(new Uint8Array([1, 2, 3, 250])); ws.send('x'.repeat(5000)); };
ws.onmessage = function (e) {
  log.push(typeof e.data == 'string' ? (e.data.length > 100 ? 'long ' + e.data.length : e.data) : 'bytes ' + Array.from(new Uint8Array(e.data)).join(','));
  if (log.length == 4) ws.close(1000, 'done');
};
ws.onclose = function (e) {
  log.push('close ' + e.code);
  console.log('websocket: ' + log.join('|'));
  b.style.background = log.join('|') == 'open|echo:ping|bytes 1,2,3,250|long 5005|close 1000' ? '#20c060' : '#c02020';
};
ws.onerror = function () { log.push('error'); };
</script></body></html>
HTML
# 3. Local storage: amber the first time (set), violet once it was kept
cat > "$W/www/store.html" <<'HTML'
<!doctype html><html><head><title>Storage</title></head><body style="margin:0">
<div id="b" style="height:400px;background:#808080">storage</div>
<script>
var b = document.getElementById('b');
if (localStorage.getItem('rx') == 'kept') { b.style.background = '#6040c0'; }
else { localStorage.setItem('rx', 'kept'); b.style.background = '#c0a040'; }
</script></body></html>
HTML
# The test CA and the HTTPS server's certificate for 10.0.2.2 (as
# run-browser-test.sh's; the CA served as www/ca.pem for the guest to add)
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=Rustica extras test CA" \
    -keyout "$W/ca.key" -out "$W/www/ca.pem" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj "/CN=10.0.2.2" -keyout "$W/srv.key" -out "$W/srv.csr" 2>/dev/null
printf 'subjectAltName=IP:10.0.2.2\n' > "$W/srv.ext"
openssl x509 -req -in "$W/srv.csr" -CA "$W/www/ca.pem" -CAkey "$W/ca.key" -CAcreateserial -days 2 \
    -extfile "$W/srv.ext" -out "$W/srv.pem" 2>/dev/null
# 4. A slow file (3 MB at about 300 KB/s) that honours ranges (the server
# notes each range asked for); and the WebSocket echo server
python3 - "$W" > "$W/ports" 2>"$W/www.log" <<'SERVER' &
import base64, functools, hashlib, http.server, socket, struct, sys, threading, time
W = sys.argv[1]
DATA = bytes((i * 7 + i // 251) & 255 for i in range(3000000))
open(W + '/slow.sha', 'w').write(hashlib.sha256(DATA).hexdigest())
class H(http.server.SimpleHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, *a): pass
    def small(self, code, body=b'', headers=()):
        self.send_response(code)
        for k, v in headers:
            self.send_header(k, v)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def do_GET(self):
        tls = getattr(self.server, 'tls', False)
        # NETSURF=1 (2026-12-23): a cookie the HTTPS server asks for again
        # with each range of tls.bin
        if self.path.startswith('/cookie.html'):
            return self.small(200, b'<!doctype html><html><body style="margin:0"><div style="height:400px;background:#40a0c0">cookie</div></body></html>',
                              [('Content-Type', 'text/html'), ('Set-Cookie', 'dl=granted; Path=/' + ('; Secure' if tls else ''))])
        if self.path.startswith('/end.bin'):
            return self.end_bin()
        name = '/tls.bin' if tls else '/slow.bin'
        if not self.path.startswith(name):
            return super().do_GET()
        if tls:
            has = 'dl=granted' in self.headers.get('Cookie', '')
            open(W + '/tls.txt', 'a').write('%s %s\n' % (self.headers.get('Range', '-').replace(' ', ''), 'cookie' if has else 'no-cookie'))
            if not has:
                return self.small(403)
        start = 0
        r = self.headers.get('Range', '')
        if r.startswith('bytes='):
            start = int(r[6:].split('-')[0] or 0)
            open(W + ('/ranges-tls.txt' if tls else '/ranges.txt'), 'a').write('%d\n' % start)
            self.send_response(206)
            self.send_header('Content-Range', 'bytes %d-%d/%d' % (start, len(DATA) - 1, len(DATA)))
        else:
            self.send_response(200)
        self.send_header('Content-Type', 'application/octet-stream')
        self.send_header('Content-Length', str(len(DATA) - start))
        self.end_headers()
        try:
            for i in range(start, len(DATA), 30000):
                self.wfile.write(DATA[i:i + 30000])
                self.wfile.flush()
                time.sleep(0.1)
        except OSError:
            pass
    def end_bin(self):
        # A pause as the download finishes: all of it sent quickly, no
        # length, then the connection held 8 s before it closes (the
        # browser has every byte and does not know it); a range from its
        # end: 416
        r = self.headers.get('Range', '')
        if r.startswith('bytes='):
            start = int(r[6:].split('-')[0] or 0)
            open(W + '/end.txt', 'a').write('range %d\n' % start)
            if start >= len(DATA):
                return self.small(416, headers=[('Content-Range', 'bytes */%d' % len(DATA))])
            self.send_response(206)
            self.send_header('Content-Range', 'bytes %d-%d/%d' % (start, len(DATA) - 1, len(DATA)))
            self.send_header('Content-Length', str(len(DATA) - start))
            self.end_headers()
            self.wfile.write(DATA[start:])
            return
        self.send_response(200)
        self.send_header('Content-Type', 'application/octet-stream')
        self.send_header('Connection', 'close')
        self.end_headers()
        self.close_connection = True
        try:
            for i in range(0, len(DATA), 100000):
                self.wfile.write(DATA[i:i + 100000])
                self.wfile.flush()
                time.sleep(0.05)
            open(W + '/end.txt', 'a').write('sent all\n')
            time.sleep(8)
        except OSError:
            pass
web = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(H, directory=W + '/www'))
# The HTTPS server (NETSURF=1): its certificate for 10.0.2.2 from the test CA
import ssl
tlsweb = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(H, directory=W + '/www'))
tlsweb.tls = True
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(W + '/srv.pem', W + '/srv.key')
tlsweb.socket = ctx.wrap_socket(tlsweb.socket, server_side=True)
threading.Thread(target=tlsweb.serve_forever, daemon=True).start()
# The WebSocket echo server: text comes back as "echo:" and the text
def ws_conn(c):
    req = b''
    while b'\r\n\r\n' not in req:
        d = c.recv(1024)
        if not d:
            return
        req += d
    key = [l.split(b':', 1)[1].strip() for l in req.split(b'\r\n') if l.lower().startswith(b'sec-websocket-key:')][0]
    acc = base64.b64encode(hashlib.sha1(key + b'258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest())
    c.sendall(b'HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ' + acc + b'\r\n\r\n')
    f = c.makefile('rb')
    while True:
        h = f.read(2)
        if len(h) < 2:
            return
        op, n = h[0] & 15, h[1] & 127
        if n == 126:
            n = struct.unpack('>H', f.read(2))[0]
        elif n == 127:
            n = struct.unpack('>Q', f.read(8))[0]
        mask = f.read(4) if h[1] & 128 else b'\0\0\0\0'
        data = bytes(b ^ mask[i % 4] for i, b in enumerate(f.read(n)))
        if op == 8:
            c.sendall(b'\x88\x02' + data[:2])
            return
        if op in (1, 2):
            out = (b'echo:' if op == 1 else b'') + data
            hdr = bytes([0x80 | op]) + (bytes([len(out)]) if len(out) < 126 else b'\x7e' + struct.pack('>H', len(out)))
            c.sendall(hdr + out)
wss = socket.socket()
wss.bind(('127.0.0.1', 0))
wss.listen(8)
def ws_loop():
    while True:
        c, _ = wss.accept()
        threading.Thread(target=ws_conn, args=(c,), daemon=True).start()
threading.Thread(target=ws_loop, daemon=True).start()
print(web.server_address[1], wss.getsockname()[1], tlsweb.server_address[1], flush=True)
web.serve_forever()
SERVER
SRV=$!
for _ in $(seq 50); do [ -s "$W/ports" ] && break; sleep 0.1; done
read -r HP WSP HS < "$W/ports"

qemu-system-x86_64 -machine q35 -m 1536M -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw,if=none,id=u \
    -device qemu-xhci -device usb-storage,drive=u -device usb-tablet \
    -nic user,model=virtio-net-pci \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
    -qmp unix:"$W/qmp",server,nowait >/dev/null 2>&1 &
Q=$!
python3 - "$W" "$HP" "$WSP" "$HS" <<'PY'
import json, math, re, socket, sys, time
W_DIR, HP, WSP, HS = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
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

# 4. A download paused and resumed (Downloads in the library); also
# NetSurf's alone with NETSURF=1 (2026-12-23: its downloads by curl ranges)
def download_check(url=None, name='slow.bin', ranges_file='ranges.txt', what=''):
    """Download URL (typed in the address bar), pause it in the library,
    resume it: the part kept, the rest asked for with a range (the
    server notes it in RANGES_FILE), the file whole"""
    url = url or '10.0.2.2:%s/slow.bin' % HP
    q = re.escape(name)
    time.sleep(3)
    mon('sendkey meta_l-up'); time.sleep(2)
    n = len(log())
    mon('sendkey ctrl-l'); time.sleep(1)
    type_(url + '\n')
    # (Servo names the address and the file; NetSurf the file's name)
    check(wait(r'browser: download (\S+/%s to /root/Downloads/%s|%s\r?\n)' % (q, q, q), 30, n) is not None, what + 'a slow download starts')
    time.sleep(2)
    mon('sendkey ctrl-j'); time.sleep(3)
    snap('downloads')
    PX, PY_ = [int(v) for v in os.environ.get('PAUSE_AT', '1144,266').split(',')]
    click(PX, PY_)
    m = wait(r'browser: download paused %s (\d+)' % q, 15, n)
    check(m is not None and 0 < int(m.group(1)) < 3000000, what + 'Pause: the transfer stops, the part kept (%s bytes)' % (m.group(1) if m else '?'))
    time.sleep(3)
    snap('paused')
    click(PX, PY_)
    m2 = wait(r'browser: download resumed %s from (\d+)' % q, 15, n)
    check(m2 is not None and m is not None and m2.group(1) == m.group(1), what + 'Resume: from where it stopped (%s)' % (m2.group(1) if m2 else '?'))
    check(wait(r'browser: downloaded %s 3000000 ok' % q, 60, n) is not None, what + 'the download ends whole (3000000 bytes)')
    try:
        ranges = open(W_DIR + '/' + ranges_file).read().split()
    except OSError:
        ranges = []
    check(m is not None and m.group(1) in ranges, what + 'the rest was asked for with a range (%s)' % ranges)
    want = open(W_DIR + '/slow.sha').read().strip()
    n = console('sha256sum /root/Downloads/' + name, 3)
    check(wait(want, 10, n) is not None, what + 'the file is the same as on the server (sha256)')
    return m.group(1) if m else None

NS = os.environ.get('NETSURF') == '1'
if NS:
    # NetSurf's downloads only: a page in NetSurf, then section 4
    n = console('appctl run org.rustica.browser --netsurf http://10.0.2.2:%s/font.html &' % HP, 2)
    desktop()
    time.sleep(8)
    download_check(what='HTTP: ')
    # 4b. HTTPS, the site's cookie asked for again with the rest: the
    # test CA added, a page that sets dl=granted (Secure), then tls.bin,
    # which the server refuses (403) without it
    n = console('curltest -o /tmp/ca.pem http://10.0.2.2:%s/ca.pem && cat /tmp/ca.pem >> /etc/ssl/certs/ca-certificates.crt && echo CA-$((40+2))' % HP, 6)
    check(wait(r'CA-42', 30, n) is not None, 'HTTPS: the test CA added to /etc/ssl/certs/ca-certificates.crt')
    desktop()
    mon('sendkey esc'); time.sleep(1)
    mon('sendkey ctrl-l'); time.sleep(1)
    type_('https://10.0.2.2:%s/cookie.html\n' % HS)
    c = wait_colour(0x40A0C0, 30000, 40)
    check(c >= 30000, 'HTTPS: the page that sets the cookie (%d pixels of blue)' % c)
    at = download_check('https://10.0.2.2:%s/tls.bin' % HS, 'tls.bin', 'ranges-tls.txt', 'HTTPS: ')
    try:
        seen = open(W_DIR + '/tls.txt').read().split('\n')
    except OSError:
        seen = []
    check(at is not None and ('bytes=%s-' % at) + ' cookie' in seen and 'no-cookie' not in ' '.join(seen),
          'HTTPS: the resumed request carried the cookie, and every request had it (%s)' % [l for l in seen if l])
    # 4c. A pause as the download finishes: end.bin is all there but its
    # connection still open (no length): Pause keeps the whole part;
    # Resume's range past its end gets 416, and it is done, not failed
    desktop()
    mon('sendkey esc'); time.sleep(1)
    n = len(log())
    mon('sendkey ctrl-l'); time.sleep(1)
    type_('10.0.2.2:%s/end.bin\n' % HP)
    check(wait(r'browser: download end\.bin\r?\n', 30, n) is not None, 'at the end: the download starts')
    end = time.time() + 30
    while time.time() < end and 'sent all' not in (open(W_DIR + '/end.txt').read() if os.path.exists(W_DIR + '/end.txt') else ''):
        time.sleep(0.2)
    time.sleep(1.5)
    mon('sendkey ctrl-j'); time.sleep(2)
    PX, PY_ = [int(v) for v in os.environ.get('PAUSE_AT', '1144,266').split(',')]
    click(PX, PY_)
    m = wait(r'browser: download paused end\.bin (\d+)', 10, n)
    check(m is not None and m.group(1) == '3000000', 'at the end: Pause while the connection is still open keeps the whole part (%s bytes)' % (m.group(1) if m else '?'))
    time.sleep(2)
    snap('end-paused')
    click(PX, PY_)
    check(wait(r'browser: downloaded end\.bin 3000000 ok', 30, n) is not None and 'failed' not in log()[n:].split('downloaded end.bin')[-1][:20],
          'at the end: Resume gets 416 for a range past its end, and the download is done (not failed)')
    try:
        endlog = open(W_DIR + '/end.txt').read()
    except OSError:
        endlog = ''
    check('range 3000000' in endlog, 'at the end: the range asked for was from its end (%s)' % endlog.split())
    want = open(W_DIR + '/slow.sha').read().strip()
    n = console('sha256sum /root/Downloads/end.bin', 3)
    check(wait(want, 10, n) is not None, 'at the end: the file is whole (sha256)')
    if fails:
        print('run-browser-extras-test: %d checks failed' % fails)
        print(log()[-6000:])
        sys.exit(1)
    sys.exit(0)

# 1. A WOFF2 font: the four squares green (about 4 x 120 x 120 pixels;
# sans-serif's letters would be a fraction of that)
n = console('browser http://10.0.2.2:%s/font.html &' % HP, 2)
desktop()
time.sleep(5)
mon('sendkey meta_l-up')
g = wait_colour(0x12AB34, 40000, 60)
snap('font')
check(g >= 40000, 'WOFF2: the web font is loaded and drawn (%d pixels of its green squares)' % g)

# 2. WebSocket
mon('sendkey ctrl-l'); time.sleep(1)
type_('10.0.2.2:%s/ws.html?%s\n' % (HP, WSP))
g = wait_colour(0x20C060, 30000, 40)
snap('ws')
check(g >= 30000, 'WebSocket: open, text, binary and a long message echoed, closed (%d pixels of green)' % g)
if g < 30000:
    print('  (%d pixels of red: an error)' % count(0xC02020))

# 3. Local storage kept on disk: set, closed, started again
mon('sendkey ctrl-l'); time.sleep(1)
type_('10.0.2.2:%s/store.html\n' % HP)
a = wait_colour(0xC0A040, 30000, 30)
check(a >= 30000, 'local storage: the page sets an item (%d pixels of amber)' % a)
n = len(log())
mon('sendkey alt-f4')
check(wait(r'org\.rustica\.browser ended', 90, n) is not None, 'the browser closes (its storage written)')
# A lock as an older browser left its databases after a crash (DG2: a
# "NAME.lock" directory; every use then waited 5 s and failed): removed
# when it starts, the item still there
n = console("ls -R /root/.local/share/apps/org.rustica.browser/servo | head -20; for f in /root/.local/share/apps/org.rustica.browser/servo/webstorage/*/webstorage.sqlite; do mkdir $f.lock && echo LOCKED-$((40+2)); done", 3)
wait(r'LOCKED-42', 20, n)
locked = 'LOCKED-42' in log()[n:]
n = console('browser http://10.0.2.2:%s/store.html &' % HP, 2)
if not locked:
    print('\n'.join('    ' + l for l in log()[n - 2000:].splitlines()[-24:]))
check(locked and wait(r'removed a stale lock', 60, n) is not None and 'another browser has' not in log()[n:],
      'storage: a stale lock left by a crashed browser is removed when it starts (and the storage is its own)')
desktop()
v = wait_colour(0x6040C0, 30000, 60)
snap('store')
check(v >= 30000, 'local storage: after the browser started again the item is still there (%d pixels of violet)' % v)

# 4. A download paused and resumed
download_check()

# 5. Video plays (the media backend's picture loop): red, then blue
desktop()
mon('sendkey esc'); time.sleep(1)
n = len(log())
mon('sendkey ctrl-l'); time.sleep(1)
type_('10.0.2.2:%s/video.html\n' % HP)
def reddish():
    return count(0xE03010, tol=40)
def bluish():
    return count(0x1040E0, tol=40)
red = 0
end = time.time() + 40
while time.time() < end and red < 20000:
    red = reddish()
    time.sleep(0.5)
blue = 0
end = time.time() + 20
while time.time() < end and blue < 20000:
    blue = bluish()
    time.sleep(0.5)
snap('video')
check(red >= 20000 and blue >= 20000, 'video: an H.264 clip plays (looped, so seeking back too): red, then blue (%d, %d pixels)' % (red, blue))

# 6. MSE in small pieces, a seek whose data comes after it began
mon('sendkey esc'); time.sleep(1)
mon('sendkey ctrl-l'); time.sleep(1)
type_('10.0.2.2:%s/mse.html\n' % HP)
end = time.time() + 45
g = r = 0
while time.time() < end:
    g, r = count(0x20C060), count(0xC02020)
    if g > 100000 or r > 100000:
        break
    time.sleep(1)
snap('mse')
check(g > 100000, 'MSE: appended in 600-byte pieces, played, sought to 4.4 s with its data appended after the seek began: the time goes on past 6 s (%d green, %d red)' % (g, r))
# (started from the console, the browser's lines are on it)
media = re.findall(r'browser: media(?: #\d+)?: [^\n]*', log())
check(any('pieces' in l for l in media) and any('seek to' in l for l in media), 'the media log: appends summed up, the seek (%d lines)' % len(media))
for l in media[-12:]:
    print('    ' + l)

# 7. A far seek (LB6): seek where nothing is held, the data 0.8 s later
mon('sendkey esc'); time.sleep(1)
mon('sendkey ctrl-l'); time.sleep(1)
n7 = len(log())
type_('10.0.2.2:%s/far.html\n' % HP)
# (blue when it played on, amber when stuck: not the MSE page's colours)
end = time.time() + 70
b = a = 0
while time.time() < end:
    b, a = count(0x2090E0), count(0xE0A020)
    if b > 100000 or a > 100000:
        break
    time.sleep(1)
snap('far')
check(b > 100000, 'a far seek: to 146.11 s with nothing held there, its data appended 0.8 s later: it plays on past 148.5 s (%d blue, %d amber)' % (b, a))
# (LB7) a right click on the video: its menu (a stream the page feeds: the
# page's address at the video's time)
p7 = find(0x2090E0, (0, 60, SW, SH), run=40)
if p7:
    n = len(log())
    to(p7[0] - 160, p7[1] + 120)
    qmp_events([{'type': 'btn', 'data': {'down': True, 'button': 'right'}}])
    qmp_events([{'type': 'btn', 'data': {'down': False, 'button': 'right'}}])
    check(wait(r'browser: context menu video', 10, n) is not None, 'a right click on the video: the menu for videos (%s)' % (p7,))
    snap('videomenu')
    # Open video page in new tab (the first item)
    mon('sendkey ret')
    check(wait(r'browser: (start|loaded) \S*far\.html#t=\d+', 15, n) is not None, 'Open video page in new tab: the page at the video\'s time')
else:
    check(False, 'a right click on the video: the page not found')
for l in re.findall(r'browser: media(?: #\d+)?: [^\n]*', log()[n7:])[-14:]:
    print('    ' + l)

# 8. The page busy with buffered while the sound plays and seeks come (LB8)
mon('sendkey ctrl-l'); time.sleep(1)
n8 = len(log())
type_('10.0.2.2:%s/busy.html\n' % HP)
end = time.time() + 90
b = a = 0
while time.time() < end:
    b, a = count(0x2090E0), count(0xE0A020)
    if b > 100000 or a > 100000:
        break
    time.sleep(1)
snap('busy')
stands = re.findall(r'media #\d+: the player stands[^\n]*', log()[n8:])
check(b > 100000 and not stands, 'the page asking for buffered all the time while the sound plays and it seeks every 0.7 s: 20 s on, no stuck player (%d blue, %d amber%s)' % (b, a, '; ' + stands[0] if stands else ''))

# Where a stuck page waits (2026-12-10, DG1): the browser's threads by
# name, with what each waits on
n = console('threads netsurf', 4)
wait(r'process \d+: \d+ threads', 30, n)
time.sleep(2)
out = log()[n:]
check('Constellation' in out and 'tokio-runtime' in out and re.search(r'wait +wait_one', out) is not None,
      'threads: the browser\'s threads by name (Constellation, tokio-runtime-N), waiting in wait_one')
for l in out.splitlines()[:30]:
    print('    ' + l)

if fails:
    print('run-browser-extras-test: %d checks failed' % fails)
    print(log()[-6000:])
    sys.exit(1)
PY
r=$?
kill $Q 2>/dev/null; wait $Q 2>/dev/null
[ $r -eq 0 ] && echo "run-browser-extras-test: all checks passed" || echo "run-browser-extras-test: some checks failed"
exit $r

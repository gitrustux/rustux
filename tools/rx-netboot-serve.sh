#!/usr/bin/env bash
# rx-netboot-serve: serve one folder over HTTP for a test machine's UEFI
# HTTP boot (docs/LAB.md "Booting a test build over the network", AI2b R6).
#
# Read-only and small on purpose: GET and HEAD only, Range requests (the
# firmware's HTTP boot asks for parts), no folder listings, nothing outside
# the folder (no "..", no links leading out), and only the test machine's
# address: every other address gets 403. Run it on the lab's own computer,
# never from a web server's folder.
#
#   tools/rx-netboot-serve.sh --allow IP [--bind ADDR] [--port N] FOLDER
#
#   --allow  the test machine's address (repeat for more than one); required
#   --bind   the address to listen on (default 0.0.0.0)
#   --port   the port (default 8080)
#
# The test machine then boots with
#   sudo efibootmgr -c -u http://THIS-COMPUTER:8080/BOOTX64.EFI --next
#   sudo reboot
# (the file is the kernel, rustux.efi, renamed or not).
set -u
ALLOW=() BIND=0.0.0.0 PORT=8080 DIR=""
while [ $# -gt 0 ]; do
    case $1 in
        --allow) ALLOW+=("$2"); shift 2 ;;
        --bind) BIND=$2; shift 2 ;;
        --port) PORT=$2; shift 2 ;;
        -h|--help) sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        -*) echo "rx-netboot-serve: unknown option $1" >&2; exit 2 ;;
        *) DIR=$1; shift ;;
    esac
done
[ -n "$DIR" ] || { echo "usage: rx-netboot-serve.sh --allow IP [--bind ADDR] [--port N] FOLDER" >&2; exit 2; }
[ ${#ALLOW[@]} -gt 0 ] || { echo "rx-netboot-serve: --allow IP is required (the test machine's address)" >&2; exit 2; }
[ -d "$DIR" ] || { echo "rx-netboot-serve: no folder $DIR" >&2; exit 2; }
REAL=$(realpath "$DIR")
case $REAL/ in
    /var/www/*) echo "rx-netboot-serve: not from /var/www (a folder of its own, on this computer)" >&2; exit 2 ;;
esac
exec python3 -I - "$REAL" "$BIND" "$PORT" "${ALLOW[@]}" <<'PY'
import http.server, os, socketserver, sys, time

ROOT, BIND, PORT, ALLOW = sys.argv[1], sys.argv[2], int(sys.argv[3]), set(sys.argv[4:])

class Handler(http.server.BaseHTTPRequestHandler):
    server_version = 'rx-netboot-serve'
    protocol_version = 'HTTP/1.1'
    sys_version = ''

    def log_message(self, fmt, *args):
        sys.stderr.write('%s %s %s\n' % (time.strftime('%H:%M:%S'), self.client_address[0], fmt % args))

    def refuse(self, code, why):
        body = (why + '\n').encode()
        self.send_response(code)
        self.send_header('Content-Type', 'text/plain')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        if self.command != 'HEAD':
            self.wfile.write(body)

    def path_of(self):
        p = self.path.split('?', 1)[0].split('#', 1)[0]
        parts = [x for x in p.split('/') if x]
        if not parts or any(x in ('.', '..') or '\\' in x or x.startswith('.') for x in parts):
            return None
        full = os.path.realpath(os.path.join(ROOT, *parts))
        if not full.startswith(ROOT + os.sep) or not os.path.isfile(full):
            return None
        return full

    def serve(self, body):
        if self.client_address[0] not in ALLOW:
            return self.refuse(403, 'not this address')
        full = self.path_of()
        if full is None:
            return self.refuse(404, 'no such file')
        size = os.path.getsize(full)
        start, end, partial = 0, size - 1, False
        rng = self.headers.get('Range')
        if rng:
            try:
                unit, spec = rng.split('=', 1)
                a, b = spec.split(',')[0].strip().split('-', 1)
                if unit.strip() != 'bytes':
                    raise ValueError
                if a == '':
                    start = max(0, size - int(b))
                else:
                    start = int(a)
                    end = min(int(b), size - 1) if b else size - 1
                if start > end or start >= size:
                    raise ValueError
                partial = True
            except ValueError:
                self.send_response(416)
                self.send_header('Content-Range', 'bytes */%d' % size)
                self.send_header('Content-Length', '0')
                self.end_headers()
                return
        self.send_response(206 if partial else 200)
        self.send_header('Content-Type', 'application/efi' if full.lower().endswith('.efi') else 'application/octet-stream')
        self.send_header('Content-Length', str(end - start + 1))
        self.send_header('Accept-Ranges', 'bytes')
        if partial:
            self.send_header('Content-Range', 'bytes %d-%d/%d' % (start, end, size))
        self.end_headers()
        if not body:
            return
        with open(full, 'rb') as f:
            f.seek(start)
            left = end - start + 1
            while left > 0:
                chunk = f.read(min(left, 1 << 16))
                if not chunk:
                    break
                self.wfile.write(chunk)
                left -= len(chunk)

    def do_GET(self):
        self.serve(True)

    def do_HEAD(self):
        self.serve(False)

    def other(self):
        self.refuse(405, 'GET and HEAD only')

    do_POST = do_PUT = do_DELETE = do_PATCH = do_OPTIONS = other

class Server(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True

srv = Server((BIND, PORT), Handler)
sys.stderr.write('rx-netboot-serve: %s on http://%s:%d/ for %s\n' % (ROOT, BIND, srv.server_address[1], ', '.join(sorted(ALLOW))))
try:
    srv.serve_forever()
except KeyboardInterrupt:
    pass
PY

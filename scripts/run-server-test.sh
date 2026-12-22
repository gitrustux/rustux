#!/bin/bash
# The web server test (2026-12-03, the server stack: docs/SERVER.md,
# docs/TESTS.md): the server packages (scripts/make-server-packages.sh:
# sqlite3, nginx, php) on a disk, Rustux booted in QEMU with a network
# (user mode, the guest's port 80 forwarded to the host), then in the guest
# (scripts/server-test.sh):
#   1. rpg installs the three packages: their programs in /opt/bin, the
#      www-data user, the nginx and php-cgi services started;
#   2. sqlite3 (by PATH): a database made, filled and queried (a join, an
#      aggregate, JSON, full-text search), read again by a second sqlite3;
#   3. the site: files in /var/www/html, additions in
#      /etc/nginx/default.d, nginx restarted, port 80 opened in the
#      firewall; from the host: a static page and a picture with their
#      types and lengths, a missing page 404, gzip, a directory listing, a
#      rewrite (PCRE2), the access log;
#   4. PHP: nginx passing .php to php-cgi over FastCGI (answers larger
#      than nginx's buffers too, phpinfo()), a page that runs
#      PHP, reads a query string and a POSTed form, uses SQLite through
#      PDO, JSON and PCRE;
#   6. svc reload nginx (SV2b, 2026-12-08): SIGHUP to the master, the new
#      configuration served by new workers;
#   5. several processes (fork, 2026-12-03): nginx's master as root and its
#      workers as www-data, php-cgi's parent and four children, a slow PHP
#      request not holding up a quick one, a killed worker replaced.
# Exit status 0 if all is well.
#
#   scripts/run-server-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, dosfstools, python3, curl, and
# cargo (rpg for the packages).
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mformat mmd mcopy mkfs.fat python3 curl; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
W=$(mktemp -d)
trap 'kill $Q 2>/dev/null; rm -rf "$W"' EXIT

# The disk: the packages, the test's script and files
mkdir -p "$W/d/www"
scripts/make-server-packages.sh "$W/d/pkgs" | sed 's/^/  /' || exit 2
cp scripts/server-test.sh "$W/d/t.sh"
printf '<html><body><h1>Rustica serves this</h1></body></html>\n' > "$W/d/www/index.html"
python3 -c "import sys; sys.stdout.write('lorem ipsum dolor sit amet ' * 2000)" > "$W/d/www/big.txt"
python3 - "$W/d/www/fox.png" <<'PY'
import struct, sys, zlib
w, h = 64, 48
raw = b''.join(b'\0' + bytes([255, 101, 0]) * w for _ in range(h))
def chunk(t, d):
    return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b'')
open(sys.argv[1], 'wb').write(png)
PY
mkdir -p "$W/d/www/files" && echo one > "$W/d/www/files/a.txt" && echo two > "$W/d/www/files/b.txt"
cp scripts/server-test.php "$W/d/www/test.php"
cp scripts/server-test-db.php "$W/d/db.php"
cp scripts/server-test-dbweb.php "$W/d/dbweb.php"
truncate -s 128M "$W/data.img"
mkfs.fat -F 32 -n SRVTEST "$W/data.img" >/dev/null
mcopy -s -i "$W/data.img" "$W/d"/* ::

dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI

PORT=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
qemu-system-x86_64 -machine q35 -m 2G -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw \
    -drive file="$W/data.img",if=none,id=d,format=raw -device virtio-blk-pci,drive=d \
    -netdev user,id=n0,hostfwd=tcp:127.0.0.1:$PORT-:80 -device virtio-net-pci,netdev=n0 \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait >/dev/null 2>&1 &
Q=$!
export PORT
python3 - "$W" <<'PY'
import os, re, socket, subprocess, sys, time
W_DIR = sys.argv[1]
LOG, MON = W_DIR + '/console.log', W_DIR + '/mon'
PORT = os.environ['PORT']
fails = 0

def check(ok, what):
    global fails
    print(('  ok   ' if ok else '  FAIL ') + what, flush=True)
    if not ok:
        fails += 1

def mon(cmd):
    for _ in range(100):
        try:
            c = socket.socket(socket.AF_UNIX)
            c.connect(MON)
            break
        except OSError:
            time.sleep(0.1)
    c.recv(4096)
    c.sendall((cmd + '\n').encode())
    time.sleep(0.15)
    c.close()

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

NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', '>': 'shift-dot', '&': 'shift-7', '=': 'equal'}

def type_(text):
    for ch in text:
        mon('sendkey ' + ('shift-' + ch.lower() if ch.isupper() else ch if ch.isalnum() else NAMES[ch]))

def curl(path, *args):
    r = subprocess.run(['curl', '-s', '-m', '20', '-D', '-', *args, 'http://127.0.0.1:%s%s' % (PORT, path)], capture_output=True)
    return r.stdout.decode('latin1')

if not wait(r'rustux.*:.*/root.* > ', 150):
    print('no shell prompt')
    print(log()[-3000:])
    sys.exit(1)
time.sleep(2)
n = len(log())
# The disk's script does the work in the guest; its lines say how it went
type_('mount LABEL=SRVTEST /mnt && sh /mnt/t.sh\n')

# 1. The packages
m = wait(r'INSTALLED status=\d+', 180, n)
out = log()[n:]
check(m is not None and m.group(0) == 'INSTALLED status=0', 'rpg installs sqlite3, nginx and php')
check(all(re.search(r'(?m)^%s\s' % p, out) for p in ('sqlite3', 'nginx', 'php')), 'rpg list --installed has them')
# FoxDen step FD8: server packages are Kind: service, the bundle with them
m = wait(r'KINDS-END', 60, n)
out = log()[n:]
seg = out[out.find('BUNDLE status'):out.find('KINDS-END')] if m else ''
check('BUNDLE status=0' in out and all(re.search(r'(?m)^%s\s' % p, seg) for p in ('nginx', 'php', 'sqlite3', 'web-server')),
      'rpg list --kind service: nginx, php, sqlite3 and the web-server bundle')

# 2. SQLite
m = wait(r'SQLITE-DONE', 120, n)
out = log()[n:]
check(m is not None, 'the sqlite3 part ran (sqlite3 found in /opt/bin by PATH)')
check('join: Ada|Rustux|3' in out, 'sqlite3: a table made and filled; a join')
check('sum: 6' in out and 'avg: 2.0' in out, 'sqlite3: an aggregate')
check('json: [1,2,3]|Ada' in out, 'sqlite3: JSON functions')
check('fts: a quick fox document' in out, 'sqlite3: full-text search (FTS5)')
check('again: 3 rows, integrity ok' in out, 'sqlite3: the file read again by another sqlite3, integrity_check ok')

# 3. nginx
m = wait(r'PHP-UP|PHP-FAILED', 90, n)
check(m is not None, 'the site set up, the services looked at')
if m:
    out = log()[n:]
    if 'INSTALLED status=0' in out:
        check('syntax is ok' in out and 'test is successful' in out, 'nginx -t: the configuration with default.d is good')
        check(re.search(r'nginx\s.*running', out) is not None and re.search(r'php-cgi\s.*running', out) is not None, 'svc list: the nginx and php-cgi services run')
        check('NGINX-UP' in out, 'nginx listens on port 80')
        r = curl('/')
        check(' 200 ' in r.splitlines()[0] if r else False, 'GET / from the host: 200 (%s)' % (r.splitlines()[0] if r else 'no answer'))
        check('Rustica serves this' in r and re.search(r'(?im)^content-type: text/html', r) is not None, 'the page and its type')
        check(re.search(r'(?im)^server: nginx', r) is not None, 'Server: nginx')
        r = curl('/fox.png')
        check(re.search(r'(?im)^content-type: image/png', r) is not None and re.search(r'(?im)^content-length: \d+', r) is not None, 'a picture: image/png with its length')
        r = curl('/nothing-here')
        check(r.startswith('HTTP/1.1 404'), 'a missing page: 404')
        r = curl('/big.txt', '-H', 'Accept-Encoding: gzip')
        check(re.search(r'(?im)^content-encoding: gzip', r) is not None, 'gzip for a large text file')
        r = curl('/files/')
        check('a.txt' in r and 'b.txt' in r, 'a directory listing (autoindex)')
        # 4. PHP
        if 'PHP-UP' in log()[n:]:
            r = curl('/test.php?name=Rustica')
            check(' 200 ' in (r.splitlines()[0] if r else ''), 'PHP: /test.php answers 200 through FastCGI')
            check('Hello, Rustica' in r, 'PHP: runs, reads the query string')
            check(re.search(r'PHP \d+\.\d+', r) is not None, 'PHP: its version')
            check('pdo: 2 notes' in r, 'PHP: SQLite through PDO (a table made, two rows, counted)')
            check('json: {"fox":true,"n":[1,2]}' in r, 'PHP: json_encode')
            check('preg: hello world' in r, 'PHP: preg_replace (PCRE2)')
            r = curl('/hello/Fox')
            check('Hello, Fox' in r, 'nginx: a rewrite with a regular expression (/hello/Fox to the PHP page)')
            r = curl('/test.php', '-d', 'note=from a form')
            check('posted: from a form' in r, 'PHP: a POSTed form')
            # Answers larger than nginx's buffers (2026-12-04: 502, its
            # ioctl(FIONREAD) on the upstream socket failed)
            r = curl('/test.php?big=40000')
            lines = r.count('of the large answer')
            check(' 200 ' in (r.splitlines()[0] if r else '') and lines == 40000 and 'big: end' in r,
                  'PHP: a 2.4 MB answer, larger than nginx\'s buffers, whole (%d lines)' % lines)
            r = curl('/test.php?info=1')
            check(' 200 ' in (r.splitlines()[0] if r else '') and 'PHP Version' in r and len(r) > 30000,
                  'PHP: phpinfo() (%d bytes)' % len(r))
        else:
            check(False, 'php-cgi listens on 127.0.0.1:9000 (as www-data)')
        # 5. Several processes (fork): nginx's workers as www-data, PHP's
        #    children; a slow PHP request does not hold up another; a
        #    killed worker is replaced
        def procs():
            m0 = len(log())
            type_('sh /mnt/t.sh ps\n')
            wait(r'PS-END\r?\n', 20, m0)
            seg = log()[m0:]
            seg = seg[seg.rfind('PS-START'):]
            rows = [l.split() for l in seg.splitlines() if re.match(r'\s*\d+\s', l)]
            return [(r[0], r[1], r[-1]) for r in rows if len(r) >= 7]
        ps1 = procs()
        masters = [p for p in ps1 if p[2] == 'nginx' and p[1] == 'root']
        workers = [p for p in ps1 if p[2] == 'nginx' and p[1] == 'www-data']
        phps = [p for p in ps1 if p[2] == 'php-cgi' and p[1] == 'www-data']
        check(len(masters) == 1 and len(workers) >= 2, 'nginx: a master as root and its workers as www-data (%d, %d)' % (len(masters), len(workers)))
        check(len(phps) == 5, 'php-cgi: a parent and four children (%d processes)' % len(phps))
        import threading
        slow = {}
        def slow_req():
            slow['r'] = curl('/test.php?sleep=4')
        th = threading.Thread(target=slow_req)
        t0 = time.time()
        th.start()
        time.sleep(0.8)
        r = curl('/test.php?name=Quick')
        quick = time.time() - t0
        th.join()
        check('Hello, Quick' in r and quick < 3.5 and 'slept' in slow.get('r', ''), 'a slow PHP request does not hold up another (%.1f s)' % quick)
        m0 = len(log())
        type_('sh /mnt/t.sh killworker\n')
        k = wait(r'KILLED (\d+)', 20, m0)
        time.sleep(5)
        ps2 = procs()
        workers2 = [p for p in ps2 if p[2] == 'nginx' and p[1] == 'www-data']
        gone = k is not None and all(p[0] != k.group(1) for p in workers2)
        check(gone and len(workers2) == len(workers), 'a killed worker is replaced by the master (SIGCHLD)')
        r = curl('/')
        check(' 200 ' in (r.splitlines()[0] if r else ''), 'and nginx still serves')
        check('the firewall lets tcp port 80 in' in log()[n:], 'rpg service open-ports: port 80 opened (FD8)')
        m0 = len(log())
        type_('sh /mnt/t.sh service\n')
        k = wait(r'SVC-END', 60, m0)
        seg = log()[m0:]
        r = curl('/')
        check(k is not None and 'SVC status=0' in seg and 'nginx: restarted' in seg and 'php-cgi: restarted' in seg
              and re.search(r'running', seg) is not None and ' 200 ' in (r.splitlines()[0] if r else ''),
              'rpg service restart web-server: nginx and php-cgi restarted, serving again (FD8)')
        workers2 = [p for p in procs() if p[2] == 'nginx' and p[1] == 'www-data']
        masters = [p for p in procs() if p[2] == 'nginx' and p[1] == 'root']
        # 6. svc reload nginx (SV2b: SIGHUP to the master, as nginx -s
        #    reload): the configuration read again, new workers, the master
        #    the same
        m0 = len(log())
        type_('sh /mnt/t.sh reload\n')
        k = wait(r'MASTER (\d+) (\d+)', 40, m0)
        r = curl('/')
        check(k is not None and 'RELOAD status=0' in log()[m0:] and re.search(r'(?im)^x-reloaded: yes', r or '') is not None,
              'svc reload nginx: the new configuration serves (SIGHUP to the master)')
        ps3 = procs()
        masters3 = [p for p in ps3 if p[2] == 'nginx' and p[1] == 'root']
        workers3 = [p for p in ps3 if p[2] == 'nginx' and p[1] == 'www-data']
        old_ids = {p[0] for p in workers2}
        check(k is not None and k.group(1) == k.group(2) and [p[0] for p in masters3] == [p[0] for p in masters]
              and len(workers3) == len(workers2) and not old_ids & {p[0] for p in workers3},
              'the master stays; new workers replace the old ones (%d)' % len(workers3))
        type_('sh /mnt/t.sh log\n')
        time.sleep(4)
        out = log()[n:]
        check(re.search(r'GET /fox\.png HTTP/1\.1" 200', out) is not None, 'the access log has the requests')
        m0 = len(log())
        type_('sh /mnt/t.sh errors\n')
        wait(r'ERRORS-END\r?\n', 20, m0)
        seg = log()[m0:]
        seg = seg[seg.rfind('ERRORS-START'):]
        # (the worker killed above is an alert of its own: "exited on signal")
        bad = [l for l in seg.splitlines() if ('[alert]' in l or '[emerg]' in l or '[crit]' in l) and 'exited on signal' not in l]
        check(not bad, 'nginx\'s error log has no alerts (%d: %s)' % (len(bad), bad[:2]))
# 7. SpiderMonkey (W4d): the jstest package, then its checks
m0 = len(log())
type_('sh /mnt/t.sh js\n')
m = wait(r'JS-END status=\d+', 240, m0)
seg = log()[m0:]
check('JSPKG status=0' in seg, 'rpg installs the jstest package')
check(m is not None and m.group(0) == 'JS-END status=0' and 'jstest: all checks passed' in seg,
      'jstest: SpiderMonkey runs its %d checks' % seg.count('  ok   '))
if not (m and m.group(0) == 'JS-END status=0'):
    print(seg[-3000:])
# 8. MariaDB (SV3): the package, PHP's mysqli and PDO, a page through
#    nginx, a restart (the data kept), a clean stop
m0 = len(log())
type_('sh /mnt/t.sh db\n')
m = wait(r'DB-WEB-READY', 300, m0)
time.sleep(2)
seg = log()[m0:]
check('DBPKG status=0' in seg, 'rpg installs the mariadb package (its data folder made, the service started)')
check('CONFD there' in seg and 'DEFAULTS status=0' in seg, 'its settings folder /etc/mariadb/conf.d is there, and its settings read (G3)')
nc = re.search(r'([^\n]*)\n[^\n]*NOCONFD', seg)
print('  (without conf.d: %s)' % (nc.group(1).strip() if nc else '?'))
check(re.search(r'-rw------- .*root-password', seg) is not None, "root's password is readable by root only")
check(re.search(r'wrong password: refused \d+', seg) is not None, 'a wrong password is refused')
check('version: 12.3.4-MariaDB' in seg, 'PHP (PDO) connects to MariaDB 12.3.4 on 127.0.0.1')
check(re.search(r'mysqli: 3 14\.75 fox,owl,\S+ 3', seg) is not None, 'tables made, rows written and read (PDO, mysqli; a rollback undone; UTF-8; JSON)')
check('engine: InnoDB' in seg, 'the table is InnoDB')
check(re.search(r'localhost: Localhost via UNIX socket 3', seg) is not None, 'mysqli to "localhost": the Unix socket /run/mysqld/mysqld.sock')
check('pdo socket: 3' in seg, 'PDO with unix_socket=')
check(re.search(r's[rwx-]{9} .*mysql .*mysqld\.sock', seg) is not None, 'the socket is in /run/mysqld (runtime_dir=)')
check('client: 3 /run/mysqld/mysqld.sock' in seg, 'the mariadb client: a query given with -e, over the socket')
check(re.search(r'client stdin: \S+lan', seg) is not None, 'the mariadb client: statements read from its input')
check('dump inserts: 1' in seg, 'mariadb-dump writes the table out')
r = curl('/db.php')
check(r is not None and re.search(r'dearest: \S+lan', r) is not None, 'a page through nginx and php-cgi reads MariaDB as its own user (%r)' % (r or '')[-40:])
if fails:
    print(seg[-2500:])
    print(r)
m0 = len(log())
type_('sh /mnt/t.sh dbrestart\n')
m = wait(r'DB-END', 300, m0)
seg = log()[m0:]
check(re.search(r'after restart: 3 14\.75 fox,owl,\S+ 3', seg) is not None, 'svc restart mariadb: the data is still there')
check(re.search(r'SHUTDOWNS [2-9]', seg) is not None and '[ERROR]' not in seg, 'svc restart and svc stop: clean shutdowns (TERM), no errors in its log')
if not m or 'after restart: 3' not in seg:
    print(seg[-3000:])
type_('poweroff\n')
time.sleep(3)
if fails or os.environ.get("VERBOSE"):
    print(log()[n:][-4000:])
sys.exit(1 if fails else 0)
PY
r=$?
[ $r -eq 0 ] && echo "run-server-test: all checks passed" || echo "run-server-test: some checks failed"
exit $r

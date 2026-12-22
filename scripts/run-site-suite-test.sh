#!/bin/bash
# The nightly site suite's test (FoxLabs AI2b R5, 2026-12-22; docs/LAB.md,
# docs/TESTS.md): scripts/run-site-suite.sh run twice in QEMU on two pages
# served from the build machine. The first run makes the baseline (exit 0).
# Before the second, page A is broken on purpose: another colour, a
# script error, a 5 s wait before the server answers; page B stays as it
# was. The second run must exit 1, its summary name page A (the screen's
# regions, the new page error, slower) and not page B, keep A's
# screenshots (before and now) and log beside it, and make itself the
# baseline. Exit status 0 if all is well.
#
#   scripts/run-site-suite-test.sh [KERNEL.efi]
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
W=$(mktemp -d)
mkdir "$W/www"
echo good > "$W/mode"
cat > "$W/server.py" <<'PY'
import http.server, os, sys, time
W = sys.argv[1]
GOOD_A = b'<!DOCTYPE html><html><head><title>Page A</title></head><body style="background:#12ab34;margin:0;height:100vh"><h1 style="color:white;font:48px sans-serif;padding:40px">Page A</h1></body></html>'
BAD_A = b'<!DOCTYPE html><html><head><title>Page A</title></head><body style="background:#d01020;margin:0;height:100vh"><h1 style="color:white;font:48px sans-serif;padding:40px">Page A, broken</h1><script>brokenOnPurposeForTheSuite();</script></body></html>'
B = b'<!DOCTYPE html><html><head><title>Page B</title></head><body style="background:#3456c8;margin:0;height:100vh"><h1 style="color:white;font:48px sans-serif;padding:40px">Page B</h1></body></html>'
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        bad = open(W + '/mode').read().strip() == 'bad'
        if self.path.startswith('/a.html'):
            if bad:
                time.sleep(5)
            body = BAD_A if bad else GOOD_A
        elif self.path.startswith('/b.html'):
            body = B
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header('Content-Type', 'text/html')
        self.send_header('Content-Length', str(len(body)))
        self.send_header('Cache-Control', 'no-store')
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a):
        pass
s = http.server.ThreadingHTTPServer(('', 0), H)
open(W + '/port', 'w').write(str(s.server_address[1]))
s.serve_forever()
PY
python3 -I "$W/server.py" "$W" &
HS=$!
trap 'kill $HS 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
for _ in $(seq 50); do [ -s "$W/port" ] && break; sleep 0.1; done
P=$(cat "$W/port")
printf '# the test pages\nhttp://10.0.2.2:%s/a.html\nhttp://10.0.2.2:%s/b.html\n' "$P" "$P" > "$W/sites.txt"
fails=0
check() { if eval "$2"; then echo "  ok   $1"; else echo "  FAIL $1"; fails=$((fails + 1)); fi; }

scripts/run-site-suite.sh --kernel "$EFI" --sites "$W/sites.txt" --secs 20 --out "$W/out" > "$W/run1" 2>&1
r1=$?
cat "$W/run1"
check 'the first run: exit 0, the baseline made' '[ $r1 = 0 ] && grep -q "The first run" "$W/run1" && [ -f "$W/out/baseline/report.txt" ] && [ -f "$W/out/baseline/01.png" ]'

echo bad > "$W/mode"
scripts/run-site-suite.sh --kernel "$EFI" --sites "$W/sites.txt" --secs 20 --out "$W/out" > "$W/run2" 2>&1
r2=$?
cat "$W/run2"
N=$(ls -d "$W"/out/2*/ | tail -n 1)
check 'the second run: exit 1 (something differs)' '[ $r2 = 1 ]'
check 'page A: the screen differs' 'sed -n "/a.html:/,/^ *[0-9]* http/p" "$N/summary.txt" | grep -q "the screen differs"'
check 'page A: its new page error' 'grep -q "a new page error: .*brokenOnPurposeForTheSuite" "$N/summary.txt"'
check 'page A: slower' 'grep -q "slower: " "$N/summary.txt"'
check 'page B: not named' '! grep -q "b.html:" "$N/summary.txt"'
check 'page A kept: 01.png, 01-before.png, 01.log; page B not' '[ -f "$N/01.png" ] && [ -f "$N/01-before.png" ] && [ -f "$N/01.log" ] && [ ! -f "$N/02.png" ]'
check 'the second run is the baseline now' 'grep -q "brokenOnPurposeForTheSuite" "$W/out/baseline/01.log"'

if [ $fails = 0 ]; then echo "run-site-suite-test: all checks passed"; else echo "run-site-suite-test: $fails checks failed"; exit 1; fi

#!/usr/bin/env python3
# labbuildd: FoxLabs' builder service (AI6, LB11 2026-12-16; docs/LAB.md
# "AI6"). Runs as the user labbuild on the project's server, listening on
# 127.0.0.1 only; web/lab-builder/api.php passes HTTPS requests to it.
# Each build runs scripts/lab-builder/lab-build.sh in a throwaway container
# (rootless Docker, image rustica-builder): no network, a
# memory-only /work, its /out, 4 CPUs, 6 GB, no capabilities, a time
# limit; the SDK of the newest build not newer than the asker's system,
# read only. Nothing of a build is kept but its result, for a day.
#
#   labbuildd.py serve [--port 8740] [--no-container]
#   labbuildd.py token new NAME | list | revoke NAME
#
# API (each request with X-Lab-Token):
#   GET  /v1/sdk                  the SDKs here
#   POST /v1/builds               body: the project (.tar.gz, at most 8 MB);
#                                 X-Lab-Target: the system's version
#                                 -> 202 {"id"}
#   GET  /v1/builds/ID            {"state": queued|running|done, ...};
#                                 done: "result", "log", "test_log"
#   GET  /v1/builds/ID/candidate  the program, when it built and passed
import hashlib, json, os, re, secrets, shutil, subprocess, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HOME = os.environ.get('LABBUILD_HOME', '/var/lib/labbuild')
SDKS = HOME + '/sdk'
JOBS = HOME + '/jobs'
TOKENS = HOME + '/tokens'
HERE = os.path.dirname(os.path.abspath(__file__))
IMAGE = os.environ.get('LABBUILD_IMAGE', 'rustica-builder')
WORKERS = int(os.environ.get('LABBUILD_WORKERS', '2'))
MAX_QUEUE = 8
MAX_BODY = 8 << 20
TIME_LIMIT = int(os.environ.get('LABBUILD_TIME', '2400'))
NO_CONTAINER = False
lock = threading.Lock()
queue = []

# Versions (the system's, the SDKs') are the builds' numbers, 0.N.N
# (0.2.62), or 0.N for a development build (not release.sh's:
# VERSION_ID=0.1, before 0.1.0), and nothing else (2026-12-23): another
# form is refused, never sorted by a guess (a change of format must change
# this first)
VERSION = re.compile(r'0\.(0|[1-9][0-9]{0,5})(?:\.(0|[1-9][0-9]{0,5}))?')

def vkey(v):
    m = VERSION.fullmatch(v)
    if not m:
        raise ValueError('%r is not a version of the form 0.N.N (as 0.2.62) or 0.N' % v)
    return (int(m.group(1)), -1 if m.group(2) is None else int(m.group(2)))

def tokens():
    out = {}
    try:
        for l in open(TOKENS):
            f = l.split()
            if len(f) >= 2:
                out[f[0]] = f[1]
    except OSError:
        pass
    return out

def who(token):
    if not token or len(token) > 200:
        return None
    return tokens().get(hashlib.sha256(token.encode()).hexdigest())

def sdks():
    """{version: its folder} (make-sdk.sh's rustica-sdk-V folders)"""
    out = {}
    try:
        for d in os.listdir(SDKS):
            try:
                v = open(os.path.join(SDKS, d, 'VERSION')).read().strip()
            except OSError:
                continue
            if VERSION.fullmatch(v):
                out[v] = d
            else:
                log('SDK %s refused: its VERSION %r is not of the form 0.N.N (as 0.2.62) or 0.N' % (d, v))
    except OSError:
        pass
    return out

def sdk_for(target):
    ok = sorted((v for v in sdks() if vkey(v) <= vkey(target)), key=vkey)
    return ok[-1] if ok else None

def log(m):
    print('labbuildd: ' + m, flush=True)

def run_job(jid):
    d = os.path.join(JOBS, jid)
    meta = json.load(open(d + '/meta.json'))
    meta['state'] = 'running'
    meta['started'] = time.time()
    json.dump(meta, open(d + '/meta.json', 'w'))
    out = d + '/out'
    os.makedirs(out, exist_ok=True)
    sdk = os.path.join(SDKS, sdks().get(meta['sdk'], meta['sdk']))
    log('build %s for %s (SDK %s, target %s)' % (jid, meta['who'], meta['sdk'], meta['target']))
    if NO_CONTAINER:
        cmd = [HERE + '/lab-build.sh', d + '/in.tar.gz', sdk, out, meta['target']]
    else:
        cmd = ['docker', 'run', '--rm', '--name', 'lab-' + jid, '--network', 'none',
               '--tmpfs', '/work:rw,exec,size=3g', '--tmpfs', '/tmp:rw,exec,size=1g',
               '--cpus', '4', '--memory', '6g', '--pids-limit', '1024',
               '--security-opt', 'no-new-privileges', '--security-opt', 'apparmor=unconfined', '--cap-drop', 'ALL',
               '-e', 'LAB_WORK=/work', '-e', 'LAB_STD_CACHE=/opt/std-target', '-e', 'LAB_TARGET_DIR=/work/target',
               '-v', d + '/in.tar.gz:/in/project.tar.gz:ro', '-v', sdk + ':/sdk:ro', '-v', out + ':/out',
               '-v', HERE + ':/lab:ro', IMAGE, '/lab/lab-build.sh', '/in/project.tar.gz', '/sdk', '/out', meta['target']]
    try:
        r = subprocess.run(cmd, stdout=open(d + '/run.log', 'w'), stderr=subprocess.STDOUT, timeout=TIME_LIMIT)
        code = r.returncode
    except subprocess.TimeoutExpired:
        if not NO_CONTAINER:
            subprocess.run(['docker', 'kill', 'lab-' + jid], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        code = -1
        open(out + '/build.log', 'a').write('\nlabbuildd: stopped after %d s\n' % TIME_LIMIT)
    meta['state'] = 'done'
    meta['code'] = code
    meta['finished'] = time.time()
    json.dump(meta, open(d + '/meta.json', 'w'))
    log('build %s done (%d) in %d s' % (jid, code, meta['finished'] - meta['started']))

def worker():
    while True:
        jid = None
        with lock:
            if queue:
                jid = queue.pop(0)
        if jid:
            try:
                run_job(jid)
            except Exception as e:
                log('build %s failed: %s' % (jid, e))
        else:
            time.sleep(1)

def sweeper():
    while True:
        now = time.time()
        for j in os.listdir(JOBS) if os.path.isdir(JOBS) else []:
            try:
                m = json.load(open(os.path.join(JOBS, j, 'meta.json')))
                if m.get('state') == 'done' and now - m.get('finished', now) > 86400:
                    shutil.rmtree(os.path.join(JOBS, j), ignore_errors=True)
            except Exception:
                pass
        time.sleep(600)

def read(path, limit):
    try:
        with open(path, 'rb') as f:
            b = f.read()
        return b[-limit:].decode('utf-8', 'replace')
    except OSError:
        return ''

class H(BaseHTTPRequestHandler):
    server_version = 'labbuildd'
    def log_message(self, *a):
        pass

    def send(self, code, obj=None, raw=None, ctype='application/json'):
        b = raw if raw is not None else json.dumps(obj).encode()
        self.send_response(code)
        self.send_header('Content-Type', ctype)
        self.send_header('Content-Length', str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def auth(self):
        w = who(self.headers.get('X-Lab-Token', ''))
        if not w:
            self.send(401, {'error': 'no such token (labbuildd.py token new NAME on the server)'})
        return w

    def job(self, w, jid):
        d = os.path.join(JOBS, jid)
        try:
            m = json.load(open(d + '/meta.json'))
        except (OSError, ValueError):
            return None, None
        return (m, d) if m.get('who') == w else (None, None)

    def do_GET(self):
        w = self.auth()
        if not w:
            return
        p = self.path.split('?')[0]
        if p == '/v1/sdk':
            m = sdks()
            vs = sorted(m, key=vkey)
            return self.send(200, {'sdks': vs, 'emulated': [v for v in vs if os.path.isfile(os.path.join(SDKS, m[v], 'qemu', 'rustux.efi'))], 'you': w})
        m = re.fullmatch(r'/v1/builds/([a-z0-9]{16})(/candidate)?', p)
        if not m:
            return self.send(404, {'error': 'no such path'})
        meta, d = self.job(w, m.group(1))
        if not meta:
            return self.send(404, {'error': 'no such build'})
        if m.group(2):
            try:
                return self.send(200, raw=open(d + '/out/candidate', 'rb').read(), ctype='application/octet-stream')
            except OSError:
                return self.send(404, {'error': 'no program (it did not build or did not pass the check)'})
        if meta['state'] != 'done':
            with lock:
                pos = queue.index(m.group(1)) + 1 if m.group(1) in queue else 0
            return self.send(200, {'state': meta['state'], 'position': pos, 'sdk': meta['sdk']})
        try:
            res = json.load(open(d + '/out/result.json'))
        except (OSError, ValueError):
            res = {'built': False, 'error': 'no result: ' + read(d + '/run.log', 2000)}
        self.send(200, {'state': 'done', 'result': res, 'log': read(d + '/out/build.log', 200000), 'test_log': read(d + '/out/test.log', 8000),
                        'candidate': os.path.isfile(d + '/out/candidate')})

    def do_POST(self):
        w = self.auth()
        if not w:
            return
        if self.path.split('?')[0] != '/v1/builds':
            return self.send(404, {'error': 'no such path'})
        n = int(self.headers.get('Content-Length', '0'))
        if n <= 0 or n > MAX_BODY:
            return self.send(413, {'error': 'a project is at most 8 MB'})
        body = self.rfile.read(n)
        if body[:2] != b'\x1f\x8b':
            return self.send(400, {'error': 'not a .tar.gz'})
        target = self.headers.get('X-Lab-Target', '')
        if not VERSION.fullmatch(target):
            return self.send(400, {'error': 'X-Lab-Target: the system\'s version, of the form 0.N.N (as 0.2.62) or 0.N, not %r' % target[:40]})
        sdk = sdk_for(target)
        if not sdk:
            return self.send(409, {'error': 'no SDK here for %s or older' % target})
        with lock:
            if len(queue) >= MAX_QUEUE:
                return self.send(429, {'error': 'the builder is busy; try again in a few minutes'})
            jid = secrets.token_hex(8)
            d = os.path.join(JOBS, jid)
            os.makedirs(d, mode=0o700)
            open(d + '/in.tar.gz', 'wb').write(body)
            json.dump({'id': jid, 'who': w, 'target': target, 'sdk': sdk, 'state': 'queued', 'queued': time.time()}, open(d + '/meta.json', 'w'))
            queue.append(jid)
            pos = len(queue)
        log('build %s queued for %s (%d bytes)' % (jid, w, n))
        self.send(202, {'id': jid, 'position': pos, 'sdk': sdk})

def main():
    global NO_CONTAINER
    a = sys.argv[1:]
    if a[:2] == ['token', 'new'] and len(a) == 3:
        if not re.fullmatch(r'[A-Za-z0-9._-]{1,40}', a[2]):
            sys.exit('a token\'s name: letters, digits, . _ -')
        t = 'lbt-' + secrets.token_urlsafe(32)
        os.makedirs(HOME, exist_ok=True)
        with open(TOKENS, 'a') as f:
            f.write('%s %s %s\n' % (hashlib.sha256(t.encode()).hexdigest(), a[2], time.strftime('%Y-%m-%d')))
        os.chmod(TOKENS, 0o600)
        print('A token for %s (shown once: enter it in FoxLabs, or lab builder set URL):\n%s' % (a[2], t))
        return
    if a[:2] == ['token', 'list']:
        for h, n in tokens().items():
            print(n)
        return
    if a[:2] == ['token', 'revoke'] and len(a) == 3:
        ls = [l for l in open(TOKENS) if l.split()[1:2] != [a[2]]]
        open(TOKENS, 'w').writelines(ls)
        print('revoked: %s' % a[2])
        return
    if not a or a[0] != 'serve':
        sys.exit('usage: labbuildd.py serve [--port N] [--no-container] | token new NAME | token list | token revoke NAME')
    NO_CONTAINER = '--no-container' in a
    port = int(a[a.index('--port') + 1]) if '--port' in a else 8740
    host = '0.0.0.0' if '--any-address' in a else '127.0.0.1'   # (tests: reached from QEMU's guest)
    os.makedirs(JOBS, exist_ok=True)
    # builds left running by a restart are lost: say so
    for j in os.listdir(JOBS):
        try:
            p = os.path.join(JOBS, j, 'meta.json')
            m = json.load(open(p))
            if m.get('state') != 'done':
                m.update(state='done', code=-2, finished=time.time())
                json.dump(m, open(p, 'w'))
        except Exception:
            pass
    for _ in range(WORKERS):
        threading.Thread(target=worker, daemon=True).start()
    threading.Thread(target=sweeper, daemon=True).start()
    log('serving on %s:%d (%s, %d at a time)' % (host, port, 'no container' if NO_CONTAINER else 'image ' + IMAGE, WORKERS))
    ThreadingHTTPServer((host, port), H).serve_forever()

main()

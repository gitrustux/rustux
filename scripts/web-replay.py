#!/usr/bin/env python3
# A web page recorded once and served again offline (2026-12-19, YT1;
# docs/TESTS.md): an HTTPS server for the browser tests that answers for
# real sites' names (the guest's /etc/hosts points them at it; its
# certificate, for those names, from the test's CA).
#
#   web-replay.py record DIR CERT KEY PORT   # forwards to the real site, keeps every answer in DIR
#   web-replay.py replay DIR CERT KEY PORT   # answers from DIR only: no network
#
# A request is keyed by its method, host, path and query (and a POST's
# body); replaying, a POST whose body was not recorded gets the first
# answer recorded for its address. What is not recorded: 404. Video
# streams (googlevideo.com) and ads and logging are not fetched: 204.
# DIR/index.json lists the answers; DIR/b/ holds their bodies. A
# recording is a copy of someone else's pages: it is kept out of git.
import gzip, hashlib, http.client, http.server, json, os, ssl, sys, threading

MODE, DIR, CERT, KEY, PORT = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], int(sys.argv[5])
os.makedirs(DIR + '/b', exist_ok=True)
IDX = DIR + '/index.json'
index = json.load(open(IDX)) if os.path.exists(IDX) else {}
lock = threading.Lock()
SKIP = ('googlevideo.com', 'doubleclick.net', 'googlesyndication.com', 'googleadservices.com', 'google-analytics.com',
        'play.google.com', '/api/stats/', '/log_event', '/ptracking', '/generate_204', '/pagead/')
HOP = {'connection', 'keep-alive', 'transfer-encoding', 'content-encoding', 'content-length', 'alt-svc',
       'strict-transport-security', 'content-security-policy', 'content-security-policy-report-only', 'report-to',
       'cross-origin-opener-policy', 'cross-origin-opener-policy-report-only', 'permissions-policy', 'nel'}

def key(method, host, path, body):
    k = '%s https://%s%s' % (method, host, path)
    return k + (' #' + hashlib.sha1(body).hexdigest()[:16] if method == 'POST' and body else '')

class H(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, fmt, *a):
        sys.stderr.write('web-replay: %s\n' % (fmt % a))
    def answer(self, status, headers, body):
        self.send_response(status)
        for k, v in headers:
            if k.lower() not in HOP:
                self.send_header(k, v)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        if self.command != 'HEAD':
            self.wfile.write(body)
    def handle_any(self):
        host = (self.headers.get('Host') or '').split(':')[0]
        n = int(self.headers.get('Content-Length') or 0)
        body = self.rfile.read(n) if n else b''
        full = host + self.path
        if any(s in full for s in SKIP):
            return self.answer(204, [], b'')
        k = key(self.command, host, self.path, body)
        with lock:
            e = index.get(k)
            if e is None and self.command == 'POST':
                pre = key('POST', host, self.path, b'')
                e = next((v for kk, v in index.items() if kk.startswith(pre + ' #') or kk == pre), None)
        if e is not None:
            return self.answer(e['status'], e['headers'], open(DIR + '/b/' + e['body'], 'rb').read())
        if MODE != 'record':
            self.log_message('not recorded: %s', k)
            return self.answer(404, [('Content-Type', 'text/plain')], b'not recorded\n')
        hdrs = {k2: v for k2, v in self.headers.items() if k2.lower() not in ('host', 'connection', 'accept-encoding', 'content-length', 'proxy-connection')}
        hdrs['Accept-Encoding'] = 'gzip'
        try:
            c = http.client.HTTPSConnection(host, timeout=60, context=ssl.create_default_context())
            c.request(self.command, self.path, body=body or None, headers=hdrs)
            r = c.getresponse()
            data = r.read()
            if (r.getheader('Content-Encoding') or '').lower() == 'gzip':
                data = gzip.decompress(data)
            status, headers = r.status, r.getheaders()
            c.close()
        except Exception as x:
            self.log_message('upstream failed: %s: %s', k, x)
            return self.answer(502, [], b'')
        name = hashlib.sha1(k.encode()).hexdigest()
        open(DIR + '/b/' + name, 'wb').write(data)
        with lock:
            index[k] = {'status': status, 'headers': headers, 'body': name}
            json.dump(index, open(IDX + '.new', 'w'), indent=0)
            os.replace(IDX + '.new', IDX)
        self.answer(status, headers, data)
    do_GET = do_POST = do_HEAD = do_OPTIONS = do_PUT = handle_any

ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(CERT, KEY)

class S(http.server.ThreadingHTTPServer):
    daemon_threads = True
    def finish_request(self, request, client_address):
        # TLS in each connection's own thread, its handshake within 30 s
        # (2026-12-20: with the listening socket wrapped, the handshake ran
        # in accept(), so one connection that sent nothing stopped every
        # other: YouTube's page in the YT1 test stayed loading, at times)
        request.settimeout(30)
        try:
            tls = ctx.wrap_socket(request, server_side=True)
        except (OSError, ssl.SSLError) as x:
            sys.stderr.write('web-replay: no TLS from %s: %s\n' % (client_address[0], x))
            return
        tls.settimeout(None)
        try:
            self.RequestHandlerClass(tls, client_address, self)
        finally:
            tls.close()

srv = S(('127.0.0.1', PORT), H)
print('web-replay: %s %s on 127.0.0.1:%d (%d answers)' % (MODE, DIR, PORT, len(index)), flush=True)
srv.serve_forever()

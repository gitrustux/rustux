#!/usr/bin/env python3
# A stand-in for the AI provider (Anthropic's Messages API), for FoxLabs'
# tests (LB9, 2026-12-11, docs/LAB.md, scripts/run-lb9-test.sh): labd is
# pointed at it by /etc/lab.conf (api=http://10.0.2.2:PORT), so the tests
# need no key and cost nothing.
#
#   lab-standin.py PORT DIR
#
# GET /v1/models: the models, if x-api-key is GOOD_KEY (else 401).
# POST /v1/messages: every request kept as DIR/NN.json ({"headers", "body"}).
# The answer depends on the last user message:
#   - tool results: a text "RESULTS: [id is_error=...] first 400 chars | ..."
#   - text with lines "CALL TOOL key=value ..." (b64=BASE64 of a JSON object
#     for richer inputs): those tool calls (after a
#     thinking block with a signature, which labd must send back as it is)
#   - other text: "ECHO: the text"
# Usage is always 1200 input and 300 output tokens (100 of the input read
# from the cache when the request asks for caching).
import json, os, re, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

GOOD_KEY = 'sk-ant-test-good-key-0123456789'
PORT, DIR = int(sys.argv[1]), sys.argv[2]
os.makedirs(DIR, exist_ok=True)
n = [0]


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def reply(self, code, obj):
        b = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header('content-type', 'application/json')
        self.send_header('content-length', str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def authorized(self):
        if self.headers.get('x-api-key') != GOOD_KEY:
            self.reply(401, {'type': 'error', 'error': {'type': 'authentication_error', 'message': 'invalid x-api-key'}})
            return False
        return True

    def do_GET(self):
        if not self.path.startswith('/v1/models'):
            return self.reply(404, {'type': 'error', 'error': {'type': 'not_found_error', 'message': 'no'}})
        if self.authorized():
            self.reply(200, {'data': [{'id': m, 'type': 'model'} for m in ('claude-sonnet-5-5', 'claude-opus-5-5', 'claude-haiku-5-5')]})

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get('content-length', '0'))) or b'{}')
        n[0] += 1
        with open('%s/%02d.json' % (DIR, n[0]), 'w') as f:
            json.dump({'headers': {k.lower(): v for k, v in self.headers.items()}, 'body': body}, f, indent=1)
        if not self.authorized():
            return
        last = body['messages'][-1]
        content = last['content'] if isinstance(last['content'], list) else [{'type': 'text', 'text': last['content']}]
        results = [b for b in content if b.get('type') == 'tool_result']
        texts = ' '.join(b.get('text', '') for b in content if b.get('type') == 'text')
        cached = any('cache_control' in b for b in body.get('system', []) if isinstance(b, dict))
        usage = {'input_tokens': 1100 if cached else 1200, 'output_tokens': 300, 'cache_creation_input_tokens': 0, 'cache_read_input_tokens': 100 if cached else 0}
        calls = []
        if not results:
            for line in texts.split('\n'):
                for m in re.finditer(r'CALL (\w+)((?: \w+=\S+)*)', line):
                    inp = {}
                    for kv in m.group(2).split():
                        k, v = kv.split('=', 1)
                        if k == 'b64':  # an input too rich for key=value: base64 of its JSON
                            import base64
                            inp.update(json.loads(base64.b64decode(v)))
                            continue
                        inp[k] = int(v) if v.lstrip('-').isdigit() else (v == 'true' if v in ('true', 'false') else v)
                    calls.append((m.group(1), inp))
        if results:
            out = []
            for r in results:
                c = r.get('content')
                c = c if isinstance(c, str) else ' '.join(x.get('text', '') for x in c or [])
                out.append('[%s is_error=%s] %s' % (r['tool_use_id'], bool(r.get('is_error')), c[:400].replace('\n', ' / ')))
            return self.reply(200, {'id': 'msg_%d' % n[0], 'type': 'message', 'role': 'assistant', 'model': body['model'], 'stop_reason': 'end_turn',
                                    'content': [{'type': 'text', 'text': 'RESULTS: ' + ' | '.join(out)}], 'usage': usage})
        if calls:
            blocks = [{'type': 'thinking', 'thinking': 'Looking first.', 'signature': 'sig-%d' % n[0]}]
            blocks += [{'type': 'tool_use', 'id': 'toolu_%d_%d' % (n[0], k), 'name': t, 'input': i} for k, (t, i) in enumerate(calls)]
            return self.reply(200, {'id': 'msg_%d' % n[0], 'type': 'message', 'role': 'assistant', 'model': body['model'], 'stop_reason': 'tool_use',
                                    'content': blocks, 'usage': usage})
        self.reply(200, {'id': 'msg_%d' % n[0], 'type': 'message', 'role': 'assistant', 'model': body['model'], 'stop_reason': 'end_turn',
                         'content': [{'type': 'text', 'text': 'ECHO: ' + texts[:200]}], 'usage': usage})


ThreadingHTTPServer(('0.0.0.0', PORT), H).serve_forever()

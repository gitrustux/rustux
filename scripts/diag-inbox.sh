#!/bin/bash
# What has come into rustux.com's report inbox (FoxLabs; docs/LAB.md):
# the reports by date, and the crash reports grouped by their crash
# (LB7), the most frequent first.
#
#   scripts/diag-inbox.sh [INBOX]        (default /var/www/rustux.com/diag-inbox)
#   then: tar -xzf INBOX/ID.tar.gz -C /tmp/r     to read one
set -u
IN=${1:-/var/www/rustux.com/diag-inbox}
python3 - "$IN" <<'PY'
import json, glob, os, sys, collections
d = sys.argv[1]
recs = []
for f in sorted(glob.glob(os.path.join(d, '*.json'))):
    try:
        recs.append(json.load(open(f)))
    except Exception:
        pass
print('%d reports in %s' % (len(recs), d))
crashes = collections.defaultdict(list)
for r in recs:
    c = r.get('crash')
    if c:
        crashes[(c.get('program', ''), c.get('kind', ''), c.get('signature', ''))].append(r)
    else:
        print('  %s  %-8s %-10s %3d files  %s' % (r.get('received', '')[:16], r.get('topic', ''), r.get('version', ''), r.get('files', 0), r['id']))
if crashes:
    print('\ncrashes (by their signature):')
    for (prog, kind, sig), rs in sorted(crashes.items(), key=lambda x: -len(x[1])):
        vers = sorted({r.get('version', '') for r in rs})
        print('  %3d x %s: %s  [%s]  %s' % (len(rs), prog, kind, ', '.join(vers), sig))
        print('        newest: %s' % max(rs, key=lambda r: r.get('received', ''))['id'])
PY

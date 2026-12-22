#!/bin/bash
# What has come into rustux.com's report inbox (FoxLabs; docs/LAB.md):
# the reports by date, and the crash reports grouped by their crash
# (LB7), the most frequent first.
#
#   scripts/diag-inbox.sh [INBOX]        (default /var/www/rustux.com/diag-inbox)
#   scripts/diag-inbox.sh --html FILE [INBOX]
#   then: tar -xzf INBOX/ID.tar.gz -C /tmp/r     to read one
#
# --html FILE (AI2b R8, docs/LAB.md "Reports grouped by signature") writes
# the same grouping as one page that needs nothing else: each crash's
# signature, how many reports and how many times in all, the first and
# the last, the versions and the devices, its reports newest first; and
# the other reports. The inbox's reports are private (they are the users'
# machines): the page is for the owner, not for a public folder. It is
# written to FILE, which must not be under /var/www (put it on the site
# yourself, behind a password, if you want it there).
set -u
HTML=""
if [ "${1:-}" = "--html" ]; then
    HTML=${2:?--html needs a file}
    shift 2
    case $(realpath -m "$HTML") in
        /var/www/*) echo "diag-inbox: not under /var/www (write it elsewhere, then copy it yourself)" >&2; exit 2 ;;
    esac
fi
IN=${1:-/var/www/rustux.com/diag-inbox}
python3 -I - "$IN" "$HTML" <<'PY'
import json, glob, os, sys, collections, html, time
d, out = sys.argv[1], sys.argv[2]
recs = []
for f in sorted(glob.glob(os.path.join(d, '*.json'))):
    try:
        r = json.load(open(f))
        if isinstance(r, dict) and 'id' in r:
            recs.append(r)
    except Exception:
        pass
crashes = collections.defaultdict(list)
others = []
for r in recs:
    c = r.get('crash')
    if isinstance(c, dict) and c:
        crashes[(c.get('program', ''), c.get('kind', ''), c.get('signature', ''))].append(r)
    else:
        others.append(r)
def times(rs):
    n = 0
    for r in rs:
        try:
            n += max(1, int(r['crash'].get('count', 1)))
        except (TypeError, ValueError):
            n += 1
    return n
groups = sorted(crashes.items(), key=lambda x: (-len(x[1]), -times(x[1]), x[0]))

if not out:
    print('%d reports in %s' % (len(recs), d))
    for r in others:
        print('  %s  %-8s %-10s %3d files  %s' % (r.get('received', '')[:16], r.get('topic', ''), r.get('version', ''), r.get('files', 0), r['id']))
    if groups:
        print('\ncrashes (by their signature):')
        for (prog, kind, sig), rs in groups:
            vers = sorted({r.get('version', '') for r in rs})
            print('  %3d x %s: %s  [%s]  %s' % (len(rs), prog, kind, ', '.join(vers), sig))
            print('        newest: %s' % max(rs, key=lambda r: r.get('received', ''))['id'])
    sys.exit(0)

e = html.escape
def when(r):
    return r.get('received', '')[:16].replace('T', ' ')
rows = []
for (prog, kind, sig), rs in groups:
    rs = sorted(rs, key=lambda r: r.get('received', ''), reverse=True)
    vers = sorted({r.get('version', '') for r in rs if r.get('version')})
    devs = sorted({r.get('device', '') for r in rs if r.get('device')})
    reports = ''.join('<li><code>%s</code> %s %s</li>' % (e(r['id']), e(when(r)), e(r.get('version', ''))) for r in rs[:20])
    more = '<li>and %d more</li>' % (len(rs) - 20) if len(rs) > 20 else ''
    rows.append('<tr><td class="n">%d</td><td class="n">%d</td><td><b>%s</b>: %s<div class="sig">%s</div>'
                '<details><summary>%d report%s</summary><ul>%s%s</ul></details></td><td>%s<br>%s</td><td>%s</td><td>%s</td></tr>'
                % (len(rs), times(rs), e(prog), e(kind), e(sig), len(rs), '' if len(rs) == 1 else 's', reports, more,
                   e(when(rs[-1])), e(when(rs[0])), e(', '.join(vers)), e(', '.join(devs[:5]) + (' ...' if len(devs) > 5 else ''))))
other = ''.join('<tr><td>%s</td><td>%s</td><td>%s</td><td class="n">%s</td><td><code>%s</code></td></tr>'
                % (e(when(r)), e(r.get('topic', '')), e(r.get('version', '')), e(str(r.get('files', 0))), e(r['id']))
                for r in sorted(others, key=lambda r: r.get('received', ''), reverse=True))
crash_table = ('<table><thead><tr><th>Reports</th><th>Times</th><th>Crash</th><th>First, last</th><th>Versions</th><th>Devices</th></tr></thead><tbody>%s</tbody></table>'
               % ''.join(rows)) if rows else '<p>None.</p>'
other_table = ('<table><thead><tr><th>Received</th><th>Topic</th><th>Version</th><th>Files</th><th>Report</th></tr></thead><tbody>%s</tbody></table>'
               % other) if other else '<p>None.</p>'
page = '''<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex">
<title>Rustica reports by signature</title>
<style>
body { font: 15px/1.45 system-ui, sans-serif; margin: 2rem auto; max-width: 72rem; padding: 0 1rem; color: #1d1d1f; background: #fafafa; }
h1 { font-size: 1.5rem; margin-bottom: .2rem; } h2 { font-size: 1.15rem; margin-top: 2rem; }
.meta { color: #666; margin-top: 0; }
table { border-collapse: collapse; width: 100%; background: #fff; }
th, td { text-align: left; vertical-align: top; padding: .45rem .6rem; border-bottom: 1px solid #e4e4e4; overflow-wrap: anywhere; }
th { font-weight: 600; font-size: .85rem; color: #555; border-bottom: 2px solid #ccc; }
td.n { text-align: right; font-variant-numeric: tabular-nums; width: 4rem; }
.sig { font-family: ui-monospace, monospace; font-size: .85rem; color: #444; margin-top: .2rem; }
details { margin-top: .3rem; font-size: .85rem; } ul { margin: .3rem 0; padding-left: 1.2rem; }
code { font-size: .85rem; }
@media (prefers-color-scheme: dark) { body { background: #17171a; color: #e6e6e6; } table { background: #202024; }
  th, td { border-color: #333; } th { color: #aaa; } .sig { color: #bbb; } .meta { color: #999; } }
</style></head><body>
<h1>Rustica reports by signature</h1>
'''
meta = '%d reports in the inbox, %d of them crash reports in %d groups; made %s. Private: these are the users\u2019 machines.' % (
    len(recs), sum(len(rs) for _, rs in groups), len(groups), time.strftime('%Y-%m-%d %H:%M UTC', time.gmtime()))
page += ('<p class="meta">' + e(meta) + '</p>\n<h2>Crashes, the most reported first</h2>\n' + crash_table +
         '\n<h2>Other reports, the newest first</h2>\n' + other_table + '\n</body></html>\n')
tmp = out + '.tmp'
with open(tmp, 'w') as f:
    f.write(page)
os.chmod(tmp, 0o600)
os.replace(tmp, out)
print('diag-inbox: %d crash group%s, %d other report%s: %s' % (len(groups), '' if len(groups) == 1 else 's', len(others), '' if len(others) == 1 else 's', out))
PY

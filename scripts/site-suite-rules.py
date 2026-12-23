# The site suite's rules per site (FoxLabs AI2, 2026-12-22): read by
# run-site-suite.sh, which takes these functions in (exec); run alone,
# `python3 -I scripts/site-suite-rules.py FILE` checks a rules file (exit 0
# if it is sound, 2 with the line that is not). The format is in
# run-site-suite.sh's header.
import re
import sys

def read_rules(path):
    """[(url or prefix*, [rule...])]; a line it cannot read stops the run"""
    out = []
    for k, l in enumerate(open(path, errors='replace'), 1):
        l = l.strip()
        if not l or l.startswith('#'):
            continue
        parts = l.split()
        for r in parts[1:]:
            if not (r in ('loads', 'no-crash', 'no-page-errors') or re.fullmatch(r'load<=\d+(\.\d+)?', r) or re.fullmatch(r'page-errors<=\d+', r)
                    or r.startswith('ignore-errors=') or re.fullmatch(r'ignore-screen=((top|upper|lower|bottom)-(left|centre-left|centre-right|right),?)+', r)):
                print('run-site-suite: %s line %d: unknown rule %s' % (path, k, r))
                sys.exit(2)
            if r.startswith('ignore-errors='):
                try:
                    re.compile(r.split('=', 1)[1])
                except re.error as ex:
                    print('run-site-suite: %s line %d: %s' % (path, k, ex))
                    sys.exit(2)
        out.append((parts[0], parts[1:]))
    return out

def rules_for(url):
    rs = []
    for u, r in RULE_LINES:
        if u == url or (u.endswith('*') and url.startswith(u[:-1])):
            rs += r
    return rs

def ignored(url, line):
    return any(re.search(r.split('=', 1)[1], line) for r in rules_for(url) if r.startswith('ignore-errors='))

def broken_rules(url, e):
    """The rules this site's run fails, in words"""
    bad = []
    errs = [x for x in e['page_error_lines'] if not ignored(url, x)]
    for r in rules_for(url):
        if r == 'loads' and e['load'] is None:
            bad.append('loads (it did not: %s)' % e['outcome'])
        elif r.startswith('load<=') and e['load'] is not None and e['load'] > float(r[6:]):
            bad.append('%s s (it took %.1f s)' % (r, e['load']))
        elif r == 'no-crash' and e['crashes']:
            bad.append('no-crash (%d crashes)' % e['crashes'])
        elif r == 'no-page-errors' and errs:
            bad.append('no-page-errors (%d: %s)' % (len(errs), errs[0]))
        elif r.startswith('page-errors<=') and len(errs) > int(r[13:]):
            bad.append('%s (%d)' % (r, len(errs)))
    return bad

def screen_ignored(url):
    out = set()
    for r in rules_for(url):
        if r.startswith('ignore-screen='):
            out |= set(r.split('=', 1)[1].split(','))
    return out


if __name__ == '__main__':
    read_rules(sys.argv[1])

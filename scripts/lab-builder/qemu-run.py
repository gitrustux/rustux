#!/usr/bin/env python3
# qemu-run.py: one emulated test of a candidate driver (AI6, LB11
# 2026-12-16; lab-build.sh runs it). Boots the system (rustux.efi) in QEMU
# with TCG and the device under test, serves the candidate and the profile
# from WORK/serve on 127.0.0.1 (the guest's 10.0.2.2), types the commands at
# the console as the tests do, and keeps the console and labtest's JSON.
#
#   qemu-run.py RUSTUX.efi WORK VVVV:DDDD "QEMU ARGS" TEST.log TEST.json
import functools, http.server, json, os, re, shlex, socket, subprocess, sys, threading, time

EFI, W, IDS, QARGS, LOGF, JSONF = sys.argv[1:7]
# the firmware: one image (-bios), or code and variables (Debian trixie's 4M pair)
OVMF = next((p for p in ('/usr/share/ovmf/OVMF.fd', '/usr/share/qemu/OVMF.fd') if os.path.exists(p)), None)
FW = ['-bios', OVMF] if OVMF else None
if not FW:
    for code, vars_ in (('/usr/share/OVMF/OVMF_CODE_4M.fd', '/usr/share/OVMF/OVMF_VARS_4M.fd'), ('/usr/share/OVMF/OVMF_CODE.fd', '/usr/share/OVMF/OVMF_VARS.fd')):
        if os.path.exists(code) and os.path.exists(vars_):
            import shutil
            shutil.copy(vars_, W + '/vars.fd')
            FW = ['-drive', 'if=pflash,format=raw,readonly=on,file=' + code, '-drive', 'if=pflash,format=raw,file=%s/vars.fd' % W]
            break
if not FW:
    sys.exit('qemu-run: no OVMF firmware')
NAMES = {' ': 'spc', '\n': 'ret', '-': 'minus', '/': 'slash', '.': 'dot', ';': 'semicolon', '>': 'shift-dot', '<': 'shift-comma',
         '&': 'shift-7', '=': 'equal', '|': 'shift-backslash', '_': 'shift-minus', '"': 'shift-apostrophe', "'": 'apostrophe',
         ':': 'shift-semicolon', ',': 'comma', '$': 'shift-4', '*': 'shift-8', '(': 'shift-9', ')': 'shift-0', '+': 'shift-equal'}

# the files, served to the guest
handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=W + '/serve')
http.server.SimpleHTTPRequestHandler.log_message = lambda *a: None
srv = http.server.ThreadingHTTPServer(('127.0.0.1', 0), handler)
port = srv.server_address[1]
threading.Thread(target=srv.serve_forever, daemon=True).start()

img = W + '/boot.img'
subprocess.run(['dd', 'if=/dev/zero', 'of=' + img, 'bs=1M', 'count=256', 'status=none'], check=True)
subprocess.run(['mformat', '-i', img, '-F', '::'], check=True)
subprocess.run(['mmd', '-i', img, '::/EFI', '::/EFI/BOOT'], check=True)
subprocess.run(['mcopy', '-i', img, EFI, '::/EFI/BOOT/BOOTX64.EFI'], check=True)
mon_path, clog = W + '/mon', W + '/c.log'
for f in (mon_path, clog):
    try:
        os.unlink(f)
    except OSError:
        pass
cmd = ['qemu-system-x86_64', '-machine', 'q35,accel=tcg', '-m', '1G', '-smp', '2'] + FW + [
       '-drive', 'file=%s,format=raw' % img, '-display', 'none', '-debugcon', 'file:' + clog, '-no-reboot',
       '-monitor', 'unix:%s,server,nowait' % mon_path, '-nic', 'none',
       '-device', 'virtio-net-pci,netdev=n0', '-netdev', 'user,id=n0'] + shlex.split(QARGS)
print('qemu-run: ' + ' '.join(cmd))
qerr = open(W + '/qemu.err', 'w')
q = subprocess.Popen(cmd, stdout=qerr, stderr=subprocess.STDOUT)

class Gone(Exception):
    pass

def log():
    try:
        return open(clog, 'rb').read().decode('latin1')
    except OSError:
        return ''

def mon(c):
    """A monitor command; Gone when QEMU has ended (its socket with it)"""
    if q.poll() is not None:
        raise Gone()
    for _ in range(100):
        try:
            s = socket.socket(socket.AF_UNIX)
            s.connect(mon_path)
            break
        except OSError:
            if q.poll() is not None:
                raise Gone()
            time.sleep(0.1)
    try:
        s.recv(4096)
        s.sendall((c + '\n').encode())
        time.sleep(0.04)
    except OSError:
        raise Gone()
    finally:
        s.close()

def type_(t):
    for ch in t:
        mon('sendkey ' + ('shift-' + ch.lower() if ch.isupper() else ch if ch.isalnum() else NAMES[ch]))

result = None
try:
    end = time.time() + 300
    while time.time() < end and not re.search(r'rustux.*:.*/root.* > ', log()):
        if q.poll() is not None:
            raise Gone()
        time.sleep(0.5)
    if not re.search(r'rustux.*:.*/root.* > ', log()):
        result = {'error': 'the system did not reach its shell within 300 s (test.log)'}
        raise Gone()
    time.sleep(4)
    for _ in range(8):
        mon('sendkey ctrl-c')
        time.sleep(0.5)
        n = len(log())
        type_('echo READY""42\n')
        time.sleep(2.5)
        if 'READY42' in log()[n:]:
            break
    url = 'http://10.0.2.2:%d' % port
    # the commands as a script fetched by a short line: keys typed through
    # QEMU's monitor are sometimes lost when the guest is busy, so the line
    # is short, and tried again (three times at most) when no result comes
    open(W + '/serve/r.sh', 'w').write(
        'curl -s -o /tmp/cand %s/candidate\ncurl -s -o /tmp/profile.toml %s/profile.toml\nchmod 755 /tmp/cand\n'
        'labtest --profile /tmp/profile.toml --find %s --candidate /tmp/cand --emulated --json /tmp/r.json\n'
        'echo LABRESULT-BEGIN\ncat /tmp/r.json\necho\necho LABRESULT-END\n' % (url, url, IDS))
    for attempt in range(3):
        mon('sendkey ctrl-c')
        time.sleep(1)
        n = len(log())
        type_('curl -s -o /tmp/r.sh %s/r.sh; shell /tmp/r.sh\n' % url)
        end = time.time() + int(os.environ.get('LAB_TEST_TIME', '1200'))
        while time.time() < end and 'LABRESULT-END' not in log()[n:] and 'not found' not in log()[n:]:
            if q.poll() is not None:
                raise Gone()
            time.sleep(1)
        m = re.search(r'\nLABRESULT-BEGIN\r?\n(.*?)LABRESULT-END', log()[n:], re.S)
        if m:
            try:
                result = json.loads(m.group(1).replace('\r', ''))
                break
            except ValueError as e:
                result = {'error': 'the result could not be read: %s' % e}
        else:
            result = {'error': 'no result within the time limit'}
        print('qemu-run: attempt %d: %s' % (attempt + 1, result['error']))
except Gone:
    if result is None:
        qerr.flush()
        e = open(W + '/qemu.err').read().strip()
        # QEMU's own message (before its register dump), else its last words
        said = [l for l in e.splitlines() if l.startswith('qemu') or 'error' in l.lower() or 'assert' in l.lower()]
        err = ' / '.join(said[:4]) if said else e[-300:]
        tail = log().strip().splitlines()[-3:]
        result = {'error': 'QEMU ended by itself (exit %s) before the test was done%s; the console ended: %s' % (q.poll(), ': ' + err if err else '', ' / '.join(tail))}
finally:
    q.kill()
    q.wait()
    srv.shutdown()
    open(LOGF, 'w').write(log()[-200000:])
    json.dump(result or {'error': 'the test did not run'}, open(JSONF, 'w'), indent=1)
print('qemu-run: %s' % ('passed %s, failed %s, skipped %s' % (result.get('passed'), result.get('failed'), result.get('skipped')) if result and 'error' not in result else (result or {}).get('error')))

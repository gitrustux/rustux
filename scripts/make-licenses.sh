#!/bin/bash
# The licences of what Rustica ships (0.3.0, docs/RELEASES.md "Licences"),
# from scripts/licenses.toml: each component's own licence files, a
# COMPONENTS.txt and a SOURCES.txt in each place it is installed (the
# image's files/usr/share/licenses, each app's userspace/apps/ID/licenses,
# each server package's opt/share/licenses/PKG: a folder of its own, as two
# packages never own the same file).
#
#   scripts/make-licenses.sh          write them (on the development machine:
#                                     it reads cargo's registry, the ports'
#                                     build folders and the third-party
#                                     sources), and scripts/licenses.sha256
#   scripts/make-licenses.sh --check  only look: the inputs (the list, the
#                                     Cargo.lock files, the licence files in
#                                     git, the ports' recipes) and what was
#                                     written are as licenses.sha256 says;
#                                     exit 1 otherwise. Needs nothing but
#                                     this checkout (release.sh runs it)
#
# The crates: those each Cargo.lock names that this machine's cargo has
# unpacked (~/.cargo/registry/src: the ones built here) or
# userspace/build/servo-crates has; each distinct licence text is kept
# once (rust-crates/texts/), CRATES.txt names each crate's.
# The third-party archives (tar: in the list): searched as make-sources.sh
# does ($RX_SOURCES_FROM, userspace/build/src, /var/www/rustux.com/step/src),
# also inside rustux-thirdparty-*.tar.gz.
set -euo pipefail
cd "$(dirname "$0")/.."
MODE=write
[ "${1:-}" = --check ] && MODE=check
exec python3 -I - "$MODE" "${RX_SOURCES_FROM:-}" <<'PY'
import fnmatch, glob, hashlib, io, os, re, shutil, sys, tarfile, tomllib, zipfile

mode, sources_from = sys.argv[1], sys.argv[2]
LIST, SUMS = "scripts/licenses.toml", "scripts/licenses.sha256"
GEN = "scripts/make-licenses.sh"
URL = "https://rustux.com/rustica/source/"

def sha(b): return hashlib.sha256(b).hexdigest()
def die(m): print("make-licenses: " + m, file=sys.stderr); sys.exit(1)

def read_sums():
    try: lines = open(SUMS).read().splitlines()
    except OSError: return {}, {}
    ins, outs = {}, {}
    for l in lines:
        kind, h, p = l.split(" ", 2)
        (ins if kind == "in" else outs)[p] = h
    return ins, outs

comps = tomllib.load(open(LIST, "rb"))["component"]
apps = sorted(d for d in os.listdir("userspace/apps")
              if os.path.isfile(f"userspace/apps/{d}/RPG/control") and not os.path.isfile(f"userspace/apps/{d}/webapp"))

def roots(c):
    out = []
    for d in c["dest"]:
        if d == "image": out.append("files/usr/share/licenses")
        elif d == "app:*": out += [f"userspace/apps/{a}/licenses" for a in apps]
        elif d.startswith("app:"): out.append(f"userspace/apps/{d[4:]}/licenses")
        elif d.startswith("server:"): out.append(f"userspace/server/{d[7:]}/opt/share/licenses/{d[7:]}")
        else: die(f"{c['name']}: dest {d}?")
    return out

def where(root):   # where a root's files are once installed
    if root.startswith("files/"): return "/" + root[len("files/"):]
    m = re.match(r"userspace/apps/([^/]+)/licenses", root)
    if m: return f"/apps/{m.group(1)}/licenses (the app {m.group(1)})"
    m = re.match(r"userspace/server/([^/]+)/opt/share/licenses/", root)
    return f"/opt/share/licenses/{m.group(1)} (the package {m.group(1)})"

# The inputs --check can see in this checkout
def tracked_inputs():
    ins = {LIST: None, GEN: None}
    for c in comps:
        for f in c["files"]:
            if f.startswith("crates:"):
                for l in f[7:].split(","): ins[l] = None
            elif f.startswith("lines:"):
                if not f.split(":")[1].startswith("userspace/build/"): ins[f.split(":")[1]] = None
            elif f.startswith(("build:", "tar:", "rust-std", "cargo:")): pass
            elif f.startswith("font:"): ins[f[5:]] = None
            elif os.path.isdir(f):
                for p in licence_files(f): ins[p] = None
            else: ins[f] = None
    # what decides the untracked inputs: the versions in the recipes, the toolchain
    for p in ["userspace/ports/mozjs/recipe.sh", "userspace/ports/servo/recipe.sh", "userspace/ports/mariadb/recipe.sh",
              "userspace/ports/thirdparty-sources", "rust-toolchain.toml"]:
        ins[p] = None
    # the standard texts kept here for crates without their own
    for p in glob.glob(f"{TEXTS}/*"): ins[p] = None
    return {p: sha(open(p, "rb").read()) for p in sorted(ins)}

# Standard licence texts for crates that carry none, where neither another
# crate nor the toolchain has a copy (BSL-1.0, LGPL-2.1-or-later, MPL-2.0:
# Debian's common-licenses and boost.org, verbatim), and texts a vendored
# source lacks (ICU's LICENSE, from its git at the vendored commit)
TEXTS = "scripts/licence-texts"

LIC = re.compile(r"^(licen[cs]e|copying|notice|copyright|unlicense|readme\.ijg$|ftl\.txt$)", re.I)
SKIP = {"test", "tests", "testing", "python", "tools", "fuzzing", "pgo", "examples", "benches", "target", ".git"}
def licence_files(d):
    # (a folder of licences itself, as helix's themes/licenses: all of it)
    if re.match(r"licen[cs]es$", os.path.basename(d.rstrip("/")), re.I):
        return sorted(os.path.join(d, f) for f in os.listdir(d) if os.path.isfile(os.path.join(d, f)))
    out = []
    for top, dirs, files in os.walk(d):
        dirs[:] = sorted(x for x in dirs if x not in SKIP)
        out += [os.path.join(top, f) for f in sorted(files) if LIC.match(f)]
    return out

if mode == "check":
    ins, outs = read_sums()
    if not ins: die(f"no {SUMS}: run scripts/make-licenses.sh on the development machine")
    now = tracked_inputs()
    bad = [p for p in sorted(set(ins) | set(now)) if ins.get(p) != now.get(p)]
    for p, h in outs.items():
        try: ok = sha(open(p, "rb").read()) == h
        except OSError: ok = False
        if not ok: bad.append(p)
    gen = set()
    for r in {r for c in comps for r in roots(c)}:
        for top, _, files in os.walk(r): gen |= {os.path.join(top, f) for f in files}
    bad += sorted(gen - set(outs))
    if bad:
        print("make-licenses: the licences are out of date (scripts/make-licenses.sh on the development machine, then commit):", file=sys.stderr)
        for p in bad[:20]: print("  " + p, file=sys.stderr)
        sys.exit(1)
    print(f"make-licenses: the licences are current ({len(outs)} files)")
    sys.exit(0)

# --- writing
REG = (glob.glob(os.path.expanduser("~/.cargo/registry/src/*/")) or [None])[0]
SERVO = "userspace/build/servo-crates"
def crate_dir(n, v):
    for d in ([REG + f"{n}-{v}"] if REG else []) + [f"{SERVO}/{n}-{v}"]:
        if os.path.isdir(d): return d
    return None

search = [d for d in (sources_from.split() if sources_from else []) + ["userspace/build/src", "/var/www/rustux.com/step/src"] if os.path.isdir(d)]
def archive(pattern):
    for d in search:
        for f in sorted(glob.glob(os.path.join(d, pattern))): return f, open(f, "rb").read()
    for d in search:
        for f in sorted(glob.glob(os.path.join(d, "rustux-thirdparty-*.tar.gz"))):
            with tarfile.open(f) as t:
                for m in t.getmembers():
                    if m.isfile() and fnmatch.fnmatch(os.path.basename(m.name), pattern):
                        return m.name, t.extractfile(m).read()
    die(f"{pattern}: not found in {', '.join(search) or 'nowhere'} (RX_SOURCES_FROM=DIR)")
def members(blob, name, pattern):
    out = []
    if name.endswith(".zip"):
        with zipfile.ZipFile(io.BytesIO(blob)) as z:
            out = [(n, z.read(n)) for n in sorted(z.namelist()) if fnmatch.fnmatch(n, pattern)]
    else:
        with tarfile.open(fileobj=io.BytesIO(blob)) as t:
            out = [(m.name, t.extractfile(m).read()) for m in t.getmembers() if m.isfile() and fnmatch.fnmatch(m.name, pattern)]
    if not out: die(f"{name}: nothing matches {pattern}")
    return out

def font_notice(path):
    b = open(path, "rb").read()
    off = 12 + (struct_u32(b, 12) if b[:4] == b"ttcf" else 0) if b[:4] == b"ttcf" else 0
    if b[:4] == b"ttcf": off = struct_u32(b, 12)
    n = struct_u16(b, off + 4)
    tab = None
    for i in range(n):
        e = off + 12 + 16 * i
        if b[e:e + 4] == b"name": tab = struct_u32(b, e + 8)
    if tab is None: die(f"{path}: no name table")
    count, store = struct_u16(b, tab + 2), tab + struct_u16(b, tab + 4)
    got = {}
    for i in range(count):
        r = tab + 6 + 12 * i
        plat, enc, lang, nid, ln, so = (struct_u16(b, r + k) for k in range(0, 12, 2))
        if nid in (0, 13, 14) and plat == 3 and lang == 0x409 and nid not in got:
            got[nid] = b[store + so:store + so + ln].decode("utf-16-be")
    ofl = open("files/usr/share/fonts/noto/OFL.txt", encoding="utf-8").read()
    body = ofl[ofl.index("This Font Software is licensed"):]
    head = "\n".join(got[k] for k in (0, 13, 14) if k in got)
    return (f"From the font's own name table ({os.path.basename(path)}):\n\n{head}\n\n" + body).encode()
def struct_u16(b, o): return int.from_bytes(b[o:o + 2], "big")
def struct_u32(b, o): return int.from_bytes(b[o:o + 4], "big")

def rust_std():
    root = os.popen("rustc --print sysroot").read().strip()
    d = os.path.join(root, "share/doc/rust")
    out = []
    for f in ["COPYRIGHT-library.html"]:   # (COPYRIGHT.html: the whole toolchain, 13 MB; programs carry only the library)
        if os.path.isfile(os.path.join(d, f)): out.append((f, open(os.path.join(d, f), "rb").read()))
    for f in sorted(glob.glob(os.path.join(d, "licenses", "*"))):
        if os.path.isfile(f): out.append(("licenses-" + os.path.basename(f), open(f, "rb").read()))
    if not out: die(f"no licence files in {d} (the toolchain's docs)")
    return out

def crates(locks):
    seen, missing = {}, 0
    for l in locks:
        for p in tomllib.load(open(l, "rb")).get("package", []):
            if not (p.get("source") or "").startswith("registry+"): continue
            k = (p["name"], p["version"])
            if k in seen: continue
            d = crate_dir(*k)
            if d is None: missing += 1; continue
            seen[k] = d
    return seen, missing

texts_all = {}
def write_crates(dest, locks):
    found, missing = crates(locks)
    os.makedirs(f"{dest}/texts", exist_ok=True)
    lines, by_id = [], {}
    for (n, v), d in sorted(found.items()):
        meta = tomllib.load(open(f"{d}/Cargo.toml", "rb")).get("package", {})
        lic = meta.get("license") or ("see " + meta["license-file"] if meta.get("license-file") else "?")
        fs = [f for f in sorted(os.listdir(d)) if LIC.match(f) and os.path.isfile(f"{d}/{f}")]
        if meta.get("license-file") and os.path.isfile(f"{d}/{meta['license-file']}") and os.path.basename(meta["license-file"]) not in fs:
            fs.append(meta["license-file"])
        names = []
        for f in fs:
            b = open(f"{d}/{f}", "rb").read()
            t = f"texts/{sha(b)[:12]}-{os.path.basename(f)}"
            if not os.path.exists(f"{dest}/{t}"): open(f"{dest}/{t}", "wb").write(b)
            names.append(t)
            by_id.setdefault(lic, t)
        if names:
            lines.append(f"{n} {v}  {lic}  {' '.join(names)}")
        else:
            authors = ", ".join(meta.get("authors") or []) or "not given"
            lines.append(f"{n} {v}  {lic}  (no licence file in the crate; its authors: {authors}; the texts: {{{{TEXT:{lic}}}}})")
    out = []
    for l in lines:
        m = re.search(r"\{\{TEXT:(.+?)\}\}", l)
        if m:
            # each licence of the expression: another crate's text of it alone,
            # else the toolchain's standard text (rust-std's licenses/)
            names = []
            for atom in [a for a in re.split(r"\s+(?:OR|AND|WITH)\s+|[()/\s]+", m.group(1)) if a]:
                t = by_id.get(atom)
                if not t:
                    std = os.path.join(os.popen("rustc --print sysroot").read().strip(), f"share/doc/rust/licenses/{atom}.txt")
                    if not os.path.isfile(std):
                        std = f"{TEXTS}/{atom}.txt"
                    if os.path.isfile(std):
                        b = open(std, "rb").read()
                        t = f"texts/{sha(b)[:12]}-{atom}.txt"
                        open(f"{dest}/{t}", "wb").write(b)
                names.append(f"{atom} {t}" if t else f"{atom} (no copy here: spdx.org/licenses/{atom})")
            l = l.replace(m.group(0), "; ".join(names))
        out.append(l)
    hdr = ("The crates these programs are built with: NAME VERSION  LICENCE (Cargo.toml's)  its licence files (texts/:\n"
           "each distinct text once). A crate without licence files: the text of its licence from another crate,\n"
           "with that crate's copyright line; the crate's own authors are named.\n\n")
    open(f"{dest}/CRATES.txt", "w").write(hdr + "\n".join(out) + "\n")
    return len(found), missing

def flat(paths):
    # names: the basename, or the path below the files' common folder when two share one
    base = [os.path.basename(p) for p in paths]
    if len(set(base)) == len(base): return base
    common = os.path.commonpath([os.path.dirname(p) for p in paths]) if len(paths) > 1 else ""
    return [os.path.relpath(p, common).replace("/", "-") for p in paths]

all_roots = sorted({r for c in comps for r in roots(c)})
for r in all_roots:
    if os.path.isdir(r): shutil.rmtree(r)
listing = {r: [] for r in all_roots}
report = []
for c in comps:
    for r in roots(c):
        dest = f"{r}/{c['name']}"
        os.makedirs(dest, exist_ok=True)
        got = []
        plain = []
        for f in c["files"]:
            if f.startswith("crates:"):
                n, miss = write_crates(dest, f[7:].split(","))
                got.append(f"CRATES.txt ({n} crates)")
                report.append(f"{dest}: {n} crates ({miss} named in the Cargo.lock files but never built here)")
            elif f == "rust-std":
                for name, b in rust_std(): open(f"{dest}/{name}", "wb").write(b); got.append(name)
            elif f.startswith("lines:"):
                _, p, rng = f.split(":")
                a, b = (int(x) for x in rng.split("-"))
                text = "".join(open(p, encoding="utf-8").readlines()[a - 1:b])
                name = os.path.basename(p) + ".licence.txt"
                open(f"{dest}/{name}", "w").write(f"From {p}, lines {a}-{b}:\n\n{text}")
                got.append(name)
            elif f.startswith("cargo:"):
                p = (REG or "") + f[6:]
                if not os.path.isfile(p): die(f"{c['name']}: no {f[6:]} in cargo's registry")
                name = f[6:].replace("/", "-")
                shutil.copyfile(p, f"{dest}/{name}"); got.append(name)
            elif f.startswith("font:"):
                name = os.path.basename(f[5:]) + ".licence.txt"
                open(f"{dest}/{name}", "wb").write(font_notice(f[5:])); got.append(name)
            elif f.startswith("tar:"):
                _, pat, mem = f.split(":", 2)
                an, blob = archive(pat)
                for mn, b in members(blob, an, mem):
                    name = os.path.basename(an).split(".tar")[0].split(".zip")[0] + "-" + os.path.basename(mn)
                    open(f"{dest}/{name}", "wb").write(b); got.append(name)
            elif f.startswith("build:"):
                d = "userspace/build/" + f[6:]
                if not os.path.isdir(d): die(f"{c['name']}: no {d} (its port's recipe makes it)")
                plain += licence_files(d)
            elif os.path.isdir(f):
                plain += licence_files(f)
            elif os.path.isfile(f):
                plain.append(f)
            else:
                die(f"{c['name']}: no {f}")
        for p, name in zip(plain, flat(plain)):
            shutil.copyfile(p, f"{dest}/{name}"); got.append(name)
        listing[r].append((c, got))

SOURCES = f"""The sources of Rustica
======================

Rustica is free software. Its own code is under the MIT licence; it
carries programs and libraries under other licences: COMPONENTS.txt
lists each one, with its licence files in the folder of its name.

The complete source of each Rustica version, Rustux and every port with
its patches and build scripts, and the third-party sources it is built
from (Servo, SpiderMonkey, MariaDB and the copyleft crates), is published
beside its images, for as long as they are published:

    {URL}VERSION/

VERSION is this system's: VERSION_ID in /etc/os-release, also in
Settings > About. An app or a server package is built from the Rustica
version that published it; {URL} lists them all.
"""
def comp_lines(c, got, r):
    l = [f"{c['name']}  ({c['licence']})"]
    if c.get("note"): l.append(f"    {c['note']}")
    l.append(f"    files: {', '.join(got)}")
    return l
for r in all_roots:
    out = [f"The components in {where(r)}", "=" * 40, "", "NAME  (LICENCE): its licence files are in the folder NAME beside this file.", ""]
    for c, got in listing[r]: out += comp_lines(c, got, r) + [""]
    if r == "files/usr/share/licenses":
        out += ["Shipped with the apps and the server packages (their own licences folders):", ""]
        for o in all_roots:
            if o == r: continue
            out.append(f"{where(o)}: " + ", ".join(f"{c['name']} ({c['licence']})" for c, _ in listing[o]))
        out.append("")
    open(f"{r}/COMPONENTS.txt", "w").write("\n".join(out))
    open(f"{r}/SOURCES.txt", "w").write(SOURCES)

outs = {}
for r in all_roots:
    for top, _, files in os.walk(r):
        for f in files:
            p = os.path.join(top, f)
            os.chmod(p, 0o644)
            outs[p] = sha(open(p, "rb").read())
with open(SUMS, "w") as s:
    for p, h in tracked_inputs().items(): s.write(f"in {h} {p}\n")
    for p in sorted(outs): s.write(f"out {outs[p]} {p}\n")
size = sum(os.path.getsize(p) for p in outs)
for l in report: print("  " + l)
print(f"make-licenses: {len(outs)} files, {size // 1024} KiB, in {len(all_roots)} places; {SUMS}")
PY

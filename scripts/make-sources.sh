#!/bin/bash
# The sources of a build, for publishing beside its images and packages
# (0.3.0, docs/RELEASES.md "Sources"): what the licences of the programs
# in them ask for (GPL-2: NetSurf, MariaDB, the browser; LGPL-2.1: TinyCC;
# MPL-2.0: Servo, SpiderMonkey, Helix and the crates they use), and the
# rest of Rustica's own (MIT) with them, so that the build can be made
# again from these files alone. Two parts:
#
# 1. Rustica's own, for each build (release.sh, step 4c):
#
#      scripts/make-sources.sh [--commit C] DIR VERSION THIRDPARTY-DIR
#      scripts/make-sources.sh --check THIRDPARTY-DIR
#      scripts/make-sources.sh --into DIR      (the archive alone: publish-apps.sh)
#
#    DIR gets rustux-VERSION-src.tar.gz (this repository at HEAD, git
#    archive, without the programs built from it: userspace/bin, apps/bin,
#    server/bin), README.txt (what is where, the third-party archive named
#    with its SHA-256), PACKAGES.txt (the server packages built from it,
#    NAME VERSION: publish-repo.sh --sources keeps those versions in the
#    pool) and SHA256SUMS. --commit C (0.3.0: the builds published before
#    sources were, from BUILDS.txt's commit, release.sh --sources V): that
#    commit instead of HEAD. A commit from before the third-party list
#    (userspace/ports/thirdparty-sources) either fetched nothing (no
#    Servo, SpiderMonkey or MariaDB port, no copyleft crate in its
#    Cargo.lock files: README.txt says so and names no archive) or must
#    have the same third-party inputs as HEAD (those ports and every
#    Cargo.lock unchanged), and then shares HEAD's archive; else refused. THIRDPARTY-DIR must hold, or gets,
#    the third-party archive userspace/ports/thirdparty-sources names:
#    found there, else in userspace/build/src or /var/www/rustux.com/step/src
#    (a handoff brings it there, as NAME or NAME.partNN), and used only
#    with the SHA-256 git has; missing, nothing is written. --check only
#    looks for it, writing nothing (release.sh before it publishes
#    anything, --dry-run too). HEAD is what goes in:
#    uncommitted changes are refused unless RX_SOURCES_DIRTY=1 (a test).
#
# 2. The sources a build fetches, kept out of git (made where the browser
#    and MariaDB are built, when they change; a handoff carries it):
#
#      scripts/make-sources.sh --thirdparty DIR
#
#    DIR gets rustux-thirdparty-FP.tar.gz: Servo's crates with our changes
#    (build/servo-crates), SpiderMonkey (build/mozjs_sys, rustux.patch
#    applied), MariaDB's and fmt's release archives (unchanged, build/src),
#    and the crates from crates.io under a copyleft licence (GPL, LGPL,
#    MPL, EPL, CDDL, with no permissive choice beside it) that a build used
#    (from each Rust package's Cargo.lock, the crates cargo's registry has
#    unpacked). FP: 16 hex digits of a SHA-256 over every file in it, so
#    the same sources give the same name. Its line (name, bytes, SHA-256)
#    is written into userspace/ports/thirdparty-sources: commit it.
set -euo pipefail
cd "$(dirname "$0")/.."
die() { echo "make-sources: $*" >&2; exit 1; }
LIST=userspace/ports/thirdparty-sources
B=userspace/build
# (where else the third-party archive is looked for: RX_SOURCES_FROM, a
# handoff's folder)
FROM="${RX_SOURCES_FROM:+$RX_SOURCES_FROM }$B/src /var/www/rustux.com/step/src /var/www/rustux.com/html/rustica/source/thirdparty"

# The third-party archive git names, put in DIR (found or joined from
# parts); with a second argument, only found (nothing written: --check)
thirdparty_in() {   # DIR [look]
    local dir=$1 look=${2:-} name bytes sum d f
    read -r name bytes sum < <(grep -v '^#' "$LIST" | grep . | head -1) || die "$LIST names no archive"
    if [ -f "$dir/$name" ] && [ "$(sha256sum "$dir/$name" | cut -d' ' -f1)" = "$sum" ]; then
        TPN=$name TPSUM=$sum
        return
    fi
    for d in $FROM; do
        f=""
        if [ -f "$d/$name" ]; then
            f="$d/$name"
        elif [ -f "$d/$name.part00" ] && [ -n "$look" ]; then
            if [ "$(cat "$d/$name".part[0-9][0-9] | wc -c)" = "$bytes" ] && [ "$(cat "$d/$name".part[0-9][0-9] | sha256sum | cut -d' ' -f1)" = "$sum" ]; then
                echo "make-sources: $name in $d, in parts (SHA-256 checked)"
                TPN=$name TPSUM=$sum
                return
            fi
            echo "make-sources: $d/$name.part* are not the one git names (size or SHA-256): left out" >&2
            continue
        elif [ -f "$d/$name.part00" ]; then
            mkdir -p "$dir"
            cat "$d/$name".part[0-9][0-9] > "$dir/$name.join"
            f="$dir/$name.join"
        fi
        [ -n "$f" ] || continue
        if [ "$(stat -c %s "$f")" = "$bytes" ] && [ "$(sha256sum "$f" | cut -d' ' -f1)" = "$sum" ]; then
            if [ -n "$look" ]; then
                echo "make-sources: $name in $d (SHA-256 checked)"
                TPN=$name TPSUM=$sum
                return
            fi
            mkdir -p "$dir"
            [ "$f" = "$dir/$name.join" ] && mv -f "$f" "$dir/$name" || { cp "$f" "$dir/$name.part" && mv -f "$dir/$name.part" "$dir/$name"; }
            chmod 644 "$dir/$name"
            (cd "$dir" && { grep -v " $name\$" SHA256SUMS 2>/dev/null || true; echo "$sum  $name"; } > SHA256SUMS.new && mv -f SHA256SUMS.new SHA256SUMS && chmod 644 SHA256SUMS)
            echo "make-sources: $name from $d (SHA-256 checked)"
            TPN=$name TPSUM=$sum
            return
        fi
        rm -f "$dir/$name.join"
        echo "make-sources: $f is not the one git names (size or SHA-256): left out" >&2
    done
    die "the third-party sources $name are not here (in $dir, or $FROM): the handoff that changed them brings them (scripts/make-sources.sh --thirdparty)"
}

# The copyleft crates a build used: from the Cargo.lock files given, those
# cargo has unpacked (a crate never unpacked was never built into
# anything), each one's licence from its Cargo.toml; their folders
copyleft_crates() {   # REGISTRY LOCK...
    python3 -I - "$@" <<'PY'
import os, re, sys, tomllib
reg, locks = sys.argv[1], sys.argv[2:]
copyleft = re.compile(r"\b(A?GPL|LGPL|MPL|EPL|CDDL)")
permissive = re.compile(r"\b(MIT|Apache|BSD|ISC|Zlib|Unlicense|0BSD|CC0|BSL)")
seen = set()
for lock in locks:
    with open(lock, "rb") as f:
        pkgs = tomllib.load(f).get("package", [])
    for p in pkgs:
        if not (p.get("source") or "").startswith("registry+"):
            continue
        d = os.path.join(reg, "%s-%s" % (p["name"], p["version"]))
        if d in seen or not os.path.isfile(os.path.join(d, "Cargo.toml")):
            continue
        seen.add(d)
        with open(os.path.join(d, "Cargo.toml"), "rb") as f:
            lic = tomllib.load(f).get("package", {}).get("license") or ""
        if not isinstance(lic, str) or not copyleft.search(lic):
            continue
        # a permissive licence offered beside it ("MIT OR MPL-2.0"): that one
        if " OR " in lic and any(permissive.search(a) for a in lic.split(" OR ")):
            continue
        print(d.rstrip("/"))
PY
}
registry() {
    REG=$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/ 2>/dev/null | head -1)
    [ -n "$REG" ] || die "no cargo registry (${CARGO_HOME:-$HOME/.cargo}/registry/src)"
}

if [ "${1:-}" = --check ]; then
    [ $# -eq 2 ] || die "usage: make-sources.sh --check THIRDPARTY-DIR"
    thirdparty_in "$2" look
    echo "make-sources: $TPN found (nothing written)"
    exit 0
fi
# --into DIR (publish-apps.sh, 0.3.0): the third-party archive put in DIR
# alone; its name and SHA-256 on the last line
if [ "${1:-}" = --into ]; then
    [ $# -eq 2 ] || die "usage: make-sources.sh --into DIR"
    thirdparty_in "$2"
    echo "$TPN $TPSUM"
    exit 0
fi

T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT

if [ "${1:-}" = --thirdparty ]; then
    [ $# -eq 2 ] || die "usage: make-sources.sh --thirdparty DIR"
    OUT=$2
    [ -d $B/servo-crates ] || die "no $B/servo-crates (the browser's build makes it: userspace/ports/servo/recipe.sh)"
    [ -d $B/mozjs_sys ] || die "no $B/mozjs_sys (userspace/ports/mozjs/recipe.sh makes it)"
    find_src() { for d in $FROM; do [ -f "$d/$1" ] && { echo "$d/$1"; return; }; done; die "no $1 (in $FROM; userspace/ports/mariadb/recipe.sh fetches it)"; }
    # (the names in the recipe: V=, and fmt's F=$D/fmt-X.zip)
    MARIADB=$(find_src "mariadb-$(sed -n 's/^V=//p' userspace/ports/mariadb/recipe.sh | head -1).tar.gz")
    FMT=$(find_src "$(sed -n 's|^F=\$D/\(fmt-[^ ]*\.zip\)$|\1|p' userspace/ports/mariadb/recipe.sh | head -1)")
    registry
    copyleft_crates "$REG" userspace/rust/*/Cargo.lock > "$T/crates.txt"
    N=$(wc -l < "$T/crates.txt")
    TP=$T/tp
    mkdir -p "$TP/crates" "$TP/archives"
    while read -r d; do cp -a "$d" "$TP/crates/"; done < "$T/crates.txt"
    cp -a $B/servo-crates "$TP/servo-crates"
    tar -C $B --exclude=target -cf - mozjs_sys | tar -C "$TP" -xf -
    cp "$MARIADB" "$FMT" "$TP/archives/"
    FP=$(cd "$TP" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum | sha256sum | cut -c1-16)
    TPN=rustux-thirdparty-$FP
    cat > "$TP/README.txt" <<EOF
Sources a Rustica build fetches, kept out of its git repository (the
builds whose README.txt names $TPN.tar.gz):
  servo-crates/  Servo's crates with Rustux's changes (MPL-2.0;
                 userspace/ports/servo/patch.py in the source archive)
  mozjs_sys/     SpiderMonkey for Servo (MPL-2.0), rustux.patch applied
                 (userspace/ports/mozjs)
  archives/      MariaDB (GPL-2.0) and fmt (MIT), their release archives as
                 downloaded (userspace/ports/mariadb/recipe.sh)
  crates/        the crates from crates.io under a copyleft licence that
                 the Rust programs were built with ($N), unchanged
In the source tree: servo-crates and mozjs_sys go in userspace/build/,
the archives in userspace/build/src/; docs/BUILDING.md says how to build.
EOF
    mv "$TP" "$T/$TPN"
    tar -C "$T" -cf - "$TPN" | gzip -n -6 > "$T/$TPN.tar.gz"
    mkdir -p "$OUT"
    cp "$T/$TPN.tar.gz" "$OUT/$TPN.tar.gz.part" && mv -f "$OUT/$TPN.tar.gz.part" "$OUT/$TPN.tar.gz"
    chmod 644 "$OUT/$TPN.tar.gz"
    line="$TPN.tar.gz $(stat -c %s "$OUT/$TPN.tar.gz") $(sha256sum "$OUT/$TPN.tar.gz" | cut -d' ' -f1)"
    { grep '^#' "$LIST" 2>/dev/null || cat <<'EOF'
# The third-party sources of the builds (scripts/make-sources.sh): the
# archive's name, bytes and SHA-256. make-sources.sh --thirdparty writes
# this line; release.sh publishes the archive beside each build's sources
# (html/rustica/source/thirdparty/), from where a handoff put it.
EOF
      echo "$line"; } > "$LIST.new" && mv -f "$LIST.new" "$LIST"
    echo "make-sources: $OUT/$TPN.tar.gz ($(du -h "$OUT/$TPN.tar.gz" | cut -f1), $N copyleft crates); $LIST written (commit it)"
    exit 0
fi

REV=HEAD
if [ "${1:-}" = --commit ]; then
    [ $# -ge 2 ] || die "usage: make-sources.sh [--commit C] DIR VERSION THIRDPARTY-DIR"
    REV=$2
    shift 2
fi
[ $# -eq 3 ] || die "usage: make-sources.sh [--commit C] DIR VERSION THIRDPARTY-DIR"
DIR=$1 V=$2 TPDIR=$3
COMMIT=$(git rev-parse --verify -q "$REV^{commit}") || die "no commit $REV here"
if [ "$REV" = HEAD ]; then
    [ -n "$(git status --porcelain --untracked-files=no)" ] && [ "${RX_SOURCES_DIRTY:-}" != 1 ] && die "uncommitted changes: commit them first (the archive is HEAD)"
fi
# The third-party sources: HEAD's list; an older commit's own (the same as
# HEAD's, or refused), or none if it fetched nothing, or HEAD's if what
# HEAD's archive was made from is the same there
TPN=""
if [ "$REV" = HEAD ] || git cat-file -e "$COMMIT:$LIST" 2>/dev/null; then
    [ "$REV" = HEAD ] || [ "$(git show "$COMMIT:$LIST" | grep -v '^#' | grep .)" = "$(grep -v '^#' "$LIST" | grep .)" ] ||
        die "$COMMIT names other third-party sources than HEAD ($LIST): make them from that commit's checkout"
    thirdparty_in "$TPDIR"
else
    mkdir -p "$T/locks"
    n=0
    for f in $(git ls-tree -r --name-only "$COMMIT" -- userspace/rust | grep '/Cargo\.lock$'); do
        n=$((n + 1))
        git show "$COMMIT:$f" > "$T/locks/$n.lock"
    done
    ports=$(git ls-tree --name-only "$COMMIT" -- userspace/ports/servo userspace/ports/mozjs userspace/ports/mariadb | sed 's|.*/||' | tr '\n' ' ')
    crates=0
    if [ $n -gt 0 ]; then
        registry
        crates=$(copyleft_crates "$REG" "$T"/locks/*.lock | wc -l)
    fi
    if [ -z "$ports" ] && [ "$crates" = 0 ]; then
        echo "make-sources: $COMMIT fetched no third-party sources (no Servo, SpiderMonkey or MariaDB port, no copyleft crate in its $n Cargo.lock files)"
    elif [ "$(git ls-tree -r "$COMMIT" -- userspace/rust | grep '/Cargo\.lock$')" = "$(git ls-tree -r HEAD -- userspace/rust | grep '/Cargo\.lock$')" ] &&
         git diff --quiet "$COMMIT" HEAD -- userspace/ports/servo userspace/ports/mozjs userspace/ports/mariadb; then
        echo "make-sources: $COMMIT has HEAD's third-party inputs (${ports}$crates copyleft crates, the same ports and Cargo.lock files): HEAD's archive"
        thirdparty_in "$TPDIR"
    else
        die "$COMMIT fetched third-party sources (${ports}$crates copyleft crates) other than HEAD's (its ports or Cargo.lock files differ): not made"
    fi
fi
P=rustux-$V
git archive --format=tar --prefix="$P/" "$COMMIT" -- . ':(exclude)userspace/bin' ':(exclude)userspace/apps/bin' ':(exclude)userspace/server/bin' \
    | gzip -n -9 > "$T/$P-src.tar.gz"
# The server packages built from it (publish-repo.sh --sources)
for c in $(git ls-tree --name-only "$COMMIT" -- userspace/server/); do
    git cat-file -e "$COMMIT:$c/RPG/control" 2>/dev/null || continue
    git show "$COMMIT:$c/RPG/control" | awk '/^Package: /{p=$2} /^Version: /{v=$2} END{if (p && v) print p, v}'
done | LC_ALL=C sort > "$T/PACKAGES.txt"
REL=$(python3 -c 'import os, sys; print(os.path.relpath(sys.argv[1], sys.argv[2]))' "$TPDIR" "$DIR" 2>/dev/null || echo "$TPDIR")
if [ -n "$TPN" ]; then
    TPTEXT="  $REL/$TPN
      SHA-256 $TPSUM
      the sources the build fetches (Servo, SpiderMonkey, MariaDB, fmt,
      the copyleft crates), shared by the builds that have the same"
else
    TPTEXT="  (no third-party archive: this build fetched no sources; everything
  it was built from is in the archive above, the ports' in userspace/ports)"
fi
cat > "$T/README.txt" <<EOF
The sources of Rustica $V (rustux commit $COMMIT):
  $P-src.tar.gz
      Rustica: the kernel, the C library, the programs and the ported
      libraries (MIT; the ports under their own licences:
      userspace/ports/README.md)
$TPTEXT
  PACKAGES.txt
      the server packages built from these sources (name, version)
Each package's licence is its control file's License: line (rpg show
NAME on an installed system).
EOF
(cd "$T" && sha256sum "$P-src.tar.gz" README.txt PACKAGES.txt > SHA256SUMS)
mkdir -p "$DIR"
for f in "$P-src.tar.gz" README.txt PACKAGES.txt SHA256SUMS; do
    cp "$T/$f" "$DIR/$f.part" && mv -f "$DIR/$f.part" "$DIR/$f"
    chmod 644 "$DIR/$f"
done
echo "make-sources: $DIR/$P-src.tar.gz ($(du -h "$DIR/$P-src.tar.gz" | cut -f1)); ${TPN:-no third-party archive}"

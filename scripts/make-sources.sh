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
#    server/bin, but the scripts there), README.txt (what is where, the
#    third-party archive named with its SHA-256), PACKAGES.txt (the server packages built from it,
#    NAME VERSION: publish-repo.sh --sources keeps those versions in the
#    pool) and SHA256SUMS. A server package's programs are committed
#    (userspace/server/bin) and were built at the commit that last changed
#    them; when the C library, a library port, its own port or its Rust
#    package (userspace/rust/NAME) changed after it, that commit's
#    tree goes beside the build's (rustux-COMMIT12-src.tar.gz, the same
#    git archive), and README.txt names it for the package (2026-12-24,
#    the owner: MariaDB, not rebuilt, published with the sources it was
#    built from). --commit C (0.3.0: the builds published before
#    sources were, from BUILDS.txt's commit, release.sh --sources V): that
#    commit instead of HEAD. A commit from before the third-party list
#    (userspace/ports/thirdparty-sources) either fetched nothing (no
#    Servo, SpiderMonkey or MariaDB port, no copyleft crate in its
#    Cargo.lock files: README.txt says so and names no archive) or must
#    have the same third-party inputs as HEAD (the Servo and SpiderMonkey
#    ports and every Cargo.lock unchanged, MariaDB's port fetching the same
#    archives), and then shares HEAD's archive; else refused.
#    THIRDPARTY-DIR must hold, or gets,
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
#    unpacked). Since 2026-12-24 (the owner: a build from the published
#    files alone, with no network) also: vendor/, every crates.io crate
#    the Cargo.lock files name (rboot's, userspace/rust's, the
#    toolchain's own standard library's for -Zbuild-std, and those of the
#    crates whose build scripts run cbindgen on their own Cargo.lock:
#    SpiderMonkey's glue crates), as cargo vendor writes them, made with
#    a CARGO_HOME of its own (cargo's registry here unchanged: what
#    make-licenses.sh reads); downloads/, the crates.io files the mozjs
#    and servo recipes start from; helix-grammars/, the grammar tarballs
#    of userspace/rust/helix/grammars.list. FP: 16 hex digits of a SHA-256
#    over every file in it, so the same sources give the same name. Its
#    line (name, bytes, SHA-256) is written into
#    userspace/ports/thirdparty-sources: commit it.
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
# What MariaDB's port fetches at a commit: the archive holds MariaDB's and
# fmt's release archives unchanged, so their version, SHA-256s and
# addresses are its third-party inputs, not how the recipe builds them
# (2026-12-24: the recipe's flags changed after 0.2.62, which fetched the
# same two archives; its patch is in that commit's own tree)
fetched_by_mariadb() {   # COMMIT
    git show "$1:userspace/ports/mariadb/recipe.sh" 2>/dev/null | grep -E '^(V|[A-Z_]*SHA)=|https://' || true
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
    # (2026-12-24) the recipes' crates.io files, as they check them
    mkdir -p "$TP/downloads"
    MV=$(sed -n 's/^V=//p' userspace/ports/mozjs/recipe.sh | head -1)
    for c in "mozjs_sys-$MV" $(sed -n '/^CRATES="/,/^"/{/^[a-z]/{s/ /-/;p}}' userspace/ports/servo/recipe.sh); do
        [ -f "$B/downloads/$c.crate" ] || die "no $B/downloads/$c.crate (the mozjs and servo recipes fetch it)"
        cp "$B/downloads/$c.crate" "$TP/downloads/"
    done
    # Helix's grammars, as fetch-grammars.sh checks them
    mkdir -p "$TP/helix-grammars"
    while read -r _ repo rev _ _; do
        g=$B/helix-grammars/${repo//\//_}-$rev.tar.gz
        [ -f "$g" ] || die "no $g (userspace/rust/helix/fetch-grammars.sh fetches it)"
        [ -f "$TP/helix-grammars/${g##*/}" ] || cp "$g" "$TP/helix-grammars/"
    done < <(grep -v '^\s*\(#\|$\)' userspace/rust/helix/grammars.list)
    # Every crate: cargo vendor with a CARGO_HOME of its own (the registry
    # here copied in, the rest fetched), twice: the second time with the
    # crates whose build scripts run cbindgen on their own Cargo.lock
    command -v cargo >/dev/null || die "cargo is needed"
    CH=$T/cargo-home
    mkdir -p "$CH/registry"
    for r in index cache; do
        [ -d "${CARGO_HOME:-$HOME/.cargo}/registry/$r" ] && cp -a "${CARGO_HOME:-$HOME/.cargo}/registry/$r" "$CH/registry/"
    done
    LIBSRC=$(rustc --print sysroot)/lib/rustlib/src/rust/library
    [ -f "$LIBSRC/Cargo.lock" ] || die "no $LIBSRC/Cargo.lock (rustup component add rust-src)"
    VARGS=(-s "$PWD/rboot/Cargo.toml" -s "$LIBSRC/Cargo.toml")
    for l in userspace/rust/*/Cargo.lock userspace/test/Cargo.lock; do
        [ -f "$l" ] && VARGS+=(-s "$PWD/$(dirname "$l")/Cargo.toml")
    done
    vend() { CARGO_HOME=$CH cargo vendor --locked --versioned-dirs --manifest-path "$PWD/Cargo.toml" "${VARGS[@]}" "$1" > /dev/null 2> "$T/vendor.err" || { tail -n 20 "$T/vendor.err"; die "cargo vendor failed (above)"; }; }
    vend "$T/vendor1"
    mkdir -p "$T/glue"
    for b in "$T"/vendor1/*/build.rs; do
        d=$(dirname "$b")
        [ -f "$d/Cargo.lock" ] && grep -q 'cbindgen::' "$b" || continue
        cp -a "$d" "$T/glue/" && VARGS+=(-s "$T/glue/$(basename "$d")/Cargo.toml")
    done
    vend "$TP/vendor"
    rm -rf "$T/vendor1" "$T/glue" "$CH"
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
  vendor/        every crate from crates.io the build's Cargo.lock files
                 name, the standard library's too, as cargo vendor
                 writes them ($(ls "$TP/vendor" | wc -l), under their own licences)
  downloads/     the crates.io files the mozjs and servo recipes start
                 from (SHA-256 checked there)
  helix-grammars/ the tree-sitter grammars Helix links (GitHub's tarballs)
In the source tree: servo-crates, mozjs_sys, vendor, downloads and
helix-grammars go in userspace/build/, the archives in
userspace/build/src/; cargo is pointed at vendor (a source replacement
for crates.io). scripts/build-from-sources.sh does all of it and the
build; BUILDING.md says more.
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
         git diff --quiet "$COMMIT" HEAD -- userspace/ports/servo userspace/ports/mozjs &&
         [ "$(fetched_by_mariadb "$COMMIT")" = "$(fetched_by_mariadb HEAD)" ]; then
        echo "make-sources: $COMMIT has HEAD's third-party inputs (${ports}$crates copyleft crates, the same ports and Cargo.lock files): HEAD's archive"
        thirdparty_in "$TPDIR"
    else
        die "$COMMIT fetched third-party sources (${ports}$crates copyleft crates) other than HEAD's (its ports or Cargo.lock files differ): not made"
    fi
fi
# The programs built from the tree, left out of its archive: every file
# committed in userspace/bin, apps/bin and server/bin but the scripts
# (#!), which are sources (2026-12-25: runtests, which build.rs puts in
# the image, was missing from the tarball, so an image built from it had
# none), as git pathspecs
built_programs() {   # COMMIT
    local f
    git ls-tree -r --name-only "$1" -- userspace/bin userspace/apps/bin userspace/server/bin | while read -r f; do
        [ "$(git cat-file -p "$1:$f" | head -c 2)" = '#!' ] || echo ":(exclude)$f"
    done
}
P=rustux-$V
git archive --format=tar --prefix="$P/" "$COMMIT" -- . $(built_programs "$COMMIT") \
    | gzip -n -9 > "$T/$P-src.tar.gz"
# The server packages built from it (publish-repo.sh --sources)
for c in $(git ls-tree --name-only "$COMMIT" -- userspace/server/); do
    git cat-file -e "$COMMIT:$c/RPG/control" 2>/dev/null || continue
    git show "$COMMIT:$c/RPG/control" | awk '/^Package: /{p=$2} /^Version: /{v=$2} END{if (p && v) print p, v}'
done | LC_ALL=C sort > "$T/PACKAGES.txt"
# The commits the server packages' programs were built at, when not
# this one's sources (make-server-packages.sh's "make NAME PROGRAM..." lines)
BUILT=""
EXTRA=()
git show "$COMMIT:scripts/make-server-packages.sh" | sed -n 's/^make \([a-z0-9-]*\)\(.*\)$/\1 \2/p' > "$T/server-progs"
# (each package's own port, userspace/ports/NAME or NAME without its
# digits: sqlite3's is sqlite; a change to another package's own port is
# not a change to this one's sources, a change to a library port is)
own_port() { local d; for d in "userspace/ports/$1" "userspace/ports/${1%%[0-9]*}"; do git cat-file -e "$COMMIT:$d" 2>/dev/null && { echo "$d"; return; }; done; return 0; }
while read -r name progs; do
    paths=()
    for pr in $progs; do
        git cat-file -e "$COMMIT:userspace/server/bin/$pr" 2>/dev/null && paths+=("userspace/server/bin/$pr")
    done
    [ ${#paths[@]} -gt 0 ] || continue
    b=$(git log -1 --format=%H "$COMMIT" -- "${paths[@]}")
    [ -n "$b" ] && [ "$b" != "$COMMIT" ] || continue
    excl=()
    while read -r other _; do
        [ "$other" = "$name" ] && continue
        op=$(own_port "$other")
        [ -n "$op" ] && [ "$op" != "$(own_port "$name")" ] && excl+=(":(exclude)$op")
    done < "$T/server-progs"
    git diff --quiet "$b" "$COMMIT" -- userspace/libc userspace/ports "userspace/rust/$name" ${excl[@]+"${excl[@]}"} && continue
    a=rustux-${b:0:12}-src.tar.gz
    if [ ! -f "$T/$a" ]; then
        git archive --format=tar --prefix="rustux-${b:0:12}/" "$b" -- . $(built_programs "$b") \
            | gzip -n -9 > "$T/$a"
        EXTRA+=("$a")
    fi
    v=$(awk -v n="$name" '$1 == n { print $2 }' "$T/PACKAGES.txt")
    BUILT="$BUILT
  $a
      $name ${v:-?}: its programs (${progs# }) were built at commit
      $b,
      before this commit's changes to the C library or the ports: that
      commit's tree is theirs"
done < "$T/server-progs"
REL=$(python3 -c 'import os, sys; print(os.path.relpath(sys.argv[1], sys.argv[2]))' "$TPDIR" "$DIR" 2>/dev/null || echo "$TPDIR")
if [ -n "$TPN" ]; then
    TPTEXT="  $REL/$TPN
      SHA-256 $TPSUM
      what the build would fetch: Servo, SpiderMonkey, MariaDB, fmt,
      every crate from crates.io (vendor/), Helix's grammars; shared by
      the builds whose README.txt names it. To build from these files
      alone, with no network: scripts/build-from-sources.sh in the
      tree (BUILDING.md, \"Building from the published sources\")"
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
      the server packages built from these sources (name, version)$BUILT
Each package's licence is its control file's License: line (rpg show
NAME on an installed system).
EOF
(cd "$T" && sha256sum "$P-src.tar.gz" ${EXTRA[@]+"${EXTRA[@]}"} README.txt PACKAGES.txt > SHA256SUMS)
mkdir -p "$DIR"
for f in "$P-src.tar.gz" ${EXTRA[@]+"${EXTRA[@]}"} README.txt PACKAGES.txt SHA256SUMS; do
    cp "$T/$f" "$DIR/$f.part" && mv -f "$DIR/$f.part" "$DIR/$f"
    chmod 644 "$DIR/$f"
done
echo "make-sources: $DIR/$P-src.tar.gz ($(du -h "$DIR/$P-src.tar.gz" | cut -f1)); ${TPN:-no third-party archive}${EXTRA[@]+; the trees some server programs were built from: ${EXTRA[*]}}"

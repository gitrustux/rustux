#!/bin/bash
# Publish the system's packages as the signed repository (package step E5,
# docs/RELEASES.md): what https://rustux.com/download/rustica serves.
#
#   scripts/publish-repo.sh --key KEYFILE [--pub PUBFILE] [--keep N]
#                           [--suite S] [--promote] [--version V] [--arm64] [--riscv64] REPODIR
#
# Suites (2026-12-05, docs/RELEASES.md "Channels"): one pool, an index per
# suite: the stable channel's, what installed systems follow, and testing
# (every build). --suite S publishes V into S only; each suite keeps its
# own newest N versions, and a version's files leave the pool when no
# suite lists it. --promote: V is already in the pool (published to
# testing): nothing is built, S's index gains it (the stable channel).
# The stable suite is blackfox (2026-12-20; redfox before, the codename
# until 2026-12-02): --suite stable, the default, publishes the same
# versions into both blackfox and redfox (each its own signed Release),
# until installed systems have moved (rpg update moves Rustux's source to
# blackfox once it is signed); then redfox goes. --suite blackfox or
# redfox: that one alone.
#
# 1. The key: an Ed25519 private key (OpenSSL's PEM) whose public half must
#    be the archive key the image trusts (files/etc/rpg/keys/
#    rustux-archive-2026.pub, or --pub, for tests). It must not be inside
#    the web root (the folder two above REPODIR) or under /var/www.
# 2. The packages for VERSION (default 0.1.N, N the commits so far:
#    scripts/make-system-packages.sh, from the built kernel and rboot) are
#    made in a staging folder beside REPODIR's pool. A version the signed
#    index lists already is left as it is (published packages never
#    change): nothing to do.
#    The server packages (scripts/make-server-packages.sh: nginx, php,
#    sqlite3, docs/SERVER.md) are made too: each has its own version, so an
#    unchanged one is the same file as published; a changed one must have
#    a new version (refused otherwise). They are all kept, not pruned.
# 3. A new index of the newest N versions (default 3) is made in a staging
#    folder beside REPODIR, Release signed with the key (openssl pkeyutl),
#    then checked as a client would: rpg update, with only the public key,
#    from that folder.
# 4. Only then the new packages go into the pool, the new dists/ replaces
#    the old one (two renames), and pool files of older versions go. A
#    failed run leaves the repository as it was.
#
# --sources DIR (0.3.0, release.sh: html/rustica/source): a server
# package's version stays in the pool only while a build's sources there
# list it (DIR/V/PACKAGES.txt, make-sources.sh), or this run makes it:
# the others leave this suite's index at once and the pool when no index
# lists them (a version from before sources were published, or whose
# builds have all gone). Without it every server version is kept.
#
# --arm64: the aarch64 system packages of V too (their kernel and rboot
# built: make-system-packages.sh with RUSTUX_ARCH=arm64), in the same pool
# and signed index (PORTING.md A8). --riscv64: the riscv64 ones the same
# way (RUSTUX_ARCH=riscv64; PORTING.md R8).
#
# Needs openssl 3, cargo (rpg for this computer, unless $RPG), the kernel and
# rboot built (as make-system-packages.sh says).
set -euo pipefail
cd "$(dirname "$0")/.."
KEY="" PUB=files/etc/rpg/keys/rustux-archive-2026.pub KEEP=3 V="" REPO="" SUITE=stable PROMOTE=0 ARM=0 RV=0 SRCDIR=""
while [ $# -gt 0 ]; do
    case $1 in
        --key) KEY=$2; shift 2 ;;
        --pub) PUB=$2; shift 2 ;;
        --keep) KEEP=$2; shift 2 ;;
        --version) V=$2; shift 2 ;;
        --suite) SUITE=$2; shift 2 ;;
        --promote) PROMOTE=1; shift ;;
        --arm64) ARM=1; shift ;;
        --riscv64) RV=1; shift ;;
        --sources) SRCDIR=$2; shift 2 ;;
        -*) echo "publish-repo: $1?"; exit 2 ;;
        *) REPO=$1; shift ;;
    esac
done
[ -n "$KEY" ] && [ -n "$REPO" ] || { echo "usage: scripts/publish-repo.sh --key KEYFILE [--pub PUBFILE] [--keep N] [--version V] REPODIR"; exit 2; }
[ "$KEEP" -ge 2 ] 2>/dev/null || { echo "publish-repo: --keep needs 2 or more (clients may still want the one before)"; exit 2; }
V=${V:-0.1.$(git rev-list --count HEAD)}
case $SUITE in
    stable) SUITES="blackfox redfox" ;;
    blackfox|redfox|testing) SUITES=$SUITE ;;
    *) echo "publish-repo: --suite stable, testing, blackfox or redfox"; exit 2 ;;
esac
die() { echo "publish-repo: $*"; exit 1; }
command -v openssl >/dev/null || die "openssl is needed"

# --- 1. the key
[ -r "$KEY" ] || die "$KEY: cannot read the key"
mkdir -p "$REPO"
REPO=$(cd "$REPO" && pwd)
KEYREAL=$(realpath "$KEY")
WEBROOT=$(dirname "$(dirname "$REPO")")
case $KEYREAL in
    /var/www/*|"$WEBROOT"/*) die "$KEYREAL is inside the web root: keep the archive key out of it (and out of git)" ;;
esac
if [ -n "$(find "$KEYREAL" -perm /077 2>/dev/null)" ]; then
    echo "publish-repo: warning: $KEYREAL can be read by others than its owner (chmod 600 it)"
fi
want=$(awk '$1 == "rpg-ed25519" { print $2 }' "$PUB")
have=$(openssl pkey -in "$KEY" -pubout -outform DER 2>/dev/null | tail -c 32 | od -An -tx1 | tr -d ' \n')
[ -n "$have" ] || die "$KEY: not an Ed25519 private key openssl can read"
[ "$have" = "$want" ] || die "$KEY is not the archive key the image trusts ($PUB): refused, nothing changed"

# --- rpg for this computer, and versions in its order (rpg_sort, rpg_newest)
. scripts/rpg-host.sh
export RPG

# --- 2. the packages: into the staging folder only (the pool gets them
# once everything is checked, so a failed run leaves nothing behind)
T=$(mktemp -d)
STAGE="$REPO/.staging"
trap 'rm -rf "$T" "$STAGE"' EXIT
# What a suite's signed index lists (default this one): published, never
# to change; and the system versions it lists
indexed() { find "$REPO/dists/${1:-$SUITE}" -name Packages.gz -exec zcat {} + 2>/dev/null | sed -n 's/^Filename: //p'; }
indexed_all() { find "$REPO/dists" -name Packages.gz -exec zcat {} + 2>/dev/null | sed -n 's/^Filename: //p'; }
sys_versions() { indexed "$1" | sed -n 's|.*/rustica-system-[^/_]*_\([^_]*\)_.*|\1|p' | rpg_sort; }
# (stable: published once V is in both of its suites)
missing=""
for su in $SUITES; do
    indexed "$su" | grep -q "/rustica-system-${V}_${V}_" || missing="$missing $su"
done
if [ -z "$missing" ]; then
    echo "publish-repo: $V is published in $(echo $SUITES | tr ' ' ',') already (published packages never change): nothing to do"
    exit 0
fi
rm -rf "$STAGE"
mkdir -p "$STAGE/pool"
NEW=()
if [ $PROMOTE -eq 1 ]; then
    [ -n "$(find "$REPO/pool" -name "rustica-system-${V}_${V}_*.rpg" 2>/dev/null)" ] ||
        die "$V is not in the pool (publish it to testing first): nothing changed"
else
    # SYSTEM_KERNEL_AMD64, SYSTEM_KERNEL_ARM64: the kernel each architecture's
    # image package carries (release.sh: the split kernel, its system.img
    # beside it; default target/TRIPLE/release/rustux.efi)
    KERNEL="${SYSTEM_KERNEL_AMD64:-}" scripts/make-system-packages.sh "$T/new" "$V" > /dev/null
    [ $ARM -eq 1 ] && { KERNEL="${SYSTEM_KERNEL_ARM64:-}" RUSTUX_ARCH=arm64 scripts/make-system-packages.sh "$T/new" "$V" > /dev/null || die "the aarch64 packages were not made"; }
    [ $RV -eq 1 ] && { KERNEL="${SYSTEM_KERNEL_RISCV64:-}" RUSTUX_ARCH=riscv64 scripts/make-system-packages.sh "$T/new" "$V" > /dev/null || die "the riscv64 packages were not made"; }
    # The server packages (nginx, php, sqlite3: docs/SERVER.md) go with every
    # publish; each keeps its own version, so an unchanged one is the same file
    scripts/make-server-packages.sh "$T/new" > /dev/null
    for f in "$T"/new/*.rpg; do
        rel=$("$RPG" pool-path "$f")
        if indexed_all | grep -qxF "$rel" && ! cmp -s "$f" "$REPO/$rel"; then
            die "$rel is published with other contents: a version is never published twice"
        fi
        mkdir -p "$STAGE/$(dirname "$rel")"
        install -m 644 "$f" "$STAGE/$rel"
        NEW+=("$rel")
    done
fi

# --- 3. the newest KEEP versions, indexed and signed in the staging folder
# (NAME_VERSION_ARCH.rpg: names have no "_", architectures may: x86_64)
# (this suite's: the versions its index lists, and V; stable's: those of
# both its suites, so that blackfox starts with what redfox has)
versions=$( { for su in $SUITES; do sys_versions "$su"; done; echo "$V"; } | rpg_newest "$KEEP")
# (V older than the newest KEEP already listed would leave at once)
grep -qxF "$V" <<< "$versions" ||
    die "$V is older than the newest $KEEP versions $(echo $SUITES | tr ' ' ',') lists ($(echo $versions | tr ' ' ',')), by rpg's ordering: nothing published"
# The system's packages (rustica-*, rboot) are kept for the newest KEEP
# versions; other packages (the server's) are all kept, or with --sources
# those whose sources are published
system_pkg() { case $(basename "$1") in rustica-*|rboot_*) return 0 ;; esac; return 1; }
SOURCED=""
[ -n "$SRCDIR" ] && SOURCED=$(cat "$SRCDIR"/*/PACKAGES.txt 2>/dev/null || true)
has_source() {   # FILE: its name and version listed (or no --sources)
    local b
    [ -n "$SRCDIR" ] || return 0
    b=$(basename "$1" .rpg)
    grep -qxF "$(cut -d_ -f1 <<< "$b") $(cut -d_ -f2 <<< "$b")" <<< "$SOURCED"
}
dropped=0
while IFS= read -r f; do
    ver=$(basename "$f" | cut -d_ -f2)
    system_pkg "$f" && ! grep -qxF "$ver" <<< "$versions" && continue
    rel=${f#"$REPO"/}
    [ -e "$STAGE/$rel" ] && continue
    if ! system_pkg "$f" && ! has_source "$f"; then
        dropped=$((dropped + 1))
        continue
    fi
    mkdir -p "$STAGE/$(dirname "$rel")"
    ln "$f" "$STAGE/$rel" 2>/dev/null || cp "$f" "$STAGE/$rel"
done < <(find "$REPO/pool" -name '*.rpg' 2>/dev/null)
# (a client sees its architecture's packages and "all" ones: rpg update
# here counts this computer's; each other index is counted from its file)
HOSTA=$(uname -m)
n=$(find "$STAGE/pool" -name "*_${HOSTA}.rpg" -o -name '*_all.rpg' | wc -l)
for su in $SUITES; do "$RPG" index "$STAGE" --suite "$su" > /dev/null; done
# Only kinds every installed rpg reads (system, app): rpg before 2026-12-09
# refused a whole index with another (Kind: service stopped updates)
bad=$(find "$STAGE/dists" -name Packages.gz -exec zcat {} + | sed -n 's/^Kind: *//p' | sort -u | { grep -vxE 'system|app' || true; } | tr '\n' ' ')
[ -z "$bad" ] || die "a package of a kind installed systems cannot read ($bad): nothing published"
for su in $SUITES; do
    openssl pkeyutl -sign -inkey "$KEY" -rawin -in "$STAGE/dists/$su/Release" -out "$STAGE/dists/$su/Release.sig"
done
chmod -R a+rX "$STAGE/dists" "$STAGE/pool"
# As a client: only the public key, rpg update from the staging folder
C=$T/client
mkdir -p "$C/etc/rpg/keys"
cp "$PUB" "$C/etc/rpg/keys/archive.pub"
for su in $SUITES; do
    echo "file://$STAGE  $su  main" > "$C/etc/rpg/sources.list"
    out=$("$RPG" --root "$C" update 2>&1) || die "the new $su index does not pass rpg update (nothing published): $out"
    grep -q "file://$STAGE $su: $n packages" <<< "$out" || die "rpg update read something else than the $n packages of $su (nothing published): $out"
    for a in $(find "$STAGE/pool" -name '*.rpg' -printf '%f\n' | sed 's/^[^_]*_[^_]*_\(.*\)\.rpg$/\1/' | sort -u | grep -vx -e all -e "$HOSTA"); do
        want=$(find "$STAGE/pool" -name "*_${a}.rpg" -o -name '*_all.rpg' | wc -l)
        got=$(zcat "$STAGE/dists/$su/main/$a/Packages.gz" 2>/dev/null | grep -c '^Package: ')
        [ "$want" = "$got" ] || die "the $a index of $su lists $got packages, not $want (nothing published)"
    done
done

# --- 4. the new packages into the pool, the new index in place, then
# old versions go
for rel in "${NEW[@]}"; do
    mkdir -p "$REPO/$(dirname "$rel")"
    install -m 644 "$STAGE/$rel" "$REPO/$rel"
done
# (only these suites' indexes replaced: the others stay as they are)
mkdir -p "$REPO/dists"
for su in $SUITES; do
    rm -rf "$REPO/dists/$su.old"
    [ -d "$REPO/dists/$su" ] && mv "$REPO/dists/$su" "$REPO/dists/$su.old"
    mv "$STAGE/dists/$su" "$REPO/dists/$su"
    rm -rf "$REPO/dists/$su.old"
done
# A system version's files go when no suite lists it any more; with
# --sources, a server package without sources too (once no index lists it)
listed=$(for d in "$REPO"/dists/*/; do sys_versions "$(basename "$d")"; done | sort -u)
listed_files=$(indexed_all | sort -u)
gone=0
while IFS= read -r f; do
    ver=$(basename "$f" | cut -d_ -f2)
    if system_pkg "$f"; then
        grep -qxF "$ver" <<< "$listed" && continue
    else
        has_source "$f" && continue
        grep -qxF "${f#"$REPO"/}" <<< "$listed_files" && continue
    fi
    rm -f "$f"
    gone=$((gone + 1))
done < <(find "$REPO/pool" -name '*.rpg')
find "$REPO/pool" -mindepth 1 -type d -empty -delete
msg="publish-repo: $V published in $REPO ($(echo $SUITES | tr ' ' ',')): $n packages, versions $(echo $versions | tr ' ' ',')"
[ "$gone" -gt 0 ] && msg="$msg; $gone package files of older versions removed"
[ "$dropped" -gt 0 ] && msg="$msg; $dropped server package versions without published sources left out of the index"
echo "$msg"

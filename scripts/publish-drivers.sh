#!/bin/bash
# Publish the driver packages as their own signed repository (FoxLabs AI9,
# docs/DRIVERS.md "Driver packages"): what https://rustux.com/download/drivers
# serves, and what the image's /etc/rpg/sources.list.d/drivers.list reads.
#
#   scripts/publish-drivers.sh --key KEYFILE [--pub PUBFILE] [--keep N]
#                              [--add DIR] [--promote NAME=VERSION]... DRIVERSDIR
#
# A repository apart from the system's (download/rustica): systems older
# than 2026-12-09 refused a whole index holding a kind they did not know
# (publish-repo.sh publishes system and app kinds only), and these never
# read this one. Two suites, as the system's channels: testing (every
# driver package published) and blackfox (the stable channel's: those
# promoted from testing). The channel switch (Settings, FoxDen) moves that
# line with sources.list's.
#
# 1. The key: the archive key (as publish-repo.sh: its public half must be
#    files/etc/rpg/keys/rustux-archive-2026.pub, or --pub for tests; not
#    inside the web root or under /var/www).
# 2. --add DIR: the .rpg files in DIR (scripts/fetch-drivers.sh made them
#    from a gitrustux/drivers checkout), each Kind: driver and checked as
#    rpg install would (rpg index: drvpkg.rs), go into the pool and the
#    testing suite. A NAME_VERSION_ARCH.rpg published already must be the
#    same file (published packages never change).
# 3. --promote NAME=VERSION: that version (in the pool, so in testing
#    first) joins the stable suite, every architecture it was built for.
# 4. Each suite keeps the newest N versions of each package (default 3);
#    a pool file no suite lists goes. Indexes for x86_64, aarch64 and
#    riscv64 are always written, empty ones too (a client's rpg update
#    finds its architecture's), Release signed, then checked as a client
#    would (rpg update with only the public key) before the new dists/
#    and pool/ replace the old ones. A failed run changes nothing.
# With neither --add nor --promote: the indexes are made if there are none
# (release.sh does this, so a new image's line finds a repository).
#
# Needs openssl 3, cargo (rpg for this computer, unless $RPG).
set -euo pipefail
cd "$(dirname "$0")/.."
KEY="" PUB=files/etc/rpg/keys/rustux-archive-2026.pub KEEP=3 REPO="" ADD="" PROMOTE=()
while [ $# -gt 0 ]; do
    case $1 in
        --key) KEY=$2; shift 2 ;;
        --pub) PUB=$2; shift 2 ;;
        --keep) KEEP=$2; shift 2 ;;
        --add) ADD=$2; shift 2 ;;
        --promote) PROMOTE+=("$2"); shift 2 ;;
        -*) echo "publish-drivers: $1?"; exit 2 ;;
        *) REPO=$1; shift ;;
    esac
done
[ -n "$KEY" ] && [ -n "$REPO" ] || { echo "usage: scripts/publish-drivers.sh --key KEYFILE [--pub PUBFILE] [--keep N] [--add DIR] [--promote NAME=VERSION]... DRIVERSDIR"; exit 2; }
[ "$KEEP" -ge 2 ] 2>/dev/null || { echo "publish-drivers: --keep needs 2 or more (rpg rollback wants the one before)"; exit 2; }
die() { echo "publish-drivers: $*"; exit 1; }
command -v openssl >/dev/null || die "openssl is needed"
SUITES="testing blackfox"
ARCHS="x86_64 aarch64 riscv64"

# --- 1. the key
[ -r "$KEY" ] || die "$KEY: cannot read the key"
mkdir -p "$REPO"
REPO=$(cd "$REPO" && pwd)
KEYREAL=$(realpath "$KEY")
WEBROOT=$(dirname "$(dirname "$REPO")")
case $KEYREAL in
    /var/www/*|"$WEBROOT"/*) die "$KEYREAL is inside the web root: keep the archive key out of it (and out of git)" ;;
esac
want=$(awk '$1 == "rpg-ed25519" { print $2 }' "$PUB")
have=$(openssl pkey -in "$KEY" -pubout -outform DER 2>/dev/null | tail -c 32 | od -An -tx1 | tr -d ' \n')
[ -n "$have" ] || die "$KEY: not an Ed25519 private key openssl can read"
[ "$have" = "$want" ] || die "$KEY is not the archive key the image trusts ($PUB): refused, nothing changed"

if [ -z "${RPG:-}" ]; then
    HOSTT=$(rustc -vV | sed -n 's/^host: //p')
    (cd userspace/rust/rpg && cargo build -q --release --target "$HOSTT" --target-dir "$PWD/../../build/rpg-host")
    RPG=$PWD/userspace/build/rpg-host/$HOSTT/release/rpg
fi

T=$(mktemp -d)
STAGE="$REPO/.staging"
trap 'rm -rf "$T" "$STAGE"' EXIT
# What a suite's signed index lists now (pool paths)
listed() { { find "$REPO/dists/$1" -name Packages.gz -exec zcat {} + 2>/dev/null || true; } | sed -n 's/^Filename: //p' | sort -u; }

have_all=1
for su in $SUITES; do [ -f "$REPO/dists/$su/Release.sig" ] || have_all=0; done
if [ -z "$ADD" ] && [ ${#PROMOTE[@]} -eq 0 ] && [ $have_all -eq 1 ]; then
    echo "publish-drivers: $REPO has its indexes, and nothing was given to add or promote: nothing to do"
    exit 0
fi

# --- 2. the pool, staged: what is there, and the new files
rm -rf "$STAGE"
mkdir -p "$STAGE/pool"
[ -d "$REPO/pool" ] && cp -al "$REPO/pool/." "$STAGE/pool/"
for su in $SUITES; do listed "$su" > "$T/$su.list"; done
if [ -n "$ADD" ]; then
    shopt -s nullglob
    files=("$ADD"/*.rpg)
    shopt -u nullglob
    [ ${#files[@]} -gt 0 ] || die "$ADD: no .rpg files in it"
    for f in "${files[@]}"; do
        kind=$("$RPG" info "$f" 2>/dev/null | sed -n 's/^Kind: *//p' | head -n 1)
        [ "$kind" = driver ] || die "$(basename "$f"): Kind ${kind:-?}, not driver: nothing published"
        rel=$("$RPG" pool-path "$f")
        if [ -e "$REPO/$rel" ]; then
            cmp -s "$f" "$REPO/$rel" || die "$rel is published with other contents: a version is never published twice"
            echo "  $rel: published already"
        else
            mkdir -p "$STAGE/$(dirname "$rel")"
            install -m 644 "$f" "$STAGE/$rel"
            echo "  $rel: new"
        fi
        echo "$rel" >> "$T/testing.list"
    done
fi
for p in "${PROMOTE[@]}"; do
    n=${p%%=*} v=${p#*=}
    [ -n "$n" ] && [ "$n" != "$p" ] && [ -n "$v" ] || die "--promote NAME=VERSION, not $p"
    got=$(grep -E "/${n}_${v}_[^/]*\.rpg$" "$T/testing.list" || true)
    [ -n "$got" ] || die "$n $v is not in the testing suite (publish it there first, --add): nothing changed"
    echo "$got" >> "$T/blackfox.list"
    echo "  $n $v: into the stable suite (blackfox)"
done

# --- 3. each suite's newest KEEP versions of each package and architecture
# (NAME_VERSION_ARCH.rpg: names have no "_"; architectures may: x86_64),
# by rpg's own ordering of the versions in the packages' control files
# (rpg newest: the file names leave the epoch out, and sort -V is not
# Debian's order)
for su in $SUITES; do
    sort -u "$T/$su.list" | while IFS= read -r rel; do
        [ -n "$rel" ] || continue
        [ -e "$STAGE/$rel" ] || die "$rel: listed in $su but not in the pool"
        b=$(basename "$rel" .rpg)
        n=${b%%_*} rest=${b#*_}
        v=$(tar -xzOf "$STAGE/$rel" control | sed -n 's/^Version: *//p' | head -n 1)
        [ -n "$v" ] || die "$rel: no Version in its control file"
        printf '%s\t%s\t%s\n' "$n:${rest#*_}" "$v" "$rel"
    done > "$T/$su.vers"
    for g in $(cut -f1 "$T/$su.vers" | sort -u); do
        newest=$("$RPG" newest --keep "$KEEP" $(awk -F'\t' -v g="$g" '$1 == g { print $2 }' "$T/$su.vers")) || die "$g: its versions (above)"
        for v in $newest; do
            awk -F'\t' -v g="$g" -v v="$v" '$1 == g && $2 == v { print $3 }' "$T/$su.vers"
        done
    done | sort > "$T/$su.keep"
    R=$T/repo-$su
    mkdir -p "$R/pool"
    while IFS= read -r rel; do
        [ -e "$STAGE/$rel" ] || die "$rel: listed in $su but not in the pool"
        mkdir -p "$R/$(dirname "$rel")"
        ln "$STAGE/$rel" "$R/$rel"
    done < "$T/$su.keep"
    args=()
    for a in $ARCHS; do args+=(--arch "$a"); done
    "$RPG" index "$R" --suite "$su" --origin "Rustux drivers" "${args[@]}" > /dev/null || die "rpg index refused the $su suite (above): nothing published"
    mkdir -p "$STAGE/dists"
    cp -r "$R/dists/$su" "$STAGE/dists/$su"
    openssl pkeyutl -sign -inkey "$KEY" -rawin -in "$STAGE/dists/$su/Release" -out "$STAGE/dists/$su/Release.sig"
done
# Pool files no suite lists go
cat "$T"/*.keep | sort -u > "$T/all.keep"
find "$STAGE/pool" -name '*.rpg' | sed "s|^$STAGE/||" | sort | comm -23 - "$T/all.keep" | while IFS= read -r rel; do
    echo "  $rel: no suite lists it now: removed"
    rm -f "$STAGE/$rel"
done
find "$STAGE/pool" -mindepth 1 -type d -empty -delete
chmod -R a+rX "$STAGE/dists" "$STAGE/pool"

# As a client: only the public key, rpg update from the staging folder
for su in $SUITES; do
    C=$T/client-$su
    mkdir -p "$C/etc/rpg/keys"
    cp "$PUB" "$C/etc/rpg/keys/archive.pub"
    echo "file://$STAGE  $su  main" > "$C/etc/rpg/sources.list"
    "$RPG" --root "$C" update > "$T/client.out" 2>&1 || { cat "$T/client.out"; die "a client could not read the $su suite: nothing published"; }
    echo "  $su: $(wc -l < "$T/$su.keep") package files"
done

# --- 4. into place: the pool first (new files only add), then dists/
mkdir -p "$REPO/pool"
while IFS= read -r rel; do
    [ -e "$REPO/$rel" ] && continue
    mkdir -p "$REPO/$(dirname "$rel")"
    ln "$STAGE/$rel" "$REPO/$rel" 2>/dev/null || cp -p "$STAGE/$rel" "$REPO/$rel"
done < "$T/all.keep"
rm -rf "$REPO/dists.old"
[ -d "$REPO/dists" ] && mv "$REPO/dists" "$REPO/dists.old"
mv "$STAGE/dists" "$REPO/dists"
rm -rf "$REPO/dists.old"
find "$REPO/pool" -name '*.rpg' | sed "s|^$REPO/||" | sort | comm -23 - "$T/all.keep" | while IFS= read -r rel; do rm -f "$REPO/$rel"; done
find "$REPO/pool" -mindepth 1 -type d -empty -delete
echo "publish-drivers: $REPO published (testing $(wc -l < "$T/testing.keep"), blackfox $(wc -l < "$T/blackfox.keep") package files)"

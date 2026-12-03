#!/bin/bash
# Build a release of Rustica (2026-12-03, docs/BUILDING.md): every build
# gets the next number, its system packages are published under it, and
# the live image is named by it, so an installed Rustica's update check
# finds each build and the image says which one it is.
#
#   scripts/release.sh [--key KEYFILE] [--version V] [--dry-run]
#
# The number: 0.2.N, N one more than the newest 0.2.x system published in
# the repository (0.2.1 the first). 0.2 and not 0.1: systems published
# before numbered builds were 0.1.<commits so far> (0.1.94 and up), and a
# build must have a higher number than what is installed to be offered as
# an update. --version V forces one (it must be higher than the newest).
#
# 1. checks: on main, no uncommitted changes, the archive key readable
# 2. builds rboot and the kernel, the build's number in its
#    /etc/os-release (Settings > About, rpg, uname's users)
# 3. publishes the system packages as version V (scripts/publish-repo.sh:
#    the signed repository, newest three kept)
# 4. builds the live image rustica-live-amd64-V.img (build-live-image.sh,
#    its packages the same version), its SHA-256 beside it
# 5. notes the build in $OUTPUT_DIR/BUILDS.txt (number, date, commits, image)
#
# Needs what publish-repo.sh and build-live-image.sh need (root for the
# image's loop device, openssl 3, cargo).
set -euo pipefail
cd "$(dirname "$0")/.."
PROD=$PWD
SERIES=0.2
REPO_DIR="${RX_REPO:-/var/www/rustux.com/html/download/rustica}"
OUTPUT_DIR="${OUTPUT_DIR:-/var/www/rustux.com/html/rustica}"
KEY="${RUSTUX_ARCHIVE_KEY:-/root/keys/rustux-archive-2026.key}"
V=""
DRY=0
while [ $# -gt 0 ]; do
    case $1 in
        --key) KEY=${2:-}; shift 2 ;;
        --version) V=${2:-}; shift 2 ;;
        --dry-run) DRY=1; shift ;;
        -h|--help) sed -n 2,24p "$0"; exit 0 ;;
        *) echo "release.sh: $1? (--key PATH, --version V, --dry-run)"; exit 2 ;;
    esac
done
say() { printf '\n\033[1;36m==> %s\033[0m\n' "$*"; }
die() { printf '\033[1;31mrelease.sh: %s\033[0m\n' "$*"; exit 1; }

# --- the number
newest=$(find "$REPO_DIR/pool" -name "rustica-system-${SERIES}.*_*_*.rpg" -printf '%f\n' 2>/dev/null | cut -d_ -f2 | sort -V | tail -n 1)
any=$(find "$REPO_DIR/pool" -name 'rustica-system-*_*_*.rpg' -printf '%f\n' 2>/dev/null | cut -d_ -f2 | sort -V | tail -n 1)
if [ -z "$V" ]; then
    if [ -n "$newest" ]; then V="${SERIES}.$(( ${newest##*.} + 1 ))"; else V="${SERIES}.1"; fi
fi
if [ -n "$any" ] && [ "$(printf '%s\n%s\n' "$any" "$V" | sort -V | tail -n 1)" != "$V" ] || [ "$any" = "$V" ]; then
    die "version $V is not higher than the newest published ($any): installed systems would not take it"
fi
echo "This build: $V (the newest published: ${any:-none})"
echo "  rustux  $(git -C "$PROD" log --oneline -1)"
echo "  rustica $(git -C "$PROD/rustica" log --oneline -1 2>/dev/null || echo '(none)')"
echo "  image   $OUTPUT_DIR/rustica-live-amd64-$V.img"
[ $DRY -eq 1 ] && { echo "(--dry-run: nothing built or published)"; exit 0; }

# --- 1. checks
say "Checks"
[ "$(git -C "$PROD" rev-parse --abbrev-ref HEAD)" = main ] || die "rustux is not on main"
git -C "$PROD" diff --quiet HEAD -- || die "rustux has uncommitted changes (a build is of what is committed)"
[ -r "$KEY" ] || die "no archive key at $KEY (--key PATH)"
command -v openssl >/dev/null && openssl version | grep -q '^OpenSSL 3' || die "OpenSSL 3 is needed to sign"

# --- 2. rboot and the kernel
say "Building rboot and the kernel"
(cd rboot && cargo build --release --target x86_64-unknown-uefi) || die "rboot did not build"
# RUSTICA_VERSION: the build's number in /etc/os-release (build.rs)
RUSTICA_VERSION="$V" cargo build --release --bin rustux --features uefi_kernel --target x86_64-unknown-uefi || die "the kernel did not build"

# --- 3. the system packages, published as V
say "Publishing the system as $V"
scripts/publish-repo.sh --key "$KEY" --version "$V" "$REPO_DIR" || die "publishing failed; the previous index is still in place"

# --- 4. the live image
say "Building the live image $V"
RUSTUX_VERSION="$V" PKG_VERSION="$V" OUTPUT_DIR="$OUTPUT_DIR" ./build-live-image.sh || die "the live image did not build (the packages are published: run this again with --version $V)"
IMG="$OUTPUT_DIR/rustica-live-amd64-$V.img"
[ -f "$IMG" ] || die "no $IMG"
SUM=$(sha256sum "$IMG" | cut -d' ' -f1)
echo "$SUM  rustica-live-amd64-$V.img" > "$IMG.sha256"

# --- 5. the note
printf '%s  %s  rustux %s  rustica %s  %s  sha256 %s\n' "$V" "$(date -u +%Y-%m-%dT%H:%MZ)" \
    "$(git -C "$PROD" rev-parse --short HEAD)" "$(git -C "$PROD/rustica" rev-parse --short HEAD 2>/dev/null || echo -)" \
    "rustica-live-amd64-$V.img" "$SUM" >> "$OUTPUT_DIR/BUILDS.txt"

say "Build $V done"
echo "  image:  $IMG ($(du -h "$IMG" | cut -f1))"
echo "  sha256: $SUM"
echo "  published: rustica-system-$V in $REPO_DIR"
echo "  To test the update: on an installed Rustica, Settings > Updates > Check now (or wait: it checks"
echo "  once the network is up after a start); it should offer rustica-system-$V."

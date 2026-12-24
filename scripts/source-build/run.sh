#!/bin/bash
# Build Rustica from its published sources alone, in a container with no
# network (2026-12-24, the owner; BUILDING.md "Building from the published
# sources"). Run as root on a machine with Docker:
#
#   scripts/source-build/run.sh [--sources DIR] [--version V]
#       [--arch x86_64,aarch64,riscv64] [--compare DIR] [--work DIR]
#
# --sources: the published sources' folder, holding V/ and thirdparty/
#   (default /var/www/rustux.com/html/rustica/source); read only. Before
#   a release has published any (the first is 0.2.63), a folder made
#   with make-sources.sh in the same layout:
#     scripts/make-sources.sh DIR/V V DIR/thirdparty
# --version: which build (default the newest V/ there).
# --arch: passed to build-from-sources.sh (default all three).
# --compare: what was published, to compare the build with (default
#   /var/www/rustux.com/html/download, if there); read only.
# --work: where the tree is unpacked and built, and the report written
#   (default /var/tmp/rustica-source-build/V; about 60 GB). Never under
#   /var/www.
#
# 1. checks the build's files against its SHA256SUMS and the third-party
#    archive against the SHA-256 its README.txt gives;
# 2. builds the image rustica-source-build (Dockerfile here; this step
#    uses the network: Ubuntu's packages and rustup, the Rust that the
#    tarball's rust-toolchain.toml names), taking only rust-toolchain.toml
#    from the tarball;
# 3. runs it with --network none: the tarball unpacked into the work
#    folder, the third-party archive read from the sources' folder, and
#    the tree's scripts/build-from-sources.sh, which builds each part,
#    goes on past one that fails, and writes REPORT.txt;
# 4. prints REPORT.txt (in the work folder, with logs/ and the packages).
#
# Exit status: build-from-sources.sh's (0 if every step built).
set -euo pipefail
die() { echo "source-build: $*" >&2; exit 1; }
HERE=$(cd "$(dirname "$0")" && pwd)
SRC=/var/www/rustux.com/html/rustica/source
V="" ARCHS=x86_64,aarch64,riscv64 COMPARE=/var/www/rustux.com/html/download WORK=""
while [ $# -gt 0 ]; do
    case $1 in
        --sources) SRC=$2; shift 2 ;;
        --version) V=$2; shift 2 ;;
        --arch) ARCHS=$2; shift 2 ;;
        --compare) COMPARE=$2; shift 2 ;;
        --work) WORK=$2; shift 2 ;;
        *) die "$1? (--sources DIR, --version V, --arch LIST, --compare DIR, --work DIR)" ;;
    esac
done
[ "$(id -u)" -eq 0 ] || die "run it as root (docker)"
command -v docker >/dev/null || die "no docker"
[ -d "$SRC" ] || die "no $SRC: nothing published with sources yet (release.sh does it from 0.2.63). To try a build first: scripts/make-sources.sh DIR/V V DIR/thirdparty, then --sources DIR --version V"
SRC=$(cd "$SRC" && pwd)
if [ -z "$V" ]; then
    V=$(cd "$SRC" && ls -d [0-9]*/ 2>/dev/null | tr -d / | sort -V | tail -1)
    [ -n "$V" ] || die "no build in $SRC"
fi
D=$SRC/$V
[ -f "$D/rustux-$V-src.tar.gz" ] || die "no $D/rustux-$V-src.tar.gz"
WORK=${WORK:-/var/tmp/rustica-source-build/$V}
case $(realpath -m "$WORK")/ in /var/www/*) die "the work folder must not be under /var/www" ;; esac
[ -d "$COMPARE" ] || { echo "source-build: no $COMPARE: not compared"; COMPARE=""; }

echo "== 1. the published files ($D)"
(cd "$D" && sha256sum -c --quiet SHA256SUMS) || die "$D: SHA256SUMS does not match"
read -r TPREL TPSUM < <(awk '/rustux-thirdparty-.*\.tar\.gz$/ { n = $1; getline; print n, $2; exit }' "$D/README.txt") \
    || die "$D/README.txt names no third-party archive"
TP=$(realpath -m "$D/$TPREL")
case $TP in "$SRC"/*) ;; *) die "the third-party archive ($TPREL) is not in $SRC" ;; esac
[ -f "$TP" ] || die "no $TP"
echo "$TPSUM  $TP" | sha256sum -c --quiet - || die "$TP is not the archive README.txt names (SHA-256 $TPSUM)"
echo "ok: $(basename "$D/rustux-$V-src.tar.gz"), $(basename "$TP")"

echo "== 2. the image (network: Ubuntu's packages, rustup)"
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
tar -xzf "$D/rustux-$V-src.tar.gz" -C "$T" "rustux-$V/rust-toolchain.toml"
CH=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$T/rustux-$V/rust-toolchain.toml")
TG=$(sed -n 's/^targets *= *\[\(.*\)\]/\1/p' "$T/rustux-$V/rust-toolchain.toml" | tr -d '",')
[ -n "$CH" ] || die "the tarball's rust-toolchain.toml names no channel"
docker build -t "rustica-source-build:$CH" --build-arg RUST_CHANNEL="$CH" --build-arg RUST_TARGETS="$TG" -f "$HERE/Dockerfile" "$T"

echo "== 3. the build (no network; $WORK)"
mkdir -p "$WORK"
rm -rf "${WORK:?}/rustux-$V" "${WORK:?}/report"
tar -xzf "$D/rustux-$V-src.tar.gz" -C "$WORK"
RC=0
docker run --rm --network none \
    -v "$WORK:/work" -v "$SRC:/sources:ro" ${COMPARE:+-v "$COMPARE:/published:ro"} \
    "rustica-source-build:$CH" \
    "/work/rustux-$V/scripts/build-from-sources.sh" --third-party "/sources/${TP#"$SRC"/}" --version "$V" \
        --arch "$ARCHS" --out /work/report ${COMPARE:+--compare /published} || RC=$?

echo "== 4. the report ($WORK/report/REPORT.txt; logs in $WORK/report/logs)"
cat "$WORK/report/REPORT.txt" 2>/dev/null || echo "source-build: no report (the container did not start?)"
exit $RC

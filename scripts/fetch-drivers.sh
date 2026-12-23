#!/bin/bash
# Driver packages from a checkout of the drivers repository (FoxLabs AI9,
# docs/DRIVERS.md "Driver packages"): gitrustux/drivers, private, the
# project's own. Makes the .rpg files publish-drivers.sh --add publishes.
#
#   scripts/fetch-drivers.sh [--arch x86_64|aarch64|riscv64]... CHECKOUT OUTDIR
#
# The repository's layout:
#
#   drivers/NAME/RPG/control    Package: NAME (lower-case: it names
#                               /drivers/NAME), Version, Kind: driver,
#                               Architecture: any (made for each --arch)
#                               or one of them, Description, Maintainer;
#                               "Boot: yes" for a driver needed to boot
#                               (the system disk's, the display's): the
#                               next image built carries it too
#                               (boot-drivers.sh)
#   drivers/NAME/drivers.conf   devmgr's lines ("VVVV:DDDD
#                               /drivers/NAME/PROGRAM [display] [override]")
#   drivers/NAME/files/...      copied into /drivers/NAME/ as they are
#                               (and /drivers/NAME/VERSION, the version)
#   drivers/NAME/build.sh       optional: builds the programs, run as
#                               "bash build.sh" in its folder with ARCH
#                               (x86_64, aarch64, riscv64), RUSTUX (this
#                               checkout of rustux, for its libc, SDK and
#                               build-rust.sh) and DEST (/drivers/NAME's
#                               folder in the package) set
#   hwdb/rustica.tsv            the hardware database's lines (as
#                               files/usr/share/hwdb/rustica.tsv); its
#                               version is hwdb/VERSION, or the date of
#                               the last commit that changed it
#                               (YYYY.MM.DD), as the package "hwdb"
#
# build.sh is code from that repository run on this computer, as any build
# is: the drivers repository is the project's own (never an outside one).
# Every package is checked as rpg install would (rpg build: drvpkg.rs);
# the programs drivers.conf names are made 755, the rest 644, all root's.
# Default --arch: this computer's.
set -euo pipefail
cd "$(dirname "$0")/.."
RUSTUX=$PWD
ARCHS=() SRC="" OUT=""
while [ $# -gt 0 ]; do
    case $1 in
        --arch) ARCHS+=("$2"); shift 2 ;;
        -*) echo "fetch-drivers: $1?"; exit 2 ;;
        *) if [ -z "$SRC" ]; then SRC=$1; else OUT=$1; fi; shift ;;
    esac
done
[ -n "$SRC" ] && [ -n "$OUT" ] || { echo "usage: scripts/fetch-drivers.sh [--arch A]... CHECKOUT OUTDIR"; exit 2; }
[ ${#ARCHS[@]} -gt 0 ] || ARCHS=("$(uname -m)")
die() { echo "fetch-drivers: $*"; exit 1; }
for a in "${ARCHS[@]}"; do
    case $a in x86_64|aarch64|riscv64) ;; *) die "--arch $a: x86_64, aarch64 or riscv64" ;; esac
done
SRC=$(cd "$SRC" && pwd)
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
if [ -z "${RPG:-}" ]; then
    HOSTT=$(rustc -vV | sed -n 's/^host: //p')
    (cd userspace/rust/rpg && cargo build -q --release --target "$HOSTT" --target-dir "$PWD/../../build/rpg-host")
    RPG=$PWD/userspace/build/rpg-host/$HOSTT/release/rpg
fi
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
field() { sed -n "s/^$1: *//p" "$2" | head -n 1; }
made=0
shopt -s nullglob
for d in "$SRC"/drivers/*/; do
    d=${d%/}
    n=$(basename "$d")
    c=$d/RPG/control
    [ -f "$c" ] || die "drivers/$n: no RPG/control"
    [ "$(field Package "$c")" = "$n" ] || die "drivers/$n: its control file's Package is $(field Package "$c"), not $n"
    [ "$(field Kind "$c")" = driver ] || die "drivers/$n: Kind: driver is missing"
    [ -f "$d/drivers.conf" ] || die "drivers/$n: no drivers.conf"
    arch=$(field Architecture "$c")
    for a in "${ARCHS[@]}"; do
        [ "$arch" = any ] || [ "$arch" = "$a" ] || continue
        P=$T/$n-$a
        rm -rf "$P"
        mkdir -p "$P/RPG" "$P/drivers/$n"
        sed "s/^Architecture: *any$/Architecture: $a/" "$c" > "$P/RPG/control"
        [ -d "$d/files" ] && cp -r "$d/files/." "$P/drivers/$n/"
        cp "$d/drivers.conf" "$P/drivers/$n/drivers.conf"
        # (the version where devmgr reads it: an image's copy of the same
        # version is the same driver, boot-drivers.sh)
        field Version "$c" > "$P/drivers/$n/VERSION"
        if [ -f "$d/build.sh" ]; then
            (cd "$d" && ARCH=$a RUSTUX=$RUSTUX DEST=$P/drivers/$n bash build.sh) || die "drivers/$n: build.sh failed for $a"
        fi
        find "$P/drivers" -type d -exec chmod 755 {} +
        find "$P/drivers" -type f -exec chmod 644 {} +
        for prog in $(awk '!/^#/ && NF >= 2 { print $2 }' "$d/drivers.conf" | sort -u); do
            case $prog in "/drivers/$n/"*) ;; *) die "drivers/$n: drivers.conf names $prog, outside /drivers/$n" ;; esac
            [ -f "$P$prog" ] || die "drivers/$n: drivers.conf names $prog, which neither files/ nor build.sh made for $a"
            chmod 755 "$P$prog"
        done
        (cd "$OUT" && "$RPG" build "$P") > "$T/out" 2>&1 || { cat "$T/out"; die "drivers/$n: rpg build refused it for $a"; }
        echo "  $(tail -n 1 "$T/out")"
        made=$((made + 1))
    done
done
if [ -f "$SRC/hwdb/rustica.tsv" ]; then
    v=$(cat "$SRC/hwdb/VERSION" 2>/dev/null || true)
    [ -n "$v" ] || v=$(git -C "$SRC" log -1 --format=%cd --date=format:%Y.%m.%d -- hwdb/rustica.tsv 2>/dev/null || true)
    [ -n "$v" ] || die "hwdb/rustica.tsv: no hwdb/VERSION, and no commit to date it by"
    P=$T/hwdb
    mkdir -p "$P/RPG" "$P/var/lib/hwdb"
    printf 'Package: hwdb\nVersion: %s\nArchitecture: all\nKind: driver\nSection: drivers\nMaintainer: The Rustux Authors\nDescription: the hardware database\n What hwinfo, lspci and FoxDen read about devices: their names and how\n well Rustux supports them, newer than the system image'"'"'s.\n' "$v" > "$P/RPG/control"
    install -m 644 "$SRC/hwdb/rustica.tsv" "$P/var/lib/hwdb/rustica.tsv"
    (cd "$OUT" && "$RPG" build "$P") > "$T/out" 2>&1 || { cat "$T/out"; die "hwdb: rpg build refused it"; }
    echo "  $(tail -n 1 "$T/out")"
    made=$((made + 1))
fi
echo "fetch-drivers: $made packages in $OUT"

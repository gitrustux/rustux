#!/bin/bash
# The boot-critical driver packages, for the system image (FoxLabs AI9,
# docs/DRIVERS.md "Drivers needed to boot"): from the published drivers
# repository, the newest version of each package whose control file says
# "Boot: yes" (the system disk's controller, the display), unpacked into
# OUTDIR/NAME/ for build.rs (RUSTUX_BOOT_DRIVERS=OUTDIR), which puts them
# in the boot image as /boot/drivers/NAME/. release.sh runs it before it
# builds each architecture's kernels.
#
#   scripts/boot-drivers.sh [--suite SUITE] [--pub PUBFILE] --arch ARCH DRIVERSDIR OUTDIR
#
# As a client would read it, with only the public key (default the
# archive key's, files/etc/rpg/keys/rustux-archive-2026.pub; release.sh
# --test passes its throwaway key's): Release.sig checked against Release,
# an expired Valid-Until refused, the index's SHA-256 from Release, each
# package file's from the index. The suite is testing by default: the
# image is published there first and promoted with the drivers it carries.
# In OUTDIR/NAME/: the package's /drivers/NAME/ as it is, drivers.conf's
# programs renamed /boot/drivers/NAME/..., and VERSION (the package's
# version: devmgr leaves an installed package of the same version alone).
# A repository with no indexes yet (the first release), or none marked:
# OUTDIR empty, the image as before. Anything that does not check: exit 1,
# OUTDIR left empty.
#
# Needs openssl 3, gzip, tar, cargo (rpg for this computer, unless $RPG:
# the newest version by rpg's own ordering, rpg newest).
set -euo pipefail
cd "$(dirname "$0")/.."
SUITE=testing PUB=files/etc/rpg/keys/rustux-archive-2026.pub ARCH="" REPO="" OUT=""
while [ $# -gt 0 ]; do
    case $1 in
        --suite) SUITE=$2; shift 2 ;;
        --pub) PUB=$2; shift 2 ;;
        --arch) ARCH=$2; shift 2 ;;
        -*) echo "boot-drivers: $1?"; exit 2 ;;
        *) if [ -z "$REPO" ]; then REPO=$1; else OUT=$1; fi; shift ;;
    esac
done
[ -n "$ARCH" ] && [ -n "$REPO" ] && [ -n "$OUT" ] || { echo "usage: scripts/boot-drivers.sh [--suite S] [--pub PUBFILE] --arch ARCH DRIVERSDIR OUTDIR"; exit 2; }
die() { echo "boot-drivers: $*"; rm -rf "${OUT:?}"/*; exit 1; }
case $ARCH in x86_64|aarch64|riscv64) ;; *) echo "boot-drivers: --arch $ARCH: x86_64, aarch64 or riscv64"; exit 2 ;; esac
mkdir -p "$OUT"
rm -rf "${OUT:?}"/*
if [ -z "${RPG:-}" ]; then
    HOSTT=$(rustc -vV | sed -n 's/^host: //p')
    (cd userspace/rust/rpg && cargo build -q --release --target "$HOSTT" --target-dir "$PWD/../../build/rpg-host") || die "rpg did not build"
    RPG=$PWD/userspace/build/rpg-host/$HOSTT/release/rpg
fi
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
D=$REPO/dists/$SUITE
if [ ! -f "$D/Release" ]; then
    echo "boot-drivers: $D: no index yet: no boot drivers"
    exit 0
fi
# The public key: rpg's form (rpg-ed25519 HEX NAME) or PEM
if head -c 12 "$PUB" | grep -q '^rpg-ed25519 '; then
    hex=$(awk '{ print $2 }' "$PUB")
    [ ${#hex} -eq 64 ] || die "$PUB: not a 32-byte Ed25519 key"
    printf '302a300506032b6570032100%s' "$hex" | xxd -r -p > "$T/pub.der"
    KEYARGS=(-pubin -inkey "$T/pub.der" -keyform DER)
else
    KEYARGS=(-pubin -inkey "$PUB")
fi
openssl pkeyutl -verify "${KEYARGS[@]}" -rawin -in "$D/Release" -sigfile "$D/Release.sig" > /dev/null 2>&1 \
    || die "$D/Release: its signature does not check with $PUB"
vu=$(sed -n 's/^Valid-Until: *//p' "$D/Release")
if [ -n "$vu" ]; then
    [ "$(date -u -d "${vu% UTC}" +%s)" -gt "$(date -u +%s)" ] || die "$D/Release: expired ($vu)"
fi
idx=main/$ARCH/Packages.gz
want=$(awk -v f="$idx" '$3 == f { print $1 }' "$D/Release")
[ -n "$want" ] || { echo "boot-drivers: no $idx in $D/Release: no boot drivers"; exit 0; }
[ "$(sha256sum < "$D/$idx" | cut -d' ' -f1)" = "$want" ] || die "$D/$idx: not the file Release names"
gzip -dc "$D/$idx" > "$T/Packages"
# Each stanza's Package, Version, Boot, Kind, Filename, SHA256 (one line each)
awk -v RS= -F'\n' '{
    p = v = b = k = f = s = ""
    for (i = 1; i <= NF; i++) {
        if ($i ~ /^Package: /) p = substr($i, 10)
        else if ($i ~ /^Version: /) v = substr($i, 10)
        else if ($i ~ /^Boot: /) b = substr($i, 7)
        else if ($i ~ /^Kind: /) k = substr($i, 7)
        else if ($i ~ /^Filename: /) f = substr($i, 11)
        else if ($i ~ /^SHA256: /) s = substr($i, 9)
    }
    if (b == "yes" && k == "driver" && p != "hwdb") print p "\t" v "\t" f "\t" s
}' "$T/Packages" > "$T/boot"
n=0
for name in $(cut -f1 "$T/boot" | sort -u); do
    # the newest version, by rpg's own ordering (as a client's upgrade)
    ver=$("$RPG" newest $(awk -F'\t' -v p="$name" '$1 == p { print $2 }' "$T/boot")) || die "$name: its versions (above)"
    line=$(awk -F'\t' -v p="$name" -v v="$ver" '$1 == p && $2 == v' "$T/boot" | head -n 1)
    IFS=$'\t' read -r _ _ file sha <<< "$line"
    case $file in pool/*) ;; *) die "$name: a bad Filename ($file)" ;; esac
    case $file in *..*) die "$name: a bad Filename ($file)" ;; esac
    [ "$(sha256sum < "$REPO/$file" | cut -d' ' -f1)" = "$sha" ] || die "$REPO/$file: not the file the index names"
    X=$T/x-$name
    mkdir -p "$X"
    tar -xzf "$REPO/$file" -C "$X" --no-same-owner --no-same-permissions 'data/drivers' 2>/dev/null || die "$file: no data/drivers in it"
    [ -f "$X/data/drivers/$name/drivers.conf" ] || die "$file: no /drivers/$name/drivers.conf"
    [ -z "$(find "$X/data/drivers" -mindepth 1 -maxdepth 1 ! -name "$name")" ] || die "$file: something beside /drivers/$name"
    [ -z "$(find "$X/data/drivers" -type l)" ] || die "$file: a link"
    cp -r "$X/data/drivers/$name" "$OUT/$name"
    sed -i "s|/drivers/$name/|/boot/drivers/$name/|g" "$OUT/$name/drivers.conf"
    echo "$ver" > "$OUT/$name/VERSION"
    echo "  $name $ver (boot)"
    n=$((n + 1))
done
echo "boot-drivers: $n boot drivers for $ARCH in $OUT"

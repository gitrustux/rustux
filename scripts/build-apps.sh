#!/bin/bash
# Build the apps of the apps repository (FoxDen step FD3, docs/FOXDEN.md)
# into app packages: one .rpg per folder of userspace/apps/ (RPG/control,
# manifest, icon), with its program from userspace/apps/bin/ (made by
# userspace/build-rust.sh from userspace/rust/foxden-apps).
#
#   scripts/build-apps.sh OUTDIR [ID...]
#
# Prints each file it makes. Uses rpg for this computer ($RPG, or built
# here with cargo). $APPS_SRC: another folder laid out as userspace/apps
# (the publishing test's).
set -euo pipefail
# A package's modes are what its files have here: the same for every
# builder (root's 022, a development account's 002: 2026-12-18)
umask 022
cd "$(dirname "$0")/.."
OUT=${1:?usage: scripts/build-apps.sh OUTDIR [ID...]}; shift
mkdir -p "$OUT"
if [ -z "${RPG:-}" ]; then
    HOSTT=$(rustc -vV | sed -n 's/^host: //p')
    (cd userspace/rust/rpg && cargo build -q --release --target "$HOSTT" --target-dir "$PWD/../../build/rpg-host")
    RPG=$PWD/userspace/build/rpg-host/$HOSTT/release/rpg
fi
SRC=${APPS_SRC:-userspace/apps}
IDS=("$@")
[ ${#IDS[@]} -gt 0 ] || for d in "$SRC"/*/RPG/control; do IDS+=("$(basename "$(dirname "$(dirname "$d")")")"); done
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
for id in "${IDS[@]}"; do
    src=$SRC/$id
    [ -f "$src/RPG/control" ] || { echo "build-apps: $id: no $src/RPG/control"; exit 1; }
    v=$(sed -n 's/^Version: *//p' "$src/RPG/control")
    a=$(sed -n 's/^Architecture: *//p' "$src/RPG/control")
    f=$OUT/${id}_${v}_${a}.rpg
    # A web app (docs/WEBAPPS.md): no program; rpg build makes its manifest.
    # Built from a copy, as the others are: the checkout's own folder modes
    # (775 under a development account's umask) went into the package
    # (2026-12-24: Guacable 1.0.1-1 built as rxdev was not the published file)
    if [ -f "$src/webapp" ]; then
        d=$T/$id
        rm -rf "$d"
        cp -r "$src" "$d"
        "$RPG" build "$d" -o "$f" > /dev/null
        echo "$f"
        continue
    fi
    prog=$(sed -n 's/^Exec: *//p' "$src/manifest" | awk '{ print $1 }')
    bin=$SRC/bin/$(basename "$prog")
    [ -x "$bin" ] || { echo "build-apps: $id: no program $bin (userspace/build-rust.sh makes it)"; exit 1; }
    d=$T/$id
    rm -rf "$d"
    cp -r "$src" "$d"
    mkdir -p "$d/$(dirname "$prog")"
    install -m 755 "$bin" "$d/$prog"
    "$RPG" build "$d" -o "$f" > /dev/null
    echo "$f"
done

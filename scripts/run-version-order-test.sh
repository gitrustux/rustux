#!/bin/bash
# Versions in rpg's order, everywhere (2026-12-23, docs/PACKAGES.md "rpg
# newest", docs/TESTS.md): each script that picks or keeps versions,
# given versions where rpg's order (Debian's: an epoch first, "~" before
# everything, letters before other signs) and sort -V's differ, picks
# rpg's. On this computer only, with throwaway keys. Each case first
# checks that sort -V would pick otherwise (so the case proves something).
#   0. rpg newest: 1.0+b1 over 1.0-1, 1.0a over 1.0-9, 1:0.1 over 2.0 (sort
#      -V takes the others), and 1.0.0-10 over 1.0.0-9, 1.0 over 1.0~rc1,
#      1.0.0 over 1.0 (where they agree)
#   1. publish-repo.sh --keep 2 with 0.2.900-9, 0.2.900a, 0.2.900+b1:
#      the last two kept; 0.2.900-10 then refused (older than both)
#   2. publish-apps.sh --keep 2 with the Calculator 2.0, 1:0.1-1, 1:0.1+b1
#      (the file names say 0.1-1 and 0.1+b1): the last two kept
#   3. publish-drivers.sh --keep 2 with 1.0-9, 1.0a, 1.0+b1: 1.0a and
#      1.0+b1 kept; boot-drivers.sh, given 1.0-9 and 1.0a, takes 1.0a
#   4. release.sh --test: --index (the newest image's fixed name,
#      releases.json newest first, SHA256SUMS oldest first); --promote
#      (the newest testing build, 0.2.900+b2 over 0.2.900-10; stable keeps
#      three, 0.2.900-9 to the archive); a promotion of 0.2.900-1 after
#      0.2.900+b2 refused; a build numbered 0.2.900-1 after 0.2.900+b2 was
#      published refused, 0.2.900+b3 taken
#   5. the lab builder (no rpg there: its own order, 0.N.N or a development
#      build's 0.N alone): labbuildd's SDKs in order, 0.2.62-1 and 0.2.x
#      refused, each system the newest SDK not newer, a system version
#      0.2.62-1 refused; rx-checkbin refuses such a stamp and --target
# Exit status 0 if all is well.
#
#   scripts/run-version-order-test.sh
#
# Needs openssl, cargo, the x86-64 kernel and rboot built (publish-repo.sh).
set -u
export LC_ALL=C
cd "$(dirname "$0")/.."
. scripts/rpg-host.sh
export RPG
W=$(mktemp -d)
trap '[ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
fails=0
check() {
    if eval "$1"; then echo "  ok   $2"; else echo "  FAIL $2"; fails=$((fails + 1)); [ -f "$W/out" ] && sed 's/^/    saw: /' "$W/out" | tail -8; fi
}
# The newest of the versions given, by sort -V (what the scripts used)
sortv_newest() { printf '%s\n' "$@" | sort -V | tail -n "${N:-1}" | sort; }
rpg_of() { printf '%s\n' "$@" | rpg_newest "${N:-1}" | sort; }
differs() { [ "$(sortv_newest "$@")" != "$(rpg_of "$@")" ]; }
key() {   # NAME: W/NAME.key and W/NAME.pub (rpg's form)
    (umask 077; openssl genpkey -algorithm ed25519 -out "$W/$1.key")
    echo "rpg-ed25519 $(openssl pkey -in "$W/$1.key" -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n') $1" > "$W/$1.pub"
}

# 0. rpg newest
for c in "1.0-1 1.0+b1 1.0+b1 differ" "1.0-9 1.0a 1.0a differ" "2.0 1:0.1 1:0.1 differ" \
         "1.0.0-9 1.0.0-10 1.0.0-10 agree" "1.0~rc1 1.0 1.0 agree" "1.0 1.0.0 1.0.0 agree"; do
    read -r a b want how <<< "$c"
    got=$(rpg_of "$a" "$b")
    if [ "$how" = differ ]; then
        check '[ "$got" = "$want" ] && differs "$a" "$b"' "rpg newest $a $b: $want (sort -V: $(sortv_newest "$a" "$b"))"
    else
        check '[ "$got" = "$want" ] && ! differs "$a" "$b"' "rpg newest $a $b: $want (sort -V agrees)"
    fi
done

# 1. publish-repo.sh: the system's versions kept
key archive
R=$W/web1/download/rustica
for v in 0.2.900-9 0.2.900a 0.2.900+b1; do
    scripts/publish-repo.sh --key "$W/archive.key" --pub "$W/archive.pub" --suite testing --keep 2 --version "$v" "$R" > "$W/out" 2>&1 || true
done
kept=$(zcat "$R/dists/testing/main/x86_64/Packages.gz" | sed -n 's/^Package: rustica-system-//p' | sort | tr '\n' ' ')
N=2 check '[ "$kept" = "0.2.900+b1 0.2.900a " ] && [ -z "$(find "$R/pool" -name "*_0.2.900-9_*")" ] && N=2 differs 0.2.900-9 0.2.900a 0.2.900+b1' \
    "publish-repo.sh --keep 2: 0.2.900a and 0.2.900+b1 kept, 0.2.900-9 gone from the pool (kept: $kept; sort -V: $(N=2 sortv_newest 0.2.900-9 0.2.900a 0.2.900+b1 | tr '\n' ' '))"
# an older version than both: refused (sort -V would take 0.2.900-10 as the newest)
scripts/publish-repo.sh --key "$W/archive.key" --pub "$W/archive.pub" --suite testing --keep 2 --version 0.2.900-10 "$R" > "$W/out" 2>&1
r=$?
kept=$(zcat "$R/dists/testing/main/x86_64/Packages.gz" | sed -n 's/^Package: rustica-system-//p' | sort | tr '\n' ' ')
check '[ $r != 0 ] && grep -q "0.2.900-10 is older than the newest 2" "$W/out" && [ "$kept" = "0.2.900+b1 0.2.900a " ] && [ -z "$(find "$R/pool" -name "*_0.2.900-10_*")" ]' \
    "publish-repo.sh: 0.2.900-10 after 0.2.900+b1 refused, nothing changed (kept: $kept; sort -V's newest: $(sortv_newest 0.2.900a 0.2.900+b1 0.2.900-10))"

# 2. publish-apps.sh: the Calculator's versions kept
key apps
A=$W/web1/download/apps
cp -r userspace/apps "$W/apps-src"
export APPS_SRC=$W/apps-src
C=$W/apps-src/org.rustica.calculator/RPG/control
for v in 2.0 1:0.1-1 1:0.1+b1; do
    sed -i "s/^Version: .*/Version: $v/" "$C"
    RX_SOURCES_TEST=1 RX_SOURCES_DIRTY=1 scripts/publish-apps.sh --key "$W/apps.key" --pub "$W/apps.pub" --keep 2 "$A" > "$W/out" 2>&1 || true
done
kept=$(zcat "$A"/platform/*/x86_64/Apps.gz | awk '/^Package: org.rustica.calculator$/ { p = 1 } /^$/ { p = 0 } p && /^Version: / { print $2 }' | sort | tr '\n' ' ')
check '[ "$kept" = "1:0.1+b1 1:0.1-1 " ] && [ -z "$(find "$A/pool" -name "*calculator_2.0_*")" ]' \
    "publish-apps.sh --keep 2: the Calculator's 1:0.1-1 and 1:0.1+b1 kept, 2.0 gone (kept: $kept; sort -V of the file names: $(N=2 sortv_newest 2.0 0.1-1 0.1+b1 | tr '\n' ' '))"

# 3. publish-drivers.sh and boot-drivers.sh
S=$W/drivers-src
D=$W/web1/download/drivers
for v in 1.0-9 1.0a 1.0+b1; do
    rm -rf "$S"; mkdir -p "$S/drivers/order-test/RPG" "$S/drivers/order-test/files"
    printf 'Package: order-test\nVersion: %s\nArchitecture: x86_64\nKind: driver\nBoot: yes\nMaintainer: The Rustux Authors\nDescription: the version order test\n' "$v" > "$S/drivers/order-test/RPG/control"
    printf '#!/bin/shell\ntrue\n' > "$S/drivers/order-test/files/drv"
    echo "1234:0002 /drivers/order-test/drv" > "$S/drivers/order-test/drivers.conf"
    rm -rf "$W/dp"; scripts/fetch-drivers.sh --arch x86_64 "$S" "$W/dp" > "$W/out" 2>&1
    scripts/publish-drivers.sh --key "$W/archive.key" --pub "$W/archive.pub" --keep 2 --add "$W/dp" "$D" > "$W/out" 2>&1 || true
    if [ "$v" = 1.0a ]; then   # the repository holds 1.0-9 and 1.0a
        scripts/boot-drivers.sh --pub "$W/archive.pub" --arch x86_64 "$D" "$W/boot" > "$W/out" 2>&1
        check '[ "$(cat "$W/boot/order-test/VERSION" 2>/dev/null)" = 1.0a ] && differs 1.0-9 1.0a' "boot-drivers.sh: 1.0a over 1.0-9 (sort -V: $(sortv_newest 1.0-9 1.0a))"
    fi
done
kept=$(zcat "$D/dists/testing/main/x86_64/Packages.gz" | sed -n 's/^Version: //p' | sort | tr '\n' ' ')
N=2 check '[ "$kept" = "1.0+b1 1.0a " ] && differs 1.0-9 1.0a 1.0+b1' "publish-drivers.sh --keep 2: 1.0a and 1.0+b1 kept (kept: $kept; sort -V: $(N=2 sortv_newest 1.0-9 1.0a 1.0+b1 | tr '\n' ' '))"

# 4. release.sh --test
T=$W/rel
O=$T/html/rustica
img() {   # CHANNEL VERSION: a stand-in image
    mkdir -p "$O/$1/amd64"
    echo "image $2" > "$O/$1/amd64/rustica-live-amd64-$2.img"
    (cd "$O/$1/amd64" && sha256sum "rustica-live-amd64-$2.img" > "rustica-live-amd64-$2.img.sha256")
    # (and stand-in sources: 0.3.0 promotes no build without them)
    mkdir -p "$O/source/$2"
    echo "sources $2" | gzip -n > "$O/source/$2/rustux-$2-src.tar.gz"
    printf 'The sources of %s (a stand-in)\n  (no third-party archive: this build fetched no sources; a test)\n' "$2" > "$O/source/$2/README.txt"
    (cd "$O/source/$2" && sha256sum "rustux-$2-src.tar.gz" README.txt > SHA256SUMS)
}
for v in 0.2.900-9 0.2.900a 0.2.900+b1; do img testing $v; done
scripts/release.sh --test "$T" --index > "$W/out" 2>&1
check '[ "$(readlink "$O/testing/rustica-live-amd64.img")" = amd64/rustica-live-amd64-0.2.900+b1.img ] && differs 0.2.900-9 0.2.900a 0.2.900+b1' \
    "release.sh --index: the newest image's fixed name points at 0.2.900+b1 (sort -V: $(sortv_newest 0.2.900-9 0.2.900a 0.2.900+b1))"
order=$(python3 -c 'import json, sys; print(" ".join(i["version"] for i in json.load(open(sys.argv[1]))["channels"]["testing"]["amd64"]["images"]))' "$O/releases.json" 2>/dev/null)
check '[ "$order" = "0.2.900+b1 0.2.900a 0.2.900-9" ]' "release.sh --index: releases.json newest first ($order)"
sums=$(awk '{ print $2 }' "$O/testing/amd64/SHA256SUMS" 2>/dev/null | sed 's/rustica-live-amd64-//; s/\.img$//' | tr '\n' ' ')
check '[ "$sums" = "0.2.900-9 0.2.900a 0.2.900+b1 " ]' "release.sh --index: SHA256SUMS oldest first ($sums)"
# --promote: stable holds three; the newest testing build (by rpg) promoted
for v in 0.2.900-9 0.2.900a 0.2.900+b1; do
    img stable $v
    echo "$v  2026-12-23T00:00Z  rustux test  rustica -  rustica-live-amd64-$v.img  sha256 -" >> "$O/stable/BUILDS.txt"
done
for v in 0.2.900+b2 0.2.900-10; do
    img testing $v
    echo "$v  2026-12-23T00:00Z  rustux test  rustica -  rustica-live-amd64-$v.img  sha256 -" >> "$O/testing/BUILDS.txt"
done
scripts/publish-repo.sh --key "$T/key/test-archive.key" --pub "$T/key/test-archive.pub" --suite testing --version 0.2.900+b2 "$T/html/download/rustica" > "$W/out" 2>&1
scripts/release.sh --test "$T" --promote > "$W/out" 2>&1
check 'grep -q "0.2.900+b2 is the stable build" "$W/out" && differs 0.2.900+b2 0.2.900-10' "release.sh --promote: the newest testing build, 0.2.900+b2, not 0.2.900-10 (sort -V: $(sortv_newest 0.2.900+b2 0.2.900-10))"
st=$(ls "$O/stable/amd64" | sed -n 's/^rustica-live-amd64-\(.*\)\.img$/\1/p' | sort | tr '\n' ' ')
check '[ "$st" = "0.2.900+b1 0.2.900+b2 0.2.900a " ] && [ -f "$O/archive/amd64/rustica-live-amd64-0.2.900-9.img" ]' \
    "release.sh --promote: stable keeps three, its oldest by rpg (0.2.900-9) to the archive (stable: $st; sort -V's oldest: $(printf '%s\n' 0.2.900-9 0.2.900a 0.2.900+b1 0.2.900+b2 | sort -V | head -n 1))"
# a promotion that is not newer than the stable build
img testing 0.2.900-1
echo "0.2.900-1  2026-12-23T00:00Z  rustux test  rustica -  rustica-live-amd64-0.2.900-1.img  sha256 -" >> "$O/testing/BUILDS.txt"
scripts/release.sh --test "$T" --promote 0.2.900-1 --dry-run > "$W/out" 2>&1
check 'grep -q "0.2.900-1 is not newer than the stable 0.2.900+b2" "$W/out" && differs 0.2.900+b2 0.2.900-1' "release.sh --promote 0.2.900-1: refused, not newer than 0.2.900+b2 (sort -V: $(sortv_newest 0.2.900+b2 0.2.900-1))"
# the build's number against what is published (0.2.900+b2)
scripts/release.sh --test "$T" --version 0.2.900-1 --dry-run > "$W/out" 2>&1
check 'grep -q "version 0.2.900-1 is not higher than the newest published (0.2.900+b2)" "$W/out" && differs 0.2.900+b2 0.2.900-1' "release.sh --version 0.2.900-1: refused, 0.2.900+b2 is published (sort -V's newest: $(sortv_newest 0.2.900+b2 0.2.900-1))"
scripts/release.sh --test "$T" --version 0.2.900+b3 --dry-run > "$W/out" 2>&1
check 'grep -q "This build: 0.2.900+b3" "$W/out"' "release.sh --version 0.2.900+b3: taken"

# 5. The lab builder's SDK numbers (no rpg there): 0.N.N, or 0.N for a
# development build, alone; anything else refused, never sorted
L=$W/lab
mkdir -p "$L/sdk"
for v in 0.1 0.2.9 0.2.10 0.2.62-1 0.2.x; do mkdir -p "$L/sdk/rustica-sdk-$v"; echo "$v" > "$L/sdk/rustica-sdk-$v/VERSION"; done
TOK=$(LABBUILD_HOME=$L python3 scripts/lab-builder/labbuildd.py token new order-test | tail -1)
PORT=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
LABBUILD_HOME=$L LABBUILD_WORKERS=0 python3 scripts/lab-builder/labbuildd.py serve --no-container --port "$PORT" > "$W/lab.log" 2>&1 &
LPID=$!
for i in $(seq 50); do curl -s -o /dev/null "http://127.0.0.1:$PORT/" && break; sleep 0.1; done
sdks=$(curl -s -H "X-Lab-Token: $TOK" "http://127.0.0.1:$PORT/v1/sdk" | python3 -c 'import json, sys; print(" ".join(json.load(sys.stdin)["sdks"]))')
check '[ "$sdks" = "0.1 0.2.9 0.2.10" ] && grep -q "rustica-sdk-0.2.62-1 refused" "$W/lab.log" && grep -q "rustica-sdk-0.2.x refused" "$W/lab.log"' "labbuildd: SDKs 0.1 0.2.9 0.2.10 in order, 0.2.62-1 and 0.2.x refused ($sdks)"
echo x | gzip > "$W/p.tar.gz"
post() { curl -s -H "X-Lab-Token: $TOK" -H "X-Lab-Target: $1" --data-binary @"$W/p.tar.gz" "http://127.0.0.1:$PORT/v1/builds"; }
check 'post 0.2.9 | grep -q "\"sdk\": \"0.2.9\""' "labbuildd: a 0.2.9 system gets the 0.2.9 SDK, not 0.2.10"
check 'post 0.2.62 | grep -q "\"sdk\": \"0.2.10\""' "labbuildd: a 0.2.62 system gets the 0.2.10 SDK (the newest not newer)"
check 'post 0.1 | grep -q "\"sdk\": \"0.1\""' "labbuildd: a development system (0.1) gets the 0.1 SDK"
# setup.sh's self-test: the newest SDK folder; the download tarballs beside
# them (rustica-sdk-V.tar.gz) are not SDKs (2026-12-23: 0.2.62's first
# self-test refused them as versions)
SD=$W/setup-sdk; mkdir -p "$SD/a" "$SD/b" "$SD/c"
for v in 0.2.42 0.2.57 0.2.58 0.2.61 0.2.62; do : > "$SD/a/rustica-sdk-$v.tar.gz"; done
for v in 0.2.58 0.2.61 0.2.62; do mkdir "$SD/a/rustica-sdk-$v"; done
for v in 0.1 0.2.9 0.2.10; do mkdir "$SD/b/rustica-sdk-$v"; : > "$SD/b/rustica-sdk-$v.tar.gz"; done
mkdir "$SD/c/rustica-sdk-0.2.9" "$SD/c/rustica-sdk-0.2.62-1"
check '[ "$(bash scripts/lab-builder/setup.sh --newest-sdk "$SD/a")" = 0.2.62 ]' "setup.sh: the newest SDK folder (0.2.62), the tarballs beside them left out"
check '[ "$(bash scripts/lab-builder/setup.sh --newest-sdk "$SD/b")" = 0.2.10 ]' "setup.sh: 0.2.10 after 0.2.9 and 0.1"
check '! bash scripts/lab-builder/setup.sh --newest-sdk "$SD/c" > "$W/out" 2>&1 && grep -q "0.2.62-1: refused" "$W/out"' "setup.sh: an SDK folder of another form refused, nothing sorted"
check 'post 0.2.62-1 | grep -q "of the form 0.N.N"' "labbuildd: a system version 0.2.62-1 refused, saying why"
kill "$LPID" 2>/dev/null; wait "$LPID" 2>/dev/null
{ cat userspace/bin/rpg; printf 'RUSTICA-SDK-STAMP 0.2.62-1\0'; } > "$W/stamped"   # (a real ELF)
scripts/rx-checkbin --target 0.2.62 "$W/stamped" > "$W/out" 2>&1
check 'grep -q "SDK stamp 0.2.62-1: not a version of the form 0.N.N" "$W/out"' "rx-checkbin: an SDK stamp 0.2.62-1 refused"
scripts/rx-checkbin --target 0.2.62+b1 "$W/stamped" > "$W/out" 2>&1
r=$?
check '[ $r = 2 ] && grep -q "target 0.2.62+b1: not a version of the form 0.N.N" "$W/out"' "rx-checkbin --target 0.2.62+b1 refused (exit 2)"

[ $fails = 0 ] && echo "run-version-order-test: all checks passed" || echo "run-version-order-test: $fails checks failed"
[ $fails = 0 ]

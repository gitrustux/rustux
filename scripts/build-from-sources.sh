#!/bin/bash
# Build Rustica from its published sources alone (2026-12-24, the owner;
# BUILDING.md "Building from the published sources"): run in a tree
# unpacked from html/rustica/source/V/rustux-V-src.tar.gz, with the
# third-party archive its README.txt names. Nothing is fetched: cargo is
# offline, crates.io replaced by the archive's vendor/ folder. Every step
# is tried and reported, so one that fails does not hide the others.
#
#   scripts/build-from-sources.sh --third-party ARCHIVE [--version V]
#       [--arch x86_64,aarch64,riscv64] [--out DIR] [--compare DIR]
#
# --third-party: rustux-thirdparty-FP.tar.gz (servo-crates, mozjs_sys,
#   vendor, downloads and helix-grammars go in userspace/build/, its
#   archives in userspace/build/src/).
# --version: the build's number for the kernels' /etc/os-release
#   (RUSTICA_VERSION, as release.sh gives it); default from the
#   tarball's folder name (rustux-V).
# --arch: x86_64 (default) builds what an amd64 release holds: the C
#   library and programs with their tests, every port (the browser, with
#   Servo and SpiderMonkey, from netsurf's), the Rust programs, rboot, both
#   kernels and the system image, the apps and the server packages.
#   aarch64 and riscv64: their C and Rust programs, rboot and kernels, as
#   release.sh --arm64 --riscv64 does.
# --out: where REPORT.txt, logs/ and the packages go (default
#   build-report/).
# --compare DIR: what was published (a folder holding the release's .rpg
#   files anywhere below it, e.g. a copy of html/download): each package
#   built is compared with the published one of the same name, file by
#   file (a version not published: with the newest one that is), and the
#   kernels and system images with the rustica-system package's.
# --compare-only: no build; the comparison alone, of an earlier run's
#   --out (its report kept up to the comparison, which is made again).
# Exit status 0 if every step built.
set -u
cd "$(dirname "$0")/.."
TOP=$PWD
TPA="" V="" ARCHS=x86_64 OUT=build-report COMPARE="" ONLY=""
while [ $# -gt 0 ]; do
    case $1 in
        --third-party) TPA=$2; shift 2 ;;
        --version) V=$2; shift 2 ;;
        --arch) ARCHS=$2; shift 2 ;;
        --out) OUT=$2; shift 2 ;;
        --compare) COMPARE=$2; shift 2 ;;
        --compare-only) ONLY=1; shift ;;
        *) echo "build-from-sources: $1? (--third-party ARCHIVE, --version V, --arch LIST, --out DIR, --compare DIR, --compare-only)"; exit 2 ;;
    esac
done
if [ -n "$ONLY" ]; then
    [ -n "$COMPARE" ] || { echo "build-from-sources: --compare-only needs --compare DIR"; exit 2; }
else
    [ -n "$TPA" ] && [ -f "$TPA" ] || { echo "build-from-sources: --third-party ARCHIVE (the rustux-thirdparty-*.tar.gz its README names)"; exit 2; }
fi
[ -n "$V" ] || V=$(basename "$TOP" | sed -n 's/^rustux-//p')
[ -n "$V" ] || { echo "build-from-sources: --version V (the folder is not rustux-V)"; exit 2; }
mkdir -p "$OUT/logs" "$OUT/packages"
OUT=$(cd "$OUT" && pwd)
[ -z "$TPA" ] || TPA=$(cd "$(dirname "$TPA")" && pwd)/$(basename "$TPA")
[ -z "$COMPARE" ] || COMPARE=$(cd "$COMPARE" && pwd)
R=$OUT/REPORT.txt
FAILS=0
K=$OUT/kernels
if [ -n "$ONLY" ]; then
    [ -f "$R" ] || { echo "build-from-sources: no $R (--compare-only: an earlier run's --out)"; exit 2; }
    sed -i '/^--- against what was published/,$d; /^build-from-sources: /d' "$R"
    sed -i '${/^$/d}' "$R"
    FAILS=$(grep -c '^FAILED' "$R")
fi
say() { echo "$*" | tee -a "$R"; }
# step NAME COMMAND...: its output in logs/NAME.log, a line in the report
step() {
    local name=$1 t0 rc
    shift
    t0=$(date +%s)
    echo "== $name"
    ( "$@" ) > "$OUT/logs/$name.log" 2>&1
    rc=$?
    if [ $rc -eq 0 ]; then
        say "ok      $name ($(( $(date +%s) - t0 )) s)"
    else
        FAILS=$((FAILS + 1))
        say "FAILED  $name ($(( $(date +%s) - t0 )) s): $(grep -v '^\s*$' "$OUT/logs/$name.log" | tail -n 1 | cut -c1-160)"
    fi
    return $rc
}
if [ -z "$ONLY" ]; then
: > "$R"
say "Rustica $V from its sources ($(date -u +%Y-%m-%dT%H:%MZ)), in $TOP"
say "third-party archive: $(basename "$TPA") ($(sha256sum "$TPA" | cut -c1-16)...)"
say "rustc: $(rustc -V 2>&1)"

# --- the third-party archive into the tree, cargo offline on its vendor/
place() {
    local t
    t=$(mktemp -d)
    tar -xzf "$TPA" -C "$t" || return 1
    t=$(ls -d "$t"/rustux-thirdparty-*/) || return 1
    mkdir -p userspace/build/src
    for d in servo-crates mozjs_sys vendor downloads helix-grammars; do
        [ -d "$t/$d" ] || { echo "the archive has no $d/ (one made before 2026-12-24?)"; return 1; }
        rm -rf "userspace/build/${d:?}"
        mv "$t/$d" userspace/build/
    done
    cp "$t"/archives/* userspace/build/src/
}
step third-party place || { echo "build-from-sources: the third-party archive could not be placed (above)"; exit 1; }
export CARGO_HOME=$TOP/userspace/build/cargo-home
mkdir -p "$CARGO_HOME"
cat > "$CARGO_HOME/config.toml" <<EOF
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "$TOP/userspace/build/vendor"

[net]
offline = true
EOF
export CARGO_NET_OFFLINE=true

# The names to build one by one
PORTS=$(sed -n '/^PORTS=(/,/)/p' userspace/ports/build-ports.sh | tr -d '()' | sed 's/^PORTS=//' | tr -s ' \n' ' ')
RUST=$(cd userspace/rust && for d in */Cargo.toml; do d=${d%/Cargo.toml}; [ "$d" = browser ] || echo "$d"; done)
SERVER=$(sed -n 's/^make \([a-z0-9-]*\).*/\1/p' scripts/make-server-packages.sh)

split_kernel() {   # IMAGE CARGO-ARGS... (release.sh's split_build)
    local img=$1 od
    shift
    od=$(RUSTICA_VERSION="$V" cargo build "$@" --message-format=json-render-diagnostics | python3 -I -c '
import json, sys
out = ""
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if m.get("reason") == "build-script-executed" and "#rustux@" in m.get("package_id", ""):
        out = m["out_dir"]
print(out)') || return 1
    [ -n "$od" ] && [ -s "$od/bootfs.img" ] || { echo "no system image in the kernel build's output"; return 1; }
    cp "$od/bootfs.img" "$img"
}
K=$OUT/kernels
RV_T=riscv64gc-unknown-uefi-elf
RV_BUILD=(--release --target "$TOP/targets/$RV_T.json" -Zbuild-std=core,alloc,compiler_builtins -Zbuild-std-features=compiler-builtins-mem)

for a in ${ARCHS//,/ }; do
    say ""
    say "--- $a"
    case $a in
    x86_64)
        step x86_64-c bash -c 'cd userspace && ARCH=x86_64 ./build.sh'
        for p in $PORTS; do
            [ -d "userspace/ports/$p" ] && step "x86_64-port-$p" bash -c "cd userspace && ports/build-ports.sh $p"
        done
        # (the ports' programs, progs/*.c, into userspace/bin)
        step x86_64-port-programs bash -c 'cd userspace && ports/build-ports.sh --programs'
        for p in $RUST; do step "x86_64-rust-$p" bash -c "cd userspace && ARCH=x86_64 ./build-rust.sh $p"; done
        step x86_64-rboot bash -c 'cd rboot && cargo build --release --target x86_64-unknown-uefi'
        mkdir -p "$K/x86_64"
        step x86_64-kernel-split bash -c "$(declare -f split_kernel); V=$V; split_kernel '$K/x86_64/system.img' --release --bin rustux --features 'uefi_kernel split_image' --target x86_64-unknown-uefi && cp target/x86_64-unknown-uefi/release/rustux.efi '$K/x86_64/'"
        step x86_64-kernel-full bash -c "RUSTICA_VERSION=$V cargo build --release --bin rustux --features uefi_kernel --target x86_64-unknown-uefi && cp target/x86_64-unknown-uefi/release/rustux.efi '$K/x86_64/rustux-full.efi'"
        mkdir -p "$OUT/packages/apps" "$OUT/packages/server"
        for id in $(cd userspace/apps && ls -d */RPG/control 2>/dev/null | cut -d/ -f1); do
            step "x86_64-app-$id" scripts/build-apps.sh "$OUT/packages/apps" "$id"
        done
        for p in $SERVER; do step "x86_64-server-$p" scripts/make-server-packages.sh "$OUT/packages/server" "$p"; done
        ;;
    aarch64)
        step aarch64-c bash -c 'cd userspace && ARCH=aarch64 ./build.sh'
        step aarch64-rust bash -c 'cd userspace && ARCH=aarch64 ./build-rust.sh'
        step aarch64-rboot bash -c 'cd rboot && cargo build --release --target aarch64-unknown-uefi'
        mkdir -p "$K/aarch64"
        step aarch64-kernel-split bash -c "$(declare -f split_kernel); V=$V; split_kernel '$K/aarch64/system.img' --release --bin rustux --features 'uefi_kernel split_image' --target aarch64-unknown-uefi && cp target/aarch64-unknown-uefi/release/rustux.efi '$K/aarch64/'"
        ;;
    riscv64)
        step riscv64-c bash -c 'cd userspace && ARCH=riscv64 ./build.sh'
        step riscv64-rust bash -c 'cd userspace && ARCH=riscv64 ./build-rust.sh'
        step riscv64-rboot bash -c "cd rboot && RUSTC_BOOTSTRAP=1 cargo build ${RV_BUILD[*]} && python3 ../scripts/elf2efi.py target/$RV_T/release/rboot target/$RV_T/release/rboot.efi"
        mkdir -p "$K/riscv64"
        step riscv64-kernel-split bash -c "$(declare -f split_kernel); V=$V; RUSTC_BOOTSTRAP=1 split_kernel '$K/riscv64/system.img' ${RV_BUILD[*]} --bin rustux --features 'uefi_kernel split_image' && python3 scripts/elf2efi.py target/$RV_T/release/rustux '$K/riscv64/rustux.efi'"
        ;;
    *) say "FAILED  $a: no such architecture (x86_64, aarch64, riscv64)"; FAILS=$((FAILS + 1)) ;;
    esac
done

# Anything that reached for the network (cargo is offline; a download
# by another tool fails, and says so here)
say ""
n=$(grep -l -i -E "could not resolve|failed to connect|network is unreachable|temporary failure in name resolution|curl: \([0-9]+\)" "$OUT"/logs/*.log 2>/dev/null | wc -l)
say "steps whose logs show a download tried: $n$( [ "$n" -gt 0 ] && echo " ($(grep -l -i -E "could not resolve|failed to connect|network is unreachable|temporary failure in name resolution|curl: \([0-9]+\)" "$OUT"/logs/*.log | xargs -n1 basename | sed 's/\.log$//' | tr '\n' ' '))")"
fi

# --- against what was published
if [ -n "$COMPARE" ]; then
    say ""
    say "--- against what was published ($COMPARE)"
    W=$(mktemp -d)
    pkgcmp() {   # BUILT.rpg PUBLISHED.rpg: identical, or how many files differ
        local b=$1 p=$2 same=0 diff=0 only=0 f
        if cmp -s "$b" "$p"; then echo "identical"; return; fi
        rm -rf "$W/b" "$W/p"; mkdir -p "$W/b" "$W/p"
        tar -xzf "$b" -C "$W/b" 2>/dev/null; tar -xzf "$p" -C "$W/p" 2>/dev/null
        while read -r f; do
            if [ ! -f "$W/p/$f" ]; then only=$((only + 1))
            elif cmp -s "$W/b/$f" "$W/p/$f"; then same=$((same + 1))
            else diff=$((diff + 1)); fi
        done < <(cd "$W/b" && find . -type f | sort)
        echo "differs: $same files identical, $diff differ ($(while read -r f; do [ -f "$W/p/$f" ] && ! cmp -s "$W/b/$f" "$W/p/$f" && echo "${f#./}"; done < <(cd "$W/b" && find . -type f | sort) | head -5 | tr '\n' ' ' | sed 's/ $//')), $only not in the published one"
    }
    for b in "$OUT"/packages/*/*.rpg; do
        [ -f "$b" ] || continue
        p=$(find "$COMPARE" -name "$(basename "$b")" -type f 2>/dev/null | head -1)
        if [ -n "$p" ]; then say "$(basename "$b"): $(pkgcmp "$b" "$p")"; continue; fi
        # (NAME_VERSION_ARCH.rpg: the newest published version of NAME;
        # the architecture x86_64 has a _ of its own)
        arch=$(basename "$b" .rpg | sed -E 's/.*_(all|x86_64|aarch64|riscv64)$/\1/')
        n=$(basename "$b" .rpg | sed -E 's/_[^_]+_(all|x86_64|aarch64|riscv64)$//')
        p=$(find "$COMPARE" -name "${n}_*_$arch.rpg" -type f 2>/dev/null | awk -F/ '{ print $NF "\t" $0 }' | sort -V | tail -1 | cut -f2)
        if [ -z "$p" ]; then say "$(basename "$b"): not published"; continue; fi
        say "$(basename "$b"): not published; against $(basename "$p"): $(pkgcmp "$b" "$p")"
    done
    for a in x86_64 aarch64 riscv64; do
        [ -d "$K/$a" ] || continue
        p=$(find "$COMPARE" -name "rustica-system-${V}_${V}_$a.rpg" -type f 2>/dev/null | head -1)
        pv=$V
        if [ -z "$p" ]; then
            p=$(find "$COMPARE" -name "rustica-system-*_$a.rpg" -type f 2>/dev/null | awk -F/ '{ print $NF "\t" $0 }' | sort -V | tail -1 | cut -f2)
            [ -n "$p" ] || { say "rustica-system-$V ($a): not published"; continue; }
            pv=$(basename "$p" | sed 's/^rustica-system-\([^_]*\)_.*/\1/')
            say "rustica-system-$V ($a): not published; against $pv's"
        fi
        rm -rf "$W/s"; mkdir -p "$W/s"; tar -xzf "$p" -C "$W/s" data 2>/dev/null
        for pair in "rustux.efi:rustux-$pv.efi" "system.img:system-$pv.img"; do
            mine=${pair%%:*} theirs=$(find "$W/s" -name "${pair##*:}" -type f | head -1)
            [ -f "$K/$a/$mine" ] || { say "$a $mine: not built"; continue; }
            [ -n "$theirs" ] || { say "$a $mine: not in the published package"; continue; }
            cmp -s "$K/$a/$mine" "$theirs" && say "$a $mine: identical" || say "$a $mine: differs ($(stat -c %s "$K/$a/$mine") bytes built, $(stat -c %s "$theirs") published)"
        done
    done
    rm -rf "$W"
fi
say ""
[ $FAILS -eq 0 ] && say "build-from-sources: every step built" || say "build-from-sources: $FAILS steps failed (logs in $OUT/logs)"
[ $FAILS -eq 0 ]

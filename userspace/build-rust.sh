#!/bin/bash
# Build the Rust programs in userspace/rust/ (one Cargo package each) into
# userspace/bin/; names as arguments build those packages alone (the
# browser's is built by the netsurf port's recipe, after the library it
# links). Like the C programs, the binaries are committed; run
# this after changing them. docs/RUST.md explains how Rust's std runs on
# Rustux.
#
# Needs: a Rust toolchain with the rust-src component (std is rebuilt for
# x86_64-unknown-linux-musl, so the musl target itself need not be
# installed), gcc and ld, and the C library (built by build.sh).
#
# ARCH=aarch64 (docs/PORTING.md, step A5d): the same for
# aarch64-unknown-linux-musl, linked by ld.lld against the aarch64 C
# library (ARCH=aarch64 build.sh), into build/aarch64/bin/ (not committed;
# apps and server programs: build/aarch64/apps/bin, server/bin). C code
# in crates is compiled by clang.
#
# ARCH=riscv64 (docs/PORTING.md, step R6): the same for
# riscv64gc-unknown-linux-musl into build/riscv64/ (the C library from
# ARCH=riscv64 build.sh; the cross libgcc libgcc-13-dev-riscv64-cross).
set -euo pipefail
cd "$(dirname "$0")"
U=$PWD
ARCH=${ARCH:-x86_64}
export ARCH
case $ARCH in
x86_64)
    TARGET=x86_64-unknown-linux-musl
    OUTDIR=.
    LIBC_DIR=build
    CCX=${CC:-gcc}
    ARX=${AR:-ar}
    CINC="-isystem $(${CC:-gcc} -print-file-name=include) -I$U/libc/include"
    EXTRA_RUSTFLAGS=""
    STRIP=strip
    ;;
aarch64)
    TARGET=aarch64-unknown-linux-musl
    OUTDIR=build/aarch64
    LIBC_DIR=build/aarch64
    CCX="clang --target=aarch64-linux-gnu"
    ARX=llvm-ar
    CINC="-I$U/libc/include -isystem $(clang -print-resource-dir)/include -mno-outline-atomics"
    # atomics inline: the out-of-line ones ask Linux's getauxval (build.sh)
    EXTRA_RUSTFLAGS="-C target-feature=-outline-atomics"
    STRIP=llvm-strip
    ;;
riscv64)
    # (RV64GC, lp64d: the C library's ISA and ABI)
    TARGET=riscv64gc-unknown-linux-musl
    OUTDIR=build/riscv64
    LIBC_DIR=build/riscv64
    CCX="clang --target=riscv64-linux-gnu -march=rv64gc -mabi=lp64d"
    ARX=llvm-ar
    CINC="-I$U/libc/include -isystem $(clang -print-resource-dir)/include"
    EXTRA_RUSTFLAGS=""
    STRIP=llvm-strip
    ;;
*)
    echo "build-rust.sh: ARCH is x86_64, aarch64 or riscv64" >&2
    exit 1
    ;;
esac
[ -f $LIBC_DIR/libc.a ] || ./build.sh

# -Zbuild-std is unstable; RUSTC_BOOTSTRAP lets a stable toolchain use it
export RUSTC_BOOTSTRAP=1
export RUSTFLAGS="-C panic=abort -C relocation-model=static -C target-feature=+crt-static
                  -C linker=$U/rust/rxld.sh -C linker-flavor=ld -C link-self-contained=no
                  --cfg rustix_use_libc $EXTRA_RUSTFLAGS"
# C code inside crates (oniguruma, under find) is compiled against the
# Rustux C library's headers, not the build machine's
T_=${TARGET//-/_}
export CC_$T_="$CCX" AR_$T_="$ARX"
export CFLAGS_$T_="-ffreestanding -nostdinc $CINC -fno-stack-protector -fno-pie -fno-builtin -O2"
dirs=(rust/*/)
[ $# -gt 0 ] && dirs=("${@/#/rust/}")
for dir in "${dirs[@]}"; do
    dir=${dir%/}/
    [ -f "$dir/Cargo.toml" ] || { [ $# -gt 0 ] && { echo "no package: $dir" >&2; exit 1; }; continue; }
    name=$(basename "$dir")
    # (each package in a shell of its own: what its rustux-build sets, the
    # C++ compilers for SpiderMonkey and Servo among it, stays with it; set
    # -e does not reach into it, hence the exits)
    (
    CARGO_ARGS=()
    RUSTUX_SKIP=
    [ -f "$dir/rustux-build" ] && . "$dir/rustux-build"
    # (rustux-build may say to skip it: the browser without NetSurf's library)
    [ -n "$RUSTUX_SKIP" ] && { echo "skipped: $name ($RUSTUX_SKIP)"; exit 0; }
    # cargo doesn't see changes to the C library: always link again
    rm -f "build/rust/$TARGET/release/$name" "build/rust/$TARGET/release/deps/${name//-/_}"-*
    for f in "$dir/rustux-bins" "$dir/rustux-apps"; do
        [ -f "$f" ] || continue
        for b in $(cat "$f"); do rm -f "build/rust/$TARGET/release/$b" "build/rust/$TARGET/release/deps/${b//-/_}"-*; done
    done
    # (BUILD_STD: rustux-build may unwind panics: Servo, whose threads
    # catch their own panics, 2026-12-07)
    (cd "$dir" && cargo build --release --target $TARGET -Zbuild-std=${BUILD_STD:-std,panic_abort} \
        --target-dir "$U/build/rust" "${CARGO_ARGS[@]}") || exit 1
    # The package's programs: its own name, or those listed in rustux-bins
    # (a library package with its demos, e.g. rustica-ui). Apps
    # (rustux-apps: FoxDen step FD3) go to apps/bin, outside the system
    # image: scripts/build-apps.sh makes app packages of them
    bins=$name out=$OUTDIR/bin
    [ -f "$dir/rustux-bins" ] && bins=$(cat "$dir/rustux-bins")
    [ -f "$dir/rustux-apps" ] && bins=$(cat "$dir/rustux-apps") out=$OUTDIR/apps/bin
    # (rustux-server: a program for a package of its own in /opt, kept out
    # of the boot image: scripts/make-server-packages.sh; 2026-12-07)
    [ -f "$dir/rustux-server" ] && out=$OUTDIR/server/bin
    mkdir -p "$out"
    for b in $bins; do
        [ -f "build/rust/$TARGET/release/$b" ] && $STRIP -o "$out/$b" "build/rust/$TARGET/release/$b"
        # (a program kept out of git, userspace/apps/prebuilt: its size and
        # SHA-256 written there, git keeps that line; 2026-12-08)
        if [ "$out" = ./apps/bin ] && [ -f "$out/$b" ] && grep -q "^$b " apps/prebuilt 2>/dev/null; then
            sed -i "s|^$b \([^ ]*\) .*|$b \1 $(stat -c %s "$out/$b") $(sha256sum "$out/$b" | cut -d' ' -f1)|" apps/prebuilt
            echo "build-rust: $out/$b: userspace/apps/prebuilt updated (commit it; raise the app's Version)"
        fi
        # (the programs are committed: GitHub takes no file over 100 MiB)
        # (one not kept, .gitignore's, may be larger: servotest, the browser;
        # outside a git checkout, as from a source tarball, nothing is
        # committed: no check, 2026-12-24)
        if [ -f "$out/$b" ] && [ "$(stat -c %s "$out/$b")" -gt 104857600 ] && git rev-parse --is-inside-work-tree >/dev/null 2>&1 && ! git check-ignore -q "$out/$b" 2>/dev/null; then
            echo "build-rust: $out/$b is over 100 MiB, which GitHub refuses" >&2
            exit 1
        fi
    done
    exit 0
    ) || exit 1
done
echo "built: $(cd rust && ls -d */Cargo.toml | cut -d/ -f1 | tr '\n' ' ')"

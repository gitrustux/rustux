#!/bin/bash
# Build the Rustux C library and the C programs into userspace/bin/.
# The kernel build (build.rs) embeds every file in userspace/bin/ in the
# ramdisk as /bin/<name>. The binaries are committed, so building the
# kernel does not need this script; run it after changing C code.
#
# Needs: gcc for x86-64 (any Linux distribution's gcc works), ar.
#
# ARCH=aarch64 (docs/PORTING.md, step A5c): the same library and programs
# for aarch64, with clang and lld (no cross gcc needed) and the cross
# libgcc (Debian/Ubuntu: libgcc-13-dev-arm64-cross), into build/aarch64/
# (bin/ there; not committed). Programs in X86-ONLY are left out.
#
# ARCH=riscv64 (docs/PORTING.md, step R5): the same for RV64GC (lp64d),
# with the cross libgcc libgcc-13-dev-riscv64-cross, into build/riscv64/.
set -euo pipefail
# The C locale (2026-12-24): a glob's order, and so the C library's
# archive and every program linked with it, followed the builder's locale
# (en_US.UTF-8 sorts libm's __cos.c beside cos.c, C before the letters);
# a build from the published sources in Docker, in the C locale, came out
# different. Now the same everywhere.
export LC_ALL=C
cd "$(dirname "$0")"

ARCH=${ARCH:-x86_64}
case $ARCH in
x86_64)
    CC=${CC:-gcc}
    AR=${AR:-ar}
    LD=$CC
    # (-no-pie: gcc links; clang, which links the others, has no use for it)
    LDFLAGS="-no-pie"
    OUT=build
    BIN=bin
    LIBGCC=$($CC -print-libgcc-file-name)
    INCS="-isystem $($CC -print-file-name=include) -isystem libc/include"
    ;;
aarch64)
    CC="${CC:-clang} --target=aarch64-linux-gnu"
    AR=${AR:-llvm-ar}
    LD=$CC
    LDFLAGS="-fuse-ld=lld"
    OUT=build/aarch64
    BIN=$OUT/bin
    # the library's headers before clang's (its limits.h would hide ours)
    INCS="-isystem libc/include -isystem $(clang -print-resource-dir)/include"
    # atomics inline (LL/SC, every ARMv8 CPU): libgcc's out-of-line ones
    # ask Linux's getauxval which CPU this is
    INCS="$INCS -mno-outline-atomics"
    LIBGCC=$(ls /usr/lib/gcc-cross/aarch64-linux-gnu/*/libgcc.a 2>/dev/null | sort -V | tail -1)
    [ -n "$LIBGCC" ] || { echo "build.sh: no aarch64 libgcc.a (libgcc-13-dev-arm64-cross)" >&2; exit 1; }
    ;;
riscv64)
    # (RV64GC, lp64d: the kernel's ISA; clang and lld as for aarch64)
    CC="${CC:-clang} --target=riscv64-linux-gnu -march=rv64gc -mabi=lp64d"
    AR=${AR:-llvm-ar}
    LD=$CC
    LDFLAGS="-fuse-ld=lld"
    OUT=build/riscv64
    BIN=$OUT/bin
    INCS="-isystem libc/include -isystem $(clang -print-resource-dir)/include"
    LIBGCC=$(ls /usr/lib/gcc-cross/riscv64-linux-gnu/*/libgcc.a 2>/dev/null | sort -V | tail -1)
    [ -n "$LIBGCC" ] || { echo "build.sh: no riscv64 libgcc.a (libgcc-13-dev-riscv64-cross)" >&2; exit 1; }
    ;;
*)
    echo "build.sh: ARCH is x86_64, aarch64 or riscv64" >&2
    exit 1
    ;;
esac
CFLAGS="-std=gnu11 -O2 -Wall -Wextra -ffreestanding -fno-stack-protector -fno-pie -fno-pic
        -fno-asynchronous-unwind-tables -nostdinc $INCS"

mkdir -p "$OUT/libc" "$BIN"

# The library
objs=()
# (libc/src/arch/: this architecture's part; docs/PORTING.md)
for src in libc/src/*.c libc/src/arch/$ARCH.c; do
    obj="$OUT/libc/$(basename "${src%.c}").o"
    [[ $src == */arch/* ]] && obj="$OUT/libc/arch-$(basename "${src%.c}").o"
    $CC $CFLAGS -c "$src" -o "$obj"
    [[ $src == */crt0.c ]] || objs+=("$obj")
done
# The rest of C99's maths (2026-12-03): musl 1.2.5's, unchanged
# (libc/src/libm, its COPYRIGHT), with its own internal header
mkdir -p "$OUT/libc/libm"
for src in libc/src/libm/*.c; do
    obj="$OUT/libc/libm/$(basename "${src%.c}").o"
    # shellcheck disable=SC2086
    $CC $CFLAGS -w -Ilibc/src/libm -c "$src" -o "$obj"
    objs+=("$obj")
done
# Wide characters, multibyte text (UTF-8), fnmatch and glob
# (2026-12-03): musl 1.2.5's (libc/src/wide, its COPYRIGHT), with small
# headers standing in for its internal ones
mkdir -p "$OUT/libc/wide"
for src in libc/src/wide/*.c; do
    obj="$OUT/libc/wide/$(basename "${src%.c}").o"
    # shellcheck disable=SC2086
    $CC $CFLAGS -w -Ilibc/src/wide -c "$src" -o "$obj"
    objs+=("$obj")
done
rm -f "$OUT/libc.a"
$AR rcs "$OUT/libc.a" "${objs[@]}"
# LIBC_ONLY=1: the library alone (scripts/build-outside-app.sh, for an
# outside developer's app: FoxDen step FD7a)
[ "${LIBC_ONLY:-}" = 1 ] && exit 0

# The programs: one per .c file in c-progs/ (on other architectures, not
# the ones X86-ONLY names)
x86_only=" $(sed 's/#.*//' X86-ONLY | awk 'NF {print $1}' | tr '\n' ' ') "
for src in c-progs/*.c; do
    name=$(basename "${src%.c}")
    [ "$ARCH" != x86_64 ] && [[ $x86_only == *" $name "* ]] && continue
    $CC $CFLAGS -Ic-progs -c "$src" -o "$OUT/$name.o"
    # shellcheck disable=SC2086
    $LD $LDFLAGS -static -nostdlib -Wl,--build-id=none -Wl,-z,noseparate-code -T libc/rustux.ld \
        "$OUT/libc/crt0.o" "$OUT/$name.o" "$OUT/libc.a" "$LIBGCC" -o "$BIN/$name"
done
echo "built ($ARCH): $(ls "$BIN" | tr '\n' ' ')"

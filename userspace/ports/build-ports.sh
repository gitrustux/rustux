#!/bin/bash
# Build the ported C libraries (userspace/ports/NAME/) into a sysroot:
# build/sysroot/include and build/sysroot/lib/libNAME.a, for programs that
# need more than the C library (the NetSurf browser, phase W).
#
# Each port is NAME/src/ (the upstream sources we use, unchanged unless its
# README says otherwise) and NAME/recipe.sh, sourced here: it calls
# compile (sources to objects with the port's flags), archive and headers.
# Ports are built in the order of PORTS; one name as the argument builds
# that one alone (its dependencies must be built already); --programs
# links the ports' programs alone (scripts/build-from-sources.sh, after
# building each port by name, so that one that fails stops nothing else).
#
# Needs what userspace/build.sh needs (gcc for x86-64, ar), and the C
# library built by it (build/libc.a).
set -euo pipefail
# The C locale (2026-12-24): a glob's order, and so the C library's
# archive and every program linked with it, followed the builder's locale
# (en_US.UTF-8 sorts libm's __cos.c beside cos.c, C before the letters);
# a build from the published sources in Docker, in the C locale, came out
# different. Now the same everywhere.
export LC_ALL=C
cd "$(dirname "$0")"
U=$(cd .. && pwd)
CC=${CC:-gcc}
AR=${AR:-ar}
GCCINC=$($CC -print-file-name=include)
SYSROOT=$U/build/sysroot
JOBS=${JOBS:-$(nproc)}
mkdir -p "$SYSROOT/include" "$SYSROOT/lib"

# What every port is compiled with: the Rustux C library's headers, no
# hosted headers of the build machine, static code
BASE_CFLAGS="-O2 -g0 -ffreestanding -fbuiltin -fno-stack-protector -fno-pie -fno-pic -fno-asynchronous-unwind-tables"
BASE_CFLAGS+=" -nostdinc -isystem $GCCINC -isystem $U/libc/include -isystem $SYSROOT/include -D__rustux__ -w"

# (netsurf after libcxx, mozjs and servo, 2026-12-24: its recipe builds
# the browser, which needs all three; found building from the published
# sources alone, where none was there from an earlier build)
PORTS=(zlib nghttp2 brotli zstd mbedtls curl libpng libjpeg-turbo freetype
       libwapcaplet libparserutils libhubbub libcss libdom libnsutils libnsbmp libnsgif libnspsl libutf8proc libnsfb
       sqlite pcre2 nginx php termcap libcxx mozjs servo netsurf mariadb tcc)

# compile OUTDIR FLAGS SOURCES...: one object per source (the source's path
# with / as _), JOBS at a time; only sources newer than their object
compile() {
    local out=$1 flags=$2 src o bad=0; shift 2
    mkdir -p "$out"
    for src in "$@"; do
        o="$out/$(echo "$src" | tr / _ | sed 's/\.c$/.o/')"
        [ -f "$o" ] && [ ! "$src" -nt "$o" ] && continue
        # shellcheck disable=SC2086
        { $CC $BASE_CFLAGS $flags -c "$src" -o "$o" || { echo "port: failed: $src" >&2; exit 1; }; } &
        while [ "$(jobs -rp | wc -l)" -ge "$JOBS" ]; do wait -n || bad=1; done
    done
    while [ "$(jobs -rp | wc -l)" -gt 0 ]; do wait -n || bad=1; done
    wait || bad=1
    [ $bad = 0 ] || { echo "port: compiling failed" >&2; return 1; }
}

# archive LIBNAME OBJDIR: libLIBNAME.a in the sysroot
archive() {
    rm -f "$SYSROOT/lib/lib$1.a"
    $AR rcs "$SYSROOT/lib/lib$1.a" "$2"/*.o
}

# headers DEST-SUBDIR FILES...: copied to the sysroot's include/DEST
headers() {
    local d="$SYSROOT/include/$1"; shift
    mkdir -p "$d"
    cp -r "$@" "$d/"
}

# program NAME OBJDIR [LIBS...]: the objects in OBJDIR (and -lLIB for each
# of LIBS, from the sysroot) linked as userspace/build.sh links the C
# programs, without symbols, into server/bin/NAME (2026-12-03: programs of
# several files, such as nginx and the sqlite3 shell; not into
# userspace/bin, which is the boot image: these are committed and go into
# packages, scripts/make-server-packages.sh, docs/SERVER.md)
program() {
    local name=$1 dir=$2; shift 2
    mkdir -p "$U/server/bin"
    # shellcheck disable=SC2046
    $CC -static -nostdlib -no-pie -Wl,--build-id=none -Wl,-z,noseparate-code -T "$U/libc/rustux.ld" \
        "$U/build/libc/crt0.o" "$dir"/*.o -L"$SYSROOT/lib" $(for l in "$@"; do echo "-l$l"; done) \
        "$U/build/libc.a" "$($CC -print-libgcc-file-name)" -o "$U/server/bin/$name"
    strip "$U/server/bin/$name"
    echo "built: server/bin/$name"
}

build_port() {
    local name=$1
    echo "== port $name"
    (
        cd "$name"
        OBJ=$U/build/ports/$name
        # Its configuration (recipe.sh, a config header beside it) newer than
        # its last build: every object again (compile only looks at sources)
        if [ -f "$OBJ/.built" ] && [ -n "$(find . -maxdepth 1 -type f -newer "$OBJ/.built")" ]; then
            find "$OBJ" -maxdepth 1 -name '*.o' -delete
        fi
        # shellcheck source=/dev/null
        . ./recipe.sh
        mkdir -p "$OBJ" && touch "$OBJ/.built"
    )
}

if [ "${1:-}" = --programs ]; then
    :
elif [ $# -gt 0 ]; then
    for p in "$@"; do build_port "$p"; done
else
    for p in "${PORTS[@]}"; do [ -d "$p" ] && build_port "$p"; done
fi
echo "ports: $(ls "$SYSROOT/lib" | tr '\n' ' ')"

# The programs that use them: progs/NAME.c, its libraries named on a
# "// link: A B ..." line (-lA -lB ...), linked as userspace/build.sh links
# the C programs, into userspace/bin/
[ $# -gt 0 ] && [ "$1" != --programs ] && exit 0
mkdir -p "$U/build/ports/progs"
LIBGCC=$($CC -print-libgcc-file-name)
for src in progs/*.c; do
    [ -f "$src" ] || continue
    name=$(basename "${src%.c}")
    libs=$(sed -n 's|^// link: ||p' "$src" | head -1)
    # shellcheck disable=SC2086
    $CC $BASE_CFLAGS -Wall -c "$src" -o "$U/build/ports/progs/$name.o"
    # shellcheck disable=SC2046,SC2086
    $CC -static -nostdlib -no-pie -Wl,--build-id=none -Wl,-z,noseparate-code -T "$U/libc/rustux.ld" \
        "$U/build/libc/crt0.o" "$U/build/ports/progs/$name.o" -L"$SYSROOT/lib" $(for l in $libs; do echo "-l$l"; done) \
        "$U/build/libc.a" "$LIBGCC" -o "$U/bin/$name"
    echo "built: $name"
done

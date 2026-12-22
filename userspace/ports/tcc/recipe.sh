# TinyCC (https://repo.or.cz/tinycc.git, branch mob at
# 3d75aa81765c1231b00a54249e3febb3619f0fb0, 2026-12-18, "0.9.28rc";
# LGPL 2.1, src/COPYING): a C compiler, assembler and linker in one small
# program, for Rustica itself (0.2.62, P3: the package tcc, docs/TCC.md).
# src/ is upstream trimmed to the x86-64 target (no tests, Windows, other
# processors or documents); our changes are rustux.patch (CONFIG_RUSTUX),
# applied to a copy in the build folder:
#   - programs are static by default (Rustux has no shared libraries);
#   - __ehdr_start defined, as GNU ld does: the C library finds the
#     thread-local storage template through it;
#   - tcc -run puts the code in memory from mmap (malloc's cannot be made
#     executable on Rustux) and calls tcc's own C library, whose every
#     global is in a table (rx-syms.c, made below from libc.a), instead of
#     linking a second copy of it into the program (its own heap, its own
#     threads' state).
# stdint.h is ours: the C library takes it from the compiler (gcc's,
# clang's), and TinyCC has none.
#
# Built here: build/tcc-host/tcc for this computer (to compile
# libtcc1.a, TinyCC's own run-time helpers, for Rustux) and tcc for
# Rustux, into server/bin/tcc; its files go to server/tcc/opt/lib/tcc
# (the package's, committed: include/, libc/include/, lib/ with
# crt1.o (our crt0.o), empty crti.o and crtn.o, libc.a, empty libm.a,
# libpthread.a, libdl.a and librt.a (all in libc.a), libtcc1.a,
# runmain.o for tcc -run).
P=$U/server/tcc/opt/lib/tcc
B=$U/build/tcc-src
rm -rf "$B" && cp -r src "$B"
(cd "$B" && patch -p1 -s < "$U/ports/tcc/rustux.patch") || { echo "tcc: rustux.patch does not apply"; exit 1; }
cat > "$B/config.h" <<'EOF'
/* config.h for Rustux (userspace/ports/tcc/recipe.sh) */
#define TCC_VERSION "0.9.28rc"
#define TCC_TARGET_X86_64 1
#define CONFIG_TRIPLET "x86_64-rustux"
#ifdef CONFIG_RUSTUX
# define CONFIG_TCCDIR "/opt/lib/tcc"
# define CONFIG_TCC_SYSINCLUDEPATHS "{B}/include:{B}/libc/include"
# define CONFIG_TCC_LIBPATHS "{B}/lib"
# define CONFIG_TCC_CRTPREFIX "{B}/lib"
# define CONFIG_TCC_STATIC 1
# define CONFIG_TCC_BACKTRACE 0
# define CONFIG_TCC_BCHECK 0
#endif
/* tccdefs.h read from {B}/include at each start, not built in */
#define CONFIG_TCC_PREDEFS 0
EOF

# The compiler for this computer (its paths do not matter: always given)
H=$U/build/tcc-host
mkdir -p "$H"
gcc -O2 -w -DONE_SOURCE=1 -I"$B" "$B/tcc.c" -o "$H/tcc" -lm -ldl -lpthread

# libtcc1.a for Rustux, with that compiler and the C library's headers
L=$OBJ/libtcc1
rm -rf "$L" && mkdir -p "$L"
TI="-nostdinc -I$U/ports/tcc -I$B/include -I$U/libc/include -D__rustux__"
for f in libtcc1.c stdatomic.c builtin.c va_list.c dsohandle.c alloca.S alloca-bt.S atomic.S; do
    # shellcheck disable=SC2086
    "$H/tcc" $TI -c "$B/lib/$f" -o "$L/${f%.*}.o" || { echo "tcc: libtcc1: $f failed"; exit 1; }
done

# The table of the C library's globals for tcc -run (not its thread-local
# ones: none are global)
nm -g --defined-only "$U/build/libc.a" | awk 'NF==3 && $2 ~ /[TDBRVW]/ {print $3}' | sort -u > "$OBJ/libc.syms"
{
    echo "/* made by userspace/ports/tcc/recipe.sh from libc.a */"
    echo "typedef struct { const char *str; void *ptr; } TCCSyms;"
    sed 's/.*/extern char &[];/' "$OBJ/libc.syms"
    echo "TCCSyms rx_syms[] = {"
    sed 's/.*/    { "&", \&& },/' "$OBJ/libc.syms"
    echo "    { 0, 0 },"
    echo "};"
} > "$OBJ/rx-syms.c"

# tcc for Rustux: all of it in one file (ONE_SOURCE), as upstream's
# Makefile does
compile "$OBJ/tcc" "-DONE_SOURCE=1 -DCONFIG_RUSTUX -I$B" "$B/tcc.c"
compile "$OBJ/tcc" "-fno-builtin" "$OBJ/rx-syms.c"
program tcc "$OBJ/tcc"

# The package's files
rm -rf "$P" && mkdir -p "$P/include" "$P/libc" "$P/lib"
cp "$B"/include/*.h stdint.h "$P/include/"
cp -r "$U/libc/include" "$P/libc/include"
cp "$U/build/libc/crt0.o" "$P/lib/crt1.o"
: > "$OBJ/empty.c"
gcc -c "$OBJ/empty.c" -o "$P/lib/crti.o"
cp "$P/lib/crti.o" "$P/lib/crtn.o"
cp "$U/build/libc.a" "$P/lib/libc.a"
for l in m pthread dl rt; do rm -f "$P/lib/lib$l.a"; $AR rcs "$P/lib/lib$l.a"; done
$AR rcs "$P/lib/libtcc1.a" "$L"/*.o
# tcc -run's start (constructors, main, exit)
# shellcheck disable=SC2086
"$H/tcc" $TI -c "$B/lib/runmain.c" -o "$P/lib/runmain.o"
cp src/COPYING "$P/COPYING"
echo "built: server/tcc/opt/lib/tcc"

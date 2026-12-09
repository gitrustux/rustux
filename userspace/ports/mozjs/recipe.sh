# SpiderMonkey for Servo (2026-12-07, W4d; docs/BROWSER.md): the mozjs_sys
# crate (servo/mozjs 153.6.0-1, the version servo 0.8 asks for; SpiderMonkey 153, MPL-2.0) fetched from crates.io and
# checked by its SHA-256, unpacked into build/mozjs_sys with rustux.patch
# applied (SpiderMonkey's configure refuses a static C++ library, taking it
# for libstdc++; Rustux links LLVM's libc++ statically on purpose). Not
# kept in the repository: 175 MB of source.
#
# The Rust programs on it (rust/jstest; later the browser) point
# [patch.crates-io] mozjs_sys at build/mozjs_sys and build it through
# cargo, with Rustux's compilers (their rustux-build): SpiderMonkey 153
# needs clang 19 or newer on the build machine (apt install clang-19), and
# it is configured without ICU (no Intl). The JIT is the programs' choice
# (mozjs's `jit` feature, Servo's `js_jit`: on since W6). Built for size,
# -Os instead of SpiderMonkey's -O3 (W6, 2026-12-08: with the JIT the
# browser passed GitHub's 100 MB a file; the JIT makes up the speed).
V=153.6.0-1
STAMP=$V-os
SHA=199dc451e15dc64f4c879abccb1c9956504dfebdc9f2ab0ecded313d481c949a
D="$U/build/mozjs_sys"
if [ -f "$D/.rustux-$STAMP" ] && [ ! ./rustux.patch -nt "$D/.rustux-$STAMP" ]; then
    echo "built: build/mozjs_sys ($V, already there)"
    exit 0
fi
command -v clang-19 >/dev/null || { echo "mozjs: clang 19 is needed (apt install clang-19 lld-19)" >&2; exit 1; }
mkdir -p "$U/build/downloads"
C="$U/build/downloads/mozjs_sys-$V.crate"
# cargo's own copy if it has one, else crates.io's
[ -f "$C" ] || cp ~/.cargo/registry/cache/*/"mozjs_sys-$V.crate" "$C" 2>/dev/null ||
    curl -sSfL "https://static.crates.io/crates/mozjs_sys/mozjs_sys-$V.crate" -o "$C"
echo "$SHA  $C" | sha256sum -c --quiet || { echo "mozjs: the crate's SHA-256 differs" >&2; rm -f "$C"; exit 1; }
rm -rf "$D" "$D.new"
mkdir -p "$D.new"
tar xzf "$C" -C "$D.new" --strip-components=1
(cd "$D.new/mozjs" && patch -p1 -s < "$OLDPWD/rustux.patch")
# (for size: see above)
grep -q '^CONFIGURE_FLAGS := \\$' "$D.new/makefile.cargo" || { echo "mozjs: makefile.cargo changed" >&2; exit 1; }
sed -i 's/^CONFIGURE_FLAGS := \\$/CONFIGURE_FLAGS := --enable-optimize=-Os \\/' "$D.new/makefile.cargo"
mv "$D.new" "$D"
touch "$D/.rustux-$STAMP"
echo "built: build/mozjs_sys ($V, patched)"

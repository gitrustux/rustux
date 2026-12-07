# SpiderMonkey for Servo (2026-12-07, W4d; docs/BROWSER.md): the mozjs_sys
# crate (servo/mozjs, SpiderMonkey 153, MPL-2.0) fetched from crates.io and
# checked by its SHA-256, unpacked into build/mozjs_sys with rustux.patch
# applied (SpiderMonkey's configure refuses a static C++ library, taking it
# for libstdc++; Rustux links LLVM's libc++ statically on purpose). Not
# kept in the repository: 175 MB of source.
#
# The Rust programs on it (rust/jstest; later the browser) point
# [patch.crates-io] mozjs_sys at build/mozjs_sys and build it through
# cargo, with Rustux's compilers (their rustux-build): SpiderMonkey 153
# needs clang 19 or newer on the build machine (apt install clang-19), and
# it is configured without its JIT (the portable baseline interpreter) and
# without ICU (no Intl).
V=153.8.0-1
SHA=39d0cf4e4e359584059b8bfce071526f8cd36495f2270508fd7ba5891ecbb455
D="$U/build/mozjs_sys"
if [ -f "$D/.rustux-$V" ] && [ ! ./rustux.patch -nt "$D/.rustux-$V" ]; then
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
mv "$D.new" "$D"
touch "$D/.rustux-$V"
echo "built: build/mozjs_sys ($V, patched)"

# NetSurf (https://github.com/netsurf-browser/netsurf, 170d894 2026-11-18; GPL 2,
# src/COPYING): the browser's core and its framebuffer frontend, without
# the other frontends, its tests and documents. Built by its own Makefile
# (TARGET=rustica, our frontend: frontends/rustica, a library for the
# browser's Rust program, userspace/rust/browser; src/Makefile.config: JavaScript with Duktape, its
# bindings made by nsgenbind (../tools/nsgenbind, built here for the build
# machine: needs flex and bison), FreeType fonts from /usr/share/fonts/noto) with tools/rx-cc as the compiler and
# the ports' pkg-config files, in a copy of src/ under build/. Our changes
# are applied in src/ and listed in rustica.patch: download.c (downloads
# to ~/Downloads), the layout's text for key presses, the Rustica surface
# chosen first, a window that fits the desktop, no regex or mmap on
# Rustux, the root's and body's overflow scrolled by the window, the
# compositor's pointer shapes, JavaScript on by default. NetSurf is an app (org.rustica.browser,
# docs/BROWSER.md): output userspace/apps/bin/netsurf and its resources in
# userspace/apps/org.rustica.browser/share/netsurf.
B="$OBJ/tree"
# A fresh tree each time: NetSurf's Makefile does not rebuild what
# Makefile.config's paths are compiled into when only they change
rm -rf "$B"
mkdir -p "$B"
cp -a src/. "$B/"
../tools/make-pc.sh >/dev/null
../tools/nsgenbind/build.sh "$OBJ/nsgenbind" >/dev/null
nsmake() {
    PATH="$OBJ/nsgenbind:$PATH" PKG_CONFIG_LIBDIR="$SYSROOT/lib/pkgconfig" PKG_CONFIG_PATH= make -s -C "$B" -j"$JOBS" \
        CC="$(cd ../tools && pwd)/rx-cc" BUILD_CC=gcc HOST=rustux TARGET=rustica "$@"
}
# NetSurf's core and the Rustica frontend (frontends/rustica), linked once
# as nsrx (which shows nothing is missing), then as a library for the
# browser's Rust program (userspace/rust/browser): libnetsurf-rustica.a and
# the libraries it needs (netsurf-rustica.ldflags), in the sysroot
nsmake
objs=$(nsmake rustica-objects | sed -n "s/^RXNS-OBJECTS: //p")
rm -f "$SYSROOT/lib/libnetsurf-rustica.a"
(cd "$B" && ar rcs "$SYSROOT/lib/libnetsurf-rustica.a" $objs)
nsmake rustica-ldflags | sed -n "s/^RXNS-LDFLAGS: //p" > "$SYSROOT/lib/netsurf-rustica.ldflags"
mkdir -p "$SYSROOT/include/netsurf-rustica"
cp src/frontends/rustica/rxns.h "$SYSROOT/include/netsurf-rustica/"
# The browser: its program (userspace/apps/bin/netsurf) and NetSurf's
# resources
A="$U/apps"
"$U/build-rust.sh" browser
R="$A/org.rustica.browser/share/netsurf"
mkdir -p "$R"
for f in adblock.css default.css internal.css quirks.css favicon.png netsurf.png; do cp -L "$B/frontends/framebuffer/res/$f" "$R/"; done
cp -L "$B/frontends/framebuffer/res/en/Messages" "$B/frontends/framebuffer/res/en/welcome.html" \
    "$B/frontends/framebuffer/res/en/credits.html" "$B/frontends/framebuffer/res/en/licence.html" "$R/"

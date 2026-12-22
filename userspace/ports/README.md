# Ported C libraries (`userspace/ports/`)

Libraries from elsewhere that Rustica programs link against, built for
Rustux with its C library. Added 2026-11-26 for the web browser (phase W,
`docs/BROWSER.md`).

```
ports/build-ports.sh            # all of them, then the programs in progs/
ports/build-ports.sh NAME...    # those alone (their dependencies built already)
```

It needs what `userspace/build.sh` needs (gcc for x86-64, ar) and that
script run first (`build/libc.a`); NetSurf also needs perl and the build
machine's libpng (for its tools that run during the build). The output is
`userspace/build/sysroot/` (`include/`, `lib/libNAME.a`, `lib/pkgconfig/`)
and, for programs, `userspace/bin/`, which the kernel embeds (NetSurf:
`userspace/apps/bin/`, an app's program; the server stack's programs,
`sqlite3`, `nginx`, `php`, `php-cgi`: `userspace/server/bin/`, which go into
packages, `docs/SERVER.md`).

Each port is a folder: `src/` holds the upstream sources it uses (trimmed:
no tests, documents or other platforms), and `recipe.sh` says where they
came from (repository, tag or commit, licence), what was changed, and how
it is compiled (`compile`, `archive`, `headers`). Sources are unchanged
unless the recipe says otherwise.

| Port | Version | Licence | Notes |
|---|---|---|---|
| zlib | 1.3.1 | zlib | |
| mbedtls | 3.6.2 | Apache 2.0 | `rustux_config.h`: entropy from `getrandom`, no sockets or key files |
| nghttp2 | 1.64.0 | MIT | `lib/` only, for curl's HTTP/2 |
| brotli | 1.1.0 | MIT | the decoder only (`libbrotlidec`) |
| zstd | 1.5.6 | BSD | the decompressor only, no assembly |
| curl | 8.11.1 | curl | `curl_config.h` by hand: HTTP, HTTP/2 (nghttp2), HTTPS (mbedTLS), gzip, Brotli and Zstandard, DNS on a thread; CA bundle `/etc/ssl/certs/ca-certificates.crt` |
| libpng | 1.6.44 | libpng | the prebuilt `pnglibconf.h` |
| libjpeg-turbo | 3.0.4 | IJG, BSD | no SIMD; its config headers by hand |
| freetype | 2.13.3 | FTL | TrueType, CFF, hinting, the anti-aliasing renderer |
| libwapcaplet, libparserutils, libhubbub, libcss, libdom, libnsutils, libnsbmp, libnsgif, libnspsl, libutf8proc | NetSurf's, November 2026 | MIT | source lists from their own builds; generated files included |
| libnsfb | NetSurf's | MIT | plus `rustica.c`, a surface that is a window of the compositor |
| netsurf | 3.12 (dev) | GPL 2 | its own Makefile with `tools/rx-cc` (a fresh tree each build), `TARGET=rustica` (our frontend, since 2026-12-04): `libnetsurf-rustica.a` and `netsurf-rustica.ldflags` in the sysroot, then the browser's Rust program (`userspace/rust/browser`, `build-rust.sh browser`); our changes in `netsurf/rustica.patch`; the program and its resources go to the app `org.rustica.browser` (`userspace/apps/`) |
| libcxx | LLVM 18.1.8 | Apache-2.0 with LLVM exceptions | libc++, libc++abi and libunwind by their own CMake with the host's clang, for the C library's musl interface; then `userspace/cxx/*.cpp` with `tools/rx-c++` into `userspace/bin` (`docs/CXX.md`) |
| sqlite | 3.54.1 | public domain | the amalgamation; `libsqlite3` and the `sqlite3` shell; locks by lock folder (`unix-dotfile`), no WAL (`docs/SERVER.md`) |
| pcre2 | 10.49 | BSD | the 8-bit library with Unicode, no JIT (`libpcre2-8`) |
| nginx | 1.30.8 | BSD-2-Clause | its configure's output for Rustux kept in `objs/` (below); a master and workers, poll, PCRE2; one change, marked `__rustux__` |
| php | 8.5.13 | PHP 3.01 | its own configure and Makefile with `tools/rx-cc` (a fresh tree each build); `php` and `php-cgi`; the extensions in its recipe |
| tcc | 0.9.28rc (mob, 2026-12-18) | LGPL 2.1 | TinyCC for Rustica itself: `rustux.patch` (static by default, `__ehdr_start`, `-run` with tcc's own C library), our `stdint.h`; `server/bin/tcc` and `server/tcc/opt/lib/tcc`, the package `tcc` (`docs/TCC.md`) |

Tools:

- `tools/rx-cc`: gcc for Rustux programs, for build systems of their own
  (compiles against the C library and the sysroot, links static Rustux
  executables).
- `tools/make-pc.sh`: pkg-config files for the ports.
- `tools/gperf-lite.py`: what the ports need of GNU gperf (a sorted table
  and binary search instead of a perfect hash), as gperf is not on the
  build machine.

`progs/NAME.c` are programs built against the ports, their libraries on a
`// link:` line: `curltest` (libcurl over mbedTLS, for the network test).

The C library gained, for these ports: `setjmp`/`longjmp` (each
architecture), the `scanf` family, `iconv` (musl's), `basename`/`dirname`,
`scandir`/`alphasort`, `strtof`/`strtold`, `sincos`, `setbuf`,
`fseeko`/`ftello`, `isascii`, `<endian.h>`, every `<inttypes.h>` format,
the `S_I*` mode bits, the `M_*` constants, `EILSEQ`, `_POSIX_VERSION`, and
`fd_set` through `<sys/time.h>`.

For the server stack (2026-12-03, `docs/SERVER.md`) it gained: wide
characters and multibyte text (musl's, `libc/src/wide`), `fnmatch` and
`glob`, the rest of C99's maths (musl's libm, `libc/src/libm`),
`<fenv.h>`, `<sys/resource.h>`, `<sys/file.h>`, `<sys/un.h>`,
`<sys/sysmacros.h>`, `<wchar.h>`, `<wctype.h>`, `system`/`popen`,
temporary files, `random`, `strcoll`/`strxfrm`, `strchrnul`, `siginfo_t`,
the BSD type names (`u_char`...), `CMSG_*`, `IN6_IS_ADDR_*`, BIND's DNS
header macros, `dn_skipname`, and IFUNC relocations applied at start.

**nginx's `objs/`.** nginx's configure cannot run for Rustux directly; its
output was made once with `--crossbuild=Rustux:0.2:x86_64`, the host's
gcc with `-ffreestanding -nostdinc` and the Rustux C library's and the
sysroot's headers (`-isystem`), `-no-pie -L` the sysroot's `lib` (for
the PCRE2 check), and the options in `objs/ngx_auto_config.h`'s comment;
then `ngx_auto_config.h` was checked against what the library really has
(`pwritev` and `strerrordesc_np` taken out) and `sources.txt` written from
its Makefile. To change modules, configure again so and copy
`ngx_auto_config.h`, `ngx_auto_headers.h` and `ngx_modules.c`.

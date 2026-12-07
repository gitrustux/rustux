# C++ on Rustux (W3)

Since 2026-12-03 Rustux programs can be written in C++: the C++ standard
library is **libc++** with **libc++abi** and **libunwind**, from LLVM
18.1.8, built for the Rustux C library (the `libcxx` port,
`userspace/ports/libcxx`). This is what every modern browser engine
(SpiderMonkey and Servo's parts in C++, Ladybird), MariaDB and LLVM itself
need (`CHECKLIST.md`, W3 then W4, SV3, T4).

## What works

C++20 (and what libc++ 18 has of C++23): the language with exceptions
and RTTI, and the library:

- containers, strings, algorithms, `<format>`, `<regex>`, `<random>`
  (`random_device` reads `/dev/urandom`, which fsd now serves);
- iostreams, file streams and string streams; `std::cout` and the others
  on the C library's stdio;
- `<thread>`, `<mutex>`, `<shared_mutex>`, `<condition_variable>`,
  `<future>`, `<atomic>` with C++20's `wait`/`notify` (the C library's
  futex), `thread_local` (with destructors);
- `<filesystem>` (directories, files, sizes, renames, `space`);
- `<chrono>` (`steady_clock` is `CLOCK_MONOTONIC`), `<locale>` (one
  locale, below);
- exceptions thrown through any number of frames, across threads with
  `exception_ptr`; a global object's constructor before `main` and its
  destructor at `exit`.

`cxxtest` (in the boot image; `cxx.sh` in `runtests`) checks all of it.

Not there: shared libraries (Rustux programs are static), the time zone
database of `<chrono>` (`std::chrono::tzdb`: built off), `<print>` to a
terminal's own encoding (it is UTF-8 anyway), locales other than C.

## Building a C++ program

`userspace/ports/tools/rx-c++` is clang++ for Rustux, as `rx-cc` is gcc
for C (`rx-clang` is clang for C the same way):

```sh
userspace/ports/tools/rx-c++ -std=c++20 -O2 hello.cpp -o hello
```

It compiles with libc++'s headers (the sysroot's `include/c++/v1`), the C
library's and the ports' (`--target=x86_64-unknown-linux-musl`: the C
library has musl's interface), and links a static Rustux program with
`libc++.a` (libc++abi inside), `libunwind.a`, the C library and the
compiler's runtime, the unwind tables reachable through `PT_GNU_EH_FRAME`
(`--eh-frame-hdr`; `libc/rustux.ld` places `.eh_frame_hdr` and
`.eh_frame`). Build systems take it as `CXX` (and `rx-clang` as `CC`), as
`rx-cc` is taken by NetSurf's Makefile and PHP's configure.

`userspace/ports/build-ports.sh libcxx` builds the three libraries into
the sysroot with their own CMake (clang 18 on the host: libc++ needs
clang of its own version or the one before, so a newer libc++ comes with
a newer host clang), then the programs in `userspace/cxx/` into
`userspace/bin/` (the boot image).

## What the C library gained for it

- Every header is usable from C++: `extern "C"`, and `restrict` spelled
  `__restrict` there (C++ has no `restrict`); parameters named `new` renamed.
- **Locale objects** (`newlocale`, `uselocale`, `freelocale`,
  `duplocale`, `LC_*_MASK`) and the `_l` functions (`isalpha_l`,
  `toupper_l`, `strcoll_l`, `strftime_l`, `strtod_l`, `iswalpha_l`,
  `towupper_l`, `wcscoll_l`...). Rustux has one locale, C with UTF-8 text;
  `"C"`, `"POSIX"`, `""` and any `*.UTF-8` name give it.
- Wide text: `wcstol` and the other number conversions, `swprintf`,
  `vswprintf`, `wcsftime`, `wcscoll`, `wcsxfrm`, and wide characters on
  streams (`fgetwc`, `fputwc`, `fgetws`, `fputws`, `ungetwc` for ASCII,
  `fwide`), done through UTF-8 by the narrow functions
  (`libc/src/wide/wnarrow.c`).
- Reader-writer locks (`pthread_rwlock_*`), `__cxa_atexit` and
  `__dso_handle` (destructors of global objects; `exit` also runs
  `.fini_array` now, and takes any number of functions), `div`/`ldiv`/
  `lldiv`, `asprintf`/`vasprintf`, `statvfs`, `pathconf`, `dladdr` (finds
  nothing), `S_ISBLK`/`S_ISSOCK`, `_POSIX_TIMERS`.
- Headers: `<features.h>`, `<elf.h>`, `<link.h>`, `<nl_types.h>` (no
  catalogues: `catgets` returns its default), `<sys/statvfs.h>`,
  `<linux/futex.h>` (the operations the C library's `syscall(SYS_futex)`
  emulates), `<bits/alltypes.h>` and `<bits/types/mbstate_t.h>` (where
  libc++ looks for `mbstate_t`).

**For SpiderMonkey** (2026-12-07, W4d): the long double functions of
`<math.h>` (`atan2l`, `fabsl`, `frexpl` and the rest; computed in double
precision, which libc++'s `<cmath>` and `<complex>` and SpiderMonkey need
to compile), `fma` and `fmaf`; `<sys/auxv.h>`, `<sys/prctl.h>`
(`PR_SET_NAME` names the thread), `<malloc.h>`, `<linux/random.h>`,
`madvise` and `posix_madvise` (accepted; memory not handed back yet),
`msync`, `mlock`; the stack protector (`-fstack-protector`, which
SpiderMonkey's build turns on): a random value per thread at `%fs:0x28`
and `__stack_chk_fail`; `abort` is weak, so a program may bring its own
(SpiderMonkey's mozalloc does). Rust programs that link C++ (`-lc++`, as
mozjs_sys asks) get libc++, libc++abi and libunwind from `rxld.sh`.


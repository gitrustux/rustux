# TinyCC on Rustica (0.2.62, P3)

The package `tcc` (FoxDen, or `sudo rpg install tcc`) is a C compiler that
runs on Rustica itself: TinyCC (`https://repo.or.cz/tinycc.git`, LGPL 2.1),
its compiler, assembler and linker in one program, with the system's C
library and its headers. It compiles quickly and does not optimize much:
for small programs, scripts in C and learning, not for building the system.

```
tcc hello.c -o hello && ./hello
tcc -Wall prog.c util.c -o prog -lm        # -lm, -lpthread, -ldl, -lrt: accepted (all in libc.a)
tcc -c a.c && tcc -c b.c && tcc a.o b.o -o ab
tcc -run prog.c ARGS                        # compiled and run at once
```

## What is where

| Path | What |
|------|------|
| `/opt/bin/tcc` | the compiler (x86-64; about 750 KB) |
| `/opt/lib/tcc/include` | TinyCC's own headers (`stddef.h`, `stdarg.h`, `float.h`, ...) and our `stdint.h` |
| `/opt/lib/tcc/libc/include` | the C library's headers (as `userspace/libc/include`) |
| `/opt/lib/tcc/lib` | `crt1.o` (the C library's start), `libc.a`, `libtcc1.a` (TinyCC's helpers), `runmain.o` (`-run`'s start); empty `crti.o`, `crtn.o`, `libm.a`, `libpthread.a`, `libdl.a`, `librt.a` |

Programs come out as every Rustica program is: static ELF executables.
TinyCC lays them out as GNU ld does on Linux (from 0x400000, the ELF
header in the first segment), which the system's loader takes as it is;
the C library finds its thread-local storage template through
`__ehdr_start`, which the port defines.

## How it is built

`userspace/ports/tcc` (`recipe.sh` says what and why): upstream's source
trimmed to the x86-64 target, `rustux.patch` (`CONFIG_RUSTUX`), our
`stdint.h`. `build-ports.sh tcc` builds TinyCC for the build machine first
(to compile `libtcc1.a` and `runmain.o` for Rustux), then tcc for Rustux
into `userspace/server/bin/tcc` and its files into
`userspace/server/tcc/opt/lib/tcc` (both committed);
`scripts/make-server-packages.sh` makes the package. The C library inside
is the one of that build: rebuild the port when the C library changes.

The patch:

- **static by default**: there are no shared libraries;
- **`__ehdr_start`** defined (as GNU ld does);
- **`tcc -run`** puts the code in memory from `mmap` (only that can be
  made executable on Rustux: the C library's `malloc` memory cannot) and
  links it against tcc's own C library, through a table of all of its
  globals (`rx-syms.c`, made from `libc.a` by the recipe), instead of a
  second copy of the C library inside tcc's process (its own heap and
  threads' state). So `-run` programs share tcc's `stdout`, `malloc` and
  threads.

## Limits

- `tcc -run` programs cannot have thread-local variables (`__thread`,
  `_Thread_local`): TinyCC refuses them there ("thread-local storage not
  supported with -run"). Compiled programs can.
- No optimizer; no C++; C11 atomics through `libtcc1.a`'s helpers;
  no debugger on Rustica yet.
- x86-64 only for now (the server packages are x86-64; TinyCC also has
  aarch64 and riscv64 code generators, for later).
- `tcc -m32` and other targets need other tcc programs: not in the package.

## Test

`scripts/run-tcc-test.sh` (`TESTS.md`): the package installed in QEMU;
hello; a program with a constructor, the heap, qsort, floating point and
the maths functions, files, errno, four threads with a mutex and
thread-local variables, arguments, the environment and its exit status;
two objects linked; the same program with `tcc -run`; a compile error
reported with its file and line.

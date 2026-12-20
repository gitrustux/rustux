// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// Program entry point. The kernel starts the first thread at _start with
// the bootstrap channel in the first argument register (RDI, x0, a0) and the
// stack as the architecture's ABI wants it at a function's entry.

#include <rustux/syscalls.h>

void __libc_start(rx_handle_t bootstrap) __attribute__((noreturn));

#if defined(__riscv)
// riscv64: gp first, for code a linker relaxed to gp-relative addressing
// (GNU ld does; lld only with --relax-gp): __global_pointer$ if the
// program has one (weak: 0 otherwise); the kernel starts it with 0
__asm__(".text\n"
        ".globl _start\n"
        "_start:\n"
        ".weak __global_pointer$\n"
        ".option push\n"
        ".option norelax\n"
        "    lla gp, __global_pointer$\n"
        ".option pop\n"
        "    tail __libc_start\n");
#else
void _start(rx_handle_t bootstrap) {
    __libc_start(bootstrap);
}
#endif

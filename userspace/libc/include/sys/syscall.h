// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// Linux system call numbers that the C library's syscall() emulates for
// programs built for Linux's ABI (Rust's std): futex, getrandom, gettid.
// Others fail with ENOSYS.

#ifndef _SYS_SYSCALL_H
#define _SYS_SYSCALL_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

// (Linux's numbers for the architecture: aarch64 and riscv64 share the
// generic table)
#if defined(__x86_64__)
#define SYS_gettid 186
#define SYS_futex 202
#define SYS_getrandom 318
#else
#define SYS_gettid 178
#define SYS_futex 98
#define SYS_getrandom 278
#endif
// (the same under the kernel headers' names, 2026-12-07: SpiderMonkey)
#define __NR_gettid SYS_gettid
#define __NR_futex SYS_futex
#define __NR_getrandom SYS_getrandom

long syscall(long number, ...);

#ifdef __cplusplus
}
#endif

#endif

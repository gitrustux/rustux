// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// What a signal handler with SA_SIGINFO gets as its third argument
// (2026-12-08, W6): Linux's x86-64 layout, as musl and glibc spell it.
// The registers at a fault (SIGSEGV, SIGILL, SIGFPE, SIGBUS, SIGTRAP);
// what the handler changes in them is where the program goes on.
// getcontext/setcontext are not provided.
#ifndef _SYS_UCONTEXT_H
#define _SYS_UCONTEXT_H
#include <signal.h>

#ifdef __cplusplus
extern "C" {
#endif

#if defined(__x86_64__)
#define NGREG 23
typedef long long greg_t, gregset_t[NGREG];
#define REG_R8 0
#define REG_R9 1
#define REG_R10 2
#define REG_R11 3
#define REG_R12 4
#define REG_R13 5
#define REG_R14 6
#define REG_R15 7
#define REG_RDI 8
#define REG_RSI 9
#define REG_RBP 10
#define REG_RBX 11
#define REG_RDX 12
#define REG_RAX 13
#define REG_RCX 14
#define REG_RSP 15
#define REG_RIP 16
#define REG_EFL 17
#define REG_CSGSFS 18
#define REG_ERR 19
#define REG_TRAPNO 20
#define REG_OLDMASK 21
#define REG_CR2 22

struct _fpstate {
    unsigned short cwd, swd, ftw, fop;
    unsigned long long rip, rdp;
    unsigned mxcsr, mxcr_mask;
    struct { unsigned short significand[4], exponent, padding[3]; } _st[8];
    struct { unsigned element[4]; } _xmm[16];
    unsigned padding[24];
};
typedef struct _fpstate *fpregset_t;

typedef struct {
    gregset_t gregs;
    fpregset_t fpregs;
    unsigned long long __reserved1[8];
} mcontext_t;
typedef struct ucontext_t {
    unsigned long uc_flags;
    struct ucontext_t *uc_link;
    stack_t uc_stack;
    mcontext_t uc_mcontext;
    sigset_t uc_sigmask;
    unsigned long __fpregs_mem[64];
} ucontext_t;
#elif defined(__aarch64__)
// Linux's (and musl's) layout: the general registers in mcontext_t, the
// FP/SIMD ones in a record in its reserved space (FPSIMD_MAGIC)
typedef unsigned long greg_t, gregset_t[34];
typedef struct { __uint128_t vregs[32]; unsigned int fpsr, fpcr; } fpregset_t;
typedef struct sigcontext {
    unsigned long fault_address;
    unsigned long regs[31];
    unsigned long sp, pc, pstate;
    unsigned char __reserved[4096] __attribute__((aligned(16)));
} mcontext_t;
#define FPSIMD_MAGIC 0x46508001
struct _aarch64_ctx { unsigned int magic, size; };
struct fpsimd_context {
    struct _aarch64_ctx head;
    unsigned int fpsr, fpcr;
    __uint128_t vregs[32];
};
typedef struct ucontext_t {
    unsigned long uc_flags;
    struct ucontext_t *uc_link;
    stack_t uc_stack;
    sigset_t uc_sigmask;
    mcontext_t uc_mcontext;
} ucontext_t;
#else
typedef struct { unsigned long __regs[64]; } mcontext_t;
typedef struct ucontext_t {
    unsigned long uc_flags;
    struct ucontext_t *uc_link;
    stack_t uc_stack;
    mcontext_t uc_mcontext;
    sigset_t uc_sigmask;
} ucontext_t;
#endif

#ifdef __cplusplus
}
#endif
#endif

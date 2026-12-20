// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// RISC-V 64's part of the library (docs/PORTING.md, step R5): where a
// thread starts (the control block in a0; gp set as _start sets it: the
// kernel starts every thread with 0), setjmp and longjmp, <fenv.h>,
// faults as signals.
#if defined(__riscv) && __riscv_xlen == 64
__asm__(".text\n"
        ".globl __thread_entry\n"
        "__thread_entry:\n"
        ".weak __global_pointer$\n"
        ".option push\n"
        ".option norelax\n"
        "    lla gp, __global_pointer$\n"
        ".option pop\n"
        "    li fp, 0\n"
        "    li ra, 0\n"
        "    andi sp, sp, -16\n"
        "    call __thread_start\n"
        "    unimp\n");
#endif

#if defined(__riscv) && __riscv_xlen == 64
// setjmp and longjmp (<setjmp.h>): ra, sp, s0-s11, fs0-fs11 with the D
// extension
#if defined(__riscv_flen) && __riscv_flen >= 64
#define RX_FSAVE(op) \
    "    " op " fs0, 112(a0)\n    " op " fs1, 120(a0)\n    " op " fs2, 128(a0)\n    " op " fs3, 136(a0)\n" \
    "    " op " fs4, 144(a0)\n    " op " fs5, 152(a0)\n    " op " fs6, 160(a0)\n    " op " fs7, 168(a0)\n" \
    "    " op " fs8, 176(a0)\n    " op " fs9, 184(a0)\n    " op " fs10, 192(a0)\n    " op " fs11, 200(a0)\n"
#else
#define RX_FSAVE(op) ""
#endif
__asm__(".text\n"
        ".globl setjmp\n.globl _setjmp\n.globl sigsetjmp\n"
        "setjmp:\n_setjmp:\nsigsetjmp:\n"
        "    sd ra, 0(a0)\n    sd sp, 8(a0)\n"
        "    sd s0, 16(a0)\n    sd s1, 24(a0)\n    sd s2, 32(a0)\n    sd s3, 40(a0)\n"
        "    sd s4, 48(a0)\n    sd s5, 56(a0)\n    sd s6, 64(a0)\n    sd s7, 72(a0)\n"
        "    sd s8, 80(a0)\n    sd s9, 88(a0)\n    sd s10, 96(a0)\n    sd s11, 104(a0)\n"
        RX_FSAVE("fsd")
        "    li a0, 0\n"
        "    ret\n"
        ".globl longjmp\n.globl _longjmp\n.globl siglongjmp\n"
        "longjmp:\n_longjmp:\nsiglongjmp:\n"
        "    ld ra, 0(a0)\n    ld sp, 8(a0)\n"
        "    ld s0, 16(a0)\n    ld s1, 24(a0)\n    ld s2, 32(a0)\n    ld s3, 40(a0)\n"
        "    ld s4, 48(a0)\n    ld s5, 56(a0)\n    ld s6, 64(a0)\n    ld s7, 72(a0)\n"
        "    ld s8, 80(a0)\n    ld s9, 88(a0)\n    ld s10, 96(a0)\n    ld s11, 104(a0)\n"
        RX_FSAVE("fld")
        "    seqz a0, a1\n"
        "    add a0, a0, a1\n"
        "    ret\n");
#endif

#if defined(__riscv)
// <fenv.h>: the exception flags in fflags (bits 0-4, sticky), the rounding
// mode in frm, both in fcsr (the environment); RISC-V has no FP traps
#include <fenv.h>

static unsigned int fflags_get(void) {
    unsigned long v;
    __asm__ volatile("frflags %0" : "=r"(v));
    return (unsigned int)v;
}
static void fflags_set(unsigned int v) { __asm__ volatile("fsflags %0" : : "r"((unsigned long)v)); }

int feclearexcept(int e) {
    fflags_set(fflags_get() & ~(unsigned int)(e & FE_ALL_EXCEPT));
    return 0;
}

int fetestexcept(int e) { return (int)(fflags_get() & (unsigned int)(e & FE_ALL_EXCEPT)); }

int feraiseexcept(int e) {
    fflags_set(fflags_get() | (unsigned int)(e & FE_ALL_EXCEPT));
    return 0;
}

int fegetexceptflag(fexcept_t *f, int e) {
    *f = (fexcept_t)fetestexcept(e);
    return 0;
}

int fesetexceptflag(const fexcept_t *f, int e) {
    e &= FE_ALL_EXCEPT;
    fflags_set((fflags_get() & ~(unsigned int)e) | (*f & (unsigned int)e));
    return 0;
}

int fegetround(void) {
    unsigned long v;
    __asm__ volatile("frrm %0" : "=r"(v));
    return (int)v;
}

int fesetround(int r) {
    if (r & ~3) return -1; // (frm 4, round to nearest with ties away: not in C)
    __asm__ volatile("fsrm %0" : : "r"((unsigned long)r));
    return 0;
}

int fegetenv(fenv_t *env) {
    unsigned long v;
    __asm__ volatile("frcsr %0" : "=r"(v));
    env->__fsr = (unsigned int)v;
    return 0;
}

int fesetenv(const fenv_t *env) {
    unsigned long v = env == FE_DFL_ENV ? 0 : env->__fsr;
    __asm__ volatile("fscsr %0" : : "r"(v));
    return 0;
}

int feholdexcept(fenv_t *env) {
    fegetenv(env);
    feclearexcept(FE_ALL_EXCEPT);
    return 0;
}

int feupdateenv(const fenv_t *env) {
    int e = fetestexcept(FE_ALL_EXCEPT);
    fesetenv(env);
    feraiseexcept(e);
    return 0;
}
#endif

#if defined(__riscv) && __riscv_xlen == 64
// Faults as signals (posix.c; docs/SYSCALL.md "Exceptions", riscv64): the
// kernel sends a fault to __rx_exc_trampoline with a0 and sp at its frame
// (uint64_t each: pc, x1-x31, scause, stval, mapped, spare; then f0-f31,
// fcsr, spare); __rx_exc_resume asks the kernel to go on with the frame's
// registers (exception_return, 0x35). gp and tp are the program's as they
// were (the kernel keeps tp; gp is in the frame and left alone).
__asm__(".text\n"
        ".globl __rx_exc_trampoline\n"
        "__rx_exc_trampoline:\n"
        "    call __rx_exception\n"
        "    unimp\n"
        ".globl __rx_exc_resume\n"
        "__rx_exc_resume:\n"
        "    li a7, 0x35\n"
        "    ecall\n"
        "    unimp\n");

#include "../libc.h"
#include <signal.h>
#include <string.h>
#include <sys/ucontext.h>

enum { F_PC = 0, F_CAUSE = 32, F_TVAL, F_MAPPED, F_FREGS = 36, F_FCSR = 68 };

int __rx_fault_signal(const uint64_t *f, int *code, void **addr) {
    *addr = (void *)(uintptr_t)f[F_PC];
    switch (f[F_CAUSE]) {
    case 12: case 13: case 15:  // instruction, load, store page fault
        *addr = (void *)(uintptr_t)f[F_TVAL];
        *code = f[F_MAPPED] ? SEGV_ACCERR : SEGV_MAPERR;
        return SIGSEGV;
    case 1: case 5: case 7:     // access fault (PMP, a bus error)
        *addr = (void *)(uintptr_t)f[F_TVAL];
        *code = SEGV_ACCERR;
        return SIGSEGV;
    case 0: case 4: case 6:     // misaligned
        *addr = (void *)(uintptr_t)f[F_TVAL];
        *code = BUS_ADRALN;
        return SIGBUS;
    case 3:                     // ebreak
        *code = TRAP_BRKPT;
        return SIGTRAP;
    default:                    // 2: an illegal instruction (as Linux, for the rest too)
        *code = ILL_ILLOPC;
        return SIGILL;
    }
}

void __rx_fault_to_context(const uint64_t *f, struct ucontext_t *uc) {
    mcontext_t *m = &uc->uc_mcontext;
    for (int i = 0; i < 32; i++) m->__gregs[i] = f[i];
    for (int i = 0; i < 32; i++) m->__fpregs.__d.__f[i] = f[F_FREGS + i];
    m->__fpregs.__d.__fcsr = (unsigned)f[F_FCSR];
}

void __rx_context_to_fault(const struct ucontext_t *uc, uint64_t *f) {
    const mcontext_t *m = &uc->uc_mcontext;
    for (int i = 0; i < 32; i++) f[i] = m->__gregs[i];
    for (int i = 0; i < 32; i++) f[F_FREGS + i] = m->__fpregs.__d.__f[i];
    f[F_FCSR] = m->__fpregs.__d.__fcsr;
}
#endif

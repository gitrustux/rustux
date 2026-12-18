// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// AArch64's part of the library (docs/PORTING.md): where a thread starts
// (the control block in x0), setjmp and longjmp, <fenv.h>, faults as
// signals.
#if defined(__aarch64__)
__asm__(".text\n"
        ".globl __thread_entry\n"
        "__thread_entry:\n"
        "    mov x29, #0\n"
        "    mov x30, #0\n"
        "    mov x9, sp\n"
        "    and x9, x9, #-16\n"
        "    mov sp, x9\n"
        "    bl __thread_start\n"
        "    brk #0\n");
#endif

#if defined(__aarch64__)
// setjmp and longjmp (<setjmp.h>): x19-x30, sp, d8-d15
__asm__(".text\n"
        ".globl setjmp\n.globl _setjmp\n.globl sigsetjmp\n"
        "setjmp:\n_setjmp:\nsigsetjmp:\n"
        "    stp x19, x20, [x0, #0]\n"
        "    stp x21, x22, [x0, #16]\n"
        "    stp x23, x24, [x0, #32]\n"
        "    stp x25, x26, [x0, #48]\n"
        "    stp x27, x28, [x0, #64]\n"
        "    stp x29, x30, [x0, #80]\n"
        "    mov x2, sp\n"
        "    str x2, [x0, #96]\n"
        "    stp d8, d9, [x0, #104]\n"
        "    stp d10, d11, [x0, #120]\n"
        "    stp d12, d13, [x0, #136]\n"
        "    stp d14, d15, [x0, #152]\n"
        "    mov w0, #0\n"
        "    ret\n"
        ".globl longjmp\n.globl _longjmp\n.globl siglongjmp\n"
        "longjmp:\n_longjmp:\nsiglongjmp:\n"
        "    ldp x19, x20, [x0, #0]\n"
        "    ldp x21, x22, [x0, #16]\n"
        "    ldp x23, x24, [x0, #32]\n"
        "    ldp x25, x26, [x0, #48]\n"
        "    ldp x27, x28, [x0, #64]\n"
        "    ldp x29, x30, [x0, #80]\n"
        "    ldr x2, [x0, #96]\n"
        "    mov sp, x2\n"
        "    ldp d8, d9, [x0, #104]\n"
        "    ldp d10, d11, [x0, #120]\n"
        "    ldp d12, d13, [x0, #136]\n"
        "    ldp d14, d15, [x0, #152]\n"
        "    cmp w1, #0\n"
        "    csinc w0, w1, wzr, ne\n"
        "    br x30\n");
#endif

// <fenv.h>: the exception flags in FPSR (bits 0-4, sticky), the rounding
// mode in FPCR (bits 22-23); traps stay off
#include <fenv.h>

static unsigned int fpsr_get(void) {
    unsigned long v;
    __asm__ volatile("mrs %0, fpsr" : "=r"(v));
    return (unsigned int)v;
}
static void fpsr_set(unsigned int v) { __asm__ volatile("msr fpsr, %0" : : "r"((unsigned long)v)); }
static unsigned int fpcr_get(void) {
    unsigned long v;
    __asm__ volatile("mrs %0, fpcr" : "=r"(v));
    return (unsigned int)v;
}
static void fpcr_set(unsigned int v) { __asm__ volatile("msr fpcr, %0" : : "r"((unsigned long)v)); }

int feclearexcept(int e) {
    fpsr_set(fpsr_get() & ~(unsigned int)(e & FE_ALL_EXCEPT));
    return 0;
}

int fetestexcept(int e) { return (int)(fpsr_get() & (unsigned int)(e & FE_ALL_EXCEPT)); }

int feraiseexcept(int e) {
    fpsr_set(fpsr_get() | (unsigned int)(e & FE_ALL_EXCEPT));
    return 0;
}

int fegetexceptflag(fexcept_t *f, int e) {
    *f = (fexcept_t)fetestexcept(e);
    return 0;
}

int fesetexceptflag(const fexcept_t *f, int e) {
    e &= FE_ALL_EXCEPT;
    fpsr_set((fpsr_get() & ~(unsigned int)e) | (*f & (unsigned int)e));
    return 0;
}

int fegetround(void) { return (int)(fpcr_get() & FE_TOWARDZERO); }

int fesetround(int r) {
    if (r & ~FE_TOWARDZERO) return -1;
    fpcr_set((fpcr_get() & ~(unsigned int)FE_TOWARDZERO) | (unsigned int)r);
    return 0;
}

int fegetenv(fenv_t *env) {
    env->__fpcr = fpcr_get();
    env->__fpsr = fpsr_get();
    return 0;
}

int fesetenv(const fenv_t *env) {
    fpcr_set(env == FE_DFL_ENV ? 0 : env->__fpcr);
    fpsr_set(env == FE_DFL_ENV ? 0 : env->__fpsr);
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

#if defined(__aarch64__)
// Faults as signals (posix.c; docs/SYSCALL.md "Exceptions", aarch64): the
// kernel sends a fault to __rx_exc_trampoline with x0 and sp at its frame
// (uint64_t each: x0-x30, sp, pc, pstate, ESR, FAR, 4 spare; then v0-v31,
// fpsr, fpcr), the SIMD registers already in it; __rx_exc_resume asks the
// kernel to go on with the frame's registers (exception_return, 0x35).
__asm__(".text\n"
        ".globl __rx_exc_trampoline\n"
        "__rx_exc_trampoline:\n"
        "    bl __rx_exception\n"
        "    brk #0\n"
        ".globl __rx_exc_resume\n"
        "__rx_exc_resume:\n"
        "    mov x8, #0x35\n"
        "    svc #0\n"
        "    brk #0\n");

#include "../libc.h"
#include <signal.h>
#include <string.h>
#include <sys/ucontext.h>

enum { F_SP = 31, F_PC, F_PSTATE, F_ESR, F_FAR, F_VREGS_BYTE = 320, F_FPSR_BYTE = 832, F_FPCR_BYTE = 840 };

int __rx_fault_signal(const uint64_t *f, int *code, void **addr) {
    uint64_t esr = f[F_ESR], fsc = esr & 0x3f;
    *addr = (void *)(uintptr_t)f[F_PC];
    switch (esr >> 26) {
    case 0x20: case 0x24:   // instruction or data abort from EL0
        *addr = (void *)(uintptr_t)f[F_FAR];
        if (fsc == 0x21) { *code = BUS_ADRALN; return SIGBUS; }
        *code = (fsc >= 4 && fsc <= 7) ? SEGV_MAPERR : SEGV_ACCERR;
        return SIGSEGV;
    case 0x22: case 0x26:   // PC or SP alignment
        *code = BUS_ADRALN;
        return SIGBUS;
    case 0x3c:              // brk
        *code = TRAP_BRKPT;
        return SIGTRAP;
    case 0x2c:              // a trapped floating-point exception
        *code = FPE_FLTINV;
        return SIGFPE;
    case 0x0e:              // illegal execution state
        *code = ILL_ILLOPN;
        return SIGILL;
    default:                // 0x00: an undefined instruction (as Linux, for the rest too)
        *code = ILL_ILLOPC;
        return SIGILL;
    }
}

void __rx_fault_to_context(const uint64_t *f, struct ucontext_t *uc) {
    mcontext_t *m = &uc->uc_mcontext;
    m->fault_address = f[F_FAR];
    for (int i = 0; i < 31; i++) m->regs[i] = f[i];
    m->sp = f[F_SP];
    m->pc = f[F_PC];
    m->pstate = f[F_PSTATE];
    // the FP/SIMD record, then the record that ends the list (zeroed)
    struct fpsimd_context *fp = (struct fpsimd_context *)m->__reserved;
    fp->head.magic = FPSIMD_MAGIC;
    fp->head.size = sizeof *fp;
    memcpy(fp->vregs, (const char *)f + F_VREGS_BYTE, sizeof fp->vregs);
    fp->fpsr = (unsigned)f[F_FPSR_BYTE / 8];
    fp->fpcr = (unsigned)f[F_FPCR_BYTE / 8];
}

void __rx_context_to_fault(const struct ucontext_t *uc, uint64_t *f) {
    const mcontext_t *m = &uc->uc_mcontext;
    for (int i = 0; i < 31; i++) f[i] = m->regs[i];
    f[F_SP] = m->sp;
    f[F_PC] = m->pc;
    f[F_PSTATE] = m->pstate;
    const struct fpsimd_context *fp = (const struct fpsimd_context *)m->__reserved;
    if (fp->head.magic == FPSIMD_MAGIC) {
        memcpy((char *)f + F_VREGS_BYTE, fp->vregs, sizeof fp->vregs);
        f[F_FPSR_BYTE / 8] = fp->fpsr;
        f[F_FPCR_BYTE / 8] = fp->fpcr;
    }
}
#endif

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// AArch64's part of the library (docs/PORTING.md): where a thread starts
// (the control block in x0), setjmp and longjmp, <fenv.h>.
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

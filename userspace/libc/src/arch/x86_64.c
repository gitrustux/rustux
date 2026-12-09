// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// x86-64's part of the library (docs/PORTING.md): where a thread starts.
// The kernel starts it with the control block in rdi and RSP 16-byte
// aligned; set up a frame as if __thread_start had been called.
#if defined(__x86_64__)
__asm__(".text\n"
        ".globl __thread_entry\n"
        "__thread_entry:\n"
        "    xor %ebp, %ebp\n"
        "    and $-16, %rsp\n"
        "    call __thread_start\n"
        "    ud2\n");
#endif

#if defined(__x86_64__)
// setjmp and longjmp (<setjmp.h>): rbx, rbp, r12-r15, the stack pointer
// after the return, the return address
__asm__(".text\n"
        ".globl setjmp\n.globl _setjmp\n.globl sigsetjmp\n"
        "setjmp:\n_setjmp:\nsigsetjmp:\n"
        "    mov %rbx, 0(%rdi)\n"
        "    mov %rbp, 8(%rdi)\n"
        "    mov %r12, 16(%rdi)\n"
        "    mov %r13, 24(%rdi)\n"
        "    mov %r14, 32(%rdi)\n"
        "    mov %r15, 40(%rdi)\n"
        "    lea 8(%rsp), %rdx\n"
        "    mov %rdx, 48(%rdi)\n"
        "    mov (%rsp), %rdx\n"
        "    mov %rdx, 56(%rdi)\n"
        "    xor %eax, %eax\n"
        "    ret\n"
        ".globl longjmp\n.globl _longjmp\n.globl siglongjmp\n"
        "longjmp:\n_longjmp:\nsiglongjmp:\n"
        "    mov %esi, %eax\n"
        "    test %eax, %eax\n"
        "    jnz 1f\n"
        "    inc %eax\n"
        "1:  mov 0(%rdi), %rbx\n"
        "    mov 8(%rdi), %rbp\n"
        "    mov 16(%rdi), %r12\n"
        "    mov 24(%rdi), %r13\n"
        "    mov 32(%rdi), %r14\n"
        "    mov 40(%rdi), %r15\n"
        "    mov 48(%rdi), %rsp\n"
        "    jmp *56(%rdi)\n");
#endif

// <fenv.h> (2026-12-03): the SSE unit's control and status register,
// MXCSR (doubles and floats are computed there on x86-64; the x87 unit's
// own flags, which math.c's instructions set, are cleared and read too)
#include <fenv.h>

static unsigned int mxcsr_get(void) {
    unsigned int m;
    __asm__ volatile("stmxcsr %0" : "=m"(m));
    return m;
}

static void mxcsr_set(unsigned int m) { __asm__ volatile("ldmxcsr %0" : : "m"(m)); }

int feclearexcept(int e) {
    e &= FE_ALL_EXCEPT;
    mxcsr_set(mxcsr_get() & ~(unsigned int)e);
    __asm__ volatile("fnclex");
    return 0;
}

int fetestexcept(int e) {
    unsigned short sw;
    __asm__ volatile("fnstsw %0" : "=m"(sw));
    return (int)((mxcsr_get() | sw) & (unsigned int)e & FE_ALL_EXCEPT);
}

int feraiseexcept(int e) {
    mxcsr_set(mxcsr_get() | ((unsigned int)e & FE_ALL_EXCEPT));
    return 0;
}

int fegetexceptflag(fexcept_t *f, int e) {
    *f = (fexcept_t)fetestexcept(e);
    return 0;
}

int fesetexceptflag(const fexcept_t *f, int e) {
    e &= FE_ALL_EXCEPT;
    mxcsr_set((mxcsr_get() & ~(unsigned int)e) | (*f & (unsigned int)e));
    return 0;
}

int fegetround(void) { return (int)(mxcsr_get() >> 3 & 0xc00); }

int fesetround(int r) {
    if (r & ~0xc00) return -1;
    mxcsr_set((mxcsr_get() & ~0x6000u) | (unsigned int)r << 3);
    unsigned short cw;
    __asm__ volatile("fnstcw %0" : "=m"(cw));
    cw = (unsigned short)((cw & ~0xc00) | r);
    __asm__ volatile("fldcw %0" : : "m"(cw));
    return 0;
}

int fegetenv(fenv_t *env) {
    env->__mxcsr = mxcsr_get();
    return 0;
}

int fesetenv(const fenv_t *env) {
    mxcsr_set(env == FE_DFL_ENV ? 0x1f80 : env->__mxcsr);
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

#if defined(__x86_64__)
// Faults as signals (2026-12-08, W6; docs/SYSCALL.md "Exceptions"): the
// kernel sends a fault to __rx_exc_trampoline with RDI pointing at the
// registers it saved below the stack (208 bytes, then 512 for the
// FPU/SSE registers, 16-byte aligned) and RSP just under them. Saved
// here, then posix.c's __rx_exception calls the program's handler;
// __rx_exc_resume puts the FPU/SSE registers back and asks the kernel
// to go on with the (perhaps changed) registers (exception_return, 0x35).
__asm__(".text\n"
        ".globl __rx_exc_trampoline\n"
        "__rx_exc_trampoline:\n"
        "    fxsave64 208(%rdi)\n"
        "    sub $8, %rsp\n"
        "    call __rx_exception\n"
        "    ud2\n"
        ".globl __rx_exc_resume\n"
        "__rx_exc_resume:\n"
        "    fxrstor64 208(%rdi)\n"
        "    mov $0x35, %eax\n"
        "    int $0x80\n"
        "    ud2\n");
#endif

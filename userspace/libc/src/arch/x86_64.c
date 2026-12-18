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

#if defined(__x86_64__)
// Faults as signals (posix.c; docs/SYSCALL.md "Exceptions"): the kernel's
// frame (uint64_t each): r15 r14 r13 r12 r11 r10 r9 r8 rbp rdi rsi rdx rcx
// rbx rax, rip rflags rsp, vector error address, then (from byte 208) the
// FPU/SSE registers __rx_exc_trampoline saved
#include "../libc.h"
#include <signal.h>
#include <string.h>
#include <sys/ucontext.h>

enum { F_R15, F_R14, F_R13, F_R12, F_R11, F_R10, F_R9, F_R8, F_RBP, F_RDI, F_RSI, F_RDX, F_RCX, F_RBX, F_RAX,
       F_RIP, F_RFLAGS, F_RSP, F_VECTOR, F_ERROR, F_ADDR };
static const struct { int f, g; } regmap[] = {
    { F_R8, REG_R8 }, { F_R9, REG_R9 }, { F_R10, REG_R10 }, { F_R11, REG_R11 }, { F_R12, REG_R12 },
    { F_R13, REG_R13 }, { F_R14, REG_R14 }, { F_R15, REG_R15 }, { F_RDI, REG_RDI }, { F_RSI, REG_RSI },
    { F_RBP, REG_RBP }, { F_RBX, REG_RBX }, { F_RDX, REG_RDX }, { F_RAX, REG_RAX }, { F_RCX, REG_RCX },
    { F_RSP, REG_RSP }, { F_RIP, REG_RIP }, { F_RFLAGS, REG_EFL },
};

int __rx_fault_signal(const uint64_t *f, int *code, void **addr) {
    *addr = (void *)(uintptr_t)(f[F_VECTOR] == 14 ? f[F_ADDR] : f[F_RIP]);
    switch (f[F_VECTOR]) {
    case 0: *code = FPE_INTDIV; return SIGFPE;
    case 16: case 19: *code = FPE_FLTINV; return SIGFPE;
    case 3: *code = TRAP_BRKPT; return SIGTRAP;
    case 6: *code = ILL_ILLOPN; return SIGILL;
    case 17: *code = BUS_ADRALN; return SIGBUS;
    case 14: *code = SEGV_MAPERR; return SIGSEGV;
    default: *code = SEGV_ACCERR; return SIGSEGV;   // 4, 5, 13: a general protection fault
    }
}

void __rx_fault_to_context(const uint64_t *f, struct ucontext_t *uc) {
    for (size_t i = 0; i < sizeof regmap / sizeof regmap[0]; i++) uc->uc_mcontext.gregs[regmap[i].g] = (greg_t)f[regmap[i].f];
    uc->uc_mcontext.gregs[REG_ERR] = (greg_t)f[F_ERROR];
    uc->uc_mcontext.gregs[REG_TRAPNO] = (greg_t)f[F_VECTOR];
    uc->uc_mcontext.gregs[REG_CR2] = (greg_t)f[F_ADDR];
    uc->uc_mcontext.gregs[REG_CSGSFS] = 0x33;
    uc->uc_mcontext.fpregs = (struct _fpstate *)((char *)f + 208);
}

void __rx_context_to_fault(const struct ucontext_t *uc, uint64_t *f) {
    for (size_t i = 0; i < sizeof regmap / sizeof regmap[0]; i++) f[regmap[i].f] = (uint64_t)uc->uc_mcontext.gregs[regmap[i].g];
}
#endif

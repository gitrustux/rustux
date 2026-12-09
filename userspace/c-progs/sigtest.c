// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// sigtest: faults as signals (2026-12-08, W6; docs/SYSCALL.md
// "Exceptions"): a handler for SIGSEGV, SIGILL, SIGFPE and SIGTRAP gets
// the fault, its address and the registers at it, and the program goes on
// where the handler says (the instruction stepped over, or siglongjmp);
// the registers come back as they were, the SSE ones too; a fault in a
// thread goes to the same handler; without a handler a fault still ends
// the program; a forked child keeps its parent's handler. What a JIT's
// WebAssembly needs (SpiderMonkey's traps).

#include <pthread.h>
#include <setjmp.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/ucontext.h>
#include <sys/wait.h>
#include <unistd.h>

static int failed;

static void check(int ok, const char *what) {
    printf("  %s %s\n", ok ? "ok  " : "FAIL", what);
    if (!ok) failed++;
}

static volatile int last_sig, last_code, skip;
static volatile uintptr_t last_addr;
static volatile long long last_rbx;
static sigjmp_buf jb;
static volatile int use_jmp;

static void handler(int sig, siginfo_t *si, void *ctx) {
    ucontext_t *uc = ctx;
    last_sig = sig;
    last_code = si->si_code;
    last_addr = (uintptr_t)si->si_addr;
    last_rbx = uc->uc_mcontext.gregs[REG_RBX];
    if (use_jmp) siglongjmp(jb, 1);
    uc->uc_mcontext.gregs[REG_RIP] += skip;   // over the faulting instruction
}

static void on(int sig) {
    struct sigaction a;
    memset(&a, 0, sizeof a);
    a.sa_sigaction = handler;
    a.sa_flags = SA_SIGINFO | SA_NODEFER;
    sigaction(sig, &a, 0);
}

static void *thread_fault(void *arg) {
    (void)arg;
    skip = 2;
    __asm__ volatile("ud2");
    return (void *)(intptr_t)last_sig;
}

int main(int argc, char **argv) {
    // (a child that faults with no handler)
    if (argc > 1 && !strcmp(argv[1], "--crash")) {
        volatile int *p = 0;
        return *p;
    }
    printf("sigtest: faults as signals\n");
    on(SIGSEGV);
    on(SIGILL);
    on(SIGFPE);
    on(SIGTRAP);

    // A bad read, recovered with siglongjmp
    use_jmp = 1;
    volatile int *bad = (volatile int *)0x1234;
    int got = 0;
    if (sigsetjmp(jb, 1) == 0) {
        got = *bad;
    }
    use_jmp = 0;
    check(last_sig == SIGSEGV && last_addr == 0x1234 && got == 0, "a bad read: SIGSEGV with its address; siglongjmp out of the handler");

    // A write to read-only memory, again (after a siglongjmp, the next fault
    // still arrives)
    char *ro = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    mprotect(ro, 4096, PROT_READ);
    use_jmp = 1;
    last_sig = 0;
    if (sigsetjmp(jb, 1) == 0) {
        ro[10] = 1;
    }
    use_jmp = 0;
    check(last_sig == SIGSEGV && last_addr == (uintptr_t)ro + 10, "a write to read-only memory: SIGSEGV at that address");

    // ud2, stepped over by moving RIP; registers as they were
    last_sig = 0;
    skip = 2;
    long long rbx_in = 0x1122334455667788LL, rbx_out = 0, r12_out = 0;
    __asm__ volatile("mov %2, %%rbx\n"
                     "mov $0x5a5a, %%r12\n"
                     "ud2\n"
                     "mov %%rbx, %0\n"
                     "mov %%r12, %1\n"
                     : "=r"(rbx_out), "=r"(r12_out)
                     : "r"(rbx_in)
                     : "rbx", "r12");
    check(last_sig == SIGILL && last_code == ILL_ILLOPN, "ud2: SIGILL (ILL_ILLOPN)");
    check(last_rbx == rbx_in && rbx_out == rbx_in && r12_out == 0x5a5a, "the handler sees the registers; they come back as they were; RIP moved on");

    // Division by zero: SIGFPE, stepped over (div %ecx is 2 bytes)
    last_sig = 0;
    skip = 2;
    unsigned q = 7;
    __asm__ volatile("xor %%edx, %%edx\n"
                     "xor %%ecx, %%ecx\n"
                     "mov $100, %%eax\n"
                     "div %%ecx\n"
                     "mov %%eax, %0\n"
                     : "=r"(q)
                     :
                     : "eax", "ecx", "edx");
    check(last_sig == SIGFPE && last_code == FPE_INTDIV, "division by zero: SIGFPE (FPE_INTDIV)");

    // int3: SIGTRAP (RIP is already past it)
    last_sig = 0;
    skip = 0;
    __asm__ volatile("int3");
    check(last_sig == SIGTRAP || last_sig == SIGSEGV, "int3: SIGTRAP (or SIGSEGV)");

    // SSE registers survive a handler that uses them
    volatile double x = 1.5;
    double y;
    skip = 2;
    __asm__ volatile("movsd %1, %%xmm7\n"
                     "ud2\n"
                     "movsd %%xmm7, %0\n"
                     : "=m"(y)
                     : "m"(x)
                     : "xmm7");
    check(y == 1.5, "an SSE register keeps its value across the handler");

    // A fault in another thread, the same handler
    last_sig = 0;
    pthread_t t;
    void *r = 0;
    pthread_create(&t, 0, thread_fault, 0);
    pthread_join(t, &r);
    check((intptr_t)r == SIGILL, "a fault in another thread goes to the handler");

    // A forked child keeps the handler
    pid_t pid = fork();
    if (pid == 0) {
        last_sig = 0;
        skip = 2;
        __asm__ volatile("ud2");
        _exit(last_sig == SIGILL ? 7 : 1);
    }
    int st = 0;
    waitpid(pid, &st, 0);
    check(WIFEXITED(st) && WEXITSTATUS(st) == 7, "a forked child keeps its parent's handler");

    // Many in a row (no leak, no limit)
    int n = 0;
    skip = 2;
    for (int i = 0; i < 2000; i++) {
        last_sig = 0;
        __asm__ volatile("ud2");
        if (last_sig == SIGILL) n++;
    }
    check(n == 2000, "2000 faults handled in a row");

    // Without a handler, a fault still ends the program
    pid = fork();
    if (pid == 0) {
        execl("/proc/self/exe", "sigtest", "--crash", (char *)0);
        execl("/bin/sigtest", "sigtest", "--crash", (char *)0);
        _exit(3);
    }
    st = 0;
    waitpid(pid, &st, 0);
    check(!(WIFEXITED(st) && WEXITSTATUS(st) == 0) && !(WIFEXITED(st) && WEXITSTATUS(st) == 3),
          "without a handler a fault ends the program");

    printf("sigtest: %s\n", failed ? "some checks FAILED" : "all checks passed");
    return failed ? 1 : 0;
}

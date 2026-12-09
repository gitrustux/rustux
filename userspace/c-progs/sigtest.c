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
//
// Then signals sent (SV2b, 2026-12-08; docs/USERSPACE.md "Signals"):
// raise and kill to oneself, ignored ones, a handler interrupting poll,
// epoll, sleeps and sigsuspend (EINTR), the default action ending a
// process (WTERMSIG), sigwait, masks (pending until unblocked; a thread
// that does not block it gets it), pthread_kill, SIGCHLD.

#include <errno.h>
#include <poll.h>
#include <pthread.h>
#include <sys/epoll.h>
#include <sys/time.h>
#include <time.h>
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

// ---- signals sent (SV2b) ----
static volatile int got_usr1, got_usr2, got_term, got_hup, got_chld;
static volatile pthread_t usr1_on;
static void h_usr1(int s) { (void)s; got_usr1++; usr1_on = pthread_self(); }
static void h_usr2(int s) { (void)s; got_usr2++; }
static void h_term(int s) { (void)s; got_term++; }
static void h_hup(int s) { (void)s; got_hup++; }
static void h_chld(int s) { (void)s; got_chld++; }
static volatile int got_alrm;
static void h_alrm(int s) { (void)s; got_alrm++; }
static void handle(int sig, void (*h)(int)) {
    struct sigaction a;
    memset(&a, 0, sizeof a);
    a.sa_handler = h;
    sigaction(sig, &a, 0);
}
static int child_status(pid_t pid) {
    int st = 0;
    while (waitpid(pid, &st, 0) < 0 && errno == EINTR) {}
    return st;
}
static void pause_ms(int ms) {
    struct timespec t = { ms / 1000, (ms % 1000) * 1000000L };
    nanosleep(&t, 0);
}
static volatile int thread_ready;
static void *usr1_waiter(void *arg) {
    (void)arg;
    sigset_t none;
    sigemptyset(&none);
    pthread_sigmask(SIG_SETMASK, &none, 0);
    thread_ready = 1;
    for (int i = 0; i < 300 && !got_usr1; i++) poll(0, 0, 10);
    return 0;
}

static void sent_signals(void) {
    printf("sigtest: signals sent\n");
    handle(SIGUSR1, h_usr1);
    handle(SIGUSR2, h_usr2);
    raise(SIGUSR1);
    check(got_usr1 == 1, "raise: the handler ran before raise returned");
    kill(getpid(), SIGUSR2);
    check(got_usr2 == 1, "kill to oneself: the handler ran");
    signal(SIGHUP, SIG_IGN);
    kill(getpid(), SIGHUP);
    check(1, "an ignored signal does nothing");
    signal(SIGHUP, SIG_DFL);

    // A handler interrupts poll in another process: EINTR
    pid_t pid = fork();
    if (pid == 0) {
        handle(SIGTERM, h_term);
        int r = poll(0, 0, 10000);
        _exit(r < 0 && errno == EINTR && got_term == 1 ? 42 : 1);
    }
    pause_ms(200);
    kill(pid, SIGTERM);
    int st = child_status(pid);
    check(WIFEXITED(st) && WEXITSTATUS(st) == 42, "SIGTERM's handler in a child waiting in poll: poll ends with EINTR");

    // Without a handler, SIGTERM ends it
    pid = fork();
    if (pid == 0) {
        pause();
        _exit(1);
    }
    pause_ms(100);
    kill(pid, SIGTERM);
    st = child_status(pid);
    check(WIFSIGNALED(st) && WTERMSIG(st) == SIGTERM, "without a handler SIGTERM ends the process (WTERMSIG)");

    // Blocked, then taken by sigwait
    pid = fork();
    if (pid == 0) {
        sigset_t set;
        sigemptyset(&set);
        sigaddset(&set, SIGTERM);
        sigaddset(&set, SIGHUP);
        sigprocmask(SIG_BLOCK, &set, 0);
        int sig = 0;
        int r = sigwait(&set, &sig);
        _exit(r == 0 && sig == SIGHUP ? 43 : 1);
    }
    pause_ms(200);
    kill(pid, SIGHUP);
    st = child_status(pid);
    check(WIFEXITED(st) && WEXITSTATUS(st) == 43, "a blocked SIGHUP taken by sigwait");

    // A sleep ends early, with the time left
    pid = fork();
    if (pid == 0) {
        handle(SIGHUP, h_hup);
        struct timespec t = { 5, 0 }, rem = { 0, 0 };
        int r = nanosleep(&t, &rem);
        _exit(r < 0 && errno == EINTR && got_hup && rem.tv_sec >= 3 ? 44 : 1);
    }
    pause_ms(200);
    kill(pid, SIGHUP);
    st = child_status(pid);
    check(WIFEXITED(st) && WEXITSTATUS(st) == 44, "nanosleep ends with EINTR and the time left");

    // epoll_wait too
    pid = fork();
    if (pid == 0) {
        handle(SIGTERM, h_term);
        int ep = epoll_create1(0);
        struct epoll_event ev;
        int r = epoll_wait(ep, &ev, 1, 10000);
        _exit(r < 0 && errno == EINTR && got_term ? 45 : 1);
    }
    pause_ms(200);
    kill(pid, SIGTERM);
    st = child_status(pid);
    check(WIFEXITED(st) && WEXITSTATUS(st) == 45, "epoll_wait ends with EINTR");

    // Blocked: waits; unblocked: runs
    sigset_t u1;
    sigemptyset(&u1);
    sigaddset(&u1, SIGUSR1);
    sigprocmask(SIG_BLOCK, &u1, 0);
    got_usr1 = 0;
    kill(getpid(), SIGUSR1);
    int before = got_usr1;
    sigprocmask(SIG_UNBLOCK, &u1, 0);
    check(before == 0 && got_usr1 == 1, "a blocked signal waits, and runs when unblocked");

    // sigsuspend lets it in
    sigprocmask(SIG_BLOCK, &u1, 0);
    got_usr1 = 0;
    kill(getpid(), SIGUSR1);
    sigset_t none;
    sigemptyset(&none);
    int r = sigsuspend(&none);
    sigset_t now;
    sigprocmask(SIG_BLOCK, 0, &now);
    check(r < 0 && errno == EINTR && got_usr1 == 1 && sigismember(&now, SIGUSR1), "sigsuspend: the handler runs, the mask comes back");

    // A thread that does not block it gets it
    got_usr1 = 0;
    usr1_on = 0;
    thread_ready = 0;
    pthread_t th;
    pthread_create(&th, 0, usr1_waiter, 0);
    while (!thread_ready) pause_ms(5);
    kill(getpid(), SIGUSR1);
    pthread_join(th, 0);
    check(got_usr1 == 1 && pthread_equal(usr1_on, th), "a process's signal goes to the thread that does not block it");
    sigprocmask(SIG_UNBLOCK, &u1, 0);

    // pthread_kill: that thread
    got_usr2 = 0;
    pthread_kill(pthread_self(), SIGUSR2);
    check(got_usr2 == 1, "pthread_kill to oneself");

    // SIGCHLD in poll
    handle(SIGCHLD, h_chld);
    pid = fork();
    if (pid == 0) _exit(0);
    r = poll(0, 0, 5000);
    check(r < 0 && errno == EINTR && got_chld == 1, "SIGCHLD's handler when a child ends (poll: EINTR)");
    child_status(pid);
    signal(SIGCHLD, SIG_DFL);

    // alarm: SIGALRM after a second, while waiting in pause
    handle(SIGALRM, h_alrm);
    alarm(1);
    r = pause();
    check(r < 0 && errno == EINTR && got_alrm == 1, "alarm(1): SIGALRM's handler runs in pause");
    // setitimer: every 50 ms
    got_alrm = 0;
    struct itimerval iv = { { 0, 50000 }, { 0, 50000 } };
    setitimer(ITIMER_REAL, &iv, 0);
    for (int i = 0; i < 100 && got_alrm < 4; i++) poll(0, 0, 20);
    memset(&iv, 0, sizeof iv);
    setitimer(ITIMER_REAL, &iv, 0);
    int n = got_alrm;
    pause_ms(200);
    check(n >= 4 && got_alrm == n, "setitimer: SIGALRM every 50 ms, until turned off");
    // Without a handler SIGALRM ends the process
    pid = fork();
    if (pid == 0) {
        signal(SIGALRM, SIG_DFL);
        alarm(1);
        pause();
        _exit(1);
    }
    st = child_status(pid);
    check(WIFSIGNALED(st) && WTERMSIG(st) == SIGALRM, "without a handler, SIGALRM ends the process");

    // A busy child: the default action ends it all the same
    pid = fork();
    if (pid == 0) {
        for (volatile unsigned long i = 0;; i++) {}
    }
    pause_ms(100);
    kill(pid, SIGKILL);
    st = child_status(pid);
    check(WIFSIGNALED(st) && WTERMSIG(st) == SIGKILL, "SIGKILL ends a busy process");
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

    sent_signals();

    printf("sigtest: %s\n", failed ? "some checks FAILED" : "all checks passed");
    return failed ? 1 : 0;
}

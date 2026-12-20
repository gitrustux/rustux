// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// The first user program of the aarch64 and riscv64 kernels (steps A5b,
// R5): no C library, only system calls (aarch64: svc #0, number in x8,
// arguments x0-x5, result x0; riscv64: ecall, number in a7, arguments
// a0-a5, result a0). Built by build.rs with clang for the kernel's
// architecture and started by its kmain.rs, six at once. It checks, from
// EL0 or U-mode: printing, the FP registers kept across preemption, a
// zeroed BSS paged in on demand, running on several CPUs (preempted by
// the timer, picked by the scheduler), and exit.

typedef unsigned long u64;

#if defined(__aarch64__)
#define WHERE "EL0"
static inline long sc(long n, long a, long b, long c) {
    register long x8 __asm__("x8") = n;
    register long x0 __asm__("x0") = a;
    register long x1 __asm__("x1") = b;
    register long x2 __asm__("x2") = c;
    __asm__ volatile("svc #0" : "+r"(x0) : "r"(x8), "r"(x1), "r"(x2) : "memory");
    return x0;
}
#elif defined(__riscv)
#define WHERE "U-mode"
static inline long sc(long n, long a, long b, long c) {
    register long a7 __asm__("a7") = n;
    register long a0 __asm__("a0") = a;
    register long a1 __asm__("a1") = b;
    register long a2 __asm__("a2") = c;
    __asm__ volatile("ecall" : "+r"(a0) : "r"(a7), "r"(a1), "r"(a2) : "memory");
    return a0;
}
#endif

#define SYS_PROCESS_EXIT 0x06
#define SYS_CLOCK_GET 0x40
#define SYS_DEBUG_WRITE 0x50
#define SYS_DEBUG_CPU 0x51
#define SYS_YIELD 0x72

static u64 len(const char *s) {
    u64 n = 0;
    while (s[n]) n++;
    return n;
}

static void say(const char *s) {
    sc(SYS_DEBUG_WRITE, (long)s, (long)len(s), 0);
}

static char line[160];
static u64 line_len;

static void line_add(const char *s) {
    while (*s && line_len < sizeof line - 1) line[line_len++] = *s++;
    line[line_len] = 0;
}

static void line_num(u64 v) {
    char b[24];
    int i = 23;
    b[i] = 0;
    do {
        b[--i] = '0' + v % 10;
        v /= 10;
    } while (v && i > 0);
    line_add(&b[i]);
}

// 256 KiB of BSS: zero at first touch, one page at a time (demand paging)
static volatile unsigned char big[256 * 1024];

void _start(long boot, long arg2) {
    (void)arg2;
    say("eltest: hello from " WHERE "\n");

    // the BSS: zero, then written and read back
    int bss_ok = 1;
    for (u64 i = 0; i < sizeof big; i += 4096) {
        if (big[i] != 0) bss_ok = 0;
        big[i] = (unsigned char)(i >> 12);
    }
    for (u64 i = 0; i < sizeof big; i += 4096)
        if (big[i] != (unsigned char)(i >> 12)) bss_ok = 0;
    // FP/SIMD values kept while the timer preempts and other programs run
    volatile double d = 1.0;
    u64 cpus = 0;
    long t0 = sc(SYS_CLOCK_GET, 0, 0, 0);
    u64 rounds = 0;
    while (sc(SYS_CLOCK_GET, 0, 0, 0) - t0 < 300000000L) {
        for (int k = 0; k < 1000; k++) d = d * 1.000001 + 0.0;
        long c = sc(SYS_DEBUG_CPU, 0, 0, 0);
        if (c >= 0 && c < 64) cpus |= 1UL << c;
        if (++rounds % 16 == 0) sc(SYS_YIELD, 0, 0, 0);
    }
    // d is 1.000001^(1000 * rounds): check against the same computation
    double e = 1.0;
    for (u64 r = 0; r < rounds; r++)
        for (int k = 0; k < 1000; k++) e = e * 1.000001 + 0.0;
    int fp_ok = d == e && d > 1.0;

    u64 n = 0;
    for (int i = 0; i < 64; i++) n += (cpus >> i) & 1;
    // the line in one write, so lines of programs on other CPUs don't mix
    line_add("eltest: boot channel ");
    line_num((u64)boot);
    line_add(bss_ok ? ", BSS ok" : ", BSS WRONG");
    line_add(fp_ok ? ", FP ok" : ", FP WRONG");
    line_add(", ran on ");
    line_num(n);
    line_add(" CPUs (set ");
    line_num(cpus);
    line_add("), done\n");
    say(line);
    sc(SYS_PROCESS_EXIT, 0, 0, 0);
    for (;;) {
    }
}

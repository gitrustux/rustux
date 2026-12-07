// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

#include "libc.h"
#include <ctype.h>
#include <errno.h>
#include <inttypes.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

// Functions to run at exit: atexit's, and C++'s destructors of objects
// with static storage (__cxa_atexit, 2026-12-03, W3), run newest first,
// then the .fini_array. Grows as needed (a C++ program registers one per
// global object).
struct exit_fn { void (*fn)(void *); void *arg; int plain; };
static struct exit_fn *exit_fns;
static int exit_count, exit_cap;
static volatile int exit_lock;

static int add_exit(void (*fn)(void *), void *arg, int plain) {
    __lock(&exit_lock);
    if (exit_count == exit_cap) {
        int cap = exit_cap ? exit_cap * 2 : 32;
        struct exit_fn *n = realloc(exit_fns, sizeof *n * (size_t)cap);
        if (!n) {
            __unlock(&exit_lock);
            return -1;
        }
        exit_fns = n;
        exit_cap = cap;
    }
    exit_fns[exit_count++] = (struct exit_fn){ fn, arg, plain };
    __unlock(&exit_lock);
    return 0;
}

int atexit(void (*fn)(void)) { return add_exit((void (*)(void *))fn, 0, 1); }

// The object a C++ program's destructors belong to (one: the program)
void *__dso_handle = &__dso_handle;
int __cxa_atexit(void (*fn)(void *), void *arg, void *dso) {
    (void)dso;
    return add_exit(fn, arg, 0);
}

extern void (*__fini_array_start[])(void) __attribute__((weak));
extern void (*__fini_array_end[])(void) __attribute__((weak));

void exit(int status) {
    for (;;) {
        __lock(&exit_lock);
        if (!exit_count) {
            __unlock(&exit_lock);
            break;
        }
        struct exit_fn e = exit_fns[--exit_count];
        __unlock(&exit_lock);
        if (e.plain) ((void (*)(void))e.fn)();
        else e.fn(e.arg);
    }
    for (size_t i = (size_t)(__fini_array_end - __fini_array_start); i-- > 0;) __fini_array_start[i]();
    __stdio_flush_all();
    rx_exit(status);
}

// weak (2026-12-07): a program may bring its own (SpiderMonkey's mozalloc
// does, to report the crash first)
__attribute__((weak)) void abort(void) {
    __stdio_flush_all();
    rx_exit(-6); // SIGABRT's number, negated
}

void __assert_fail(const char *expr, const char *file, int line, const char *func) {
    fprintf(stderr, "Assertion failed: %s (%s: %s: %d)\n", expr, file, func, line);
    abort();
}

// Parse an unsigned number; sets *neg for a leading '-'. Returns the value
// saturated to `max` (with *overflow set) when it does not fit.
static unsigned long long parse(const char *s, char **end, int base, int *neg, unsigned long long max, int *overflow) {
    const char *p = s;
    unsigned long long v = 0;
    int any = 0;
    *neg = 0;
    *overflow = 0;
    while (isspace((unsigned char)*p)) p++;
    if (*p == '+' || *p == '-') *neg = *p++ == '-';
    if ((base == 0 || base == 16) && p[0] == '0' && (p[1] == 'x' || p[1] == 'X') && isxdigit((unsigned char)p[2])) {
        p += 2;
        base = 16;
    } else if (base == 0) {
        base = *p == '0' ? 8 : 10;
    }
    if (base < 2 || base > 36) {
        errno = EINVAL;
        if (end) *end = (char *)s;
        return 0;
    }
    for (;; p++) {
        int d;
        if (isdigit((unsigned char)*p)) d = *p - '0';
        else if (isalpha((unsigned char)*p)) d = tolower((unsigned char)*p) - 'a' + 10;
        else break;
        if (d >= base) break;
        any = 1;
        if (v > (max - (unsigned)d) / (unsigned)base) *overflow = 1;
        else v = v * (unsigned)base + (unsigned)d;
    }
    if (end) *end = (char *)(any ? p : s);
    return *overflow ? max : v;
}

long long strtoll(const char *restrict s, char **restrict end, int base) {
    int neg, of;
    unsigned long long v = parse(s, end, base, &neg, (unsigned long long)LLONG_MAX + 1, &of);
    if (of || (!neg && v > (unsigned long long)LLONG_MAX)) {
        errno = ERANGE;
        return neg ? LLONG_MIN : LLONG_MAX;
    }
    return neg ? (long long)(0 - v) : (long long)v;
}

long strtol(const char *restrict s, char **restrict end, int base) {
    return (long)strtoll(s, end, base);
}

unsigned long long strtoull(const char *restrict s, char **restrict end, int base) {
    int neg, of;
    unsigned long long v = parse(s, end, base, &neg, ULLONG_MAX, &of);
    if (of) {
        errno = ERANGE;
        return ULLONG_MAX;
    }
    return neg ? 0 - v : v;
}

unsigned long strtoul(const char *restrict s, char **restrict end, int base) {
    return (unsigned long)strtoull(s, end, base);
}

int atoi(const char *s) { return (int)strtol(s, 0, 10); }
long atol(const char *s) { return strtol(s, 0, 10); }
long long atoll(const char *s) { return strtoll(s, 0, 10); }
int abs(int v) { return v < 0 ? -v : v; }
long labs(long v) { return v < 0 ? -v : v; }
long long llabs(long long v) { return v < 0 ? -v : v; }

static void swap(char *a, char *b, size_t n) {
    while (n--) { char t = *a; *a++ = *b; *b++ = t; }
}

// Heapsort: O(n log n) worst case, no extra memory
static void sift(char *base, size_t start, size_t end, size_t size, int (*cmp)(const void *, const void *)) {
    size_t root = start;
    while (2 * root + 1 < end) {
        size_t child = 2 * root + 1;
        if (child + 1 < end && cmp(base + child * size, base + (child + 1) * size) < 0) child++;
        if (cmp(base + root * size, base + child * size) >= 0) return;
        swap(base + root * size, base + child * size, size);
        root = child;
    }
}

void qsort(void *b, size_t n, size_t size, int (*cmp)(const void *, const void *)) {
    char *base = b;
    if (n < 2) return;
    for (size_t i = n / 2; i-- > 0;) sift(base, i, n, size, cmp);
    for (size_t end = n - 1; end > 0; end--) {
        swap(base, base + end * size, size);
        sift(base, 0, end, size, cmp);
    }
}

void *bsearch(const void *key, const void *base, size_t n, size_t size, int (*cmp)(const void *, const void *)) {
    size_t lo = 0, hi = n;
    while (lo < hi) {
        size_t mid = lo + (hi - lo) / 2;
        const char *p = (const char *)base + mid * size;
        int c = cmp(key, p);
        if (c == 0) return (void *)p;
        if (c < 0) hi = mid; else lo = mid + 1;
    }
    return 0;
}

static unsigned long long rand_state = 1;
void srand(unsigned int seed) { rand_state = seed; }
int rand(void) {
    rand_state = rand_state * 6364136223846793005ull + 1442695040888963407ull;
    return (int)((rand_state >> 33) & RAND_MAX);
}

// BSD's random(): its own sequence, 31 bits
static unsigned long long random_state = 0x2545F4914F6CDD1Dull;
void srandom(unsigned int seed) { random_state = seed ? seed : 1; }
long random(void) {
    random_state = random_state * 6364136223846793005ull + 1442695040888963407ull;
    return (long)((random_state >> 33) & 0x7fffffff);
}

// Decimal floating point ("1.5", "-2e10", "inf", "nan"); long double
// arithmetic, so the last digit or so of a 17-digit input may be off
double strtod(const char *restrict s, char **restrict end) {
    const char *p = s;
    while (isspace((unsigned char)*p)) p++;
    int neg = 0;
    if (*p == '+' || *p == '-') neg = *p++ == '-';
    if (!strncasecmp(p, "inf", 3)) {
        p += strncasecmp(p, "infinity", 8) ? 3 : 8;
        if (end) *end = (char *)p;
        return neg ? -__builtin_inf() : __builtin_inf();
    }
    if (!strncasecmp(p, "nan", 3)) {
        if (end) *end = (char *)p + 3;
        return __builtin_nan("");
    }
    unsigned long long mant = 0;
    int digits = 0, exp = 0, any = 0;
    for (; isdigit((unsigned char)*p); p++, any = 1) {
        if (digits < 19) { mant = mant * 10 + (unsigned)(*p - '0'); if (mant) digits++; }
        else exp++;
    }
    if (*p == '.') {
        for (p++; isdigit((unsigned char)*p); p++, any = 1) {
            if (digits < 19) { mant = mant * 10 + (unsigned)(*p - '0'); if (mant) digits++; exp--; }
        }
    }
    if (!any) {
        if (end) *end = (char *)s;
        return 0;
    }
    if (*p == 'e' || *p == 'E') {
        const char *q = p + 1;
        int eneg = 0, e = 0;
        if (*q == '+' || *q == '-') eneg = *q++ == '-';
        if (isdigit((unsigned char)*q)) {
            while (isdigit((unsigned char)*q)) { if (e < 100000) e = e * 10 + (*q - '0'); q++; }
            exp += eneg ? -e : e;
            p = q;
        }
    }
    if (end) *end = (char *)p;
    long double v = (long double)mant;
    if (mant) {
        long double scale = 1.0L, ten = 10.0L;
        int e = exp < 0 ? -exp : exp;
        for (; e; e >>= 1, ten *= ten) if (e & 1) scale *= ten; // 10^|exp|
        v = exp < 0 ? v / scale : v * scale;
        if (v > 1.7976931348623157e308L) errno = ERANGE;
    }
    return neg ? -(double)v : (double)v;
}

double atof(const char *s) { return strtod(s, 0); }

intmax_t strtoimax(const char *restrict s, char **restrict end, int base) { return strtoll(s, end, base); }
intmax_t imaxabs(intmax_t n) { return n < 0 ? -n : n; }
imaxdiv_t imaxdiv(intmax_t n, intmax_t d) { return (imaxdiv_t){ n / d, n % d }; }
div_t div(int n, int d) { return (div_t){ n / d, n % d }; }
ldiv_t ldiv(long n, long d) { return (ldiv_t){ n / d, n % d }; }
lldiv_t lldiv(long long n, long long d) { return (lldiv_t){ n / d, n % d }; }
uintmax_t strtoumax(const char *restrict s, char **restrict end, int base) { return strtoull(s, end, base); }

// The float and long double forms (long double holds what strtod reads)
float strtof(const char *restrict s, char **restrict end) { return (float)strtod(s, end); }
long double strtold(const char *restrict s, char **restrict end) { return (long double)strtod(s, end); }

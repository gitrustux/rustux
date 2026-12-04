// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

#ifndef _STDLIB_H
#define _STDLIB_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#include <stddef.h>

#define EXIT_SUCCESS 0
#define EXIT_FAILURE 1
#define RAND_MAX 0x7fffffff

void *malloc(size_t size);
void *calloc(size_t n, size_t size);
void *realloc(void *p, size_t size);
void free(void *p);
#define alloca __builtin_alloca
int posix_memalign(void **out, size_t align, size_t size);
void *aligned_alloc(size_t align, size_t size);
void *memalign(size_t align, size_t size);
size_t malloc_usable_size(void *p);
char *realpath(const char *restrict path, char *restrict resolved);
// Pseudo-terminals (libc pty.c): the slave is open(ptsname(master)), once
int posix_openpt(int flags);
int grantpt(int fd);
int unlockpt(int fd);
char *ptsname(int fd);
int ptsname_r(int fd, char *buf, size_t size);
double strtod(const char *restrict s, char **restrict end);
float strtof(const char *restrict s, char **restrict end);
long double strtold(const char *restrict s, char **restrict end);
struct __locale_struct;
float strtof_l(const char *restrict s, char **restrict end, struct __locale_struct *l);
double strtod_l(const char *restrict s, char **restrict end, struct __locale_struct *l);
long double strtold_l(const char *restrict s, char **restrict end, struct __locale_struct *l);
double atof(const char *s);

void exit(int status) __attribute__((noreturn));
void abort(void) __attribute__((noreturn));
int atexit(void (*fn)(void));

char *getenv(const char *name);
int setenv(const char *name, const char *value, int overwrite);
int unsetenv(const char *name);
int putenv(char *string);
int clearenv(void);

long strtol(const char *restrict s, char **restrict end, int base);
long long strtoll(const char *restrict s, char **restrict end, int base);
unsigned long strtoul(const char *restrict s, char **restrict end, int base);
unsigned long long strtoull(const char *restrict s, char **restrict end, int base);
int atoi(const char *s);
long atol(const char *s);
long long atoll(const char *s);

int abs(int v);
long labs(long v);
typedef struct { int quot, rem; } div_t;
typedef struct { long quot, rem; } ldiv_t;
typedef struct { long long quot, rem; } lldiv_t;
div_t div(int n, int d);
ldiv_t ldiv(long n, long d);
lldiv_t lldiv(long long n, long long d);
long long llabs(long long v);

void qsort(void *base, size_t n, size_t size, int (*cmp)(const void *, const void *));
void *bsearch(const void *key, const void *base, size_t n, size_t size, int (*cmp)(const void *, const void *));

int rand(void);
void srand(unsigned int seed);
long random(void);
// Temporary files (libc/src/tempfile.c)
int mkstemp(char *t);
int mkostemp(char *t, int flags);
int mkstemps(char *t, int suffix);
int mkostemps(char *t, int suffix, int flags);
char *mkdtemp(char *t);
char *mktemp(char *t);
void srandom(unsigned int seed);

int system(const char *cmd);

// Multibyte text: always UTF-8 (musl's, libc/src/wide)
#define MB_CUR_MAX 4
int mblen(const char *s, size_t n);
int mbtowc(wchar_t *restrict wc, const char *restrict s, size_t n);
int wctomb(char *s, wchar_t wc);
size_t mbstowcs(wchar_t *restrict ws, const char *restrict s, size_t wn);
size_t wcstombs(char *restrict s, const wchar_t *restrict ws, size_t n);

#ifdef __cplusplus
}
#endif

#endif

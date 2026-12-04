// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// <wchar.h> (2026-12-03, for the server stack's ports, PHP above all):
// wide characters as UTF-32, multibyte text always UTF-8. The functions are
// musl 1.2.5's (libc/src/wide, MIT). Not yet: wide stdio (fwprintf,
// fgetwc...), wcstol/wcstod, wcsftime, wcscoll/wcsxfrm.
#ifndef _WCHAR_H
#define _WCHAR_H

#include <stddef.h>
#include <stdint.h>

#ifndef __WINT_TYPE__
#define __WINT_TYPE__ unsigned int
#endif
typedef __WINT_TYPE__ wint_t;
#include <bits/types/mbstate_t.h>

// As C has <wchar.h> declare them (the wide stdio functions take FILE)
typedef struct _FILE FILE;
struct tm;

#define WEOF 0xffffffffU
#ifndef WCHAR_MIN
#define WCHAR_MIN (-1 - 0x7fffffff)
#define WCHAR_MAX 0x7fffffff
#endif

#ifdef __cplusplus
extern "C" {
#endif

wint_t btowc(int c);
int wctob(wint_t c);
int mbsinit(const mbstate_t *st);
size_t mbrlen(const char *restrict s, size_t n, mbstate_t *restrict st);
size_t mbrtowc(wchar_t *restrict wc, const char *restrict s, size_t n, mbstate_t *restrict st);
size_t wcrtomb(char *restrict s, wchar_t wc, mbstate_t *restrict st);
size_t mbsrtowcs(wchar_t *restrict ws, const char **restrict src, size_t wn, mbstate_t *restrict st);
size_t mbsnrtowcs(wchar_t *restrict ws, const char **restrict src, size_t n, size_t wn, mbstate_t *restrict st);
size_t wcsrtombs(char *restrict s, const wchar_t **restrict ws, size_t n, mbstate_t *restrict st);
size_t wcsnrtombs(char *restrict dst, const wchar_t **restrict wcs, size_t wn, size_t n, mbstate_t *restrict st);

size_t wcslen(const wchar_t *s);
size_t wcsnlen(const wchar_t *s, size_t n);
wchar_t *wcscpy(wchar_t *restrict d, const wchar_t *restrict s);
wchar_t *wcsncpy(wchar_t *restrict d, const wchar_t *restrict s, size_t n);
wchar_t *wcscat(wchar_t *restrict d, const wchar_t *restrict s);
wchar_t *wcsncat(wchar_t *restrict d, const wchar_t *restrict s, size_t n);
int wcscmp(const wchar_t *l, const wchar_t *r);
int wcsncmp(const wchar_t *l, const wchar_t *r, size_t n);
int wcscasecmp(const wchar_t *l, const wchar_t *r);
int wcsncasecmp(const wchar_t *l, const wchar_t *r, size_t n);
wchar_t *wcschr(const wchar_t *s, wchar_t c);
wchar_t *wcsrchr(const wchar_t *s, wchar_t c);
size_t wcscspn(const wchar_t *s, const wchar_t *c);
size_t wcsspn(const wchar_t *s, const wchar_t *c);
wchar_t *wcspbrk(const wchar_t *s, const wchar_t *b);
wchar_t *wcsstr(const wchar_t *restrict h, const wchar_t *restrict n);
wchar_t *wcswcs(const wchar_t *h, const wchar_t *n);
wchar_t *wcstok(wchar_t *restrict s, const wchar_t *restrict sep, wchar_t **restrict p);
wchar_t *wcsdup(const wchar_t *s);
wchar_t *wmemchr(const wchar_t *s, wchar_t c, size_t n);
int wmemcmp(const wchar_t *l, const wchar_t *r, size_t n);
wchar_t *wmemcpy(wchar_t *restrict d, const wchar_t *restrict s, size_t n);
wchar_t *wmemmove(wchar_t *d, const wchar_t *s, size_t n);
wchar_t *wmemset(wchar_t *d, wchar_t c, size_t n);
int wcwidth(wchar_t wc);

// Numbers, times, collation and formatting in wide text (2026-12-03, W3:
// libc++; libc/src/wide/wnarrow.c: done in UTF-8 by the narrow functions)
long wcstol(const wchar_t *restrict s, wchar_t **restrict end, int base);
unsigned long wcstoul(const wchar_t *restrict s, wchar_t **restrict end, int base);
long long wcstoll(const wchar_t *restrict s, wchar_t **restrict end, int base);
unsigned long long wcstoull(const wchar_t *restrict s, wchar_t **restrict end, int base);
float wcstof(const wchar_t *restrict s, wchar_t **restrict end);
double wcstod(const wchar_t *restrict s, wchar_t **restrict end);
long double wcstold(const wchar_t *restrict s, wchar_t **restrict end);
size_t wcsftime(wchar_t *restrict s, size_t n, const wchar_t *restrict fmt, const struct tm *restrict tm);
int wcscoll(const wchar_t *a, const wchar_t *b);
size_t wcsxfrm(wchar_t *restrict d, const wchar_t *restrict s, size_t n);
int swprintf(wchar_t *restrict s, size_t n, const wchar_t *restrict fmt, ...);
int vswprintf(wchar_t *restrict s, size_t n, const wchar_t *restrict fmt, __builtin_va_list ap);
// Wide characters on streams (UTF-8 in the file)
wint_t fgetwc(FILE *f);
wint_t getwc(FILE *f);
wint_t getwchar(void);
wint_t ungetwc(wint_t c, FILE *f);
wint_t fputwc(wchar_t c, FILE *f);
wint_t putwc(wchar_t c, FILE *f);
wint_t putwchar(wchar_t c);
wchar_t *fgetws(wchar_t *restrict s, int n, FILE *restrict f);
int fputws(const wchar_t *restrict s, FILE *restrict f);
int fwide(FILE *f, int mode);
int wcswidth(const wchar_t *wcs, size_t n);

#ifdef __cplusplus
}
#endif

#endif

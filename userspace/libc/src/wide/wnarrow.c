// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// Wide-text functions done by the narrow ones (2026-12-03, W3: libc++'s
// std::stol, to_wstring, wide streams and the like). Numbers' and
// formats' syntax is ASCII, so the wide text is turned into UTF-8, the
// narrow function does the work, and its result comes back as wide text:
//
// - wcstol and the others: the ASCII start of the string (a number never
//   goes past it) converted by strtol's like; the end pointer counts the
//   same characters in the wide string;
// - swprintf/vswprintf: the format in UTF-8 through vsnprintf, the output
//   back to wide characters (%ls and %lc take wide arguments as usual);
// - wcsftime through strftime; wcscoll and wcsxfrm in code point order
//   (the C locale's);
// - fgetwc, fputwc and the rest: UTF-8 in the file.

#include <errno.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <wchar.h>

// The ASCII start of s (at most cap - 1 characters) in buf
static size_t ascii_prefix(const wchar_t *s, char *buf, size_t cap) {
    size_t n = 0;
    while (n + 1 < cap && s[n] > 0 && s[n] < 0x80) {
        buf[n] = (char)s[n];
        n++;
    }
    buf[n] = 0;
    return n;
}

#define WCSTO(name, type, narrow)                                                       \
    type name(const wchar_t *restrict s, wchar_t **restrict end, int base) {            \
        char buf[256];                                                                  \
        ascii_prefix(s, buf, sizeof buf);                                               \
        char *e;                                                                        \
        type v = narrow(buf, &e, base);                                                 \
        if (end) *end = (wchar_t *)s + (e - buf);                                       \
        return v;                                                                       \
    }
WCSTO(wcstol, long, strtol)
WCSTO(wcstoul, unsigned long, strtoul)
WCSTO(wcstoll, long long, strtoll)
WCSTO(wcstoull, unsigned long long, strtoull)

#define WCSTOF(name, type, narrow)                                                      \
    type name(const wchar_t *restrict s, wchar_t **restrict end) {                      \
        char buf[512];                                                                  \
        ascii_prefix(s, buf, sizeof buf);                                               \
        char *e;                                                                        \
        type v = narrow(buf, &e);                                                       \
        if (end) *end = (wchar_t *)s + (e - buf);                                       \
        return v;                                                                       \
    }
WCSTOF(wcstof, float, strtof)
WCSTOF(wcstod, double, strtod)
WCSTOF(wcstold, long double, strtold)

// A wide string as UTF-8 (malloc'd), or 0
static char *to_utf8(const wchar_t *w) {
    mbstate_t st;
    memset(&st, 0, sizeof st);
    const wchar_t *p = w;
    size_t n = wcsrtombs(0, &p, 0, &st);
    if (n == (size_t)-1) return 0;
    char *s = malloc(n + 1);
    if (!s) return 0;
    p = w;
    memset(&st, 0, sizeof st);
    wcsrtombs(s, &p, n + 1, &st);
    s[n] = 0;
    return s;
}

// UTF-8 into s (at most n wide characters with the 0); the count, or -1
// if it did not fit
static int from_utf8(wchar_t *s, size_t n, const char *u) {
    mbstate_t st;
    memset(&st, 0, sizeof st);
    const char *p = u;
    size_t k = mbsrtowcs(s, &p, n, &st);
    if (k == (size_t)-1) return -1;
    if (k >= n) {
        if (n) s[n - 1] = 0;
        return -1;
    }
    return (int)k;
}

int vswprintf(wchar_t *restrict s, size_t n, const wchar_t *restrict fmt, va_list ap) {
    char *f = to_utf8(fmt);
    if (!f) return -1;
    va_list c;
    va_copy(c, ap);
    int len = vsnprintf(0, 0, f, c);
    va_end(c);
    if (len < 0) {
        free(f);
        return -1;
    }
    char *out = malloc((size_t)len + 1);
    if (!out) {
        free(f);
        return -1;
    }
    vsnprintf(out, (size_t)len + 1, f, ap);
    free(f);
    int r = from_utf8(s, n, out);
    free(out);
    if (r < 0) errno = EOVERFLOW;
    return r;
}

int swprintf(wchar_t *restrict s, size_t n, const wchar_t *restrict fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    int r = vswprintf(s, n, fmt, ap);
    va_end(ap);
    return r;
}

size_t wcsftime(wchar_t *restrict s, size_t n, const wchar_t *restrict fmt, const struct tm *restrict tm) {
    char *f = to_utf8(fmt);
    if (!f) return 0;
    char out[1024];
    size_t k = strftime(out, sizeof out, f, tm);
    free(f);
    if (!k && *fmt) return 0;
    int r = from_utf8(s, n, out);
    return r < 0 ? 0 : (size_t)r;
}

int wcscoll(const wchar_t *a, const wchar_t *b) { return wcscmp(a, b); }

size_t wcsxfrm(wchar_t *restrict d, const wchar_t *restrict s, size_t n) {
    size_t l = wcslen(s);
    if (n) {
        size_t k = l < n - 1 ? l : n - 1;
        wmemcpy(d, s, k);
        d[k] = 0;
    }
    return l;
}

wint_t fgetwc(FILE *f) {
    mbstate_t st;
    memset(&st, 0, sizeof st);
    for (;;) {
        int c = getc(f);
        if (c == EOF) return WEOF;
        char b = (char)c;
        wchar_t w;
        size_t r = mbrtowc(&w, &b, 1, &st);
        if (r == (size_t)-2) continue;
        if (r == (size_t)-1) {
            errno = EILSEQ;
            return WEOF;
        }
        return (wint_t)w;
    }
}
wint_t getwc(FILE *f) { return fgetwc(f); }

// Back onto the stream: a stream takes back one byte, so ASCII only
// (others give WEOF)
wint_t ungetwc(wint_t c, FILE *f) {
    if (c == WEOF || c >= 0x80) return WEOF;
    return ungetc((int)c, f) == EOF ? WEOF : c;
}

wint_t fputwc(wchar_t c, FILE *f) {
    char b[8];
    mbstate_t st;
    memset(&st, 0, sizeof st);
    size_t n = wcrtomb(b, c, &st);
    if (n == (size_t)-1) {
        errno = EILSEQ;
        return WEOF;
    }
    return fwrite(b, 1, n, f) == n ? (wint_t)c : WEOF;
}
wint_t putwc(wchar_t c, FILE *f) { return fputwc(c, f); }
wint_t putwchar(wchar_t c) { return fputwc(c, stdout); }

wchar_t *fgetws(wchar_t *restrict s, int n, FILE *restrict f) {
    int i = 0;
    while (i < n - 1) {
        wint_t c = fgetwc(f);
        if (c == WEOF) break;
        s[i++] = (wchar_t)c;
        if (c == L'\n') break;
    }
    if (!i) return 0;
    s[i] = 0;
    return s;
}

int fputws(const wchar_t *restrict s, FILE *restrict f) {
    for (; *s; s++)
        if (fputwc(*s, f) == WEOF) return -1;
    return 0;
}

// Streams have no orientation: any may take bytes and wide characters
int fwide(FILE *f, int mode) {
    (void)f;
    return mode;
}

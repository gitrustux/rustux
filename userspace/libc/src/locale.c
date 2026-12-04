// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// POSIX 2008 locale objects and message catalogues (2026-12-03, W3: what
// libc++ needs). Rustux has one locale: C, with UTF-8 text (MB_CUR_MAX 4).
// newlocale gives it for "C", "POSIX", "", "C.UTF-8" and any name ending
// in .UTF-8 or .utf8 (so a program asking for its user's "en_US.UTF-8"
// works, in the C locale's conventions), and fails with ENOENT for other
// names. The _l functions are the plain ones.

#include <ctype.h>
#include <stdlib.h>
#include <errno.h>
#include <locale.h>
#include <nl_types.h>
#include <string.h>
#include <strings.h>
#include <time.h>
#include <wctype.h>

struct __locale_struct { int unused; };
static struct __locale_struct the_locale;
static _Thread_local locale_t current = LC_GLOBAL_LOCALE;

static int known(const char *name) {
    if (!name) return 0;
    if (!*name || !strcmp(name, "C") || !strcmp(name, "POSIX")) return 1;
    const char *dot = strchr(name, '.');
    return dot && (!strcasecmp(dot + 1, "UTF-8") || !strcasecmp(dot + 1, "utf8"));
}

locale_t newlocale(int mask, const char *name, locale_t base) {
    (void)base;
    if (mask & ~LC_ALL_MASK) return errno = EINVAL, (locale_t)0;
    if (!known(name)) return errno = ENOENT, (locale_t)0;
    return &the_locale;
}
locale_t duplocale(locale_t l) { (void)l; return &the_locale; }
void freelocale(locale_t l) { (void)l; }
locale_t uselocale(locale_t l) {
    locale_t old = current;
    if (l) current = l;
    return old;
}

#define CT(name) int name##_l(int c, locale_t l) { (void)l; return name(c); }
CT(isalnum) CT(isalpha) CT(isblank) CT(iscntrl) CT(isdigit) CT(isgraph) CT(islower) CT(isprint)
CT(ispunct) CT(isspace) CT(isupper) CT(isxdigit) CT(tolower) CT(toupper)
#define WCT(name) int name##_l(wint_t c, locale_t l) { (void)l; return name(c); }
WCT(iswalnum) WCT(iswalpha) WCT(iswblank) WCT(iswcntrl) WCT(iswdigit) WCT(iswgraph) WCT(iswlower)
WCT(iswprint) WCT(iswpunct) WCT(iswspace) WCT(iswupper) WCT(iswxdigit)
int iswctype_l(wint_t c, wctype_t t, locale_t l) { (void)l; return iswctype(c, t); }
wctype_t wctype_l(const char *name, locale_t l) { (void)l; return wctype(name); }
wint_t towlower_l(wint_t c, locale_t l) { (void)l; return towlower(c); }
wint_t towupper_l(wint_t c, locale_t l) { (void)l; return towupper(c); }
int strcoll_l(const char *a, const char *b, locale_t l) { (void)l; return strcoll(a, b); }
size_t strxfrm_l(char *restrict d, const char *restrict s, size_t n, locale_t l) { (void)l; return strxfrm(d, s, n); }
int wcscoll_l(const wchar_t *a, const wchar_t *b, locale_t l) { (void)l; return wcscoll(a, b); }
size_t wcsxfrm_l(wchar_t *restrict d, const wchar_t *restrict s, size_t n, locale_t l) { (void)l; return wcsxfrm(d, s, n); }
size_t strftime_l(char *restrict s, size_t max, const char *restrict fmt, const struct tm *restrict tm, locale_t l) {
    (void)l;
    return strftime(s, max, fmt, tm);
}

nl_catd catopen(const char *name, int flag) { (void)name; (void)flag; errno = ENOENT; return (nl_catd)-1; }
char *catgets(nl_catd cat, int set, int msg, const char *s) { (void)cat; (void)set; (void)msg; return (char *)s; }
int catclose(nl_catd cat) { (void)cat; return 0; }

float strtof_l(const char *restrict s, char **restrict end, locale_t l) { (void)l; return strtof(s, end); }
double strtod_l(const char *restrict s, char **restrict end, locale_t l) { (void)l; return strtod(s, end); }
long double strtold_l(const char *restrict s, char **restrict end, locale_t l) { (void)l; return strtold(s, end); }

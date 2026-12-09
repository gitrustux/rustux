// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// termcap with one entry, xterm's (ports/termcap/recipe.sh)

#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>
#include "termcap.h"

char PC, *UP, *BC;
short ospeed;

static const char *const strs[][2] = {
    { "cl", "\033[H\033[2J" }, { "cd", "\033[J" }, { "ce", "\033[K" }, { "cm", "\033[%i%d;%dH" },
    { "ho", "\033[H" }, { "cr", "\r" }, { "le", "\b" }, { "nd", "\033[C" }, { "up", "\033[A" },
    { "do", "\n" }, { "nw", "\r\n" }, { "bl", "\007" }, { "vb", "\033[?5h\033[?5l" },
    { "dc", "\033[P" }, { "DC", "\033[%dP" }, { "ic", "\033[@" }, { "IC", "\033[%d@" },
    { "al", "\033[L" }, { "dl", "\033[M" }, { "LE", "\033[%dD" }, { "RI", "\033[%dC" },
    { "UP", "\033[%dA" }, { "DO", "\033[%dB" }, { "ch", "\033[%i%dG" },
    { "so", "\033[7m" }, { "se", "\033[27m" }, { "us", "\033[4m" }, { "ue", "\033[24m" },
    { "md", "\033[1m" }, { "me", "\033[m" }, { "mr", "\033[7m" },
    { "vi", "\033[?25l" }, { "ve", "\033[?25h" }, { "vs", "\033[?25h" },
    { "ks", "\033[?1h\033=" }, { "ke", "\033[?1l\033>" },
    { "kl", "\033OD" }, { "kr", "\033OC" }, { "ku", "\033OA" }, { "kd", "\033OB" },
    { "kh", "\033OH" }, { "@7", "\033OF" }, { "kD", "\033[3~" }, { "kI", "\033[2~" },
    { "kP", "\033[5~" }, { "kN", "\033[6~" }, { "kb", "\177" },
};

static const char *const flags[] = { "am", "km", "mi", "ms", "xn", "bs" };

int tgetent(char *bp, const char *name) {
    (void)name;
    if (bp) strcpy(bp, "xterm");
    return 1;
}

int tgetflag(const char *id) {
    for (size_t i = 0; i < sizeof flags / sizeof *flags; i++) {
        if (!strncmp(id, flags[i], 2)) return 1;
    }
    return 0;
}

int tgetnum(const char *id) {
    struct winsize w;
    int have = ioctl(1, TIOCGWINSZ, &w) == 0 && w.ws_col && w.ws_row;
    if (!strncmp(id, "co", 2)) return have ? w.ws_col : 80;
    if (!strncmp(id, "li", 2)) return have ? w.ws_row : 24;
    if (!strncmp(id, "it", 2)) return 8;
    if (!strncmp(id, "Co", 2)) return 8;
    return -1;
}

char *tgetstr(const char *id, char **area) {
    for (size_t i = 0; i < sizeof strs / sizeof *strs; i++) {
        if (strncmp(id, strs[i][0], 2)) continue;
        const char *v = strs[i][1];
        if (area && *area) {
            char *r = *area;
            strcpy(r, v);
            *area += strlen(v) + 1;
            return r;
        }
        return (char *)v;
    }
    return 0;
}

// %d (decimal), %i (one-based), %% only: what the entry above uses; the
// first parameter is the row, as termcap's cm has it
char *tgoto(const char *cap, int col, int row) {
    static char out[64];
    int args[2] = { row, col }, n = 0;
    size_t o = 0;
    if (!cap) return "OOPS";
    for (const char *p = cap; *p && o < sizeof out - 12; p++) {
        if (*p != '%') { out[o++] = *p; continue; }
        p++;
        if (*p == 'i') { args[0]++; args[1]++; }
        else if (*p == 'd') o += (size_t)snprintf(out + o, sizeof out - o, "%d", args[n++ & 1]);
        else if (*p == '%') out[o++] = '%';
        else if (!*p) break;
    }
    // (one parameter: a count, which is col for LE, RI, DC...)
    if (n == 1 && strstr(cap, "%d") && !strchr(strchr(cap, '%') + 1, '%')) {
        o = 0;
        for (const char *p = cap; *p && o < sizeof out - 12; p++) {
            if (*p != '%') { out[o++] = *p; continue; }
            p++;
            if (*p == 'd') o += (size_t)snprintf(out + o, sizeof out - o, "%d", col);
            else if (*p == '%') out[o++] = '%';
        }
    }
    out[o] = 0;
    return out;
}

int tputs(const char *str, int affcnt, int (*putc_fn)(int)) {
    (void)affcnt;
    if (!str) return -1;
    // (a leading padding count is skipped)
    while (*str >= '0' && *str <= '9') str++;
    if (*str == '*') str++;
    for (; *str; str++) putc_fn((unsigned char)*str);
    return 0;
}

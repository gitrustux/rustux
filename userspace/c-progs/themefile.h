// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// Theme files (2026-11-25): /usr/share/rustica/themes/NAME.theme and a
// user's own ~/.config/rustica/themes/NAME.theme, key=#RRGGBB lines with
// the semantic tokens below and ansi0-ansi15 (docs/SESSION.md "Themes");
// and those of installed mods, /mods/ID/themes/NAME.theme (0.2.62, P1,
// docs/MODS.md), after the system's.
// The compositor, `theme` and login read them here; rustica-ui reads the
// same files (ui.rs).

#ifndef THEMEFILE_H
#define THEMEFILE_H

#include <ctype.h>
#include <dirent.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

enum {
    TH_BG, TH_SURFACE, TH_RAISED, TH_HOVER, TH_BORDER, TH_TEXT, TH_MUTED, TH_PRIMARY, TH_PRIMARY_HOVER,
    TH_ACCENT, TH_SELECTION, TH_SUCCESS, TH_WARNING, TH_DANGER, TH_INFO, TH_TASKBAR, TH_FOX, TH_FOX_END, TH_N
};
static const char *const theme_tokens[TH_N] = {
    "bg", "surface", "surface-raised", "surface-hover", "border", "text", "text-muted", "primary", "primary-hover",
    "accent", "selection", "success", "warning", "danger", "info", "taskbar", "fox", "fox-end",
};

typedef struct {
    char name[16];  // its id (the file's name)
    char label[33]; // name= in the file
    uint32_t c[TH_N];
    uint32_t ansi[16];
} theme_t;

#define THEME_DIR "/usr/share/rustica/themes"

// Rustica: what a theme file lacks comes from it
static const theme_t theme_base = {
    "rustica", "Rustica",
    { 0x101010, 0x202024, 0x2B292B, 0x383438, 0x49302A, 0xFFFFFF, 0x858585, 0xFF6500, 0xFF812B, 0xD71920, 0x57230F,
      0x55C878, 0xFFB347, 0xFF3333, 0x65BDEB, 0x151416, 0xFF6500, 0xFF6500 },
    { 0x2B292B, 0xFF3333, 0x55C878, 0xFFB347, 0x65BDEB, 0xD96BA0, 0x5FC4C4, 0xE8E2DC, 0x858585, 0xFF5A5F, 0x8BE0A4,
      0xFFD08A, 0x8FD3F5, 0xF08CC0, 0x8AE0E0, 0xFFFFFF },
};

// BlackFox, the default (2026-12-02), should its file be missing
static const theme_t theme_builtin = {
    "blackfox", "BlackFox",
    { 0x1B1B1F, 0x242428, 0x2D2D32, 0x37373D, 0x3A3A41, 0xF8F8F2, 0xA3A3AD, 0xBD93F9, 0xD0ADFF, 0xFF79C6, 0x3D2C63,
      0x50FA7B, 0xF1FA8C, 0xFF5555, 0x8BE9FD, 0x131316, 0xE040FB, 0x29B6F6 },
    { 0x242428, 0xFF5555, 0x50FA7B, 0xF1FA8C, 0xBD93F9, 0xFF79C6, 0x8BE9FD, 0xF8F8F2, 0x6E6A86, 0xFF6E6E, 0x69FF94,
      0xFFFFA5, 0xD6ACFF, 0xFF92DF, 0xA4FFFF, 0xFFFFFF },
};

// A name a theme may have: a-z, 0-9 and -, at most 15
__attribute__((unused)) static int theme_name_ok(const char *n) {
    if (!n[0] || strlen(n) > 15) return 0;
    for (; *n; n++)
        if (!(islower((unsigned char)*n) || isdigit((unsigned char)*n) || *n == '-')) return 0;
    return 1;
}

// A file's text into t (tokens it lacks stay Rustica's; a fox it lacks is
// its primary colour, in one: a user's theme from before 2026-12-02)
__attribute__((unused)) static void theme_parse(theme_t *t, const char *name, const char *text) {
    *t = theme_base;
    int fox = 0, fox_end = 0;
    snprintf(t->name, sizeof t->name, "%s", name);
    snprintf(t->label, sizeof t->label, "%s", name);
    const char *p = text;
    while (*p) {
        const char *e = strchr(p, '\n');
        size_t n = e ? (size_t)(e - p) : strlen(p);
        char line[96];
        if (n < sizeof line) {
            memcpy(line, p, n);
            line[n] = 0;
            char *eq = strchr(line, '=');
            if (line[0] != '#' && eq) {
                *eq = 0;
                char *v = eq + 1;
                while (*v == ' ') v++;
                if (!strcmp(line, "name")) {
                    if (*v) snprintf(t->label, sizeof t->label, "%s", v);
                } else {
                    if (*v == '#') v++;
                    char *end;
                    unsigned long c = strtoul(v, &end, 16);
                    if (end - v == 6) {
                        for (int i = 0; i < TH_N; i++)
                            if (!strcmp(line, theme_tokens[i])) {
                                t->c[i] = (uint32_t)c;
                                fox |= i == TH_FOX;
                                fox_end |= i == TH_FOX_END;
                            }
                        if (!strncmp(line, "ansi", 4) && isdigit((unsigned char)line[4])) {
                            int i = atoi(line + 4);
                            if (i >= 0 && i < 16) t->ansi[i] = (uint32_t)c;
                        }
                    }
                }
            }
        }
        p += n;
        if (*p) p++;
    }
    if (!fox) t->c[TH_FOX] = t->c[TH_PRIMARY];
    if (!fox_end) t->c[TH_FOX_END] = t->c[TH_FOX];
}

// Read a theme file from fd (closed) into t; 0, or -1
__attribute__((unused)) static int theme_read_fd(theme_t *t, const char *name, int fd) {
    if (fd < 0) return -1;
    char buf[4096];
    ssize_t n = 0, r;
    while (n < (ssize_t)sizeof buf - 1 && (r = read(fd, buf + n, sizeof buf - 1 - (size_t)n)) > 0) n += r;
    close(fd);
    if (n <= 0) return -1;
    buf[n] = 0;
    theme_parse(t, name, buf);
    return 0;
}

#define THEME_MODS "/mods"

// The mods' themes, in the order of their IDs: f(path, name, arg) for
// each; stops when it returns non-zero, which it returns
__attribute__((unused)) static int theme_each_mod(int (*f)(const char *, const char *, void *), void *arg) {
    DIR *d = opendir(THEME_MODS);
    if (!d) return 0;
    char ids[64][128];
    int n = 0;
    struct dirent *e;
    while ((e = readdir(d)) && n < 64)
        if (e->d_name[0] != '.' && strlen(e->d_name) < sizeof ids[0]) snprintf(ids[n++], sizeof ids[0], "%s", e->d_name);
    closedir(d);
    for (int i = 1; i < n; i++)
        for (int j = i; j > 0 && strcmp(ids[j - 1], ids[j]) > 0; j--) {
            char tmp[128];
            memcpy(tmp, ids[j], sizeof tmp);
            memcpy(ids[j], ids[j - 1], sizeof tmp);
            memcpy(ids[j - 1], tmp, sizeof tmp);
        }
    for (int i = 0; i < n; i++) {
        char dir[200];
        snprintf(dir, sizeof dir, THEME_MODS "/%s/themes", ids[i]);
        DIR *t = opendir(dir);
        if (!t) continue;
        int r = 0;
        while (!r && (e = readdir(t))) {
            size_t l = strlen(e->d_name);
            if (l <= 6 || l - 6 >= 32 || strcmp(e->d_name + l - 6, ".theme")) continue;
            char name[32], path[300];
            snprintf(name, sizeof name, "%.*s", (int)(l - 6), e->d_name);
            if (!theme_name_ok(name)) continue;
            snprintf(path, sizeof path, "%s/%s", dir, e->d_name);
            r = f(path, name, arg);
        }
        closedir(t);
        if (r) return r;
    }
    return 0;
}

struct theme_mod_find { const char *name; char path[300]; };
static int theme_mod_match(const char *path, const char *name, void *arg) {
    struct theme_mod_find *w = arg;
    if (strcmp(name, w->name)) return 0;
    snprintf(w->path, sizeof w->path, "%s", path);
    return 1;
}

// The system's theme of that name, else an installed mod's; -1 if there
// is none
__attribute__((unused)) static int theme_load_system(theme_t *t, const char *name) {
    if (!theme_name_ok(name)) return -1;
    char path[128];
    snprintf(path, sizeof path, THEME_DIR "/%s.theme", name);
    if (theme_read_fd(t, name, open(path, O_RDONLY)) == 0) return 0;
    struct theme_mod_find w = { name, "" };
    if (!theme_each_mod(theme_mod_match, &w)) return -1;
    return theme_read_fd(t, name, open(w.path, O_RDONLY));
}

// t as a file's text into out; its length
__attribute__((unused)) static int theme_text(const theme_t *t, char *out, size_t size) {
    int k = snprintf(out, size, "name=%s\n", t->label);
    for (int i = 0; i < TH_N && k < (int)size; i++) k += snprintf(out + k, size - (size_t)k, "%s=#%06X\n", theme_tokens[i], t->c[i]);
    for (int i = 0; i < 16 && k < (int)size; i++) k += snprintf(out + k, size - (size_t)k, "ansi%d=#%06X\n", i, t->ansi[i]);
    return k < (int)size ? k : (int)size - 1;
}

#endif

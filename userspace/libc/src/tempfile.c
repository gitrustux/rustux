// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// Temporary files (2026-12-03, for PHP and the server stack): mkstemp,
// mkstemps, mkdtemp, mktemp, tmpfile. The X's become letters and digits
// from getrandom; a name taken is tried again (100 times).

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/random.h>
#include <sys/stat.h>
#include <unistd.h>

static const char letters[] = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

// The six X's before the suffix replaced; 0, or -1 (EINVAL) if they are not there
static int fill(char *t, int suffix) {
    size_t l = strlen(t);
    if (suffix < 0 || l < 6 + (size_t)suffix) return errno = EINVAL, -1;
    char *x = t + l - suffix - 6;
    if (memcmp(x, "XXXXXX", 6)) return errno = EINVAL, -1;
    unsigned char r[6];
    getrandom(r, sizeof r, 0);
    for (int i = 0; i < 6; i++) x[i] = letters[r[i] % (sizeof letters - 1)];
    return 0;
}

int mkostemps(char *t, int suffix, int flags) {
    for (int tries = 0; tries < 100; tries++) {
        if (fill(t, suffix) < 0) return -1;
        int fd = open(t, O_RDWR | O_CREAT | O_EXCL | (flags & ~O_ACCMODE), 0600);
        if (fd >= 0 || errno != EEXIST) return fd;
        memset(t + strlen(t) - suffix - 6, 'X', 6);
    }
    errno = EEXIST;
    return -1;
}
int mkstemps(char *t, int suffix) { return mkostemps(t, suffix, 0); }
int mkstemp(char *t) { return mkostemps(t, 0, 0); }
int mkostemp(char *t, int flags) { return mkostemps(t, 0, flags); }

char *mkdtemp(char *t) {
    for (int tries = 0; tries < 100; tries++) {
        if (fill(t, 0) < 0) return 0;
        if (mkdir(t, 0700) == 0) return t;
        if (errno != EEXIST) return 0;
        memset(t + strlen(t) - 6, 'X', 6);
    }
    return 0;
}

// The name only (another program may take it before it is used)
char *mktemp(char *t) {
    for (int tries = 0; tries < 100; tries++) {
        if (fill(t, 0) < 0) { if (*t) *t = 0; return t; }
        struct stat st;
        if (stat(t, &st) < 0 && errno == ENOENT) return t;
        memset(t + strlen(t) - 6, 'X', 6);
    }
    *t = 0;
    return t;
}

// A file in $TMPDIR (else /tmp) removed from its folder at once
FILE *tmpfile(void) {
    const char *d = getenv("TMPDIR");
    if (!d || !*d) d = "/tmp";
    char path[4096];
    if (snprintf(path, sizeof path, "%s/tmpfileXXXXXX", d) >= (int)sizeof path) return errno = ENAMETOOLONG, (FILE *)0;
    int fd = mkstemp(path);
    if (fd < 0) return 0;
    unlink(path);
    FILE *f = fdopen(fd, "w+");
    if (!f) close(fd);
    return f;
}

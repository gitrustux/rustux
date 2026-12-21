// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// Buffered streams on file descriptors. stdout is line-buffered on the
// console and fully buffered otherwise; stderr is unbuffered. Reading and
// writing the same stream without fflush in between is not supported.
//
// Locking (2026-12-21, POSIX's flockfile): each stream has a recursive
// lock; every function takes it once for the whole call (a printf's line
// comes out whole when threads print at once), and flockfile holds it
// across several. The _unlocked forms (getc_unlocked, putc_unlocked, ...)
// take none, for a caller that holds it. In a fork's child every stream
// is unlocked again (only the forking thread exists there); at exit a
// stream another thread holds is not waited for.

#include "libc.h"
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

struct _FILE {
    int fd;
    int mode;           // _IOFBF, _IOLBF, _IONBF
    int eof, err;
    int ungot;          // pushed-back character or -1
    char *buf;
    size_t size;
    size_t wlen;        // bytes waiting to be written
    size_t rpos, rlen;  // read buffer window
    char own[BUFSIZ];
    pthread_mutex_t lock;  // recursive: flockfile and every call
    struct _FILE *next;  // list of open streams (for fflush(NULL) and exit)
};

static FILE files[3];
FILE *stdin = &files[0], *stdout = &files[1], *stderr = &files[2];
static FILE *opened; // streams from fopen/fdopen
static volatile int opened_lock;

static void init_lock(FILE *f) {
    pthread_mutexattr_t a;
    pthread_mutexattr_init(&a);
    pthread_mutexattr_settype(&a, PTHREAD_MUTEX_RECURSIVE);
    pthread_mutex_init(&f->lock, &a);
}

void flockfile(FILE *f) { pthread_mutex_lock(&f->lock); }
int ftrylockfile(FILE *f) { return pthread_mutex_trylock(&f->lock) ? -1 : 0; }
void funlockfile(FILE *f) { pthread_mutex_unlock(&f->lock); }

void __stdio_init(void) {
    for (int i = 0; i < 3; i++) {
        files[i].fd = i;
        files[i].ungot = -1;
        files[i].buf = files[i].own;
        files[i].size = BUFSIZ;
        init_lock(&files[i]);
    }
    stdin->mode = _IOLBF;
    stdout->mode = isatty(1) ? _IOLBF : _IOFBF;
    // Line by line into a pipe when asked (2026-12-10: devmgr reads its
    // drivers' output through one, for each driver's last lines and status)
    if (getenv("RX_STDOUT_LINES")) stdout->mode = _IOLBF;
    stderr->mode = _IONBF;
}

// A fork's child: the other threads are gone, and with them any lock
// they held
void __stdio_fork_child(void) {
    for (int i = 0; i < 3; i++) init_lock(&files[i]);
    for (FILE *f = opened; f; f = f->next) init_lock(f);
    opened_lock = 0;
}

int fflush_unlocked(FILE *f) {
    size_t done = 0;
    while (done < f->wlen) {
        ssize_t r = write(f->fd, f->buf + done, f->wlen - done);
        if (r <= 0) {
            f->err = 1;
            f->wlen = 0;
            return EOF;
        }
        done += (size_t)r;
    }
    f->wlen = 0;
    return 0;
}

// Every stream, each under its lock; at exit (wait 0) a stream another
// thread holds is left, rather than waited for for ever. The opened ones
// are never waited for: the list's lock is held meanwhile, and a thread
// holding such a stream might be opening another (it flushes its own)
static void flush_all(int wait) {
    FILE *std[3] = { stdout, stderr, 0 };
    for (int i = 0; std[i]; i++) {
        if (wait) flockfile(std[i]);
        else if (ftrylockfile(std[i])) continue;
        fflush_unlocked(std[i]);
        funlockfile(std[i]);
    }
    __lock(&opened_lock);
    for (FILE *f = opened; f; f = f->next) {
        if (ftrylockfile(f)) continue;
        fflush_unlocked(f);
        funlockfile(f);
    }
    __unlock(&opened_lock);
}

int fflush(FILE *f) {
    if (!f) {
        flush_all(1);
        return 0;
    }
    flockfile(f);
    int r = fflush_unlocked(f);
    funlockfile(f);
    return r;
}

void __stdio_flush_all(void) { flush_all(0); }

static int parse_mode(const char *mode) {
    int flags;
    switch (mode[0]) {
    case 'r': flags = O_RDONLY; break;
    case 'w': flags = O_WRONLY | O_CREAT | O_TRUNC; break;
    case 'a': flags = O_WRONLY | O_CREAT | O_APPEND; break;
    default: return -1;
    }
    if (strchr(mode, '+')) flags = (flags & ~O_ACCMODE) | O_RDWR;
    if (strchr(mode, 'x')) flags |= O_EXCL;
    return flags;
}

FILE *fdopen(int fd, const char *mode) {
    if (parse_mode(mode) < 0) { errno = EINVAL; return 0; }
    FILE *f = calloc(1, sizeof *f);
    if (!f) { errno = ENOMEM; return 0; }
    f->fd = fd;
    f->ungot = -1;
    f->buf = f->own;
    f->size = BUFSIZ;
    f->mode = isatty(fd) ? _IOLBF : _IOFBF;
    init_lock(f);
    __lock(&opened_lock);
    f->next = opened;
    opened = f;
    __unlock(&opened_lock);
    return f;
}

FILE *fopen(const char *restrict path, const char *restrict mode) {
    int flags = parse_mode(mode);
    if (flags < 0) { errno = EINVAL; return 0; }
    int fd = open(path, flags, 0644);
    if (fd < 0) return 0;
    FILE *f = fdopen(fd, mode);
    if (!f) close(fd);
    return f;
}

// (2026-12-09, SV3: MariaDB sends its error log to a file this way) The
// stream's descriptor stays the same: the new file is put in its place
// (dup2), so freopen(..., stderr) makes descriptor 2 the file too
FILE *freopen(const char *restrict path, const char *restrict mode, FILE *restrict f) {
    int flags = parse_mode(mode);
    if (flags < 0) { errno = EINVAL; return 0; }
    flockfile(f);
    fflush_unlocked(f);
    if (path) {
        int fd = open(path, flags, 0644);
        if (fd < 0) { funlockfile(f); fclose(f); return 0; }
        if (f->fd >= 0 && fd != f->fd) {
            if (dup2(fd, f->fd) < 0) { close(fd); funlockfile(f); fclose(f); return 0; }
            close(fd);
        } else {
            f->fd = fd;
        }
    }
    f->rpos = f->rlen = f->wlen = 0;
    f->ungot = -1;
    f->eof = f->err = 0;
    f->mode = isatty(f->fd) ? _IOLBF : _IOFBF;
    funlockfile(f);
    return f;
}

int fclose(FILE *f) {
    flockfile(f);
    int r = fflush_unlocked(f);
    if (close(f->fd) < 0) r = EOF;
    if (f >= files && f < files + 3) {
        f->fd = -1;
        funlockfile(f);
        return r;
    }
    funlockfile(f);
    __lock(&opened_lock);
    for (FILE **p = &opened; *p; p = &(*p)->next) {
        if (*p == f) { *p = f->next; break; }
    }
    __unlock(&opened_lock);
    pthread_mutex_destroy(&f->lock);
    free(f);
    return r;
}

long ftell(FILE *f) {
    flockfile(f);
    off_t pos = lseek(f->fd, 0, SEEK_CUR);
    long r = pos < 0 ? -1 : (long)(pos - (off_t)(f->rlen - f->rpos) + (off_t)f->wlen - (f->ungot >= 0 ? 1 : 0));
    funlockfile(f);
    return r;
}

int fseek(FILE *f, long offset, int whence) {
    flockfile(f);
    int r = -1;
    if (!fflush_unlocked(f)) {
        if (whence == SEEK_CUR) offset -= (long)(f->rlen - f->rpos) + (f->ungot >= 0 ? 1 : 0);
        f->rpos = f->rlen = 0;
        f->ungot = -1;
        if (lseek(f->fd, offset, whence) >= 0) {
            f->eof = 0;
            r = 0;
        }
    }
    funlockfile(f);
    return r;
}

// The off_t forms (off_t and long are both 64 bits here)
off_t ftello(FILE *f) { return (off_t)ftell(f); }
int fseeko(FILE *f, off_t offset, int whence) { return fseek(f, (long)offset, whence); }

void rewind(FILE *f) {
    flockfile(f);
    fseek(f, 0, SEEK_SET);
    f->err = 0;
    funlockfile(f);
}

int setvbuf(FILE *restrict f, char *restrict buf, int mode, size_t size) {
    flockfile(f);
    fflush_unlocked(f);
    f->mode = mode;
    if (buf && size) {
        f->buf = buf;
        f->size = size;
    }
    funlockfile(f);
    return 0;
}

void setbuf(FILE *restrict f, char *restrict buf) {
    setvbuf(f, buf, buf ? _IOFBF : _IONBF, BUFSIZ);
}

size_t fwrite_unlocked(const void *restrict p, size_t size, size_t n, FILE *restrict f) {
    size_t total = size * n;
    if (!total) return 0;
    const char *s = p;
    if (f->mode == _IONBF) {
        if (fflush_unlocked(f)) return 0;
        size_t done = 0;
        while (done < total) {
            ssize_t r = write(f->fd, s + done, total - done);
            if (r <= 0) { f->err = 1; break; }
            done += (size_t)r;
        }
        return done / size;
    }
    for (size_t i = 0; i < total; i++) {
        f->buf[f->wlen++] = s[i];
        if (f->wlen == f->size || (f->mode == _IOLBF && s[i] == '\n')) {
            if (fflush_unlocked(f)) return i / size;
        }
    }
    return n;
}

size_t fwrite(const void *restrict p, size_t size, size_t n, FILE *restrict f) {
    flockfile(f);
    size_t r = fwrite_unlocked(p, size, n, f);
    funlockfile(f);
    return r;
}

int fputc_unlocked(int c, FILE *f) {
    unsigned char ch = (unsigned char)c;
    return fwrite_unlocked(&ch, 1, 1, f) == 1 ? ch : EOF;
}
int putc_unlocked(int c, FILE *f) { return fputc_unlocked(c, f); }
int putchar_unlocked(int c) { return fputc_unlocked(c, stdout); }

int fputc(int c, FILE *f) {
    flockfile(f);
    int r = fputc_unlocked(c, f);
    funlockfile(f);
    return r;
}
int putc(int c, FILE *f) { return fputc(c, f); }
int putchar(int c) { return fputc(c, stdout); }

int fputs_unlocked(const char *restrict s, FILE *restrict f) {
    size_t n = strlen(s);
    return fwrite_unlocked(s, 1, n, f) == n ? 0 : EOF;
}

int fputs(const char *restrict s, FILE *restrict f) {
    flockfile(f);
    int r = fputs_unlocked(s, f);
    funlockfile(f);
    return r;
}

int puts(const char *s) {
    flockfile(stdout);
    int r = fputs_unlocked(s, stdout) == EOF || fputc_unlocked('\n', stdout) == EOF ? EOF : 0;
    funlockfile(stdout);
    return r;
}

int __format(void (*out)(void *, const char *, size_t), void *ctx, const char *fmt, va_list ap);

static void file_sink(void *ctx, const char *s, size_t n) {
    fwrite_unlocked(s, 1, n, (FILE *)ctx);
}

int vfprintf(FILE *restrict f, const char *restrict fmt, va_list ap) {
    flockfile(f);
    int r = __format(file_sink, f, fmt, ap);
    funlockfile(f);
    return r;
}

int vprintf(const char *restrict fmt, va_list ap) {
    return vfprintf(stdout, fmt, ap);
}

int fprintf(FILE *restrict f, const char *restrict fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    int r = vfprintf(f, fmt, ap);
    va_end(ap);
    return r;
}

int printf(const char *restrict fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    int r = vfprintf(stdout, fmt, ap);
    va_end(ap);
    return r;
}

// Reading

int fgetc_unlocked(FILE *f) {
    if (f->ungot >= 0) {
        int c = f->ungot;
        f->ungot = -1;
        return c;
    }
    if (f->rpos >= f->rlen) {
        if (f->eof) return EOF;
        // Reading from the console: flush pending output first (prompts)
        // (tried, not waited for: a thread holding stdout may be reading)
        if (f == stdin && !ftrylockfile(stdout)) {
            fflush_unlocked(stdout);
            funlockfile(stdout);
        }
        if (f->wlen) fflush_unlocked(f);
        ssize_t r = read(f->fd, f->buf, f->size);
        if (r <= 0) {
            if (r < 0) f->err = 1; else f->eof = 1;
            return EOF;
        }
        f->rpos = 0;
        f->rlen = (size_t)r;
    }
    return (unsigned char)f->buf[f->rpos++];
}
int getc_unlocked(FILE *f) { return fgetc_unlocked(f); }
int getchar_unlocked(void) { return fgetc_unlocked(stdin); }

int fgetc(FILE *f) {
    flockfile(f);
    int c = fgetc_unlocked(f);
    funlockfile(f);
    return c;
}
int getc(FILE *f) { return fgetc(f); }
int getchar(void) { return fgetc(stdin); }

int ungetc(int c, FILE *f) {
    flockfile(f);
    if (c == EOF || f->ungot >= 0) {
        funlockfile(f);
        return EOF;
    }
    f->ungot = (unsigned char)c;
    f->eof = 0;
    funlockfile(f);
    return c;
}

char *fgets_unlocked(char *restrict s, int n, FILE *restrict f) {
    int i = 0;
    if (n <= 0) return 0;
    while (i < n - 1) {
        int c = fgetc_unlocked(f);
        if (c == EOF) break;
        s[i++] = (char)c;
        if (c == '\n') break;
    }
    if (i == 0) return 0;
    s[i] = 0;
    return s;
}

char *fgets(char *restrict s, int n, FILE *restrict f) {
    flockfile(f);
    char *r = fgets_unlocked(s, n, f);
    funlockfile(f);
    return r;
}

size_t fread_unlocked(void *restrict p, size_t size, size_t n, FILE *restrict f) {
    size_t total = size * n, i = 0;
    char *d = p;
    for (; i < total; i++) {
        int c = fgetc_unlocked(f);
        if (c == EOF) break;
        d[i] = (char)c;
    }
    return size ? i / size : 0;
}

size_t fread(void *restrict p, size_t size, size_t n, FILE *restrict f) {
    flockfile(f);
    size_t r = fread_unlocked(p, size, n, f);
    funlockfile(f);
    return r;
}

static ssize_t getdelim_unlocked(char **restrict line, size_t *restrict cap, int delim, FILE *restrict f) {
    size_t len = 0;
    if (!*line || !*cap) {
        *cap = 128;
        if (!(*line = malloc(*cap))) { errno = ENOMEM; return -1; }
    }
    for (;;) {
        int c = fgetc_unlocked(f);
        if (c == EOF) break;
        if (len + 2 > *cap) {
            size_t nc = *cap * 2;
            char *nl = realloc(*line, nc);
            if (!nl) { errno = ENOMEM; return -1; }
            *line = nl;
            *cap = nc;
        }
        (*line)[len++] = (char)c;
        if (c == delim) break;
    }
    (*line)[len] = 0;
    return len ? (ssize_t)len : -1;
}

ssize_t getdelim(char **restrict line, size_t *restrict cap, int delim, FILE *restrict f) {
    flockfile(f);
    ssize_t r = getdelim_unlocked(line, cap, delim, f);
    funlockfile(f);
    return r;
}

ssize_t getline(char **restrict line, size_t *restrict cap, FILE *restrict f) {
    return getdelim(line, cap, '\n', f);
}

int feof(FILE *f) { return f->eof; }
int ferror(FILE *f) { return f->err; }
void clearerr(FILE *f) { f->eof = f->err = 0; }
int fileno(FILE *f) { return f->fd; }
int feof_unlocked(FILE *f) { return f->eof; }
int ferror_unlocked(FILE *f) { return f->err; }
void clearerr_unlocked(FILE *f) { f->eof = f->err = 0; }
int fileno_unlocked(FILE *f) { return f->fd; }

void perror(const char *s) {
    if (s && *s) fprintf(stderr, "%s: %s\n", s, strerror(errno));
    else fprintf(stderr, "%s\n", strerror(errno));
}

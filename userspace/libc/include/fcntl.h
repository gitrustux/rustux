// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

#ifndef _FCNTL_H
#define _FCNTL_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#include <sys/types.h>

#define O_RDONLY    0x0
#define O_WRONLY    0x1
#define O_RDWR      0x2
#define O_ACCMODE   0x3
#define O_CREAT     0x40
#define O_EXCL      0x80
#define O_NOCTTY    0x100
#define O_TRUNC     0x200
#define O_APPEND    0x400
#define O_NONBLOCK  0x800
#define O_CLOEXEC   0x80000
// (these four differ between architectures in Linux's ABI: aarch64 has
// its own; riscv64 the generic ones, x86-64's but for O_LARGEFILE)
#if defined(__x86_64__)
#define O_DIRECTORY 0x10000
#define O_NOFOLLOW  0x20000
#define O_DIRECT    0x4000
#define O_LARGEFILE 0
#elif defined(__aarch64__)
#define O_DIRECTORY 0x4000
#define O_NOFOLLOW  0x8000
#define O_DIRECT    0x10000
#define O_LARGEFILE 0x20000
#else
#define O_DIRECTORY 0x10000
#define O_NOFOLLOW  0x20000
#define O_DIRECT    0x4000
#define O_LARGEFILE 0x8000
#endif

#define O_PATH      0x200000
// (2026-12-09, SV3) O_DSYNC and O_SYNC: each write is followed by fsync;
// O_DIRECT is accepted and means nothing (the filesystems have no cache to
// go around but their own), as O_RSYNC
#define O_DSYNC     0x1000
#define O_SYNC      0x101000
#define O_RSYNC     O_SYNC
#define FD_CLOEXEC  1
#define F_DUPFD 0
#define F_GETFD 1
#define F_SETFD 2
#define F_GETFL 3
#define F_SETOWN 8
#define F_GETOWN 9
#define F_SETFL 4
#define F_DUPFD_CLOEXEC 1030
// Record locks (2026-12-03): there are no locks between processes yet;
// F_SETLK and F_SETLKW succeed and F_GETLK finds none (as flock, <sys/file.h>)
#define F_GETLK 5
#define F_SETLK 6
#define F_SETLKW 7
#define F_RDLCK 0
#define F_WRLCK 1
#define F_UNLCK 2
struct flock {
    short l_type;
    short l_whence;
    off_t l_start;
    off_t l_len;
    pid_t l_pid;
};
#define AT_FDCWD (-100)
#define AT_SYMLINK_NOFOLLOW 0x100
#define AT_REMOVEDIR 0x200
#define AT_EMPTY_PATH 0x1000
#define AT_SYMLINK_FOLLOW 0x400

int open(const char *path, int flags, ...);
int openat(int dirfd, const char *path, int flags, ...);
int fcntl(int fd, int cmd, ...);
int unlinkat(int dirfd, const char *path, int flags);
int renameat(int olddirfd, const char *from, int newdirfd, const char *to);
int creat(const char *path, mode_t mode);

#ifdef __cplusplus
}
#endif

#endif

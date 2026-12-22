// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

#ifndef _UNISTD_H
#define _UNISTD_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#include <sys/types.h>

// The POSIX edition the library follows (much of it: docs/USERSPACE.md);
// ported libraries test for it (2026-11-26, phase W)
#define _POSIX_VERSION 200809L
// clock_gettime with CLOCK_MONOTONIC (libc++'s steady_clock looks)
#define _POSIX_TIMERS 200809L
#define _POSIX_MONOTONIC_CLOCK 200809L
#define _POSIX_THREADS 200809L

#define STDIN_FILENO  0
#define STDOUT_FILENO 1
#define STDERR_FILENO 2

ssize_t read(int fd, void *buf, size_t count);
ssize_t write(int fd, const void *buf, size_t count);
int close(int fd);
int dup(int fd);
int dup2(int fd, int fd2);
int isatty(int fd);
void _exit(int status) __attribute__((noreturn));
off_t lseek(int fd, off_t offset, int whence);
int pipe(int fds[2]);
int unlink(const char *path);
int rmdir(const char *path);
int chdir(const char *path);
char *getcwd(char *buf, size_t size);
int access(const char *path, int mode);
int ftruncate(int fd, off_t length);
int truncate(const char *path, off_t length);
int fsync(int fd);
int gethostname(char *name, size_t len);
pid_t getpid(void);
pid_t getppid(void);
pid_t gettid(void);
int chown(const char *path, uid_t u, gid_t g);
int lchown(const char *path, uid_t u, gid_t g);
int fchown(int fd, uid_t u, gid_t g);
char *getlogin(void);
int getgroups(int n, gid_t list[]);
uid_t getuid(void);
uid_t geteuid(void);
gid_t getgid(void);
gid_t getegid(void);
int setuid(uid_t u);
char *getpass(const char *prompt);
int seteuid(uid_t u);
int setreuid(uid_t r, uid_t e);
int setresuid(uid_t r, uid_t e, uid_t s);
int getresuid(uid_t *r, uid_t *e, uid_t *s);
int setegid(gid_t g);
int setregid(gid_t r, gid_t e);
int setresgid(gid_t r, gid_t e, gid_t s);
int getresgid(gid_t *r, gid_t *e, gid_t *s);
int setgid(gid_t g);
pid_t setsid(void);
int setpgid(pid_t p, pid_t g);
pid_t getpgrp(void);
pid_t getpgid(pid_t p);
pid_t getsid(pid_t p);
int getdtablesize(void);
pid_t fork(void);
pid_t vfork(void);
// The environment (env.c; declared here as glibc does with _GNU_SOURCE)
extern char **environ;
int execve(const char *path, char *const argv[], char *const envp[]);
int execv(const char *path, char *const argv[]);
int execvp(const char *file, char *const argv[]);
int execl(const char *path, const char *arg0, ...);
int execlp(const char *file, const char *arg0, ...);
int execle(const char *path, const char *arg0, ...);
int pipe2(int fds[2], int flags);
ssize_t pread(int fd, void *buf, size_t n, off_t off);
ssize_t pwrite(int fd, const void *buf, size_t n, off_t off);
ssize_t readlink(const char *restrict path, char *restrict buf, size_t size);
int fdatasync(int fd);
void sync(void);
long sysconf(int name);
// Limits of a file or its filesystem (the same everywhere on Rustux)
long pathconf(const char *path, int name);
long fpathconf(int fd, int name);
#define _PC_LINK_MAX 0
#define _PC_MAX_CANON 1
#define _PC_MAX_INPUT 2
#define _PC_NAME_MAX 3
#define _PC_PATH_MAX 4
#define _PC_PIPE_BUF 5
int getpagesize(void);
int chroot(const char *path);
int pause(void);
int sched_yield(void);
int symlink(const char *target, const char *link);
int link(const char *from, const char *to);
int fchdir(int fd);
int faccessat(int dirfd, const char *path, int mode, int flags);
unsigned int alarm(unsigned int seconds);

extern char *optarg;
extern int optind, opterr, optopt;
int getopt(int argc, char *const argv[], const char *optstring);

#define _SC_CLK_TCK 2
#define _SC_OPEN_MAX 4
#define _SC_PAGESIZE 30
#define _SC_PAGE_SIZE 30
#define _SC_GETPW_R_SIZE_MAX 70
#define _SC_NPROCESSORS_CONF 83
#define _SC_NPROCESSORS_ONLN 84
#define _SC_PHYS_PAGES 85

#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2

#define F_OK 0
#define X_OK 1
#define W_OK 2
#define R_OK 4
unsigned int sleep(unsigned int seconds);
int usleep(unsigned long usec);

#ifdef __cplusplus
}
#endif

#endif

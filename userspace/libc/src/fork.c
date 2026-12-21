// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// fork (2026-12-03, the server stack's second step: nginx's workers, PHP's
// FastCGI processes; docs/USERSPACE.md "fork").
//
// The kernel's process_fork copies the process: its memory (what it can
// write copied, the rest and MAP_SHARED memory shared), its handles at the
// same values (to the same objects: its own process, root VMAR and thread
// become the child's), and the calling thread. What a handle reaches is
// then shared, as an open file description is on Unix. Most things work
// shared: pipes, a connected socket's bytes, accepting on a listening
// socket (each connection reaches one process), the console, the log.
// What does not are connections where a request waits for its reply on a
// channel: two processes would take each other's replies. So:
//
// - every open file and directory (and the namespace root) gets a new
//   connection to the filesystem service before the fork (CLONE: the same
//   open file, offset shared, as on Unix), which the child takes in place
//   of the shared one;
// - service channels opened when first needed (sound, network settings)
//   are closed in the child, which opens its own;
// - messages a socket had read and kept stay the parent's.
//
// Only the calling thread exists in the child. The C library's locks
// (the heap, threads, children) are held across the fork so no other
// thread is half-way through a change in the copy; pthread_atfork
// handlers run as POSIX says.

#include "libc.h"
#include <errno.h>
#include <stdarg.h>
#include <pthread.h>
#include <rustux/fs.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

void __malloc_fork(int phase);
void __thread_fork(int phase);
void __spawn_fork(int phase);
void __spawn_remember(pid_t pid, rx_handle_t proc);
void __sound_fork_child(void);
void __stdio_fork_child(void);
void __net_fork_child(void);
extern pid_t __rx_ppid;

#define MAX_ATFORK 32
static struct { void (*prepare)(void), (*parent)(void), (*child)(void); } atfork[MAX_ATFORK];
static int natfork;
static volatile int atfork_lock;

int pthread_atfork(void (*prepare)(void), void (*parent)(void), void (*child)(void)) {
    __lock(&atfork_lock);
    if (natfork == MAX_ATFORK) {
        __unlock(&atfork_lock);
        return ENOMEM;
    }
    atfork[natfork].prepare = prepare;
    atfork[natfork].parent = parent;
    atfork[natfork].child = child;
    natfork++;
    __unlock(&atfork_lock);
    return 0;
}

static uint64_t koid_of(rx_handle_t h) {
    rx_info_handle_basic_t b;
    return rx_object_get_info(h, RX_INFO_HANDLE_BASIC, &b, sizeof b, 0, 0) == RX_OK ? b.koid : 0;
}

pid_t fork(void) {
    __lock(&atfork_lock);
    for (int i = natfork - 1; i >= 0; i--)
        if (atfork[i].prepare) atfork[i].prepare();

    // New connections for the child: each open file and directory, and
    // the namespace root
    static rx_handle_t clones[MAX_FDS];
    rx_handle_t ns_clone = 0;
    for (int fd = 0; fd < MAX_FDS; fd++) {
        clones[fd] = 0;
        if (__fds[fd].kind == RX_FD_FILE) clones[fd] = __fd_export(fd);
    }
    if (rx_ns_root()) {
        rx_handle_t s;
        if (rx_channel_create(0, &ns_clone, &s) == RX_OK &&
            __fs_call(rx_ns_root(), RX_FS_OP_CLONE, 0, 0, 0, 0, s, 0, 0, 0) < 0) {
            rx_handle_close(ns_clone);
            ns_clone = 0;
        }
    }
    pid_t me = getpid();

    __spawn_fork(0);
    __malloc_fork(0);
    __thread_fork(0);
    rx_handle_t proc = 0;
    rx_status_t r = rx_process_fork(0, &proc);

    if (r == RX_FORK_CHILD) {
        __thread_fork(2);
        __malloc_fork(2);
        __spawn_fork(2);
        __rx_ppid = me;
        for (int fd = 0; fd < MAX_FDS; fd++) {
            struct fd *f = &__fds[fd];
            if (clones[fd] && f->kind == RX_FD_FILE) {
                rx_handle_close(f->handle);
                f->handle = clones[fd];
            } else if (clones[fd]) {
                rx_handle_close(clones[fd]);
            }
            if (f->kind == RX_FD_SOCKET) __sock_fork_child(f);
        }
        if (ns_clone) rx_ns_set_root(ns_clone);
        __stdio_fork_child();
        __sound_fork_child();
        __net_fork_child();
        for (int i = 0; i < natfork; i++)
            if (atfork[i].child) atfork[i].child();
        atfork_lock = 0;
        return 0;
    }

    __thread_fork(1);
    __malloc_fork(1);
    __spawn_fork(1);
    for (int fd = 0; fd < MAX_FDS; fd++)
        if (clones[fd]) rx_handle_close(clones[fd]);
    if (ns_clone) rx_handle_close(ns_clone);
    pid_t pid = -1;
    if (r == RX_OK) {
        pid = (pid_t)koid_of(proc);
        __spawn_remember(pid, proc);
    }
    for (int i = 0; i < natfork; i++)
        if (atfork[i].parent) atfork[i].parent();
    __unlock(&atfork_lock);
    if (r != RX_OK) return (pid_t)__set_errno_status(r);
    return pid;
}

pid_t vfork(void) { return fork(); }

// The execl family: the arguments as a list (execve, pspawn.c)
static char **list_args(const char *arg0, va_list ap, char *const **envp_out) {
    va_list c;
    va_copy(c, ap);
    int n = 1;
    while (va_arg(c, char *)) n++;
    va_end(c);
    char **v = malloc(sizeof(char *) * (size_t)(n + 1));
    if (!v) return 0;
    v[0] = (char *)arg0;
    for (int i = 1; i < n; i++) v[i] = va_arg(ap, char *);
    v[n] = 0;
    if (envp_out) *envp_out = va_arg(ap, char *const *);
    return v;
}

int execl(const char *path, const char *arg0, ...) {
    va_list ap;
    va_start(ap, arg0);
    char **v = list_args(arg0, ap, 0);
    va_end(ap);
    if (!v) return (errno = ENOMEM, -1);
    execv(path, v);
    free(v);
    return -1;
}

int execlp(const char *file, const char *arg0, ...) {
    va_list ap;
    va_start(ap, arg0);
    char **v = list_args(arg0, ap, 0);
    va_end(ap);
    if (!v) return (errno = ENOMEM, -1);
    execvp(file, v);
    free(v);
    return -1;
}

int execle(const char *path, const char *arg0, ...) {
    va_list ap;
    va_start(ap, arg0);
    char *const *envp = 0;
    char **v = list_args(arg0, ap, &envp);
    va_end(ap);
    if (!v) return (errno = ENOMEM, -1);
    execve(path, v, envp);
    free(v);
    return -1;
}

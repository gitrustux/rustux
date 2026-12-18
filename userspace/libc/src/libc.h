// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// Internal declarations shared by the C library's source files.

#ifndef LIBC_INTERNAL_H
#define LIBC_INTERNAL_H

#include <rustux/process.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/socket.h>

#define MAX_FDS 1024  // as Linux's default (64 ran out in the browser on heavy sites, 2026-11-27)

struct fd {
    int kind;             // RX_FD_*
    rx_handle_t handle;
    int flags;            // open flags (O_ACCMODE, O_APPEND, O_NONBLOCK)
    int cloexec;          // FD_CLOEXEC (recorded; spawned programs get only fds 0-2)
    char *path;           // absolute path of a file or directory (for openat & co.)
    // Console input left over from the last message
    char *rbuf;
    uint32_t rlen, rpos;
    struct pty *pty;      // a pseudo-terminal's master (pty.c)
    struct sock *sock;    // a network socket (net.c); handle: its data socket once connected
    void *ext;            // an eventfd's or epoll's state (epoll.c), shared by dups
    uint32_t epoch;       // bumped by every call that names the fd (epoll's edge mode)
    int ep_latched;       // an edge-triggered epoll entry waits for the fd to be used
    rx_handle_t aux;      // a socketpair's end: the channel descriptors pass on (SV2b)
    int iolock;           // pread/pwrite's seek, transfer, seek back, one thread at a time
    // A Unix-domain socket's (unix.c): 1 for a connected end (RX_FD_PIPE),
    // and who is at the other end (accepted ones: the client's)
    int unix_end;
    int peer_known;
    uint64_t peer_pid;
    uint32_t peer_uid, peer_gid;
};

// Unix-domain stream sockets bound to a path (unix.c, 2026-12-09): an
// unconnected or bound one, or a listening one (handle: the channel its
// connections arrive on, published at its path in fsd)
#define RX_FD_UNIX 9
int __unix_socket(int type);
int __unix_fd(int fd);
int __unix_bind(int fd, const struct sockaddr *addr, socklen_t len);
int __unix_listen(int fd, int backlog);
int __unix_accept(int fd, struct sockaddr *addr, socklen_t *len, int flags);
int __unix_connect(int fd, const struct sockaddr *addr, socklen_t len);
int __unix_name(int fd, struct sockaddr *addr, socklen_t *len, int peer);
int __unix_getsockopt(int fd, int level, int name, void *val, socklen_t *len);
int __unix_setsockopt(int fd, int level, int name, const void *val, socklen_t len);
int __unix_shutdown(int fd, int how);

// eventfd and epoll (epoll.c, 2026-12-07): kinds of fd of the library's own
#define RX_FD_EVENT 7     // handle: an event, RX_USER_SIGNAL_0 while the count is not 0
#define RX_FD_EPOLL 8     // handle: an event, RX_USER_SIGNAL_0 when the interest list changes
void __ext_ref(struct fd *f);
void __ext_release(struct fd *f);
long __eventfd_read(struct fd *f, char *buf, size_t n);
long __eventfd_write(struct fd *f, const char *buf, size_t n);
int __eventfd_ready(struct fd *f);   // the count is not 0
int __epoll_peek(struct fd *f);      // one of an epoll set's fds is ready now
void __epoll_forget(int fd);         // fd is closed: out of every epoll set
void __epoll_poke(void);             // wake epoll waiters: a latched fd was used
// poll's core: as poll, and also waits for `extra`'s signals `extra_sig`
// (when extra is not 0), setting *extra_fired; -1 and errno on failure
struct pollfd;
int __poll_core(struct pollfd *fds, unsigned long n, int timeout_ms, uint64_t deadline,
                rx_handle_t extra, uint32_t extra_sig, int *extra_fired);

// Network sockets (net.c)
struct sock;
void __sock_ref(struct fd *f);
void __sock_release(struct fd *f);
long __sock_read(struct fd *f, char *buf, size_t n);
long __sock_write(struct fd *f, const char *buf, size_t n);
// poll: the events ready now; or the handle and signals to wait for
int __sock_nread(struct fd *f);
short __sock_poll_prepare(struct fd *f, void *held, short events, rx_handle_t *h, uint32_t *signals);
short __sock_poll_result(struct fd *f, short events, uint32_t pending);
void __sock_fork_child(struct fd *f);
void *__sock_hold(struct fd *f);   // a reference while poll waits
void __sock_drop(void *s);

// Pseudo-terminal masters (pty.c)
struct pty;
int __pty_open_slave(const char *path);
long __pty_read(struct fd *f, char *buf, size_t n);
long __pty_write(struct fd *f, const char *buf, size_t n);
uint32_t __pty_poll_signals(void);
void __pty_ref(struct fd *f);
void __pty_release(struct fd *f);

// Threads. The thread pointer (on x86-64 the FS base) points at the
// thread's control block; its thread-local storage lies just below it
// (x86-64 variant II; another architecture's port settles its own:
// docs/PORTING.md).
#define RX_KEYS_MAX 128
struct __pthread {
    struct __pthread *self;     // must stay first: %fs:0 on x86-64
    int err;                    // errno
    volatile int detach_state;  // 0 joinable, 1 detached, 2 joined
    rx_handle_t handle;         // the thread
    rx_handle_t wake;           // event for futex waits (created when first needed)
    uint64_t tid;               // the thread's koid
    void *(*fn)(void *);
    uintptr_t canary;           // %fs:0x28: the stack protector's value (2026-12-07)
    void *arg, *result;
    void *map;                  // stack + TLS + this block (0: main thread)
    size_t map_size;
    char *stack;                // lowest address
    size_t stack_size;
    const void *tsd[RX_KEYS_MAX];
    struct __pthread *next;     // on the list of ended detached threads
    char name[32];
    uint64_t sigmask;           // the signals it blocks (SV2b; the kernel has a copy)
};

_Static_assert(__builtin_offsetof(struct __pthread, canary) == 0x28, "the stack protector reads %fs:0x28");

// The control block and the thread pointer (<rustux/arch.h>): at it with
// TLS variant II (x86-64), just below it with variant I (aarch64, riscv64)
#define __PTHREAD_SPACE ((sizeof(struct __pthread) + 15) & ~(size_t)15)
#if RX_ARCH_TLS_VARIANT == 2
static inline struct __pthread *__self(void) { return (struct __pthread *)rx_arch_thread_pointer(); }
static inline void *__tp_of(struct __pthread *t) { return t; }
#else
static inline struct __pthread *__self(void) {
    return (struct __pthread *)((char *)rx_arch_thread_pointer() - __PTHREAD_SPACE);
}
static inline void *__tp_of(struct __pthread *t) { return (char *)t + __PTHREAD_SPACE; }
#endif

// Faults as signals (posix.c), the architecture's part (arch/*.c): the
// kernel's frame (docs/SYSCALL.md "Exceptions") as a signal, its code and
// address, and into a ucontext_t and back
struct ucontext_t;
int __rx_fault_signal(const uint64_t *f, int *code, void **addr);
void __rx_fault_to_context(const uint64_t *f, struct ucontext_t *uc);
void __rx_context_to_fault(const struct ucontext_t *uc, uint64_t *f);

// A spin lock for the library's internals (malloc, filesystem calls,
// futex queues): spins briefly, then yields the CPU
void __lock(volatile int *l);
void __unlock(volatile int *l);
// Futexes, emulated in the library: wait while *addr == val (deadline in
// monotonic ns, RX_TIME_INFINITE for none); returns 0, -EAGAIN or -ETIMEDOUT
int __futex_wait(volatile int *addr, int val, uint64_t deadline);
int __futex_wake(volatile int *addr, int n);
void __init_tls(void);
// A boot-image file's bytes as a VMO (RX_FS_OP_GET_VMO); 0 or -errno
int __fs_get_vmo(int fd, rx_handle_t *vmo, uint64_t *offset, uint64_t *size);
void __run_init_array(int argc, char **argv, char **envp);
// Monotonic deadline for an absolute time on `clock` (CLOCK_REALTIME or
// CLOCK_MONOTONIC); RX_TIME_INFINITE for NULL
uint64_t __deadline_abs(int clock, const void *ts);
// The console's terminal modes (termios), for console reads
extern unsigned __tty_lflag, __tty_vmin, __tty_vtime;

extern struct fd __fds[MAX_FDS];
extern char **environ;

void __stdio_init(void);
void __fs_init(void);
// Lowest free fd at or above `from`, or -1 (EMFILE)
// A free fd at `from` or above, claimed at once (its kind is
// RX_FD_RESERVED until the caller fills it in), so two threads never get
// the same one (2026-11-26); -1 and EMFILE if none. A caller that fails
// before filling it in gives it back with __fd_unreserve.
#define RX_FD_RESERVED 15
int __fd_alloc(int from);
void __fd_unreserve(int fd);
struct fd *__fd_get(int fd);
int __at_path(int dirfd, const char *path, char *out);  // dirfd + path, for the *at calls
// A handle another process can use for `fd` (a new connection for a file,
// a copy otherwise); 0 on failure
rx_handle_t __fd_export(int fd);
// Send a request on a filesystem connection and wait for the reply. `a` and
// `b` are appended after the header; `h` (if not 0) travels with it.
// Returns the reply status (>= 0) or a negative errno; the reply's payload
// goes to `out` (up to `cap` bytes) and its length to *len.
int __fs_call(rx_handle_t ch, uint32_t op, const void *a, size_t alen, const void *b, size_t blen,
              rx_handle_t h, void *out, size_t cap, size_t *len);
void __stdio_flush_all(void);
void __malloc_init(void);
void __env_init(char **envp);
int __set_errno_status(rx_status_t s);   // sets errno, returns -1

// POSIX signals (SV2b, posix.c): the wait items a wait that signals may
// interrupt adds (the thread's SIGNAL_PENDING; SIGCHLD's children), at
// most RX_SIG_ITEMS_MAX, and after the wait: the handlers run, how many
#define RX_SIG_ITEMS_MAX 66
// rx_spawn_etc's flag for execve (SV2b): this process becomes the program
#define RX_SPAWN_EXEC_ 0x100u
extern uint64_t __rx_sig_handled;
int __rx_sig_items(rx_wait_item_t *items, int max);
int __rx_sig_after(rx_wait_item_t *items, int n);
int __rx_sig_run(void);
// pspawn.c: the children whose end SIGCHLD has not told yet, as wait
// items; after the wait, how many of them ended (each told once)
int __spawn_child_items(rx_wait_item_t *items, int max);
int __spawn_children_ended(rx_wait_item_t *items, int n);

#endif

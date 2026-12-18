// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// More of POSIX, as far as Rustux can give it: memory mappings, poll,
// scatter/gather I/O, fcntl and ioctl, terminal modes, system
// configuration, random bytes, getopt, and calls that Unix programs (and
// Rust's std, which is built for Linux's ABI) expect even where Rustux
// has nothing behind them: signals, user ids, fork/exec, dynamic loading.

#include "libc.h"
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <getopt.h>
#include <poll.h>
#include <sched.h>
#include <sys/stat.h>
#include <time.h>
#include <rustux/console.h>
#include <rustux/ldisc.h>
#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/random.h>
#include <sys/uio.h>
#include <termios.h>
#include <unistd.h>

static int fail(int e) {
    errno = e;
    return -1;
}

// ---- memory mappings (anonymous only) ----

// A file mapped (2026-12-07, W4c: Rust's memmap2, fonts, databases read
// in place): its bytes copied into fresh memory at mapping time. Right for
// MAP_PRIVATE, and for MAP_SHARED mappings that are only read.
// Writable shared file mappings (2026-12-09, SV3: MariaDB's transaction
// coordinator log): a copy, as the others, written back to the file by
// msync and munmap. Seen by this process only (another process mapping
// the file sees it as of its own mmap or the last write-back).
#define SHARED_MAX 32
static struct { char *addr; size_t len; int fd; off_t off; } shared_maps[SHARED_MAX];
static int shared_lock;

static void shared_lock_take(void) {
    while (__atomic_exchange_n(&shared_lock, 1, __ATOMIC_ACQUIRE)) sched_yield();
}

static void shared_lock_give(void) {
    __atomic_store_n(&shared_lock, 0, __ATOMIC_RELEASE);
}

// Write back what of [a, a + n) shared mappings cover; with forget, the
// mappings wholly inside it are dropped (munmap)
static int shared_write_back(char *a, size_t n, int forget) {
    int r = 0;
    shared_lock_take();
    for (int i = 0; i < SHARED_MAX; i++) {
        char *s = shared_maps[i].addr;
        if (!s) continue;
        char *e = s + shared_maps[i].len;
        char *lo = a > s ? a : s, *hi = a + n < e ? a + n : e;
        if (lo < hi) {
            size_t done = 0, want = (size_t)(hi - lo);
            while (done < want) {
                ssize_t k = pwrite(shared_maps[i].fd, lo + done, want - done, shared_maps[i].off + (lo - s) + (off_t)done);
                if (k <= 0) { r = -1; break; }
                done += (size_t)k;
            }
        }
        if (forget && a <= s && e <= a + n) {
            close(shared_maps[i].fd);
            shared_maps[i].addr = 0;
        }
    }
    shared_lock_give();
    return r;
}

static void *map_file(void *addr, size_t len, int prot, int flags, int fd, off_t off) {
    if (off < 0 || (off & 4095)) {
        errno = EINVAL;
        return MAP_FAILED;
    }
    int keep = -1;
    if ((flags & MAP_SHARED) && (prot & PROT_WRITE)) {
        keep = dup(fd);
        if (keep < 0) return MAP_FAILED;
    }
    struct stat st;
    if (fstat(fd, &st) < 0) return MAP_FAILED;
    if (!S_ISREG(st.st_mode)) {
        errno = ENODEV;
        return MAP_FAILED;
    }
    void *p = mmap(addr, len, PROT_READ | PROT_WRITE, (flags & MAP_FIXED) | MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (p == MAP_FAILED) return p;
    // (past the end of the file the pages stay zero, as Linux's)
    size_t want = (off_t)len < st.st_size - off ? len : (st.st_size > off ? (size_t)(st.st_size - off) : 0);
    size_t done = 0;
    while (done < want) {
        ssize_t k = pread(fd, (char *)p + done, want - done, off + (off_t)done);
        if (k < 0) {
            int e = errno;
            munmap(p, len);
            if (keep >= 0) close(keep);
            errno = e;
            return MAP_FAILED;
        }
        if (k == 0) break;
        done += (size_t)k;
    }
    if (prot != (PROT_READ | PROT_WRITE)) mprotect(p, len, prot);
    if (keep >= 0) {
        int slot = -1;
        shared_lock_take();
        for (int i = 0; i < SHARED_MAX && slot < 0; i++) {
            if (!shared_maps[i].addr) slot = i;
        }
        if (slot >= 0) {
            shared_maps[slot].addr = p;
            shared_maps[slot].len = len;
            shared_maps[slot].fd = keep;
            shared_maps[slot].off = off;
        }
        shared_lock_give();
        if (slot < 0) {
            close(keep);
            munmap(p, len);
            errno = ENOMEM;
            return MAP_FAILED;
        }
    }
    return p;
}

void *mmap(void *addr, size_t len, int prot, int flags, int fd, off_t off) {
    if (flags & MAP_SYNC) {
        errno = EOPNOTSUPP;
        return MAP_FAILED;
    }
    if (!(flags & MAP_ANONYMOUS)) {
        if (fd < 0 || !len) {
            errno = fd < 0 ? EBADF : EINVAL;
            return MAP_FAILED;
        }
        return map_file(addr, len, prot, flags, fd, off);
    }
    if (!len) {
        errno = EINVAL;
        return MAP_FAILED;
    }
    uint64_t size = (len + 4095) & ~4095ull;
    rx_handle_t vmo;
    rx_status_t r = rx_vmo_create(size, 0, &vmo);
    if (r != RX_OK) {
        errno = ENOMEM;
        return MAP_FAILED;
    }
    // (executable allowed, as on Linux: a JIT writes code into anonymous
    // memory and makes it executable with mprotect; 2026-12-08, W6)
    rx_handle_t xvmo;
    if (rx_vmo_replace_as_executable(vmo, 0, &xvmo) != RX_OK) {   // (vmo closed either way)
        errno = ENOMEM;
        return MAP_FAILED;
    }
    vmo = xvmo;
    uint32_t perm = RX_VM_PERM_READ | RX_VM_PERM_WRITE; // mapped writable; mprotect narrows it
    // MAP_SHARED: the same memory in a child made by fork (anonymous
    // shared memory between a server's processes); MAP_PRIVATE: a copy
    if (flags & MAP_SHARED) perm |= RX_VM_FORK_SHARE;
    uint64_t offset = 0, out = 0;
    if (flags & MAP_FIXED) {
        if ((uint64_t)addr < RX_ROOT_VMAR_BASE) {
            rx_handle_close(vmo);
            errno = EINVAL;
            return MAP_FAILED;
        }
        // (replaced in one step: unmapping first left a gap another
        // thread's mmap could take, 2026-12-08)
        perm |= RX_VM_SPECIFIC | RX_VM_SPECIFIC_OVERWRITE;
        offset = (uint64_t)addr - RX_ROOT_VMAR_BASE;
    }
    r = rx_vmar_map(rx_vmar_root, perm, offset, vmo, 0, size, &out);
    rx_handle_close(vmo);
    if (r != RX_OK) {
        errno = ENOMEM;
        return MAP_FAILED;
    }
    if (prot != (PROT_READ | PROT_WRITE)) mprotect((void *)out, size, prot);
    return (void *)out;
}

int munmap(void *addr, size_t len) {
    shared_write_back(addr, len, 1);
    if ((uint64_t)addr & 4095) return fail(EINVAL);
    rx_status_t r = rx_vmar_unmap(rx_vmar_root, (uint64_t)addr, (len + 4095) & ~4095ull);
    return r == RX_OK ? 0 : fail(EINVAL);
}

int madvise(void *addr, size_t len, int advice) {
    (void)len;
    if ((uint64_t)addr & 4095) return fail(EINVAL);
    if (advice < 0 || advice > 20) return fail(EINVAL);
    return 0;
}

int posix_madvise(void *addr, size_t len, int advice) {
    return madvise(addr, len, advice) == 0 ? 0 : errno;
}

int msync(void *addr, size_t len, int flags) {
    (void)flags;
    // (file mappings are copies: a writable shared one is written back)
    return shared_write_back(addr, len, 0) < 0 ? -1 : 0;
}

int mlock(const void *addr, size_t len) { (void)addr; (void)len; return 0; }
int munlock(const void *addr, size_t len) { (void)addr; (void)len; return 0; }

int mprotect(void *addr, size_t len, int prot) {
    uint32_t p = 0;
    if (prot & PROT_READ) p |= RX_VM_PERM_READ;
    if (prot & PROT_WRITE) p |= RX_VM_PERM_WRITE | RX_VM_PERM_READ;
    if (prot & PROT_EXEC) p |= RX_VM_PERM_EXECUTE | RX_VM_PERM_READ;
    rx_status_t r = rx_vmar_protect(rx_vmar_root, p, (uint64_t)addr & ~4095ull, (len + 4095) & ~4095ull);
    // Guard pages (PROT_NONE) are accepted but not enforced where the
    // kernel can't remove every permission
    if (r != RX_OK && prot == PROT_NONE) return 0;
    return r == RX_OK ? 0 : fail(r == RX_ERR_ACCESS_DENIED ? EACCES : EINVAL);
}

// ---- poll ----

// One pass of poll until deadline (0: none, RX_TIME_INFINITE): how many
// are ready, or -1 with errno
// (2026-12-07: any number of fds, and an extra handle for epoll's wake-up)
static int poll_once(struct pollfd *fds, nfds_t n, int timeout_ms, uint64_t deadline_in,
                     rx_handle_t extra, uint32_t extra_sig, int *extra_fired) {
    // Each wait item's fd, its kind and what it pointed at when looked at:
    // another thread may close or replace the fd meanwhile (tokio does),
    // which then reads as POLLNVAL rather than touching what is gone
    struct seen { int i, kind; void *who; };
    // (and room for the signals' items: SV2b)
    rx_wait_item_t items_s[64 + 1 + RX_SIG_ITEMS_MAX];
    struct seen map_s[64];
    rx_wait_item_t *items = items_s;
    struct seen *map = map_s;
    int ready = 0, m = 0, nested = 0;
    if (extra_fired) *extra_fired = 0;
    if (n > 64) {
        if (n > 16000) return fail(EINVAL);
        items = malloc((n + 1 + RX_SIG_ITEMS_MAX) * sizeof *items);
        map = malloc((n + 1) * sizeof *map);
        if (!items || !map) {
            free(items);
            free(map);
            return fail(ENOMEM);
        }
    }
#define SEEN(f, w) (map[m].i = (int)i, map[m].kind = (f)->kind, map[m].who = (w), m++)
    for (nfds_t i = 0; i < n; i++) {
        fds[i].revents = 0;
        if (fds[i].fd < 0) continue;
        struct fd *f = fds[i].fd < MAX_FDS ? &__fds[fds[i].fd] : 0;
        if (!f || f->kind == RX_FD_NONE || f->kind == RX_FD_RESERVED) {
            fds[i].revents = POLLNVAL;
            ready++;
            continue;
        }
        switch (f->kind) {
        case RX_FD_CONSOLE:
            if ((fds[i].events & POLLIN) && f->rpos < f->rlen) fds[i].revents |= POLLIN;
            if (fds[i].events & POLLOUT) fds[i].revents |= POLLOUT;
            if (!fds[i].revents && (fds[i].events & POLLIN)) {
                items[m].handle = f->handle;
                items[m].waitfor = RX_CHANNEL_READABLE | RX_PEER_CLOSED;
                SEEN(f, (void *)(uintptr_t)f->handle);
            }
            break;
        case RX_FD_PTY:
            if (fds[i].events & POLLOUT) fds[i].revents |= POLLOUT;
            if (fds[i].events & POLLIN) {
                items[m].handle = f->handle;
                items[m].waitfor = __pty_poll_signals();
                SEEN(f, (void *)f->pty);
            }
            break;
        case RX_FD_SOCKET: {
            rx_handle_t h = 0;
            uint32_t sig = 0;
            // (held first: another thread may close it meanwhile)
            void *held = __sock_hold(f);
            if (!held) {
                fds[i].revents = POLLNVAL;
                break;
            }
            fds[i].revents = __sock_poll_prepare(f, held, fds[i].events, &h, &sig);
            if (!fds[i].revents && h) {
                items[m].handle = h;
                items[m].waitfor = sig;
                SEEN(f, held);
            } else {
                __sock_drop(held);
            }
            break;
        }
        case RX_FD_EVENT:
            if ((fds[i].events & POLLIN) && __eventfd_ready(f)) fds[i].revents |= POLLIN;
            if (fds[i].events & POLLOUT) fds[i].revents |= POLLOUT;
            if (!fds[i].revents && (fds[i].events & POLLIN)) {
                items[m].handle = f->handle;
                items[m].waitfor = RX_USER_SIGNAL_0;
                SEEN(f, f->ext);
            }
            break;
        case RX_FD_EPOLL:
            // An epoll set inside poll (or another epoll): readable when
            // one of its fds is ready; looked at again every 10 ms while
            // not (its fds are not waited on from here)
            if ((fds[i].events & POLLIN) && __epoll_peek(f)) fds[i].revents |= POLLIN;
            else nested = 1;
            break;
        case RX_FD_UNIX:
            // A listening Unix-domain socket: readable when a connection
            // waits; one neither listening nor connected: hung up
            if (!f->handle) {
                fds[i].revents |= POLLHUP;
                break;
            }
            items[m].handle = f->handle;
            items[m].waitfor = RX_PEER_CLOSED | ((fds[i].events & POLLIN) ? RX_CHANNEL_READABLE : 0);
            SEEN(f, (void *)(uintptr_t)f->handle);
            break;
        case RX_FD_PIPE:
            items[m].handle = f->handle;
            items[m].waitfor = RX_PEER_CLOSED | ((fds[i].events & POLLIN) ? RX_CHANNEL_READABLE : 0) |
                               ((fds[i].events & POLLOUT) ? RX_CHANNEL_WRITABLE : 0);
            SEEN(f, (void *)(uintptr_t)f->handle);
            break;
        default: // files and the log are always ready
            fds[i].revents = fds[i].events & (POLLIN | POLLOUT);
            break;
        }
        if (fds[i].revents) ready++;
    }
    int nfd = m;
    if (extra) {
        items[m].handle = extra;
        items[m].waitfor = extra_sig;
        m++;
    }
    // A signal's handler ends the wait (EINTR)
    int sbase = m, ns = __rx_sig_items(items + m, RX_SIG_ITEMS_MAX);
    m += ns;
    uint64_t deadline = ready || timeout_ms == 0 ? 0 : deadline_in;
    if (nested) {
        uint64_t soon = rx_clock_get_monotonic() + 10000000ull;
        if (deadline > soon) deadline = soon;
        if (m == 0 && deadline) {
            struct timespec t = { 0, 10000000 };
            nanosleep(&t, 0);
        }
    }
#undef SEEN
    if (m == 0) {
        if (items != items_s) {
            free(items);
            free(map);
        }
        return ready;
    }
    for (int k = 0; k < m; k++) items[k].pending = 0;
    rx_status_t r = rx_object_wait_many(items, (uint64_t)m, deadline);
    // On a timeout the kernel still reports what is pending. Another error
    // (a handle closed by another thread): nothing pending; the fds that
    // changed read as POLLNVAL below, or the caller looks again
    if (r != RX_OK && r != RX_ERR_TIMED_OUT)
        for (int k = 0; k < m; k++) items[k].pending = 0;
    if (extra && (items[nfd].pending & extra_sig) && extra_fired) *extra_fired = 1;
    int ran = __rx_sig_after(items + sbase, ns);
    m = nfd;
    for (int k = 0; k < m; k++) {
        struct pollfd *p = &fds[map[k].i];
        short before = p->revents;
        uint32_t s = items[k].pending;
        struct fd *pf = &__fds[p->fd];
        void *now = pf->kind == RX_FD_SOCKET ? (void *)pf->sock
                    : pf->kind == RX_FD_EVENT ? pf->ext
                    : pf->kind == RX_FD_PTY ? (void *)pf->pty
                    : (void *)(uintptr_t)pf->handle;
        if (pf->kind != map[k].kind || now != map[k].who) {
            // closed or replaced while we waited
            if (map[k].kind == RX_FD_SOCKET) __sock_drop(map[k].who);
            p->revents = POLLNVAL;
            if (!before) ready++;
            continue;
        }
        if (pf->kind == RX_FD_SOCKET) {
            p->revents = __sock_poll_result(pf, p->events, s);
            __sock_drop(map[k].who);
            if (!before && p->revents) ready++;
            continue;
        }
        if ((s & (RX_CHANNEL_READABLE | (__pty_poll_signals() & ~(RX_CHANNEL_READABLE | RX_PEER_CLOSED)))) && (p->events & POLLIN)) p->revents |= POLLIN;
        if ((s & RX_CHANNEL_WRITABLE) && (p->events & POLLOUT)) p->revents |= POLLOUT;
        if (pf->kind == RX_FD_EVENT) {
            if ((s & RX_USER_SIGNAL_0) && (p->events & POLLIN) && __eventfd_ready(pf)) p->revents |= POLLIN;
            if (!before && p->revents) ready++;
            continue;
        }
        if (s & RX_PEER_CLOSED) p->revents |= (p->events & POLLOUT) ? POLLERR | POLLHUP : POLLHUP;
        if (!before && p->revents) ready++;
    }
    if (items != items_s) {
        free(items);
        free(map);
    }
    if (ran && !ready) return fail(EINTR);
    return ready;
}

int __poll_core(struct pollfd *fds, unsigned long n, int timeout_ms, uint64_t deadline,
                rx_handle_t extra, uint32_t extra_sig, int *extra_fired) {
    return poll_once(fds, (nfds_t)n, timeout_ms, deadline, extra, extra_sig, extra_fired);
}

int poll(struct pollfd *fds, nfds_t n, int timeout_ms) {
    // The deadline on the monotonic clock (a change of the time of day does
    // not end a wait). A wake-up that finds nothing ready after all (another
    // process took what woke us: nginx's workers share their listening
    // sockets) waits again until the deadline, rather than returning 0
    // before it, which programs take for a time-out (2026-12-04)
    uint64_t deadline = timeout_ms < 0 ? RX_TIME_INFINITE
                        : timeout_ms == 0 ? 0
                        : rx_clock_get_monotonic() + (uint64_t)timeout_ms * 1000000ull;
    for (int spurious = 0;; spurious++) {
        int r = poll_once(fds, n, timeout_ms, deadline, 0, 0, 0);
        if (r != 0 || timeout_ms == 0) return r;
        if (deadline != RX_TIME_INFINITE && rx_clock_get_monotonic() >= deadline) return 0;
        // a signal that stays up with nothing for us behind it: not a spin
        if (spurious >= 3) {
            struct timespec ms = { 0, 1000000 };
            nanosleep(&ms, 0);
        }
    }
}

// ---- scatter/gather and positioned I/O ----

ssize_t writev(int fd, const struct iovec *iov, int n) {
    ssize_t total = 0;
    for (int i = 0; i < n; i++) {
        if (!iov[i].iov_len) continue;
        ssize_t k = write(fd, iov[i].iov_base, iov[i].iov_len);
        if (k < 0) return total ? total : -1;
        total += k;
        if ((size_t)k < iov[i].iov_len) break;
    }
    return total;
}

ssize_t readv(int fd, const struct iovec *iov, int n) {
    ssize_t total = 0;
    for (int i = 0; i < n; i++) {
        if (!iov[i].iov_len) continue;
        ssize_t k = read(fd, iov[i].iov_base, iov[i].iov_len);
        if (k < 0) return total ? total : -1;
        total += k;
        if ((size_t)k < iov[i].iov_len) break;
    }
    return total;
}

// Not atomic with respect to other users of the same open file
// The filesystem service has no transfer at an offset: pread and pwrite
// seek, transfer and seek back. Two threads doing it on one descriptor
// (2026-12-09, SV3: InnoDB's I/O threads do) took turns, each with its own
// place: one at a time now.
static void io_lock(int fd) {
    struct fd *f = __fd_get(fd);
    if (!f) return;
    while (__atomic_exchange_n(&f->iolock, 1, __ATOMIC_ACQUIRE)) sched_yield();
}

static void io_unlock(int fd) {
    struct fd *f = __fd_get(fd);
    if (f) __atomic_store_n(&f->iolock, 0, __ATOMIC_RELEASE);
}

ssize_t pread(int fd, void *buf, size_t n, off_t off) {
    io_lock(fd);
    off_t old = lseek(fd, 0, SEEK_CUR);
    if (old < 0 || lseek(fd, off, SEEK_SET) < 0) { io_unlock(fd); return -1; }
    ssize_t k = read(fd, buf, n);
    int e = errno;
    lseek(fd, old, SEEK_SET);
    io_unlock(fd);
    errno = e;
    return k;
}

ssize_t pwrite(int fd, const void *buf, size_t n, off_t off) {
    io_lock(fd);
    off_t old = lseek(fd, 0, SEEK_CUR);
    if (old < 0 || lseek(fd, off, SEEK_SET) < 0) { io_unlock(fd); return -1; }
    ssize_t k = write(fd, buf, n);
    int e = errno;
    lseek(fd, old, SEEK_SET);
    io_unlock(fd);
    errno = e;
    return k;
}

int fdatasync(int fd) { return fsync(fd); }

int pipe2(int fds[2], int flags) {
    if (pipe(fds) < 0) return -1;
    for (int i = 0; i < 2; i++) {
        __fds[fds[i]].cloexec = (flags & O_CLOEXEC) != 0;
        __fds[fds[i]].flags = (i ? O_WRONLY : O_RDONLY) | (flags & O_NONBLOCK);
    }
    return 0;
}

// ---- fcntl and ioctl ----

int fcntl(int fd, int cmd, ...) {
    va_list ap;
    va_start(ap, cmd);
    long arg = va_arg(ap, long);
    va_end(ap);
    struct fd *f = __fd_get(fd);
    if (!f) return -1;
    switch (cmd) {
    case F_GETFD: return f->cloexec ? FD_CLOEXEC : 0;
    // The process to send SIGIO and SIGURG to: accepted, never sent
    case F_SETOWN: return 0;
    case F_GETOWN: return 0;
    case F_SETFD: f->cloexec = (arg & FD_CLOEXEC) != 0; return 0;
    case F_GETFL: return f->flags;
    case F_SETFL: f->flags = (f->flags & O_ACCMODE) | ((int)arg & (O_APPEND | O_NONBLOCK)); return 0;
    case F_DUPFD:
    case F_DUPFD_CLOEXEC: {
        int nfd = __fd_alloc((int)arg);
        if (nfd < 0) return -1;
        if (dup2(fd, nfd) < 0) {
            __fd_unreserve(nfd);
            return -1;
        }
        __fds[nfd].cloexec = cmd == F_DUPFD_CLOEXEC;
        return nfd;
    }
    case F_SETLK:
    case F_SETLKW: {
        struct flock *l = (struct flock *)arg;
        if (!l || (l->l_type != F_RDLCK && l->l_type != F_WRLCK && l->l_type != F_UNLCK)) return fail(EINVAL);
        return 0;
    }
    case F_GETLK: {
        struct flock *l = (struct flock *)arg;
        if (!l) return fail(EINVAL);
        l->l_type = F_UNLCK;
        return 0;
    }
    default: return fail(EINVAL);
    }
}

// The console's modes; programs start in cooked mode (the shell sets it
// before starting a program)
static struct termios tty = {
    .c_iflag = ICRNL | IXON | IUTF8,
    .c_oflag = OPOST | ONLCR,
    .c_cflag = CS8 | CREAD | B38400,
    .c_lflag = ISIG | ICANON | ECHO | ECHOE | ECHOK | IEXTEN,
    .c_cc = { [VINTR] = 3, [VQUIT] = 28, [VERASE] = 127, [VKILL] = 21, [VEOF] = 4, [VMIN] = 1, [VSUSP] = 26 },
    .__c_ispeed = B38400,
    .__c_ospeed = B38400,
};
unsigned __tty_lflag = ISIG | ICANON | ECHO, __tty_vmin = 1, __tty_vtime = 0;

static struct fd *console(int fd) {
    struct fd *f = __fd_get(fd);
    if (!f) return 0;
    if (f->kind != RX_FD_CONSOLE && f->kind != RX_FD_PTY) {
        errno = ENOTTY;
        return 0;
    }
    return f;
}

int tcgetattr(int fd, struct termios *t) {
    if (!console(fd)) return -1;
    *t = tty;
    return 0;
}

int tcsetattr(int fd, int when, const struct termios *t) {
    (void)when;
    struct fd *f = console(fd);
    if (!f) return -1;
    if (f->kind == RX_FD_PTY) return 0; // the slave's side sets the modes
    uint32_t msg[3] = { RX_CONSOLE_OP_SET_MODE, t->c_lflag & (ISIG | ICANON | ECHO), t->c_iflag & ICRNL };
    rx_status_t r = rx_channel_write(f->handle, 0, msg, sizeof msg, 0, 0);
    if (r != RX_OK) return __set_errno_status(r);
    tty = *t;
    __tty_lflag = t->c_lflag;
    __tty_vmin = t->c_cc[VMIN];
    __tty_vtime = t->c_cc[VTIME];
    return 0;
}

void cfmakeraw(struct termios *t) {
    t->c_iflag &= ~(unsigned)(IGNBRK | BRKINT | PARMRK | ISTRIP | INLCR | IGNCR | ICRNL | IXON);
    t->c_oflag &= ~(unsigned)OPOST;
    t->c_lflag &= ~(unsigned)(ECHO | ECHONL | ICANON | ISIG | IEXTEN);
    t->c_cflag &= ~(unsigned)(CSIZE | PARENB);
    t->c_cflag |= CS8;
    t->c_cc[VMIN] = 1;
    t->c_cc[VTIME] = 0;
}

speed_t cfgetospeed(const struct termios *t) { return t->__c_ospeed; }
speed_t cfgetispeed(const struct termios *t) { return t->__c_ispeed; }
int cfsetospeed(struct termios *t, speed_t s) { t->__c_ospeed = s; return 0; }
int cfsetispeed(struct termios *t, speed_t s) { t->__c_ispeed = s; return 0; }

// (no flow control on the console: output is never held back)
int tcflow(int fd, int action) {
    (void)action;
    return console(fd) ? 0 : -1;
}

// (console output is written as it comes: nothing to wait for)
int tcdrain(int fd) {
    return console(fd) ? 0 : -1;
}

int tcsendbreak(int fd, int duration) {
    (void)duration;
    return console(fd) ? 0 : -1;
}

int tcflush(int fd, int queue) {
    (void)queue;
    struct fd *f = console(fd);
    if (!f) return -1;
    f->rpos = f->rlen = 0;
    return 0;
}

static int winsize(struct fd *f, struct winsize *w) {
    unsigned cols, rows;
    w->ws_xpixel = w->ws_ypixel = 0;
    if (rx_tty_get_size(f->handle, &cols, &rows) == 0) { // a pseudo-terminal, or the console
        w->ws_col = (unsigned short)cols;
        w->ws_row = (unsigned short)rows;
        return 0;
    }
    rx_system_stats_t s;
    memset(&s, 0, sizeof s);
    rx_system_get_stats(&s);
    w->ws_col = (unsigned short)(s.console_cols ? s.console_cols : 80);
    w->ws_row = (unsigned short)(s.console_rows ? s.console_rows : 25);
    w->ws_xpixel = w->ws_ypixel = 0;
    return 0;
}

int ioctl(int fd, unsigned long req, ...) {
    va_list ap;
    va_start(ap, req);
    void *arg = va_arg(ap, void *);
    va_end(ap);
    struct fd *f = __fd_get(fd);
    if (!f) return -1;
    switch (req) {
    case 0x80045200: // RNDGETENTCNT (<linux/random.h>, 2026-12-07: aws-lc asks
                     // /dev/urandom): the kernel's generator is always ready
        *(int *)arg = 4096;
        return 0;
    case FIOCLEX: f->cloexec = 1; return 0;
    case FIONCLEX: f->cloexec = 0; return 0;
    case FIONBIO:
        if (*(int *)arg) f->flags |= O_NONBLOCK;
        else f->flags &= ~O_NONBLOCK;
        return 0;
    case FIOASYNC:
        // SIGIO when data arrives: accepted, never sent (nginx asks it of
        // its channels to its workers and gives up without it)
        return 0;
    case FIONREAD: {
        // Bytes a read would return now (2026-12-04: nginx asks it of its
        // upstream connections when a read filled its buffer, and failed
        // the request without it)
        int n = 0;
        if (f->kind == RX_FD_SOCKET) n = __sock_nread(f);
        else if (f->kind == RX_FD_PIPE) {
            uint64_t info[6] = { 0 };
            if (rx_object_get_info(f->handle, RX_INFO_SOCKET, info, sizeof info, 0, 0) == RX_OK) n = (int)info[3];
        } else if (f->kind == RX_FD_CONSOLE) n = (int)(f->rlen - f->rpos);
        else if (f->kind == RX_FD_FILE) {
            struct stat st;
            off_t pos = lseek(fd, 0, SEEK_CUR);
            if (fstat(fd, &st) == 0 && S_ISREG(st.st_mode) && pos >= 0 && st.st_size > pos) n = (int)(st.st_size - pos > 0x7fffffff ? 0x7fffffff : st.st_size - pos);
        } else if (f->kind != RX_FD_PTY) return fail(ENOTTY);
        *(int *)arg = n;
        return 0;
    }
    case TCGETS: return tcgetattr(fd, arg);
    case TCGETS2: case TCSETS2: case TCSETSW2: case TCSETSF2: {
        // Linux's termios2, from and to ours (2026-12-10: rustix asks with
        // these first and falls back to TCGETS only on ENOTTY, so crossterm's
        // raw mode, and termscp, failed on a terminal)
        struct k_termios2 {
            tcflag_t c_iflag, c_oflag, c_cflag, c_lflag;
            cc_t c_line, c_cc[19];
            speed_t c_ispeed, c_ospeed;
        } *k = arg;
        struct termios t;
        if (tcgetattr(fd, &t) != 0) return -1;
        if (req == TCGETS2) {
            memset(k, 0, sizeof *k);
            k->c_iflag = t.c_iflag; k->c_oflag = t.c_oflag; k->c_cflag = t.c_cflag; k->c_lflag = t.c_lflag;
            k->c_line = t.c_line;
            memcpy(k->c_cc, t.c_cc, sizeof k->c_cc);
            k->c_ispeed = cfgetispeed(&t); k->c_ospeed = cfgetospeed(&t);
            return 0;
        }
        t.c_iflag = k->c_iflag; t.c_oflag = k->c_oflag; t.c_cflag = k->c_cflag; t.c_lflag = k->c_lflag;
        t.c_line = k->c_line;
        memcpy(t.c_cc, k->c_cc, sizeof k->c_cc);
        return tcsetattr(fd, TCSANOW, &t);
    }
    case TCSETS: case TCSETSW: case TCSETSF: return tcsetattr(fd, TCSANOW, arg);
    case TIOCGWINSZ:
        if (!console(fd)) return -1;
        return winsize(f, arg);
    case TIOCSWINSZ: {
        if (!console(fd)) return -1;
        const struct winsize *w = arg;
        return rx_tty_set_size(f->handle, w->ws_col, w->ws_row) == 0 ? 0 : fail(EINVAL);
    }
    default:
        return fail(f->kind == RX_FD_CONSOLE || f->kind == RX_FD_PTY ? EINVAL : ENOTTY);
    }
}

// ---- system configuration ----

long sysconf(int name) {
    rx_system_stats_t s;
    switch (name) {
    case _SC_PAGESIZE: return 4096;
    case _SC_CLK_TCK: return 100;
    case _SC_OPEN_MAX: return MAX_FDS;
    case _SC_NPROCESSORS_CONF:
    case _SC_NPROCESSORS_ONLN:
        return rx_system_get_stats(&s) == RX_OK ? (long)s.cpus : 1;
    case _SC_PHYS_PAGES:
        return rx_system_get_stats(&s) == RX_OK ? (long)(s.total_bytes / 4096) : -1;
    case _SC_GETPW_R_SIZE_MAX: return -1;
    default: errno = EINVAL; return -1;
    }
}

int getpagesize(void) { return 4096; }

// No auxiliary vector: the page size, everything else 0
unsigned long getauxval(unsigned long type) {
    if (type == 6) return 4096; // AT_PAGESZ
    errno = ENOENT;
    return 0;
}
// (glibc's name, which libgcc's aarch64 atomics ask for the CPU's features:
// none known, so they use the instructions every ARMv8 CPU has)
__attribute__((alias("getauxval"))) unsigned long __getauxval(unsigned long type);

// ---- the program's own headers (for unwinders and the like) ----

struct dl_phdr_info {
    uint64_t dlpi_addr;
    const char *dlpi_name;
    const void *dlpi_phdr;
    uint16_t dlpi_phnum;
    unsigned long long dlpi_adds, dlpi_subs;
    size_t dlpi_tls_modid;
    void *dlpi_tls_data;
};
const void *__program_headers(size_t *n);

int dl_iterate_phdr(int (*cb)(struct dl_phdr_info *, size_t, void *), void *data) {
    size_t n;
    const void *ph = __program_headers(&n);
    if (!ph) return 0;
    struct dl_phdr_info info = { 0, "", ph, (uint16_t)n, 1, 0, 0, 0 };
    return cb(&info, sizeof info, data);
}

int _dl_find_object(void *pc, void *result) {
    (void)pc;
    (void)result;
    return -1;
}

// No dynamic loading
void *dlsym(void *restrict handle, const char *restrict name) { (void)handle; (void)name; return 0; }
void *dlopen(const char *path, int flags) { (void)path; (void)flags; return 0; }
int dlclose(void *handle) { (void)handle; return 0; }
char *dlerror(void) { return "dynamic loading is not supported"; }
int dladdr(const void *addr, Dl_info *info) { (void)addr; (void)info; return 0; }

// ---- random bytes ----

static uint64_t mix(uint64_t x) {
    x += 0x9E3779B97F4A7C15ull;
    x = (x ^ (x >> 30)) * 0xBF58476D1CE4E5B9ull;
    x = (x ^ (x >> 27)) * 0x94D049BB133111EBull;
    return x ^ (x >> 31);
}

// The CPU's random numbers where it has them (RDRAND), mixed with its
// cycle counter and the clocks (no kernel entropy source yet;
// <rustux/arch.h>)
ssize_t getrandom(void *buf, size_t len, unsigned flags) {
    (void)flags;
    static uint64_t state;
    unsigned char *p = buf;
    for (size_t i = 0; i < len;) {
        uint64_t v = mix(state ^ rx_arch_cycles() ^ rx_clock_get_monotonic() ^ (uint64_t)rx_clock_get_utc());
        uint64_t r = 0;
        if (rx_arch_hw_random(&r)) v ^= r;
        state = v;
        for (int k = 0; k < 8 && i < len; k++, i++) p[i] = (unsigned char)(v >> (8 * k));
    }
    return (ssize_t)len;
}

int getentropy(void *buf, size_t len) {
    if (len > 256) return fail(EIO);
    getrandom(buf, len, 0);
    return 0;
}

// ---- signals: recorded, never delivered ----

static struct sigaction actions[NSIG];
static void sig_config(void);
static stack_t altstack = { 0, SS_DISABLE, 0 };

#if defined(__x86_64__)
// ---- faults as signals (2026-12-08, W6) ----
// The kernel hands a fault to the process's exception entry, which a
// handler for SIGSEGV, SIGILL, SIGFPE, SIGBUS or SIGTRAP sets up (until
// then a fault ends the program, as before). arch/x86_64.c has the entry.
#include <sys/ucontext.h>
void __rx_exc_trampoline(void);
__attribute__((noreturn)) void __rx_exc_resume(uint64_t *f);
static int exc_entry_set;

static int fault_signal(uint64_t vector, int *code) {
    switch (vector) {
    case 0: *code = FPE_INTDIV; return SIGFPE;
    case 16: case 19: *code = FPE_FLTINV; return SIGFPE;
    case 3: *code = TRAP_BRKPT; return SIGTRAP;
    case 6: *code = ILL_ILLOPN; return SIGILL;
    case 17: *code = BUS_ADRALN; return SIGBUS;
    case 14: *code = SEGV_MAPERR; return SIGSEGV;
    default: *code = SEGV_ACCERR; return SIGSEGV;   // 4, 5, 13: a general protection fault
    }
}

// The frame (uint64_t each): r15 r14 r13 r12 r11 r10 r9 r8 rbp rdi rsi
// rdx rcx rbx rax, rip rflags rsp, vector error address
enum { F_R15, F_R14, F_R13, F_R12, F_R11, F_R10, F_R9, F_R8, F_RBP, F_RDI, F_RSI, F_RDX, F_RCX, F_RBX, F_RAX,
       F_RIP, F_RFLAGS, F_RSP, F_VECTOR, F_ERROR, F_ADDR };
static const struct { int f, g; } regmap[] = {
    { F_R8, REG_R8 }, { F_R9, REG_R9 }, { F_R10, REG_R10 }, { F_R11, REG_R11 }, { F_R12, REG_R12 },
    { F_R13, REG_R13 }, { F_R14, REG_R14 }, { F_R15, REG_R15 }, { F_RDI, REG_RDI }, { F_RSI, REG_RSI },
    { F_RBP, REG_RBP }, { F_RBX, REG_RBX }, { F_RDX, REG_RDX }, { F_RAX, REG_RAX }, { F_RCX, REG_RCX },
    { F_RSP, REG_RSP }, { F_RIP, REG_RIP }, { F_RFLAGS, REG_EFL },
};

__attribute__((noreturn)) void __rx_exception(uint64_t *f) {
    int code;
    int sig = fault_signal(f[F_VECTOR], &code);
    struct sigaction a = actions[sig];
    if (a.sa_handler == SIG_DFL || a.sa_handler == SIG_IGN) {
        // Not handled: the fault again, with nobody to take it (the
        // kernel ends the program and logs the fault as before)
        rx_syscall(0x34, 0, 0, 0, 0, 0, 0);
        exc_entry_set = 0;
        __rx_exc_resume(f);
    }
    ucontext_t uc;
    memset(&uc, 0, sizeof uc);
    for (size_t i = 0; i < sizeof regmap / sizeof regmap[0]; i++) uc.uc_mcontext.gregs[regmap[i].g] = (greg_t)f[regmap[i].f];
    uc.uc_mcontext.gregs[REG_ERR] = (greg_t)f[F_ERROR];
    uc.uc_mcontext.gregs[REG_TRAPNO] = (greg_t)f[F_VECTOR];
    uc.uc_mcontext.gregs[REG_CR2] = (greg_t)f[F_ADDR];
    uc.uc_mcontext.gregs[REG_CSGSFS] = 0x33;
    uc.uc_mcontext.fpregs = (struct _fpstate *)((char *)f + 208);
    uc.uc_stack = altstack;
    siginfo_t si;
    memset(&si, 0, sizeof si);
    si.si_signo = sig;
    si.si_code = code;
    si.si_addr = (void *)(uintptr_t)(f[F_VECTOR] == 14 ? f[F_ADDR] : f[F_RIP]);
    if (a.sa_flags & SA_RESETHAND) actions[sig].sa_handler = SIG_DFL;
    if (a.sa_flags & SA_SIGINFO) a.sa_sigaction(sig, &si, &uc);
    else a.sa_handler(sig);
    for (size_t i = 0; i < sizeof regmap / sizeof regmap[0]; i++) f[regmap[i].f] = (uint64_t)uc.uc_mcontext.gregs[regmap[i].g];
    __rx_exc_resume(f);
}

static int is_fault_signal(int sig) {
    return sig == SIGSEGV || sig == SIGILL || sig == SIGFPE || sig == SIGBUS || sig == SIGTRAP;
}
#endif

int sigaction(int sig, const struct sigaction *restrict act, struct sigaction *restrict old) {
    if (sig <= 0 || sig >= NSIG) return fail(EINVAL);
    if (old) *old = actions[sig];
    if (act) {
        if (sig == SIGKILL || sig == SIGSTOP) return fail(EINVAL);
        actions[sig] = *act;
#if defined(__x86_64__)
        // A handler for a fault: the kernel sends faults here from now on
        if (is_fault_signal(sig) && act->sa_handler != SIG_DFL && act->sa_handler != SIG_IGN && !exc_entry_set) {
            if (rx_syscall(0x34, (int64_t)(uintptr_t)__rx_exc_trampoline, 0, 0, 0, 0, 0) == 0) exc_entry_set = 1;
        }
#endif
        sig_config();
    }
    return 0;
}

sighandler_t signal(int sig, sighandler_t handler) {
    struct sigaction a, old;
    memset(&a, 0, sizeof a);
    a.sa_handler = handler;
    if (sigaction(sig, &a, &old) < 0) return SIG_ERR;
    return old.sa_handler;
}

int sigaltstack(const stack_t *restrict ss, stack_t *restrict old) {
    if (old) *old = altstack;
    if (ss) altstack = *ss;
    return 0;
}

int sigemptyset(sigset_t *s) { memset(s, 0, sizeof *s); return 0; }
int sigfillset(sigset_t *s) { memset(s, 0xFF, sizeof *s); return 0; }
int sigaddset(sigset_t *s, int sig) {
    if (sig <= 0 || sig >= NSIG) return fail(EINVAL);
    s->__bits[(sig - 1) / (8 * sizeof(long))] |= 1ul << ((sig - 1) % (8 * sizeof(long)));
    return 0;
}
int sigdelset(sigset_t *s, int sig) {
    if (sig <= 0 || sig >= NSIG) return fail(EINVAL);
    s->__bits[(sig - 1) / (8 * sizeof(long))] &= ~(1ul << ((sig - 1) % (8 * sizeof(long))));
    return 0;
}
int sigismember(const sigset_t *s, int sig) {
    if (sig <= 0 || sig >= NSIG) return fail(EINVAL);
    return (s->__bits[(sig - 1) / (8 * sizeof(long))] >> ((sig - 1) % (8 * sizeof(long)))) & 1;
}
// ---- POSIX signals (SV2b, 2026-12-08; docs/USERSPACE.md "Signals") ----
//
// The kernel keeps the signals sent and not taken, each thread's mask,
// and which signals this process handles or ignores (signal_config, told
// at each sigaction). A signal nobody handles takes its default action in
// the kernel (most end the process). One with a handler raises
// SIGNAL_PENDING on the threads that do not block it; the waits signals
// may interrupt (poll, select, epoll, sleeps, pause, sigsuspend, waitpid,
// sigwait) wait on it too, take the signals (signal_take) and run their
// handlers, then return EINTR. A thread that never waits so (a busy loop)
// runs its handlers at its next such wait. SIGCHLD is the C library's own:
// a child it started ending, seen by those waits.

#define SBIT(n) (1ull << ((n) - 1))
#define DEFAULT_IGNORE (SBIT(SIGCHLD) | SBIT(SIGCONT) | SBIT(SIGURG) | SBIT(SIGWINCH))
uint64_t __rx_sig_handled;

static void sig_config(void) {
    uint64_t h = 0, ig = 0;
    for (int s = 1; s < NSIG; s++) {
        if (actions[s].sa_handler == SIG_IGN) ig |= SBIT(s);
        else if (actions[s].sa_handler != SIG_DFL) h |= SBIT(s);
    }
    __rx_sig_handled = h;
    rx_syscall(0x36, (int64_t)h, (int64_t)ig, 0, 0, 0, 0);
}

static void setmask(uint64_t m) {
    __self()->sigmask = m;
    rx_syscall(0x37, (int64_t)m, 0, 0, 0, 0, 0);
}

// Run signal sig's handler on this thread (or its default action)
static void run_one(int sig, siginfo_t *si) {
    struct sigaction a = actions[sig];
    if (a.sa_handler == SIG_IGN) return;
    if (a.sa_handler == SIG_DFL) {
        if (DEFAULT_IGNORE & SBIT(sig)) return;
        // (the handler went meanwhile: its default action, the kernel's)
        rx_syscall(0x38, (int64_t)__self()->handle, sig, 0, 0, 0, 0);
        return;
    }
    if (a.sa_flags & SA_RESETHAND) {
        actions[sig].sa_handler = SIG_DFL;
        actions[sig].sa_flags &= ~SA_SIGINFO;
        sig_config();
    }
    uint64_t old = __self()->sigmask;
    uint64_t blk = old | a.sa_mask.__bits[0] | ((a.sa_flags & SA_NODEFER) ? 0 : SBIT(sig));
    if (blk != old) setmask(blk);
    int e = errno;
    if (a.sa_flags & SA_SIGINFO) a.sa_sigaction(sig, si, 0);
    else a.sa_handler(sig);
    errno = e;
    if (blk != old) setmask(old);
}

static void run_sig(int sig, int code) {
    siginfo_t si;
    memset(&si, 0, sizeof si);
    si.si_signo = sig;
    si.si_code = code;
    run_one(sig, &si);
}

int __rx_sig_run(void) {
    int ran = 0;
    for (;;) {
        uint64_t got = 0;
        if (rx_syscall(0x39, -1, 0, (int64_t)(uintptr_t)&got, 0, 0, 0) != 0 || !got) return ran;
        for (int s = 1; s < NSIG; s++) {
            if (got & SBIT(s)) {
                run_sig(s, SI_USER);
                ran++;
            }
        }
    }
}

int __rx_sig_items(rx_wait_item_t *it, int max) {
    if (!__rx_sig_handled || max < 1) return 0;
    struct __pthread *t = __self();
    it[0].handle = t->handle;
    it[0].waitfor = RX_SIGNAL_PENDING;
    it[0].pending = 0;
    int n = 1;
    if ((__rx_sig_handled & SBIT(SIGCHLD)) && !(t->sigmask & SBIT(SIGCHLD))) n += __spawn_child_items(it + 1, max - 1);
    return n;
}

int __rx_sig_after(rx_wait_item_t *it, int n) {
    if (n <= 0) return 0;
    int ran = 0;
    if (n > 1 && __spawn_children_ended(it + 1, n - 1)) {
        run_sig(SIGCHLD, CLD_EXITED);
        ran++;
    }
    if (it[0].pending & RX_SIGNAL_PENDING) ran += __rx_sig_run();
    return ran;
}

int sigprocmask(int how, const sigset_t *restrict set, sigset_t *restrict old) {
    uint64_t cur = __self()->sigmask, nm = cur;
    if (set) {
        uint64_t m = set->__bits[0];
        if (how == SIG_BLOCK) nm = cur | m;
        else if (how == SIG_UNBLOCK) nm = cur & ~m;
        else if (how == SIG_SETMASK) nm = m;
        else return fail(EINVAL);
        nm &= ~(SBIT(SIGKILL) | SBIT(SIGSTOP));
    }
    if (old) {
        sigemptyset(old);
        old->__bits[0] = cur;
    }
    if (nm != cur) {
        setmask(nm);
        // (what was waiting for them runs now, as on Unix)
        if (cur & ~nm) __rx_sig_run();
    }
    return 0;
}
int pthread_sigmask(int how, const sigset_t *restrict set, sigset_t *restrict old) {
    return sigprocmask(how, set, old) < 0 ? errno : 0;
}

int sigisemptyset(const sigset_t *s) { return s->__bits[0] == 0; }

// What waits blocked cannot be read without taking it: an empty set
int sigpending(sigset_t *set) { sigemptyset(set); return 0; }

int pthread_kill(pthread_t th, int sig) {
    struct __pthread *t = (struct __pthread *)th;
    if (sig < 0 || sig >= NSIG) return EINVAL;
    if (!sig) return 0;
    int64_t r = rx_syscall(0x38, (int64_t)t->handle, sig, 0, 0, 0, 0);
    if (r != 0) return r == RX_ERR_NOT_SUPPORTED ? EINVAL : ESRCH;
    if (t == __self()) __rx_sig_run();
    return 0;
}

// A signal sent to this thread: its handler has run (unless blocked) when
// raise returns; with none, its default action (most end the program)
int raise(int sig) {
    int e = pthread_kill((pthread_t)__self(), sig);
    return e ? fail(e) : 0;
}

void psignal(int sig, const char *s) {
    if (s && *s) fprintf(stderr, "%s: ", s);
    fprintf(stderr, "%s\n", strsignal(sig));
}

// Wait until a signal's handler has run (or SIGCHLD's child ended)
static void wait_for_signal(void) {
    for (;;) {
        if (__rx_sig_run()) return;
        rx_wait_item_t it[RX_SIG_ITEMS_MAX];
        int n = __rx_sig_items(it, RX_SIG_ITEMS_MAX);
        if (!n) {
            // no handler: nothing can end this wait but the end of the program
            rx_handle_t ev;
            if (rx_event_create(0, &ev) == RX_OK) rx_object_wait_one(ev, RX_EVENT_SIGNALED, RX_TIME_INFINITE, 0);
            continue;
        }
        rx_object_wait_many(it, (uint64_t)n, RX_TIME_INFINITE);
        if (__rx_sig_after(it, n)) return;
    }
}

int pause(void) {
    wait_for_signal();
    return fail(EINTR);
}

int sigsuspend(const sigset_t *mask) {
    uint64_t old = __self()->sigmask;
    if (mask) setmask(mask->__bits[0] & ~(SBIT(SIGKILL) | SBIT(SIGSTOP)));
    wait_for_signal();
    if (mask) setmask(old);
    return fail(EINTR);
}

// sigwait and friends: the signals in set (blocked, usually), taken one
// at a time, lowest first
int sigtimedwait(const sigset_t *restrict set, siginfo_t *restrict info, const struct timespec *restrict to) {
    uint64_t want = set->__bits[0] & ~(SBIT(SIGKILL) | SBIT(SIGSTOP));
    uint64_t deadline = to ? rx_clock_get_monotonic() + (uint64_t)to->tv_sec * 1000000000ull + (uint64_t)to->tv_nsec
                           : RX_TIME_INFINITE;
    for (;;) {
        uint64_t got = 0;
        if (rx_syscall(0x39, (int64_t)want, 3, (int64_t)(uintptr_t)&got, 0, 0, 0) == 0 && got) {
            int s = __builtin_ctzll(got) + 1;
            if (info) {
                memset(info, 0, sizeof *info);
                info->si_signo = s;
                info->si_code = SI_USER;
            }
            return s;
        }
        uint64_t now = rx_clock_get_monotonic();
        if (now >= deadline) return fail(EAGAIN);
        // Woken by its thread's SIGNAL_PENDING (one it does not block:
        // its handler runs, EINTR) or the process's (any signal; one not
        // in the set keeps it up: then 10 ms at most, and look again)
        uint32_t seen = 0;
        rx_object_wait_one(rx_proc_self, RX_SIGNAL_PENDING, 0, &seen);
        rx_wait_item_t it[1 + RX_SIG_ITEMS_MAX];
        int k = 0;
        uint64_t until = deadline;
        if (seen & RX_SIGNAL_PENDING) {
            if (until > now + 10000000ull) until = now + 10000000ull;
        } else {
            it[0].handle = rx_proc_self;
            it[0].waitfor = RX_SIGNAL_PENDING;
            it[0].pending = 0;
            k = 1;
        }
        int ns = __rx_sig_items(it + k, RX_SIG_ITEMS_MAX);
        if (k + ns) {
            rx_object_wait_many(it, (uint64_t)(k + ns), until);
        } else {
            struct timespec t = { 0, (long)(until - now) };
            nanosleep(&t, 0);
        }
        if (__rx_sig_after(it + k, ns)) return fail(EINTR);
    }
}
int sigwaitinfo(const sigset_t *restrict set, siginfo_t *restrict info) { return sigtimedwait(set, info, 0); }
int sigwait(const sigset_t *restrict set, int *restrict sig) {
    int s;
    while ((s = sigwaitinfo(set, 0)) < 0)
        if (errno != EINTR) return errno;
    *sig = s;
    return 0;
}

// ---- alarm and setitimer(ITIMER_REAL) (SV2b, 2026-12-08) ----
//
// A kernel timer and a thread of the C library's own, started the first
// time, which waits for it with every signal blocked and sends SIGALRM to
// the process (the kernel gives it to a thread that does not block it).
// A forked child starts with no alarm, as on Unix. ITIMER_VIRTUAL and
// ITIMER_PROF are not supported.
#include <sys/time.h>
#include <pthread.h>
static volatile int alarm_lock;
static rx_handle_t alarm_timer, alarm_wake;
static uint64_t alarm_at, alarm_every;   // monotonic ns; 0: none
static pid_t alarm_pid;

static void *alarm_main(void *arg) {
    (void)arg;
    sigset_t all;
    sigfillset(&all);
    pthread_sigmask(SIG_BLOCK, &all, 0);
    for (;;) {
        rx_wait_item_t it[2] = { { alarm_timer, RX_TIMER_SIGNALED, 0 }, { alarm_wake, RX_EVENT_SIGNALED, 0 } };
        rx_object_wait_many(it, 2, RX_TIME_INFINITE);
        rx_object_signal(alarm_wake, RX_EVENT_SIGNALED, 0);
        int fire = 0;
        __lock(&alarm_lock);
        uint64_t now = rx_clock_get_monotonic();
        if (alarm_at && now >= alarm_at) {
            fire = 1;
            if (alarm_every) {
                while (alarm_at <= now) alarm_at += alarm_every;
                rx_timer_set(alarm_timer, alarm_at, 0);
            } else {
                alarm_at = 0;
                rx_timer_cancel(alarm_timer);
            }
        }
        __unlock(&alarm_lock);
        if (fire) rx_syscall(0x38, (int64_t)rx_proc_self, SIGALRM, 0, 0, 0, 0);
    }
    return 0;
}

// (with alarm_lock held) the timer and its thread, made in this process
static int alarm_ready(void) {
    if (alarm_pid == getpid() && alarm_timer) return 0;
    // (a forked child: the parent's are not its own)
    alarm_at = alarm_every = 0;
    if (rx_timer_create(0, 0, &alarm_timer) != RX_OK) return -1;
    if (rx_event_create(0, &alarm_wake) != RX_OK) return -1;
    sigset_t all, old;
    sigfillset(&all);
    pthread_sigmask(SIG_SETMASK, &all, &old);
    pthread_t t;
    pthread_attr_t a;
    pthread_attr_init(&a);
    pthread_attr_setstacksize(&a, 64 * 1024);
    pthread_attr_setdetachstate(&a, PTHREAD_CREATE_DETACHED);
    int r = pthread_create(&t, &a, alarm_main, 0);
    pthread_sigmask(SIG_SETMASK, &old, 0);
    if (r) return -1;
    alarm_pid = getpid();
    return 0;
}

static void left_of(uint64_t at, struct timeval *tv) {
    uint64_t now = rx_clock_get_monotonic(), d = at > now ? at - now : (at ? 1000 : 0);
    tv->tv_sec = (time_t)(d / 1000000000ull);
    tv->tv_usec = (suseconds_t)(d % 1000000000ull / 1000);
}

int setitimer(int which, const struct itimerval *restrict nv, struct itimerval *restrict old) {
    if (which != ITIMER_REAL) return fail(ENOSYS);
    __lock(&alarm_lock);
    if (alarm_pid != getpid()) alarm_at = alarm_every = 0;
    if (old) {
        memset(old, 0, sizeof *old);
        if (alarm_at) {
            left_of(alarm_at, &old->it_value);
            old->it_interval.tv_sec = (time_t)(alarm_every / 1000000000ull);
            old->it_interval.tv_usec = (suseconds_t)(alarm_every % 1000000000ull / 1000);
        }
    }
    if (nv) {
        uint64_t v = (uint64_t)nv->it_value.tv_sec * 1000000000ull + (uint64_t)nv->it_value.tv_usec * 1000ull;
        uint64_t every = (uint64_t)nv->it_interval.tv_sec * 1000000000ull + (uint64_t)nv->it_interval.tv_usec * 1000ull;
        if (!v) {
            alarm_at = alarm_every = 0;
            if (alarm_pid == getpid() && alarm_timer) rx_timer_cancel(alarm_timer);
        } else if (alarm_ready() < 0) {
            __unlock(&alarm_lock);
            return fail(EAGAIN);
        } else {
            alarm_at = rx_clock_get_monotonic() + v;
            alarm_every = every;
            rx_timer_set(alarm_timer, alarm_at, 0);
            rx_object_signal(alarm_wake, 0, RX_EVENT_SIGNALED);
        }
    }
    __unlock(&alarm_lock);
    return 0;
}

int getitimer(int which, struct itimerval *cur) {
    if (which != ITIMER_REAL) return fail(ENOSYS);
    return setitimer(which, 0, cur);
}

unsigned int alarm(unsigned int seconds) {
    struct itimerval nv, old;
    memset(&nv, 0, sizeof nv);
    nv.it_value.tv_sec = seconds;
    if (setitimer(ITIMER_REAL, &nv, &old) < 0) return 0;
    return (unsigned)old.it_value.tv_sec + (old.it_value.tv_usec >= 500000 || (!old.it_value.tv_sec && old.it_value.tv_usec) ? 1 : 0);
}

// ---- users and groups (step 17): the kernel keeps them per process ----

static rx_creds_t creds_now(void) {
    rx_creds_t c;
    if (rx_process_get_creds(0, &c) != RX_OK) memset(&c, 0, sizeof c);
    return c;
}
static int creds_set(const rx_creds_t *c) { return rx_process_set_creds(c) == RX_OK ? 0 : fail(EPERM); }

uid_t getuid(void) { return creds_now().ruid; }
uid_t geteuid(void) { return creds_now().euid; }
gid_t getgid(void) { return creds_now().rgid; }
gid_t getegid(void) { return creds_now().egid; }

int getresuid(uid_t *r, uid_t *e, uid_t *s) {
    rx_creds_t c = creds_now();
    *r = c.ruid; *e = c.euid; *s = c.suid;
    return 0;
}
int getresgid(gid_t *r, gid_t *e, gid_t *s) {
    rx_creds_t c = creds_now();
    *r = c.rgid; *e = c.egid; *s = c.sgid;
    return 0;
}
// (uid_t)-1 leaves one unchanged
int setresuid(uid_t r, uid_t e, uid_t s) {
    rx_creds_t c = creds_now();
    if (r != (uid_t)-1) c.ruid = r;
    if (e != (uid_t)-1) c.euid = e;
    if (s != (uid_t)-1) c.suid = s;
    return creds_set(&c);
}
int setresgid(gid_t r, gid_t e, gid_t s) {
    rx_creds_t c = creds_now();
    if (r != (gid_t)-1) c.rgid = r;
    if (e != (gid_t)-1) c.egid = e;
    if (s != (gid_t)-1) c.sgid = s;
    return creds_set(&c);
}
// POSIX: root sets all three; others only the effective id (to the real or saved one)
int setuid(uid_t u) {
    rx_creds_t c = creds_now();
    if (c.euid == 0) c.ruid = c.euid = c.suid = u;
    else c.euid = u;
    return creds_set(&c);
}
int setgid(gid_t g) {
    rx_creds_t c = creds_now();
    if (c.euid == 0) c.rgid = c.egid = c.sgid = g;
    else c.egid = g;
    return creds_set(&c);
}
int seteuid(uid_t u) { return setresuid((uid_t)-1, u, (uid_t)-1); }
int setegid(gid_t g) { return setresgid((gid_t)-1, g, (gid_t)-1); }
int setreuid(uid_t r, uid_t e) { return setresuid(r, e, (uid_t)-1); }
int setregid(gid_t r, gid_t e) { return setresgid(r, e, (gid_t)-1); }
int setgroups(size_t n, const gid_t *list) {
    if (n > RX_MAX_GROUPS) return fail(EINVAL);
    rx_creds_t c = creds_now();
    c.ngroups = (uint32_t)n;
    for (size_t i = 0; i < n; i++) c.groups[i] = list[i];
    return creds_set(&c);
}
int getgroups(int n, gid_t list[]) {
    rx_creds_t c = creds_now();
    if (n == 0) return (int)c.ngroups;
    if ((uint32_t)n < c.ngroups) return fail(EINVAL);
    for (uint32_t i = 0; i < c.ngroups; i++) list[i] = c.groups[i];
    return (int)c.ngroups;
}
pid_t setsid(void) { return getpid(); }
// No process groups or sessions apart from the process itself
pid_t getpgrp(void) { return getpid(); }
pid_t getpgid(pid_t p) { return p ? p : getpid(); }
pid_t getsid(pid_t p) { return p ? p : getpid(); }
int getdtablesize(void) { return 1024; }
int setpgid(pid_t p, pid_t g) { (void)p; (void)g; return 0; }
// The parent's process id in a child made by fork; 0 otherwise (a
// program started with spawn does not know its parent)
pid_t __rx_ppid;
// The process that made this one (the kernel knows since SV2b: forked,
// spawned or exec'd alike); 0 if that was the kernel
pid_t getppid(void) {
    uint64_t k = 0;
    if (rx_object_get_info(rx_proc_self, 0x1002, &k, sizeof k, 0, 0) != RX_OK) return __rx_ppid;
    return (pid_t)k;
}
int chroot(const char *path) { (void)path; return fail(EPERM); }

// fork is in fork.c, execve in pspawn.c (2026-12-03)
int execv(const char *path, char *const argv[]) { return execve(path, argv, environ); }
// The file in each directory of PATH (/bin:/opt/bin when unset) in turn,
// as given if it has a '/'
int execvp(const char *file, char *const argv[]) {
    if (!file || !*file) return fail(ENOENT);
    if (strchr(file, '/')) return execve(file, argv, environ);
    const char *path = getenv("PATH");
    if (!path || !*path) path = "/bin:/opt/bin";
    char buf[4096];
    int err = ENOENT;
    for (const char *p = path; ; ) {
        const char *c = strchr(p, ':');
        size_t n = c ? (size_t)(c - p) : strlen(p);
        if (n + strlen(file) + 2 < sizeof buf) {
            memcpy(buf, n ? p : ".", n ? n : 1);
            size_t k = n ? n : 1;
            buf[k] = '/';
            strcpy(buf + k + 1, file);
            execve(buf, argv, environ);
            if (errno != ENOENT) err = errno;
        }
        if (!c) break;
        p = c + 1;
    }
    return fail(err);
}

// Sockets are in net.c (network step D2)

// ---- getopt ----

char *optarg;
int optind = 1, opterr = 1, optopt;
static int optpos = 1;

int getopt(int argc, char *const argv[], const char *opts) {
    if (optind == 0) { optind = 1; optpos = 1; } // reset
    if (optind >= argc || !argv[optind] || argv[optind][0] != '-' || !argv[optind][1]) return -1;
    if (!strcmp(argv[optind], "--")) {
        optind++;
        return -1;
    }
    int quiet = opts[0] == ':';
    char c = argv[optind][optpos];
    const char *o = c == ':' ? 0 : strchr(opts, c);
    optopt = c;
    if (!o) {
        if (opterr && !quiet) fprintf(stderr, "%s: unknown option -%c\n", argv[0], c);
        if (!argv[optind][++optpos]) { optind++; optpos = 1; }
        return '?';
    }
    if (o[1] == ':') {
        if (argv[optind][optpos + 1]) {
            optarg = &argv[optind][optpos + 1];
        } else if (optind + 1 < argc) {
            optarg = argv[++optind];
        } else {
            optind++;
            optpos = 1;
            if (opterr && !quiet) fprintf(stderr, "%s: option -%c needs a value\n", argv[0], c);
            return quiet ? ':' : '?';
        }
        optind++;
        optpos = 1;
        return c;
    }
    if (!argv[optind][++optpos]) { optind++; optpos = 1; }
    return c;
}

// Long options: --name, --name=value, --name value
int getopt_long(int argc, char *const argv[], const char *opts, const struct option *longopts, int *index) {
    if (optind == 0) { optind = 1; optpos = 1; }
    if (optpos == 1 && optind < argc && argv[optind] && !strncmp(argv[optind], "--", 2) && argv[optind][2]) {
        const char *name = argv[optind] + 2, *eq = strchr(name, '=');
        size_t len = eq ? (size_t)(eq - name) : strlen(name);
        for (int i = 0; longopts && longopts[i].name; i++) {
            if (strlen(longopts[i].name) != len || strncmp(longopts[i].name, name, len)) continue;
            optind++;
            optarg = 0;
            if (longopts[i].has_arg == required_argument) {
                if (eq) optarg = (char *)eq + 1;
                else if (optind < argc) optarg = argv[optind++];
                else {
                    if (opterr) fprintf(stderr, "%s: option --%s needs a value\n", argv[0], longopts[i].name);
                    return '?';
                }
            } else if (longopts[i].has_arg == optional_argument && eq) {
                optarg = (char *)eq + 1;
            }
            if (index) *index = i;
            if (longopts[i].flag) {
                *longopts[i].flag = longopts[i].val;
                return 0;
            }
            return longopts[i].val;
        }
        if (opterr) fprintf(stderr, "%s: unknown option --%.*s\n", argv[0], (int)len, name);
        optind++;
        return '?';
    }
    return getopt(argc, argv, opts);
}

// ---- strings ----

int bcmp(const void *a, const void *b, size_t n) { return memcmp(a, b, n); }

void *memrchr(const void *s, int c, size_t n) {
    const unsigned char *p = s;
    while (n--) if (p[n] == (unsigned char)c) return (void *)(p + n);
    return 0;
}

char *stpcpy(char *restrict d, const char *restrict s) {
    while ((*d = *s++)) d++;
    return d;
}

char *strsignal(int sig) {
    static const char *const names[] = {
        [SIGHUP] = "Hangup", [SIGINT] = "Interrupt", [SIGQUIT] = "Quit", [SIGILL] = "Illegal instruction",
        [SIGTRAP] = "Trace trap", [SIGABRT] = "Aborted", [SIGBUS] = "Bus error",
        [SIGFPE] = "Floating point exception", [SIGKILL] = "Killed", [SIGUSR1] = "User signal 1",
        [SIGSEGV] = "Segmentation fault", [SIGUSR2] = "User signal 2", [SIGPIPE] = "Broken pipe",
        [SIGALRM] = "Alarm clock", [SIGTERM] = "Terminated",
    };
    if (sig > 0 && sig < (int)(sizeof names / sizeof *names) && names[sig]) return (char *)names[sig];
    return "Unknown signal";
}

// ---- Linux interfaces that Rustux doesn't have: callers fall back ----

int inotify_init1(int flags) { (void)flags; return fail(ENOSYS); }
int inotify_add_watch(int fd, const char *path, uint32_t mask) { (void)fd; (void)path; (void)mask; return fail(ENOSYS); }
int inotify_rm_watch(int fd, int wd) { (void)fd; (void)wd; return fail(ENOSYS); }
ssize_t sendfile(int out, int in, off_t *off, size_t n) { (void)out; (void)in; (void)off; (void)n; return fail(ENOSYS); }
ssize_t splice(int in, off_t *ioff, int out, off_t *ooff, size_t n, unsigned flags) {
    (void)in; (void)ioff; (void)out; (void)ooff; (void)n; (void)flags;
    return fail(ENOSYS);
}
int __libc_current_sigrtmin(void) { return 34; }
int __libc_current_sigrtmax(void) { return 64; }
int sched_getscheduler(pid_t pid) { (void)pid; return 0; } // SCHED_OTHER

// Every CPU
int sched_getaffinity(pid_t pid, size_t size, cpu_set_t *set) {
    (void)pid;
    memset(set, 0, size);
    long n = sysconf(_SC_NPROCESSORS_ONLN);
    for (long i = 0; i < n && (size_t)i < size * 8; i++) ((unsigned char *)set)[i / 8] |= (unsigned char)(1 << (i % 8));
    return 0;
}

// Pinning a thread (Servo pins its busy threads to the big cores): the
// kernel's scheduler places threads itself, so this is accepted and ignored
int sched_setaffinity(pid_t pid, size_t size, const cpu_set_t *set) { (void)pid; (void)size; (void)set; return 0; }

// Policies and priorities: accepted, not acted on (the kernel's scheduler
// has its own); one priority, 0
int sched_get_priority_max(int policy) { return policy == SCHED_FIFO || policy == SCHED_RR ? 99 : 0; }
int sched_get_priority_min(int policy) { return policy == SCHED_FIFO || policy == SCHED_RR ? 1 : 0; }
int sched_setscheduler(pid_t pid, int policy, const struct sched_param *p) { (void)pid; (void)policy; (void)p; return 0; }
int sched_getparam(pid_t pid, struct sched_param *p) { (void)pid; p->sched_priority = 0; return 0; }
int sched_setparam(pid_t pid, const struct sched_param *p) { (void)pid; (void)p; return 0; }

// ---- more Linux interfaces ----

// No extended attributes
ssize_t fgetxattr(int fd, const char *name, void *v, size_t n) { (void)fd; (void)name; (void)v; (void)n; return fail(ENODATA); }
ssize_t getxattr(const char *p, const char *name, void *v, size_t n) { (void)p; (void)name; (void)v; (void)n; return fail(ENODATA); }
ssize_t lgetxattr(const char *p, const char *name, void *v, size_t n) { (void)p; (void)name; (void)v; (void)n; return fail(ENODATA); }
ssize_t flistxattr(int fd, char *list, size_t n) { (void)fd; (void)list; (void)n; return 0; }
ssize_t listxattr(const char *p, char *list, size_t n) { (void)p; (void)list; (void)n; return 0; }
ssize_t llistxattr(const char *p, char *list, size_t n) { (void)p; (void)list; (void)n; return 0; }
int fsetxattr(int fd, const char *name, const void *v, size_t n, int f) { (void)fd; (void)name; (void)v; (void)n; (void)f; return fail(ENOTSUP); }
int setxattr(const char *p, const char *name, const void *v, size_t n, int f) { (void)p; (void)name; (void)v; (void)n; (void)f; return fail(ENOTSUP); }
int lsetxattr(const char *p, const char *name, const void *v, size_t n, int f) { (void)p; (void)name; (void)v; (void)n; (void)f; return fail(ENOTSUP); }

ssize_t tee(int in, int out, size_t n, unsigned flags) { (void)in; (void)out; (void)n; (void)flags; return fail(ENOSYS); }
int posix_fadvise(int fd, off_t off, off_t len, int advice) { (void)fd; (void)off; (void)len; (void)advice; return 0; }

#include <sys/resource.h>
int getrlimit(int resource, struct rlimit *r) {
    r->rlim_cur = r->rlim_max = resource == 7 ? MAX_FDS : ~0ul; // RLIMIT_NOFILE
    if (resource == 3) r->rlim_cur = r->rlim_max = 256 * 1024; // RLIMIT_STACK
    return 0;
}
int setrlimit(int resource, const struct rlimit *r) { (void)resource; (void)r; return 0; }

#include <sys/sysinfo.h>
int sysinfo(struct sysinfo *s) {
    rx_system_stats_t st;
    memset(s, 0, sizeof *s);
    memset(&st, 0, sizeof st);
    if (rx_system_get_stats(&st) != RX_OK) return fail(EINVAL);
    s->uptime = (long)(st.uptime / 1000000000ull);
    s->totalram = st.total_bytes;
    s->freeram = st.free_bytes;
    s->procs = (unsigned short)st.threads;
    s->mem_unit = 1;
    return 0;
}

// flock (2026-12-03, <sys/file.h>): no locks between processes yet, so it
// only checks its arguments
#include <sys/file.h>
int flock(int fd, int op) {
    int kind = op & ~LOCK_NB;
    if (fcntl(fd, F_GETFD) < 0) return -1;
    if (kind != LOCK_SH && kind != LOCK_EX && kind != LOCK_UN) {
        errno = EINVAL;
        return -1;
    }
    return 0;
}

// getrusage (2026-12-03): the CPU time used, all as user time (the kernel
// counts one figure a process); the rest zero
int getrusage(int who, struct rusage *u) {
    memset(u, 0, sizeof *u);
    if (who == RUSAGE_CHILDREN) return 0;
    rx_info_task_runtime_t rt;
    if (rx_object_get_info(rx_proc_self, RX_INFO_TASK_RUNTIME, &rt, sizeof rt, 0, 0) != RX_OK) return 0;
    u->ru_utime.tv_sec = (time_t)(rt.cpu_time / 1000000000ull);
    u->ru_utime.tv_usec = (long)(rt.cpu_time % 1000000000ull / 1000);
    return 0;
}

int getpriority(int which, id_t who) {
    (void)which;
    (void)who;
    errno = 0;
    return 0;
}

int setpriority(int which, id_t who, int prio) {
    (void)which;
    (void)who;
    (void)prio;
    return 0;
}

// pathconf (2026-12-03, W3): the same limits everywhere
static long path_limit(int name) {
    switch (name) {
    case _PC_LINK_MAX: return 65000;
    case _PC_MAX_CANON: case _PC_MAX_INPUT: return 4096;
    case _PC_NAME_MAX: return 255;
    case _PC_PATH_MAX: return 4096;
    case _PC_PIPE_BUF: return 4096;
    default: errno = EINVAL; return -1;
    }
}
long pathconf(const char *path, int name) { (void)path; return path_limit(name); }
long fpathconf(int fd, int name) { (void)fd; return path_limit(name); }

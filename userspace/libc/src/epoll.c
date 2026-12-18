// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// eventfd and epoll (2026-12-07, W4c: what mio, and so tokio and Servo's
// networking, needs). Both live in the library: an eventfd is a counter
// with an event that is signalled while the counter is not zero; an epoll
// set is a list of fds that epoll_wait polls with the same code as
// poll(), plus an event that wakes a waiting thread when another changes
// the list (tokio registers sockets while its driver waits).
//
// Edge-triggered entries (EPOLLET): each direction (in, out, hang-up) is
// reported once, then left out of the waits until the program has used
// the fd again (any call naming it bumps its epoch: a read or write that
// ended in EAGAIN, as the edge-triggered contract asks), while the other
// directions are still waited for (a socket reported writable is still
// watched for data): at worst an extra report after a partial read, never
// a missed one for a program that reads until EAGAIN. EPOLLONESHOT entries
// are switched off once reported until EPOLL_CTL_MOD.
//
// Not yet: the state is per process (an eventfd or epoll set copied by
// fork is a copy, not shared); EPOLLEXCLUSIVE and EPOLLWAKEUP are
// accepted and ignored; an epoll set inside poll() is looked at every
// 10 ms.

#include "libc.h"
#include <errno.h>
#include <poll.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <time.h>
#include <unistd.h>

#define O_NONBLOCK_ 04000

static int fail(int e) {
    errno = e;
    return -1;
}

// ---- the shared part of an eventfd or epoll set ----

struct evfd {
    int refs;
    int semaphore;
    uint64_t count;
};

struct epitem {
    int fd;
    uint32_t events;   // EPOLL* asked for, with EPOLLET / EPOLLONESHOT
    uint64_t data;
    int off;           // EPOLLONESHOT: reported, waiting for EPOLL_CTL_MOD
    uint32_t latched;  // EPOLLET: the directions reported at `seen`
    uint32_t seen;     // the fd's epoch when reported
};

struct ep {
    int refs;
    volatile int lock;
    int n, cap;
    struct epitem *items;
    struct ep *next;   // on the list of every set (closing an fd removes it from them)
    rx_handle_t wake;  // the set's event (a copy of the fd's handle)
};

static struct ep *all_sets;
static volatile int all_lock;

void __ext_ref(struct fd *f) {
    if (f->ext) __atomic_add_fetch((int *)f->ext, 1, __ATOMIC_ACQ_REL);   // refs is first in both
}

void __ext_release(struct fd *f) {
    if (!f->ext) return;
    if (__atomic_sub_fetch((int *)f->ext, 1, __ATOMIC_ACQ_REL) == 0) {
        if (f->kind == RX_FD_EPOLL) {
            struct ep *e = f->ext;
            __lock(&all_lock);
            for (struct ep **pp = &all_sets; *pp; pp = &(*pp)->next)
                if (*pp == e) {
                    *pp = e->next;
                    break;
                }
            __unlock(&all_lock);
            if (e->wake) rx_handle_close(e->wake);
            free(e->items);
        }
        free(f->ext);
    }
    f->ext = 0;
}

static int new_fd(int kind, void *ext, int flags) {
    rx_handle_t ev;
    if (rx_event_create(0, &ev) != RX_OK) {
        free(ext);
        return fail(ENOMEM);
    }
    int fd = __fd_alloc(0);
    if (fd < 0) {
        rx_handle_close(ev);
        free(ext);
        return -1;
    }
    struct fd n = { 0 };
    n.kind = kind;
    n.handle = ev;
    n.ext = ext;
    n.flags = (flags & O_NONBLOCK_) ? O_NONBLOCK_ : 0;
    n.cloexec = (flags & 02000000) ? 1 : 0;
    __fds[fd] = n;
    return fd;
}

// ---- eventfd ----

int eventfd(unsigned int value, int flags) {
    if (flags & ~(EFD_SEMAPHORE | EFD_CLOEXEC | EFD_NONBLOCK)) return fail(EINVAL);
    struct evfd *e = calloc(1, sizeof *e);
    if (!e) return fail(ENOMEM);
    e->refs = 1;
    e->semaphore = (flags & EFD_SEMAPHORE) != 0;
    e->count = value;
    int fd = new_fd(RX_FD_EVENT, e, flags);
    if (fd >= 0 && value) rx_object_signal(__fds[fd].handle, 0, RX_USER_SIGNAL_0);
    return fd;
}

int __eventfd_ready(struct fd *f) {
    return __atomic_load_n(&((struct evfd *)f->ext)->count, __ATOMIC_ACQUIRE) != 0;
}

long __eventfd_read(struct fd *f, char *buf, size_t n) {
    struct evfd *e = f->ext;
    if (n < 8) return fail(EINVAL);
    for (;;) {
        uint64_t c = __atomic_load_n(&e->count, __ATOMIC_ACQUIRE), take;
        if (c == 0) {
            if (f->flags & O_NONBLOCK_) return fail(EAGAIN);
            rx_object_wait_one(f->handle, RX_USER_SIGNAL_0, RX_TIME_INFINITE, 0);
            continue;
        }
        take = e->semaphore ? 1 : c;
        if (!__atomic_compare_exchange_n(&e->count, &c, c - take, 0, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) continue;
        // Down to zero: clear the signal, then set it again if a writer
        // came in between
        if (c - take == 0) {
            rx_object_signal(f->handle, RX_USER_SIGNAL_0, 0);
            if (__atomic_load_n(&e->count, __ATOMIC_ACQUIRE)) rx_object_signal(f->handle, 0, RX_USER_SIGNAL_0);
        }
        memcpy(buf, &take, 8);
        return 8;
    }
}

long __eventfd_write(struct fd *f, const char *buf, size_t n) {
    struct evfd *e = f->ext;
    uint64_t v;
    if (n < 8) return fail(EINVAL);
    memcpy(&v, buf, 8);
    if (v == UINT64_MAX) return fail(EINVAL);
    for (;;) {
        uint64_t c = __atomic_load_n(&e->count, __ATOMIC_ACQUIRE);
        if (c > UINT64_MAX - 1 - v) {
            // Would pass the largest count: wait until a reader takes some
            if (f->flags & O_NONBLOCK_) return fail(EAGAIN);
            struct timespec t = { 0, 1000000 };
            nanosleep(&t, 0);
            continue;
        }
        if (__atomic_compare_exchange_n(&e->count, &c, c + v, 0, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) break;
    }
    if (v) rx_object_signal(f->handle, 0, RX_USER_SIGNAL_0);
    return 8;
}

int eventfd_read(int fd, eventfd_t *value) {
    return read(fd, value, 8) == 8 ? 0 : -1;
}

int eventfd_write(int fd, eventfd_t value) {
    return write(fd, &value, 8) == 8 ? 0 : -1;
}

// ---- epoll ----

int epoll_create1(int flags) {
    if (flags & ~EPOLL_CLOEXEC) return fail(EINVAL);
    struct ep *e = calloc(1, sizeof *e);
    if (!e) return fail(ENOMEM);
    e->refs = 1;
    int fd = new_fd(RX_FD_EPOLL, e, flags);
    if (fd >= 0) {
        rx_handle_duplicate(__fds[fd].handle, RX_RIGHT_SAME_RIGHTS, &e->wake);
        __lock(&all_lock);
        e->next = all_sets;
        all_sets = e;
        __unlock(&all_lock);
    }
    return fd;
}

// A latched edge-triggered fd was used again (fd.c's __fd_get): wake the
// threads waiting on epoll sets so they look at it again (it was left out
// of their waits). Rare: once per report of an edge-triggered fd.
void __epoll_poke(void) {
    __lock(&all_lock);
    for (struct ep *e = all_sets; e; e = e->next)
        if (e->wake) rx_object_signal(e->wake, 0, RX_USER_SIGNAL_0);
    __unlock(&all_lock);
}

// fd is being closed (or replaced by dup2): it leaves every epoll set, so
// a later fd of the same number is not taken for it (Linux removes a file
// from its sets when it is closed)
void __epoll_forget(int fd) {
    if (!__atomic_load_n(&all_sets, __ATOMIC_ACQUIRE)) return;
    __lock(&all_lock);
    for (struct ep *e = all_sets; e; e = e->next) {
        __lock(&e->lock);
        for (int i = 0; i < e->n; i++)
            if (e->items[i].fd == fd) {
                e->items[i] = e->items[--e->n];
                break;
            }
        __unlock(&e->lock);
    }
    __unlock(&all_lock);
}

int epoll_create(int size) {
    if (size <= 0) return fail(EINVAL);
    return epoll_create1(0);
}

static struct ep *ep_of(int epfd, struct fd **pf) {
    struct fd *f = __fd_get(epfd);
    if (!f) return 0;
    if (f->kind != RX_FD_EPOLL) {
        errno = EINVAL;
        return 0;
    }
    if (pf) *pf = f;
    return f->ext;
}

static int find(struct ep *e, int fd) {
    for (int i = 0; i < e->n; i++)
        if (e->items[i].fd == fd) return i;
    return -1;
}

int epoll_ctl(int epfd, int op, int fd, struct epoll_event *ev) {
    struct fd *ef;
    struct ep *e = ep_of(epfd, &ef);
    if (!e) return -1;
    struct fd *t = __fd_get(fd);
    if (!t) return -1;
    if (fd == epfd) return fail(EINVAL);
    if (t->kind == RX_FD_FILE) return fail(EPERM);   // as Linux: regular files and directories
    if (op != EPOLL_CTL_DEL && !ev) return fail(EFAULT);
    __lock(&e->lock);
    int i = find(e, fd), r = 0;
    switch (op) {
    case EPOLL_CTL_ADD:
        if (i >= 0) {
            r = EEXIST;
            break;
        }
        if (e->n == e->cap) {
            int cap = e->cap ? e->cap * 2 : 16;
            struct epitem *n = realloc(e->items, (size_t)cap * sizeof *n);
            if (!n) {
                r = ENOMEM;
                break;
            }
            e->items = n;
            e->cap = cap;
        }
        i = e->n++;
        memset(&e->items[i], 0, sizeof e->items[i]);
        e->items[i].fd = fd;
        e->items[i].events = ev->events;
        e->items[i].data = ev->data.u64;
        break;
    case EPOLL_CTL_MOD:
        if (i < 0) {
            r = ENOENT;
            break;
        }
        e->items[i].events = ev->events;
        e->items[i].data = ev->data.u64;
        e->items[i].off = 0;
        e->items[i].latched = 0;
        break;
    case EPOLL_CTL_DEL:
        if (i < 0) {
            r = ENOENT;
            break;
        }
        e->items[i] = e->items[--e->n];
        break;
    default:
        r = EINVAL;
    }
    __unlock(&e->lock);
    if (r) return fail(r);
    // A thread waiting on the set looks at the new list
    rx_object_signal(ef->handle, 0, RX_USER_SIGNAL_0);
    return 0;
}

static short to_poll(uint32_t ev) {
    short p = 0;
    if (ev & (EPOLLIN | EPOLLRDNORM)) p |= POLLIN;
    if (ev & EPOLLPRI) p |= POLLPRI;
    if (ev & (EPOLLOUT | EPOLLWRNORM)) p |= POLLOUT;
    return p;
}

static uint32_t from_poll(short r, uint32_t asked) {
    uint32_t ev = 0;
    if (r & POLLIN) ev |= EPOLLIN | (asked & EPOLLRDNORM);
    if (r & POLLPRI) ev |= EPOLLPRI;
    if (r & POLLOUT) ev |= EPOLLOUT | (asked & EPOLLWRNORM);
    if (r & POLLERR) ev |= EPOLLERR;
    if (r & POLLHUP) ev |= EPOLLHUP | ((asked & EPOLLRDHUP) ? EPOLLRDHUP | EPOLLIN : 0);
    return ev & (asked | EPOLLERR | EPOLLHUP);
}

// One look at the set: fds to poll (and the item each came from), with
// edge-triggered entries left out until their fd was used again
static int gather(struct ep *e, struct pollfd **pfds, int **idx) {
    __lock(&e->lock);
    int n = 0;
    *pfds = malloc((size_t)(e->n ? e->n : 1) * sizeof **pfds);
    *idx = malloc((size_t)(e->n ? e->n : 1) * sizeof **idx);
    if (!*pfds || !*idx) {
        __unlock(&e->lock);
        free(*pfds);
        free(*idx);
        return -1;
    }
    for (int i = 0; i < e->n; i++) {
        struct epitem *it = &e->items[i];
        if (it->off) continue;
        uint32_t ask = it->events;
        if (it->events & EPOLLET) {
            if (it->latched && __atomic_load_n(&__fds[it->fd].epoch, __ATOMIC_RELAXED) != it->seen) it->latched = 0;
            if (it->latched & (EPOLLHUP | EPOLLERR)) continue;   // nothing new comes after a hang-up
            ask &= ~it->latched;
            if (!to_poll(ask)) continue;
        }
        (*pfds)[n].fd = it->fd;
        (*pfds)[n].events = to_poll(ask);
        (*pfds)[n].revents = 0;
        (*idx)[n++] = i;
    }
    __unlock(&e->lock);
    return n;
}

// Turn poll's results into events; items removed or changed meanwhile
// are skipped. Returns how many were written.
static int collect(struct ep *e, struct pollfd *p, int *idx, int n, struct epoll_event *out, int max, int consume) {
    int k = 0;
    __lock(&e->lock);
    for (int j = 0; j < n && k < max; j++) {
        if (!p[j].revents) continue;
        int i = idx[j];
        if (i >= e->n || e->items[i].fd != p[j].fd) {
            i = find(e, p[j].fd);
            if (i < 0) continue;
        }
        struct epitem *it = &e->items[i];
        if (p[j].revents & POLLNVAL) {
            // The fd was closed: it leaves the set, as Linux drops a closed file
            if (consume) e->items[i] = e->items[--e->n];
            continue;
        }
        uint32_t ev = from_poll(p[j].revents, it->events);
        if (it->events & EPOLLET) ev &= ~it->latched;
        if (!ev) continue;
        if (out) {
            out[k].events = ev;
            out[k].data.u64 = it->data;
        }
        k++;
        if (!consume) continue;
        if (it->events & EPOLLONESHOT) it->off = 1;
        if (it->events & EPOLLET) {
            uint32_t now = __atomic_load_n(&__fds[it->fd].epoch, __ATOMIC_RELAXED);
            if (now != it->seen) it->latched = 0;
            it->latched |= ev & (EPOLLIN | EPOLLPRI | EPOLLOUT | EPOLLHUP | EPOLLERR | EPOLLRDHUP);
            it->seen = now;
            __atomic_store_n(&__fds[it->fd].ep_latched, 1, __ATOMIC_RELEASE);
        }
    }
    __unlock(&e->lock);
    return k;
}

int __epoll_peek(struct fd *f) {
    struct ep *e = f->ext;
    struct pollfd *p;
    int *idx;
    int n = gather(e, &p, &idx);
    if (n < 0) return 0;
    if (n == 0) {
        // (nothing to look at: gather's arrays all the same)
        free(p);
        free(idx);
        return 0;
    }
    int r = __poll_core(p, (unsigned long)n, 0, 0, 0, 0, 0);
    int k = r > 0 ? collect(e, p, idx, n, 0, n, 0) : 0;
    free(p);
    free(idx);
    return k > 0;
}

int epoll_wait(int epfd, struct epoll_event *events, int maxevents, int timeout) {
    struct fd *ef;
    struct ep *e = ep_of(epfd, &ef);
    if (!e) return -1;
    if (maxevents <= 0 || !events) return fail(EINVAL);
    uint64_t deadline = timeout < 0 ? RX_TIME_INFINITE
                        : timeout == 0 ? 0
                        : rx_clock_get_monotonic() + (uint64_t)timeout * 1000000ull;
    for (int spurious = 0;; spurious++) {
        // Changes made from here on wake the wait below
        rx_object_signal(ef->handle, RX_USER_SIGNAL_0, 0);
        struct pollfd *p;
        int *idx;
        int n = gather(e, &p, &idx);
        if (n < 0) return fail(ENOMEM);
        int fired = 0;
        int r = __poll_core(p, (unsigned long)n, timeout, deadline, ef->handle, RX_USER_SIGNAL_0, &fired);
        int k = 0;
        if (r > 0) k = collect(e, p, idx, n, events, maxevents, 1);
        free(p);
        free(idx);
        if (r < 0) return -1;
        if (k > 0 || timeout == 0) return k;
        if (deadline != RX_TIME_INFINITE && rx_clock_get_monotonic() >= deadline) return 0;
        // The list changed, or what woke us was taken by another reader
        // or was a closed fd's: look again, without spinning
        if (!fired && spurious >= 3) {
            struct timespec t = { 0, 1000000 };
            nanosleep(&t, 0);
        }
    }
}

int epoll_pwait(int epfd, struct epoll_event *events, int maxevents, int timeout, const sigset_t *sigmask) {
    // (SV2b) the mask for the wait, the old one back after
    sigset_t old;
    if (sigmask) pthread_sigmask(SIG_SETMASK, sigmask, &old);
    int r = epoll_wait(epfd, events, maxevents, timeout);
    int e = errno;
    if (sigmask) pthread_sigmask(SIG_SETMASK, &old, 0);
    errno = e;
    return r;
}

int epoll_pwait2(int epfd, struct epoll_event *events, int maxevents, const struct timespec *t, const sigset_t *sigmask) {
    int ms = t ? (int)(t->tv_sec * 1000 + (t->tv_nsec + 999999) / 1000000) : -1;
    return epoll_pwait(epfd, events, maxevents, ms, sigmask);
}

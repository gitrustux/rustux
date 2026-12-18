// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// epolltest: eventfd and epoll (2026-12-07, W4c; libc/src/epoll.c), the
// way mio (tokio, Servo's networking) uses them: counters and their
// semaphore mode, level- and edge-triggered entries, one-shot entries,
// changing and removing entries, a closed fd leaving the set, a socket
// registered by another thread while one waits, time limits, 300 fds,
// TCP sockets through netd, and an epoll set inside poll.

#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <poll.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

static int failed;

static void check(int ok, const char *what) {
    printf("  %s %s\n", ok ? "ok  " : "FAIL", what);
    if (!ok) failed++;
}

static long ms_now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

static int add(int ep, int fd, uint32_t events, uint64_t data) {
    struct epoll_event e = { events, { .u64 = data } };
    return epoll_ctl(ep, EPOLL_CTL_ADD, fd, &e);
}

static int wait1(int ep, int timeout, uint64_t *data, uint32_t *events) {
    struct epoll_event e[8];
    int n = epoll_wait(ep, e, 8, timeout);
    if (n > 0) {
        if (data) *data = e[0].data.u64;
        if (events) *events = e[0].events;
    }
    return n;
}

struct later { int ep, fd, ms; };

static void *add_later(void *arg) {
    struct later *l = arg;
    usleep((useconds_t)l->ms * 1000);
    add(l->ep, l->fd, EPOLLIN, 99);
    return 0;
}

static void *write_later(void *arg) {
    struct later *l = arg;
    usleep((useconds_t)l->ms * 1000);
    eventfd_write(l->fd, 5);
    return 0;
}

int main(void) {
    printf("epolltest: eventfd and epoll\n");
#if defined(__x86_64__)
    check(sizeof(struct epoll_event) == 12, "struct epoll_event is packed (12 bytes) as on Linux x86-64");
#else
    check(sizeof(struct epoll_event) == 16, "struct epoll_event is 16 bytes (not packed) as on Linux off x86-64");
#endif

    // 1. eventfd: a counter
    int ev = eventfd(3, EFD_NONBLOCK);
    eventfd_t v = 0;
    check(ev >= 0 && eventfd_read(ev, &v) == 0 && v == 3, "eventfd: the initial count is read");
    check(eventfd_read(ev, &v) < 0 && errno == EAGAIN, "eventfd: empty, a non-blocking read gives EAGAIN");
    eventfd_write(ev, 2);
    eventfd_write(ev, 5);
    check(eventfd_read(ev, &v) == 0 && v == 7, "eventfd: writes add up; a read takes all of it");
    char small[4];
    check(read(ev, small, 4) < 0 && errno == EINVAL, "eventfd: reads of less than 8 bytes are refused");
    close(ev);
    int sem = eventfd(2, EFD_SEMAPHORE | EFD_NONBLOCK);
    eventfd_t a = 0, b = 0, c = 0;
    eventfd_read(sem, &a);
    eventfd_read(sem, &b);
    check(a == 1 && b == 1 && eventfd_read(sem, &c) < 0, "eventfd: in semaphore mode each read takes 1");
    close(sem);
    // blocking read woken by another thread
    int evb = eventfd(0, 0);
    struct later wl = { 0, evb, 100 };
    pthread_t th;
    pthread_create(&th, 0, write_later, &wl);
    long t0 = ms_now();
    eventfd_read(evb, &v);
    pthread_join(th, 0);
    check(v == 5 && ms_now() - t0 >= 80, "eventfd: a blocking read waits for another thread's write");
    struct pollfd pf = { evb, POLLIN, 0 };
    check(poll(&pf, 1, 0) == 0, "eventfd: poll says not readable at zero");
    eventfd_write(evb, 1);
    check(poll(&pf, 1, 0) == 1 && (pf.revents & POLLIN), "eventfd: poll says readable once written");
    eventfd_read(evb, &v);

    // 2. epoll, level-triggered, with a pipe
    int ep = epoll_create1(EPOLL_CLOEXEC);
    int p[2];
    pipe(p);
    fcntl(p[0], F_SETFL, O_NONBLOCK);
    check(ep >= 0 && add(ep, p[0], EPOLLIN, 1) == 0, "epoll: created, a pipe added");
    check(add(ep, p[0], EPOLLIN, 1) < 0 && errno == EEXIST, "epoll: adding it again gives EEXIST");
    t0 = ms_now();
    check(wait1(ep, 150, 0, 0) == 0 && ms_now() - t0 >= 140, "epoll: nothing ready, the wait ends at its time limit");
    write(p[1], "abc", 3);
    uint64_t d = 0;
    uint32_t e = 0;
    check(wait1(ep, 1000, &d, &e) == 1 && d == 1 && (e & EPOLLIN), "epoll: the pipe's data is reported with its data word");
    check(wait1(ep, 0, 0, 0) == 1, "epoll: level-triggered, it is reported again while unread");
    char buf[64];
    read(p[0], buf, sizeof buf);
    check(wait1(ep, 0, 0, 0) == 0, "epoll: read, it is no longer reported");

    // 3. edge-triggered
    struct epoll_event m = { EPOLLIN | EPOLLET, { .u64 = 2 } };
    check(epoll_ctl(ep, EPOLL_CTL_MOD, p[0], &m) == 0, "epoll: changed to edge-triggered");
    write(p[1], "x", 1);
    check(wait1(ep, 1000, &d, 0) == 1 && d == 2, "epoll ET: new data is reported");
    t0 = ms_now();
    check(wait1(ep, 100, 0, 0) == 0, "epoll ET: not reported again while the program has not read");
    while (read(p[0], buf, sizeof buf) > 0) {}
    write(p[1], "y", 1);
    check(wait1(ep, 1000, &d, 0) == 1 && d == 2, "epoll ET: read to EAGAIN, the next data is reported");
    while (read(p[0], buf, sizeof buf) > 0) {}

    // 4. one-shot
    m.events = EPOLLIN | EPOLLONESHOT;
    m.data.u64 = 3;
    epoll_ctl(ep, EPOLL_CTL_MOD, p[0], &m);
    write(p[1], "z", 1);
    check(wait1(ep, 1000, &d, 0) == 1 && d == 3, "epoll one-shot: reported once");
    check(wait1(ep, 50, 0, 0) == 0, "epoll one-shot: then off, though still readable");
    epoll_ctl(ep, EPOLL_CTL_MOD, p[0], &m);
    check(wait1(ep, 1000, &d, 0) == 1, "epoll one-shot: EPOLL_CTL_MOD arms it again");
    read(p[0], buf, sizeof buf);

    // 5. removing, writable, hang-up, a closed fd
    check(epoll_ctl(ep, EPOLL_CTL_DEL, p[0], 0) == 0 && epoll_ctl(ep, EPOLL_CTL_DEL, p[0], 0) < 0 && errno == ENOENT,
          "epoll: removed, removing again gives ENOENT");
    add(ep, p[1], EPOLLOUT, 4);
    check(wait1(ep, 1000, &d, &e) == 1 && d == 4 && (e & EPOLLOUT), "epoll: a pipe's write end is writable");
    epoll_ctl(ep, EPOLL_CTL_DEL, p[1], 0);
    add(ep, p[0], EPOLLIN | EPOLLRDHUP, 5);
    close(p[1]);
    check(wait1(ep, 1000, &d, &e) == 1 && d == 5 && (e & EPOLLHUP), "epoll: the writer gone, EPOLLHUP");
    close(p[0]);
    check(wait1(ep, 50, 0, 0) == 0, "epoll: a closed fd leaves the set");

    // 6. another thread adds an fd while one waits (tokio does this)
    int evr = eventfd(1, EFD_NONBLOCK);
    struct later l = { ep, evr, 100 };
    pthread_create(&th, 0, add_later, &l);
    t0 = ms_now();
    int n = wait1(ep, 3000, &d, 0);
    pthread_join(th, 0);
    check(n == 1 && d == 99 && ms_now() - t0 < 2000, "epoll: an fd added by another thread wakes the waiting one");
    epoll_ctl(ep, EPOLL_CTL_DEL, evr, 0);
    close(evr);

    // 7. many fds
    enum { MANY = 150 };
    int pp[MANY][2], okmany = 1;
    for (int i = 0; i < MANY; i++) {
        if (pipe(pp[i]) < 0 || add(ep, pp[i][0], EPOLLIN, 1000 + (uint64_t)i) < 0) okmany = 0;
    }
    write(pp[MANY - 7][1], "!", 1);
    n = wait1(ep, 1000, &d, 0);
    check(okmany && n == 1 && d == 1000 + MANY - 7, "epoll: 150 pipes (300 fds), the one written is reported");
    for (int i = 0; i < MANY; i++) {
        epoll_ctl(ep, EPOLL_CTL_DEL, pp[i][0], 0);
        close(pp[i][0]);
        close(pp[i][1]);
    }

    // 8. TCP through netd: accept, read, write
    int ls = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0);
    struct sockaddr_in sa = { 0 };
    sa.sin_family = AF_INET;
    sa.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    sa.sin_port = htons(47311);
    int one = 1;
    setsockopt(ls, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
    int tcp_ok = ls >= 0 && bind(ls, (struct sockaddr *)&sa, sizeof sa) == 0 && listen(ls, 8) == 0;
    if (tcp_ok) {
        add(ep, ls, EPOLLIN | EPOLLET, 10);
        int cs = socket(AF_INET, SOCK_STREAM, 0);
        connect(cs, (struct sockaddr *)&sa, sizeof sa);
        n = wait1(ep, 3000, &d, 0);
        int as = accept4(ls, 0, 0, SOCK_NONBLOCK);
        check(n == 1 && d == 10 && as >= 0, "epoll: a listening TCP socket reports a connection; accept takes it");
        add(ep, as, EPOLLIN | EPOLLOUT | EPOLLET, 11);
        // the new socket is writable at once
        n = wait1(ep, 3000, &d, &e);
        check(n >= 1 && d == 11 && (e & EPOLLOUT), "epoll ET: the accepted socket is writable");
        write(cs, "hello", 5);
        long until = ms_now() + 3000;
        int got = 0;
        int reported = 0;
        // (as mio: after each report, read until EAGAIN)
        while (!got && ms_now() < until) {
            struct epoll_event ee[4];
            int k = epoll_wait(ep, ee, 4, 500);
            for (int i = 0; i < k; i++)
                if (ee[i].data.u64 == 11 && (ee[i].events & EPOLLIN)) reported = 1;
            ssize_t r;
            while ((r = read(as, buf, sizeof buf)) > 0)
                if (r == 5 && !memcmp(buf, "hello", 5)) got = 1;
        }
        got = got && reported;
        check(got, "epoll: data on the TCP socket is reported and read");
        close(cs);
        close(as);
    } else {
        check(0, "epoll: a TCP socket on 127.0.0.1 (bind or listen failed)");
    }
    if (ls >= 0) close(ls);

    // 9. an epoll set inside poll
    int ev2 = eventfd(0, EFD_NONBLOCK);
    add(ep, ev2, EPOLLIN, 12);
    struct pollfd pe = { ep, POLLIN, 0 };
    check(poll(&pe, 1, 30) == 0, "poll on an epoll set: not readable while nothing is ready");
    eventfd_write(ev2, 1);
    check(poll(&pe, 1, 1000) == 1 && (pe.revents & POLLIN), "poll on an epoll set: readable once one of its fds is");
    check(wait1(ep, 0, &d, 0) == 1 && d == 12, "epoll: the event is still there for epoll_wait");
    close(ev2);
    close(ep);

    printf("epolltest: %s\n", failed ? "some checks FAILED" : "all checks passed");
    return failed ? 1 : 0;
}

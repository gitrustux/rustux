// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// unixtest: Unix-domain stream sockets bound to a path (the C library's
// unix.c, 2026-12-09): bind, listen, accept and connect between processes
// (fork), data both ways and half-close, a descriptor passed over one
// (SCM_RIGHTS), the client's credentials (SO_PEERCRED), poll and a
// non-blocking accept, the errors (no such socket, nobody listening, the
// address in use), names, many connections in a row.

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

static int failed;

static void check(int ok, const char *what) {
    printf("  %s %s\n", ok ? "ok  " : "FAIL", what);
    if (!ok) failed++;
}

static struct sockaddr_un addr_of(const char *p) {
    struct sockaddr_un a;
    memset(&a, 0, sizeof a);
    a.sun_family = AF_UNIX;
    strncpy(a.sun_path, p, sizeof a.sun_path - 1);
    return a;
}

static int listener(const char *p) {
    int s = socket(AF_UNIX, SOCK_STREAM, 0);
    struct sockaddr_un a = addr_of(p);
    if (s < 0 || bind(s, (struct sockaddr *)&a, sizeof a) < 0 || listen(s, 8) < 0) return -1;
    return s;
}

static int dial(const char *p) {
    int c = socket(AF_UNIX, SOCK_STREAM, 0);
    struct sockaddr_un a = addr_of(p);
    if (c < 0) return -1;
    if (connect(c, (struct sockaddr *)&a, sizeof a) < 0) {
        int e = errno;
        close(c);
        errno = e;
        return -1;
    }
    return c;
}

static ssize_t read_all(int fd, char *buf, size_t cap) {
    size_t got = 0;
    for (;;) {
        ssize_t k = read(fd, buf + got, cap - got);
        if (k <= 0) return k < 0 ? -1 : (ssize_t)got;
        got += (size_t)k;
        if (got == cap) return (ssize_t)got;
    }
}

int main(void) {
    const char *path = "/tmp/unixtest.sock";
    unlink(path);
    printf("unixtest: Unix-domain sockets\n");

    int s = listener(path);
    check(s >= 0, "socket, bind and listen at /tmp/unixtest.sock");
    struct stat st;
    check(stat(path, &st) == 0, "the path is there while it listens");
    struct sockaddr_un got;
    socklen_t gl = sizeof got;
    check(getsockname(s, (struct sockaddr *)&got, &gl) == 0 && got.sun_family == AF_UNIX && !strcmp(got.sun_path, path), "getsockname gives the path");
    int acc = -1;
    socklen_t al = sizeof acc;
    check(getsockopt(s, SOL_SOCKET, SO_ACCEPTCONN, &acc, &al) == 0 && acc == 1, "SO_ACCEPTCONN");

    // Nothing waits: a non-blocking accept says so, poll times out
    int fl = fcntl(s, F_GETFL);
    fcntl(s, F_SETFL, fl | O_NONBLOCK);
    errno = 0;
    check(accept(s, 0, 0) < 0 && errno == EAGAIN, "non-blocking accept with no client: EAGAIN");
    fcntl(s, F_SETFL, fl);
    struct pollfd p = { s, POLLIN, 0 };
    check(poll(&p, 1, 100) == 0, "poll: not readable while no client waits");

    // A child connects, writes, reads the answer, passes a descriptor
    pid_t pid = fork();
    if (pid == 0) {
        int c = dial(path);
        if (c < 0) _exit(2);
        const char *hello = "hello through a Unix socket";
        if (write(c, hello, strlen(hello)) != (ssize_t)strlen(hello)) _exit(3);
        char ans[64] = { 0 };
        ssize_t k = read(c, ans, sizeof ans - 1);
        if (k <= 0 || strcmp(ans, "HELLO BACK")) _exit(4);
        // A file passed over it
        int fd = open("/tmp/unixtest.txt", O_RDWR | O_CREAT | O_TRUNC, 0644);
        write(fd, "passed file", 11);
        lseek(fd, 0, SEEK_SET);
        char cm[CMSG_SPACE(sizeof(int))];
        memset(cm, 0, sizeof cm);
        char one = '!';
        struct iovec iov = { &one, 1 };
        struct msghdr m = { 0 };
        m.msg_iov = &iov;
        m.msg_iovlen = 1;
        m.msg_control = cm;
        m.msg_controllen = sizeof cm;
        struct cmsghdr *h = CMSG_FIRSTHDR(&m);
        h->cmsg_level = SOL_SOCKET;
        h->cmsg_type = SCM_RIGHTS;
        h->cmsg_len = CMSG_LEN(sizeof(int));
        memcpy(CMSG_DATA(h), &fd, sizeof fd);
        if (sendmsg(c, &m, 0) != 1) _exit(5);
        shutdown(c, SHUT_WR);
        close(c);
        _exit(0);
    }
    check(poll(&p, 1, 5000) == 1 && (p.revents & POLLIN), "poll: readable when a client connects");
    int a = accept(s, 0, 0);
    check(a >= 0, "accept");
    struct ucred cr;
    socklen_t cl = sizeof cr;
    check(getsockopt(a, SOL_SOCKET, SO_PEERCRED, &cr, &cl) == 0 && cr.uid == geteuid() && cr.pid > 0, "SO_PEERCRED: the client's user and process");
    char buf[64] = { 0 };
    ssize_t k = read(a, buf, 27);
    check(k == 27 && !strcmp(buf, "hello through a Unix socket"), "the client's words arrive");
    check(write(a, "HELLO BACK", 10) == 10, "and the answer goes back");
    char one = 0;
    char cm[CMSG_SPACE(sizeof(int))];
    struct iovec iov = { &one, 1 };
    struct msghdr m = { 0 };
    m.msg_iov = &iov;
    m.msg_iovlen = 1;
    m.msg_control = cm;
    m.msg_controllen = sizeof cm;
    int passed = -1;
    if (recvmsg(a, &m, 0) == 1) {
        struct cmsghdr *h = CMSG_FIRSTHDR(&m);
        if (h && h->cmsg_type == SCM_RIGHTS) memcpy(&passed, CMSG_DATA(h), sizeof passed);
    }
    char fbuf[16] = { 0 };
    check(passed >= 0 && read(passed, fbuf, 11) == 11 && !strcmp(fbuf, "passed file"), "a descriptor passed over it (SCM_RIGHTS)");
    check(read(a, buf, sizeof buf) == 0, "the client's half-close: end of file");
    close(a);
    int stt = -1;
    waitpid(pid, &stt, 0);
    check(WIFEXITED(stt) && WEXITSTATUS(stt) == 0, "the client saw everything it expected");
    if (passed >= 0) close(passed);

    // 100 connections in a row, each with 64 KiB
    pid = fork();
    if (pid == 0) {
        static char big[65536];
        for (int i = 0; i < 100; i++) {
            int c = dial(path);
            if (c < 0) _exit(2);
            memset(big, 'a' + i % 26, sizeof big);
            size_t done = 0;
            while (done < sizeof big) {
                ssize_t w = write(c, big + done, sizeof big - done);
                if (w <= 0) _exit(3);
                done += (size_t)w;
            }
            close(c);
        }
        _exit(0);
    }
    int good = 0;
    static char big[65536];
    for (int i = 0; i < 100; i++) {
        int c = accept(s, 0, 0);
        if (c < 0) break;
        ssize_t n = read_all(c, big, sizeof big);
        if (n == (ssize_t)sizeof big && big[0] == 'a' + i % 26 && big[sizeof big - 1] == 'a' + i % 26) good++;
        close(c);
    }
    waitpid(pid, &stt, 0);
    check(good == 100 && WIFEXITED(stt) && WEXITSTATUS(stt) == 0, "100 connections in a row, 64 KiB each");

    // The errors
    int t = socket(AF_UNIX, SOCK_STREAM, 0);
    struct sockaddr_un same = addr_of(path);
    errno = 0;
    check(bind(t, (struct sockaddr *)&same, sizeof same) < 0 && errno == EADDRINUSE, "bind to a path in use: EADDRINUSE");
    close(t);
    t = socket(AF_UNIX, SOCK_STREAM, 0);
    struct sockaddr_un nodir = addr_of("/tmp/no-such-folder/x.sock");
    errno = 0;
    check(bind(t, (struct sockaddr *)&nodir, sizeof nodir) < 0 && errno == ENOENT, "bind in a folder that is not there: ENOENT");
    close(t);
    errno = 0;
    check(dial("/tmp/unixtest-none.sock") < 0 && errno == ENOENT, "connect to no such path: ENOENT");
    close(s);
    errno = 0;
    check(dial(path) < 0 && errno == ECONNREFUSED, "connect after the listener closed: ECONNREFUSED");
    check(unlink(path) == 0, "the path removed (unlink)");
    s = listener(path);
    check(s >= 0, "bound again after that");
    close(s);
    unlink(path);
    unlink("/tmp/unixtest.txt");
    errno = 0;
    int d = socket(AF_UNIX, SOCK_DGRAM, 0);
    check(d < 0, "datagram sockets: not yet (refused)");

    printf("unixtest: %s\n", failed ? "some checks failed" : "all checks passed");
    return failed ? 1 : 0;
}

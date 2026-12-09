// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// Unix-domain stream sockets bound to a path (2026-12-09): what MariaDB's
// mysqld.sock, PHP-FPM's and PostgreSQL's local sockets need.
//
// A listening socket is a service in fsd (RX_FS_OP_SERVE at its path: a
// socket file in ls, `s` in its mode): its connections arrive on the
// channel it published, as rx_svc_connect_t messages each carrying a
// channel to the client. connect() opens the path (rx_service_connect)
// and sends, on that channel, the one end of a new kernel socket and of a
// channel beside it (for descriptors, SCM_RIGHTS), exactly as a
// socketpair's; accept() takes them, with the client's credentials, which
// the kernel stamps on every channel message (SO_PEERCRED). The two ends
// are then RX_FD_PIPE descriptors like a socketpair's: read, write, send,
// recv, sendmsg with descriptors, poll and epoll work on them as there.
//
// The path must be in fsd's own filesystems (/run, /tmp, and the rest of a
// live system), not on a disk's: there bind fails with EOPNOTSUPP. Datagram
// sockets and abstract names (a path starting with a NUL) are not there.

#include "libc.h"
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <rustux/fs.h>
#include <rustux/service.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#define UNIX_HELLO 0x31435855u  // "UXC1": a connection's first message

static int fail(int e) {
    errno = e;
    return -1;
}

int __unix_socket(int type) {
    int base = type & 0xf, flags = type & ~0xf;
    if (flags & ~(SOCK_NONBLOCK | SOCK_CLOEXEC)) return fail(EINVAL);
    if (base != SOCK_STREAM) return fail(base == SOCK_DGRAM || base == SOCK_SEQPACKET ? EPROTONOSUPPORT : ESOCKTNOSUPPORT);
    int fd = __fd_alloc(0);
    if (fd < 0) return -1;
    struct fd n = { 0 };
    n.kind = RX_FD_UNIX;
    n.flags = O_RDWR | ((type & SOCK_NONBLOCK) ? O_NONBLOCK : 0);
    n.cloexec = (type & SOCK_CLOEXEC) != 0;
    __fds[fd] = n;
    return fd;
}

int __unix_fd(int fd) {
    struct fd *f = __fd_get(fd);
    return f && (f->kind == RX_FD_UNIX || (f->kind == RX_FD_PIPE && f->unix_end));
}

// The path of an address (absolute: the current directory put before a
// relative one), or -1 with errno
static int path_of(const struct sockaddr *addr, socklen_t len, char *out, size_t cap) {
    if (!addr || len < sizeof(sa_family_t) + 1) return fail(EINVAL);
    if (addr->sa_family != AF_UNIX) return fail(EAFNOSUPPORT);
    const struct sockaddr_un *u = (const struct sockaddr_un *)addr;
    size_t n = len - sizeof(sa_family_t);
    if (n > sizeof u->sun_path) n = sizeof u->sun_path;
    if (u->sun_path[0] == 0) return fail(EOPNOTSUPP);   // abstract names
    size_t k = strnlen(u->sun_path, n);
    char p[sizeof u->sun_path + 1];
    memcpy(p, u->sun_path, k);
    p[k] = 0;
    if (p[0] == '/') {
        if (k + 1 > cap) return fail(ENAMETOOLONG);
        memcpy(out, p, k + 1);
        return 0;
    }
    char cwd[1024];
    if (!getcwd(cwd, sizeof cwd)) return -1;
    size_t c = strlen(cwd);
    if (c + 1 + k + 1 > cap) return fail(ENAMETOOLONG);
    memcpy(out, cwd, c);
    size_t o = c;
    if (o == 0 || out[o - 1] != '/') out[o++] = '/';
    memcpy(out + o, p, k + 1);
    return 0;
}

int __unix_bind(int fd, const struct sockaddr *addr, socklen_t len) {
    struct fd *f = __fd_get(fd);
    if (!f) return -1;
    if (f->kind != RX_FD_UNIX || f->path) return fail(EINVAL);
    char p[1024];
    if (path_of(addr, len, p, sizeof p) < 0) return -1;
    struct stat st;
    if (lstat(p, &st) == 0) return fail(EADDRINUSE);
    // Its folder must be there, and writable, as for a file made there
    char d[1024];
    snprintf(d, sizeof d, "%s", p);
    char *slash = strrchr(d, '/');
    if (slash == d) slash[1] = 0;
    else *slash = 0;
    if (stat(d, &st) != 0) return fail(ENOENT);
    if (!S_ISDIR(st.st_mode)) return fail(ENOTDIR);
    if (access(d, W_OK) != 0) return fail(EACCES);
    f->path = strdup(p);
    return f->path ? 0 : fail(ENOMEM);
}

int __unix_listen(int fd, int backlog) {
    (void)backlog;
    struct fd *f = __fd_get(fd);
    if (!f) return -1;
    if (f->kind != RX_FD_UNIX) return fail(EINVAL);
    if (f->handle) return 0;     // listening already
    if (!f->path) return fail(EINVAL);   // (an autobound name: not there)
    rx_handle_t mine, theirs;
    if (rx_channel_create(0, &mine, &theirs) != RX_OK) return fail(ENOMEM);
    int r = rx_service_publish(f->path, theirs);
    if (r < 0) {
        rx_handle_close(mine);
        // (a path on a disk's filesystem: fsd cannot serve there)
        return fail(r == -ENOTSUP ? EOPNOTSUPP : -r);
    }
    f->handle = mine;
    return 0;
}

static void put_addr(const char *path, struct sockaddr *addr, socklen_t *len) {
    if (!addr || !len) return;
    struct sockaddr_un u;
    memset(&u, 0, sizeof u);
    u.sun_family = AF_UNIX;
    size_t k = path ? strlen(path) : 0;
    if (k >= sizeof u.sun_path) k = sizeof u.sun_path - 1;
    if (k) memcpy(u.sun_path, path, k);
    socklen_t full = (socklen_t)(sizeof(sa_family_t) + k + (k ? 1 : 0));
    socklen_t n = *len < full ? *len : full;
    memcpy(addr, &u, n);
    *len = full;
}

int __unix_accept(int fd, struct sockaddr *addr, socklen_t *len, int flags) {
    struct fd *f = __fd_get(fd);
    if (!f) return -1;
    if (f->kind != RX_FD_UNIX || !f->handle) return fail(EINVAL);
    if (flags & ~(SOCK_NONBLOCK | SOCK_CLOEXEC)) return fail(EINVAL);
    for (;;) {
        rx_svc_connect_t m;
        rx_handle_t h = 0;
        uint32_t nb = 0, nh = 0;
        rx_status_t st = rx_channel_read(f->handle, 0, &m, &h, sizeof m, 1, &nb, &nh);
        if (st == RX_ERR_SHOULD_WAIT) {
            if (f->flags & O_NONBLOCK) return fail(EAGAIN);
            uint32_t seen = 0;
            if (rx_object_wait_one(f->handle, RX_CHANNEL_READABLE | RX_PEER_CLOSED, RX_TIME_INFINITE, &seen) != RX_OK) return fail(EBADF);
            continue;
        }
        if (st != RX_OK) return fail(EBADF);
        if (nh != 1 || nb < sizeof m || m.op != RX_SVC_CONNECT) {
            if (nh) rx_handle_close(h);
            continue;
        }
        // The client's first message: its socket's and channel's ends
        uint32_t seen = 0;
        rx_object_wait_one(h, RX_CHANNEL_READABLE | RX_PEER_CLOSED, rx_clock_get_monotonic() + 5000000000ull, &seen);
        uint32_t hello[2] = { 0, 0 };
        rx_handle_t hs[2] = { 0, 0 };
        rx_sender_t who;
        memset(&who, 0, sizeof who);
        st = rx_channel_read_creds(h, hello, hs, sizeof hello, 2, &nb, &nh, &who);
        rx_handle_close(h);
        if (st != RX_OK || nb < 4 || hello[0] != UNIX_HELLO || nh < 1) {
            for (uint32_t i = 0; i < nh; i++) rx_handle_close(hs[i]);
            continue;   // (a client that went away, or not one of ours)
        }
        int nfd = __fd_alloc(0);
        if (nfd < 0) {
            rx_handle_close(hs[0]);
            if (nh > 1) rx_handle_close(hs[1]);
            return -1;
        }
        struct fd n = { 0 };
        n.kind = RX_FD_PIPE;
        n.flags = O_RDWR | ((flags & SOCK_NONBLOCK) ? O_NONBLOCK : 0);
        n.cloexec = (flags & SOCK_CLOEXEC) != 0;
        n.handle = hs[0];
        n.aux = nh > 1 ? hs[1] : 0;
        n.unix_end = 1;
        n.peer_known = 1;
        n.peer_pid = who.pid;
        n.peer_uid = who.euid;
        n.peer_gid = who.egid;
        n.path = f->path ? strdup(f->path) : 0;
        __fds[nfd] = n;
        put_addr(0, addr, len);
        return nfd;
    }
}

int __unix_connect(int fd, const struct sockaddr *addr, socklen_t len) {
    struct fd *f = __fd_get(fd);
    if (!f) return -1;
    if (f->kind != RX_FD_UNIX) return fail(EISCONN);
    if (f->handle) return fail(EINVAL);   // listening
    char p[1024];
    if (path_of(addr, len, p, sizeof p) < 0) return -1;
    rx_handle_t ch;
    int r = rx_service_connect(p, &ch);
    if (r < 0) return fail(r == -ENOENT ? ENOENT : r == -EACCES ? EACCES : ECONNREFUSED);
    rx_handle_t x, y, cx = 0, cy = 0;
    if (rx_socket_create(0, &x, &y) != RX_OK) {
        rx_handle_close(ch);
        return fail(ENOMEM);
    }
    if (rx_channel_create(0, &cx, &cy) != RX_OK) cx = cy = 0;
    uint32_t hello[2] = { UNIX_HELLO, 0 };
    rx_handle_t hs[2] = { y, cy };
    rx_status_t st = rx_channel_write(ch, 0, hello, sizeof hello, hs, cy ? 2 : 1);
    rx_handle_close(ch);
    if (st != RX_OK) {
        rx_handle_close(x);
        if (cx) rx_handle_close(cx);
        return fail(ECONNREFUSED);
    }
    f->kind = RX_FD_PIPE;
    f->handle = x;
    f->aux = cx;
    f->unix_end = 1;
    free(f->path);
    f->path = strdup(p);
    return 0;
}

int __unix_name(int fd, struct sockaddr *addr, socklen_t *len, int peer) {
    struct fd *f = __fd_get(fd);
    if (!f) return -1;
    if (!addr || !len) return fail(EFAULT);
    if (peer) {
        if (f->kind != RX_FD_PIPE) return fail(ENOTCONN);
        // (the client's end knows the server's path; the server's end has
        // an unnamed peer)
        put_addr(f->peer_known ? 0 : f->path, addr, len);
        return 0;
    }
    put_addr(f->kind == RX_FD_UNIX || f->peer_known ? f->path : 0, addr, len);
    return 0;
}

static int put_int(void *val, socklen_t *len, int v) {
    if (!val || !len || *len < (socklen_t)sizeof(int)) return fail(EINVAL);
    memcpy(val, &v, sizeof v);
    *len = sizeof v;
    return 0;
}

int __unix_getsockopt(int fd, int level, int name, void *val, socklen_t *len) {
    struct fd *f = __fd_get(fd);
    if (!f) return -1;
    if (level != SOL_SOCKET) return fail(ENOPROTOOPT);
    switch (name) {
    case SO_TYPE: return put_int(val, len, SOCK_STREAM);
    case SO_ERROR: return put_int(val, len, 0);
    case SO_ACCEPTCONN: return put_int(val, len, f->kind == RX_FD_UNIX && f->handle != 0);
    case SO_SNDBUF: case SO_RCVBUF: return put_int(val, len, 65536);
    case SO_DOMAIN: return put_int(val, len, AF_UNIX);
    case SO_PEERCRED: {
        if (f->kind != RX_FD_PIPE) return fail(ENOTCONN);
        struct ucred c = { 0, 0, 0 };
        if (f->peer_known) {
            c.pid = (pid_t)f->peer_pid;
            c.uid = f->peer_uid;
            c.gid = f->peer_gid;
        } else {
            // (the client's end: the server is not told to us; ourselves
            // would be wrong, so nobody)
            c.pid = 0;
            c.uid = (uid_t)-1;
            c.gid = (gid_t)-1;
        }
        if (!val || !len || *len < (socklen_t)sizeof c) return fail(EINVAL);
        memcpy(val, &c, sizeof c);
        *len = sizeof c;
        return 0;
    }
    default:
        return put_int(val, len, 0);
    }
}

int __unix_setsockopt(int fd, int level, int name, const void *val, socklen_t len) {
    (void)fd;
    (void)level;
    (void)name;
    (void)val;
    (void)len;
    return 0;   // (buffer sizes and timeouts: accepted, unchanged)
}

int __unix_shutdown(int fd, int how) {
    struct fd *f = __fd_get(fd);
    if (!f) return -1;
    if (f->kind != RX_FD_PIPE) return fail(ENOTCONN);
    if (how != SHUT_RD) {
        uint64_t k = 0;
        rx_socket_write(f->handle, RX_SOCKET_SHUTDOWN_WRITE, 0, 0, &k);
    }
    return 0;
}

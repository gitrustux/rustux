// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// rx_lab_app: an app's request to FoxLabs' assistant (<rustux/lab.h>).
// The protocol is labd's (/svc/lab, rustica-apps' lab.rs): a channel
// message "LAB1" carrying one end of a socket, the request a line on it,
// then labd's events a line each until it closes its end.

#include <errno.h>
#include <string.h>
#include <rustux/lab.h>
#include <rustux/service.h>
#include <rustux/syscalls.h>

int rx_lab_app(const char *request, char *out, size_t cap, int seconds) {
    if (!request || !out || cap < 2 || seconds <= 0) {
        errno = EINVAL;
        return -1;
    }
    out[0] = 0;
    rx_handle_t ch, mine, theirs;
    if (rx_service_connect("/svc/lab-app", &ch) < 0) {
        errno = ENOENT;
        return -1;
    }
    if (rx_socket_create(0, &mine, &theirs) != RX_OK) {
        rx_handle_close(ch);
        errno = EIO;
        return -1;
    }
    rx_status_t w = rx_channel_write(ch, 0, "LAB1", 4, &theirs, 1);
    rx_handle_close(ch);
    if (w != RX_OK) {
        rx_handle_close(theirs);
        rx_handle_close(mine);
        errno = ENOENT;
        return -1;
    }
    uint64_t deadline = rx_clock_get_monotonic() + (uint64_t)seconds * 1000000000ull;
    // The request, then "\n"; then no more from us
    const char *parts[2] = { request, "\n" };
    for (int k = 0; k < 2; k++) {
        const char *p = parts[k];
        size_t left = strlen(p);
        while (left) {
            uint64_t done = 0;
            rx_status_t s = rx_socket_write(mine, 0, p, left, &done);
            if (s == RX_ERR_SHOULD_WAIT) {
                uint32_t pend = 0;
                if (rx_object_wait_one(mine, RX_CHANNEL_WRITABLE | RX_PEER_CLOSED, deadline, &pend) != RX_OK || !(pend & RX_CHANNEL_WRITABLE)) {
                    rx_handle_close(mine);
                    errno = (pend & RX_PEER_CLOSED) ? EIO : ETIMEDOUT;
                    return -1;
                }
                continue;
            }
            if (s != RX_OK) {
                rx_handle_close(mine);
                errno = EIO;
                return -1;
            }
            p += done;
            left -= done;
        }
    }
    rx_socket_write(mine, RX_SOCKET_SHUTDOWN_WRITE, 0, 0, 0);
    size_t n = 0;
    for (;;) {
        char buf[4096];
        uint64_t got = 0;
        rx_status_t s = rx_socket_read(mine, 0, buf, sizeof buf, &got);
        if (s == RX_OK) {
            size_t k = got < cap - 1 - n ? (size_t)got : cap - 1 - n;
            memcpy(out + n, buf, k);
            n += k;
            continue;
        }
        if (s == RX_ERR_PEER_CLOSED) break;
        if (s != RX_ERR_SHOULD_WAIT) {
            rx_handle_close(mine);
            errno = EIO;
            return -1;
        }
        uint32_t pend = 0;
        if (rx_object_wait_one(mine, RX_CHANNEL_READABLE | RX_PEER_CLOSED, deadline, &pend) != RX_OK) {
            rx_handle_close(mine);
            out[n] = 0;
            errno = ETIMEDOUT;
            return -1;
        }
    }
    rx_handle_close(mine);
    out[n] = 0;
    return (int)n;
}

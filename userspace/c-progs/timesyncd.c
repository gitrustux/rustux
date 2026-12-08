// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// timesyncd: the clock set from the network (SNTP, RFC 4330), 2026-12-08.
// Rustux reads the hardware clock at boot and could not write it back or
// learn the right time: a PC whose clock Windows keeps in local time
// (Windows on another disk, so the installer did not set /etc/adjtime)
// showed local time as UTC, hours off in any zone but UTC.
//
// Once the network answers, it asks a time server (every 30 s until one
// answers, then every 6 hours), sets the clock through init (/svc/system)
// when it is more than half a second off, and writes /run/timesync (the
// server, the offset, when). When the clock was off by the zone's offset
// and /etc/adjtime does not say so, the hardware clock keeps local time:
// it writes LOCAL there (logged), so the next boots are right before the
// network is up.
//
// /etc/timesync.conf (optional):
//   enabled=yes|no          (timedatectl set-ntp yes|no)
//   servers=NAME NAME ...   (default: pool.ntp.org time.google.com
//                            time.cloudflare.com)
//   port=123

#include <arpa/inet.h>
#include <errno.h>
#include <netdb.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

#include "sysreq.h"

#define NTP_EPOCH 2208988800ull // 1900 to 1970, in seconds

static char servers[512] = "pool.ntp.org time.google.com time.cloudflare.com";
static char port[16] = "123";
static int enabled = 1;

static void read_conf(void) {
    FILE *f = fopen("/etc/timesync.conf", "r");
    if (!f) return;
    char line[600];
    while (fgets(line, sizeof line, f)) {
        line[strcspn(line, "\r\n")] = 0;
        if (line[0] == '#') continue;
        char *eq = strchr(line, '=');
        if (!eq) continue;
        *eq = 0;
        const char *v = eq + 1;
        if (!strcmp(line, "enabled")) enabled = !(v[0] == 'n' || v[0] == '0' || !strcmp(v, "off") || !strcmp(v, "false"));
        else if (!strcmp(line, "servers") && v[0]) snprintf(servers, sizeof servers, "%s", v);
        else if (!strcmp(line, "port") && v[0]) snprintf(port, sizeof port, "%s", v);
    }
    fclose(f);
}

static int64_t now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    return (int64_t)ts.tv_sec * 1000000000 + ts.tv_nsec;
}

static void put_ts(unsigned char *p, int64_t ns) {
    uint64_t s = (uint64_t)(ns / 1000000000) + NTP_EPOCH;
    uint64_t frac = ((uint64_t)(ns % 1000000000) << 32) / 1000000000;
    for (int i = 0; i < 4; i++) p[i] = (unsigned char)(s >> (24 - 8 * i));
    for (int i = 0; i < 4; i++) p[4 + i] = (unsigned char)(frac >> (24 - 8 * i));
}

static int64_t get_ts(const unsigned char *p) {
    uint64_t s = 0, frac = 0;
    for (int i = 0; i < 4; i++) s = s << 8 | p[i];
    for (int i = 0; i < 4; i++) frac = frac << 8 | p[4 + i];
    return (int64_t)(s - NTP_EPOCH) * 1000000000 + (int64_t)((frac * 1000000000) >> 32);
}

// One server asked: the clock's offset (ns), or -1 when it did not answer
static int ask(const char *name, int64_t *offset) {
    struct addrinfo hints = { 0 }, *res = 0;
    hints.ai_family = AF_INET;
    hints.ai_socktype = SOCK_DGRAM;
    if (getaddrinfo(name, port, &hints, &res) != 0 || !res) return -1;
    int fd = socket(AF_INET, SOCK_DGRAM, 0);
    if (fd < 0) {
        freeaddrinfo(res);
        return -1;
    }
    unsigned char pkt[48] = { 0 };
    pkt[0] = (0 << 6) | (4 << 3) | 3; // no leap warning, version 4, client
    int64_t t1 = now_ns();
    put_ts(pkt + 40, t1);
    int ok = -1;
    if (sendto(fd, pkt, sizeof pkt, 0, res->ai_addr, res->ai_addrlen) == sizeof pkt) {
        struct pollfd p = { fd, POLLIN, 0 };
        if (poll(&p, 1, 3000) == 1) {
            unsigned char in[68];
            ssize_t n = recv(fd, in, sizeof in, 0);
            int64_t t4 = now_ns();
            int mode = in[0] & 7, stratum = in[1];
            // The answer to this question (our time back), from a server
            // that knows the time
            if (n >= 48 && mode == 4 && stratum >= 1 && stratum < 16 && !memcmp(in + 24, pkt + 40, 8)) {
                int64_t t2 = get_ts(in + 32), t3 = get_ts(in + 40);
                *offset = ((t2 - t1) + (t3 - t4)) / 2;
                ok = 0;
            }
        }
    }
    close(fd);
    freeaddrinfo(res);
    return ok;
}

// The hardware clock kept local time if the clock was off by the zone's
// offset (to the minute); then /etc/adjtime says so from now on
static void learn_local_rtc(int64_t offset) {
    char buf[128] = "";
    FILE *f = fopen("/etc/adjtime", "r");
    if (f) {
        size_t n = fread(buf, 1, sizeof buf - 1, f);
        buf[n] = 0;
        fclose(f);
    }
    if (strstr(buf, "LOCAL")) return;
    time_t t = time(0);
    struct tm tm;
    localtime_r(&t, &tm);
    long gmtoff = tm.tm_gmtoff;
    if (gmtoff == 0) return;
    // The clock read local time as UTC: it was ahead by gmtoff, so the
    // offset (what to add) is -gmtoff
    long off_s = (long)(offset / 1000000000);
    if (labs(off_s + gmtoff) > 90) return;
    f = fopen("/etc/adjtime", "w");
    if (!f) return;
    fputs("0.0 0 0\n0\nLOCAL\n", f);
    fclose(f);
    printf("timesyncd: the hardware clock keeps local time (as Windows keeps it): /etc/adjtime set to LOCAL\n");
}

int main(void) {
    setvbuf(stdout, 0, _IOLBF, 0);
    read_conf();
    if (!enabled) {
        printf("timesyncd: off (/etc/timesync.conf)\n");
        // (a unit that ends would be restarted: wait for good)
        for (;;) pause();
    }
    printf("timesyncd: asking %s\n", servers);
    int synced = 0, quiet = 0;
    for (;;) {
        int done = 0;
        char list[sizeof servers];
        snprintf(list, sizeof list, "%s", servers);
        for (char *save = 0, *name = strtok_r(list, " \t,", &save); name && !done; name = strtok_r(0, " \t,", &save)) {
            int64_t offset;
            if (ask(name, &offset) != 0) continue;
            done = 1;
            double off_s = (double)offset / 1e9;
            if (offset > 500000000 || offset < -500000000) {
                int64_t ns = now_ns() + offset;
                int r = sysreq(RX_SYSTEM_OP_SET_TIME, &ns, sizeof ns);
                if (r < 0) {
                    printf("timesyncd: %s: the clock is %.1f s off; setting it failed: %s\n", name, off_s, strerror(-r));
                } else {
                    time_t t = (time_t)(ns / 1000000000);
                    char when[64];
                    strftime(when, sizeof when, "%Y-%m-%d %H:%M:%S %Z", localtime(&t));
                    printf("timesyncd: %s: the clock was %.1f s off; now %s\n", name, off_s, when);
                    if (!synced) learn_local_rtc(offset);
                }
            } else if (!synced) {
                printf("timesyncd: %s: the clock is right (%.3f s)\n", name, off_s);
            }
            synced = 1;
            FILE *f = fopen("/run/timesync", "w");
            if (f) {
                fprintf(f, "server=%s\noffset=%.3f\ntime=%lld\n", name, off_s, (long long)time(0));
                fclose(f);
            }
        }
        if (!done && !quiet && synced == 0) {
            printf("timesyncd: no time server answered yet (no network?); trying every 30 s\n");
            quiet = 1;
        }
        sleep(done ? 6 * 3600 : 30);
    }
}

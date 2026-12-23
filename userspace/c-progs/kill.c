// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// kill [-SIGNAL] PID...: send a signal to processes (PIDs as shown by
// ps): TERM unless another is given (since 2026-12-08, SV2b; before, the
// process always ended at once).

#include "tasks.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <errno.h>

struct find { uint64_t koid; int found; rx_status_t r; int sig; };

// The signal through the kernel (SV2b: TERM by default, as on Unix; a
// program without a handler for it ends at once)
static void match(rx_handle_t p, uint64_t koid, uint64_t job, void *ctx) {
    (void)job;
    struct find *f = ctx;
    if (koid != f->koid || f->found) return;
    f->found = 1;
    f->r = f->sig ? (rx_status_t)rx_syscall(0x38, (int64_t)p, f->sig, 0, 0, 0, 0) : RX_OK;
}

// RX_SYSTEM_OP_SIGNAL: init's answer as the kernel's status
static rx_status_t by_init(uint64_t koid, int sig) {
    rx_handle_t ch = 0;
    if (rx_service_connect("/svc/system", &ch) != 0) return RX_ERR_ACCESS_DENIED;
    unsigned char m[16];
    uint32_t op = RX_SYSTEM_OP_SIGNAL, s = (uint32_t)sig;
    memcpy(m, &op, 4);
    memcpy(m + 4, &s, 4);
    memcpy(m + 8, &koid, 8);
    int32_t st = -EPERM;
    if (rx_channel_write(ch, 0, m, sizeof m, 0, 0) == RX_OK) {
        uint32_t seen = 0, nb = 0, nh = 0;
        rx_object_wait_one(ch, RX_CHANNEL_READABLE | RX_PEER_CLOSED, rx_clock_get_monotonic() + 3000000000ull, &seen);
        if (rx_channel_read(ch, 0, &st, 0, sizeof st, 0, &nb, &nh) != RX_OK || nb != sizeof st) st = -EPERM;
    }
    rx_handle_close(ch);
    return st == 0 ? RX_OK : st == -ESRCH ? RX_ERR_NOT_FOUND : st == -EINVAL ? RX_ERR_NOT_SUPPORTED : RX_ERR_ACCESS_DENIED;
}

static const struct { const char *name; int n; } sigs[] = {
    { "HUP", 1 }, { "INT", 2 }, { "QUIT", 3 }, { "ILL", 4 }, { "TRAP", 5 }, { "ABRT", 6 }, { "BUS", 7 }, { "FPE", 8 },
    { "KILL", 9 }, { "USR1", 10 }, { "SEGV", 11 }, { "USR2", 12 }, { "PIPE", 13 }, { "ALRM", 14 }, { "TERM", 15 },
    { "CHLD", 17 }, { "CONT", 18 }, { "STOP", 19 }, { "TSTP", 20 }, { "URG", 23 }, { "WINCH", 28 }, { "IO", 29 }, { "SYS", 31 },
};

static int sig_of(const char *s) {
    if (*s >= '0' && *s <= '9') {
        int n = atoi(s);
        return n >= 0 && n <= 64 ? n : -1;
    }
    if (!strncasecmp(s, "SIG", 3)) s += 3;
    for (size_t i = 0; i < sizeof sigs / sizeof sigs[0]; i++)
        if (!strcasecmp(s, sigs[i].name)) return sigs[i].n;
    return -1;
}

int main(int argc, char **argv) {
    int status = 0, any = 0;
    uint64_t self = rx_koid_of(rx_proc_self);
    if (argc == 2 && !strcmp(argv[1], "--help")) {
        printf("Usage: kill [-SIGNAL | -s SIGNAL | -n N] PID...\n       kill -l\n"
               "Send a signal to processes (PIDs as ps shows them): TERM unless another is\n"
               "given (-HUP, -9, -s USR1); 0 only checks they exist. A program without a\n"
               "handler for it ends (most signals), KILL always.\n");
        return 0;
    }
    int sig = 15;
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "-l") || !strcmp(argv[i], "-L")) {
            for (size_t k = 0; k < sizeof sigs / sizeof sigs[0]; k++) printf("%2d %s\n", sigs[k].n, sigs[k].name);
            return 0;
        }
        if (argv[i][0] == '-' && argv[i][1]) {
            const char *name = argv[i] + 1;
            if ((!strcmp(argv[i], "-s") || !strcmp(argv[i], "-n")) && i + 1 < argc) name = argv[++i];
            if ((sig = sig_of(name)) < 0) {
                fprintf(stderr, "kill: %s: no such signal (kill -l lists them)\n", name);
                return 2;
            }
            continue;
        }
        char *end;
        struct find f = { strtoull(argv[i], &end, 10), 0, 0, sig };
        any = 1;
        if (*end || !f.koid) {
            fprintf(stderr, "kill: %s: not a process id\n", argv[i]);
            status = 1;
            continue;
        }
        if (f.koid == self) {
            fprintf(stderr, "kill: %s: that is kill itself\n", argv[i]);
            status = 1;
            continue;
        }
        rx_walk_job(rx_system_job(), 0, match, &f);
        // A process this handle sees but cannot signal (the look handle of
        // a desktop Terminal or a program not started from a login shell
        // has no DESTROY to give its processes): init sends it, when the
        // caller may (2026-12-23)
        if (f.found && f.r == RX_ERR_ACCESS_DENIED && f.sig) f.r = by_init(f.koid, f.sig);
        if (!f.found || f.r == RX_ERR_NOT_FOUND) {
            fprintf(stderr, "kill: %s: no such process\n", argv[i]);
            status = 1;
        } else if (f.r == RX_ERR_ACCESS_DENIED) {
            fprintf(stderr, "kill: %s: Operation not permitted\n", argv[i]);   // another user's (step 17)
            status = 1;
        } else if (f.r == RX_ERR_NOT_SUPPORTED) {
            fprintf(stderr, "kill: %s: that signal is not supported (no job control)\n", argv[i]);
            status = 1;
        } else if (f.r != RX_OK) {
            fprintf(stderr, "kill: %s: error %lld\n", argv[i], (long long)f.r);
            status = 1;
        }
    }
    if (!any) {
        fprintf(stderr, "usage: kill PID...\n");
        return 2;
    }
    return status;
}

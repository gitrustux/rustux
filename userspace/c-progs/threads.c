// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// threads: what each thread of a process is doing (2026-12-10, DG1), to
// see where a program is stuck.
//
//   threads PID|NAME [-a]
//
//   TID     thread id (koid)        NAME   its name (pthread_setname_np)
//   STATE   run, ready, wait        IN     the system call it is in
//   FOR     how long it has been in it
//   ON      what it waits on (event: a lock or condition variable;
//           channel: a reply from a service such as netd; timeout: when
//           the wait ends by itself)
//   CPU     CPU time used
//
// Without -a, threads with the same name, state and call are counted on
// one line.

#include "tasks.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define RX_INFO_PROCESS_THREAD_STATES 0x1003

struct rec {
    uint64_t koid;
    uint32_t tid, state, sysno, wtype;
    uint64_t ns, until, cpu;
    char name[32];
};
_Static_assert(sizeof(struct rec) == 80, "the kernel's record");

static const char *want_name;
static uint64_t want_pid;
static rx_handle_t found;
static uint64_t found_koid;

static void visit(rx_handle_t p, uint64_t koid, uint64_t job, void *ctx) {
    (void)job; (void)ctx;
    if (found) return;
    char name[RX_MAX_NAME_LEN] = "";
    rx_object_get_property(p, RX_PROP_NAME, name, sizeof name);
    if ((want_pid && koid == want_pid) || (want_name && !strcmp(name, want_name))) {
        rx_handle_duplicate(p, RX_RIGHT_SAME_RIGHTS, &found);
        found_koid = koid;
    }
}

static const char *call(uint32_t n) {
    static char b[16];
    switch (n) {
    case 0: return "-";
    case 0x26: return "wait_one";
    case 0x27: return "wait_many";
    case 0x21: return "chan_write";
    case 0x22: return "chan_read";
    case 0x2B: return "sock_write";
    case 0x2C: return "sock_read";
    case 0x72: return "yield";
    case 0x05: return "thread_exit";
    case 0x14: return "vmar_map";
    case 0x15: return "vmar_unmap";
    case 0x10: return "vmo_create";
    case 0x0A: return "get_info";
    case 0x40: return "clock_get";
    case 0x42: return "timer_set";
    case 0x25: return "signal";
    case 0x08: return "thread_new";
    case 0x04: return "thread_start";
    }
    snprintf(b, sizeof b, "0x%x", n);
    return b;
}

static const char *otype(uint32_t t) {
    switch (t) {
    case 0: return "";
    case 1: return "process";
    case 2: return "thread";
    case 4: return "channel";
    case 5: return "event";
    case 14: return "socket";
    case 16: return "eventpair";
    case 22: return "timer";
    case 9: return "interrupt";
    }
    return "other";
}

static void dur(char *b, size_t n, uint64_t ns) {
    if (ns >= 60000000000ull) snprintf(b, n, "%llum%02llus", (unsigned long long)(ns / 60000000000ull), (unsigned long long)(ns / 1000000000ull % 60));
    else if (ns >= 1000000000ull) snprintf(b, n, "%.1fs", ns / 1e9);
    else snprintf(b, n, "%llums", (unsigned long long)(ns / 1000000));
}

static const char *st(uint32_t s) { return s == 0 ? "run" : s == 1 ? "ready" : s == 2 ? "wait" : "other"; }

int main(int argc, char **argv) {
    int all = 0;
    const char *what = 0;
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "-a")) all = 1;
        else if (!strcmp(argv[i], "-h") || !strcmp(argv[i], "--help")) what = 0, argc = 0;
        else what = argv[i];
    }
    if (!what) {
        printf("Usage: threads PID|NAME [-a]\nWhat each thread of a process is doing: its name, state, the system call\n"
               "it is in, for how long, and what it waits on. -a: every thread on its own line.\n");
        return 2;
    }
    char *end;
    want_pid = strtoull(what, &end, 10);
    if (*end) want_pid = 0, want_name = what;
    rx_walk_job(rx_system_job(), rx_koid_of(rx_system_job()), visit, 0);
    if (!found) {
        fprintf(stderr, "threads: no process %s\n", what);
        return 1;
    }
    static struct rec r[4096];
    uint64_t n = 0, avail = 0;
    rx_status_t s = rx_object_get_info(found, RX_INFO_PROCESS_THREAD_STATES, r, sizeof r, &n, &avail);
    if (s != RX_OK) {
        fprintf(stderr, "threads: cannot read the threads (%ld)%s\n", (long)s, s == RX_ERR_NOT_SUPPORTED ? ": the kernel is older than this command" : "");
        return 1;
    }
    for (uint64_t i = 0; i < n; i++) r[i].name[31] = 0;
    printf("process %llu: %llu threads\n", (unsigned long long)found_koid, (unsigned long long)avail);
    printf("%7s %-16s %-5s %-11s %8s %-10s %8s %9s\n", all ? "TID" : "COUNT", "NAME", "STATE", "IN", "FOR", "ON", "TIMEOUT", "CPU");
    static int done[4096];
    for (uint64_t i = 0; i < n; i++) {
        if (done[i]) continue;
        int count = 1;
        uint64_t ns = r[i].ns, cpu = r[i].cpu;
        if (!all) {
            // Same name (up to a trailing number), state, call and object
            size_t k = strlen(r[i].name);
            while (k && r[i].name[k - 1] >= '0' && r[i].name[k - 1] <= '9') k--;
            for (uint64_t j = i + 1; j < n; j++) {
                if (done[j] || r[j].state != r[i].state || r[j].sysno != r[i].sysno || r[j].wtype != r[i].wtype) continue;
                if (strncmp(r[j].name, r[i].name, k)) continue;
                size_t m = k;
                while (r[j].name[m] >= '0' && r[j].name[m] <= '9') m++;
                if (r[j].name[m]) continue;
                done[j] = 1;
                count++;
                if (r[j].ns < ns) ns = r[j].ns; // the shortest: "all in it for at least"
                cpu += r[j].cpu;
            }
        }
        char f[16], t[16], c[16], id[24];
        dur(f, sizeof f, ns);
        if (r[i].sysno && r[i].until != ~0ull) dur(t, sizeof t, r[i].until); else strcpy(t, "-");
        dur(c, sizeof c, cpu);
        if (all) snprintf(id, sizeof id, "%llu", (unsigned long long)r[i].koid); else snprintf(id, sizeof id, "%d", count);
        printf("%7s %-16s %-5s %-11s %8s %-10s %8s %9s\n", id, r[i].name[0] ? r[i].name : "(no name)", st(r[i].state),
               call(r[i].sysno ? r[i].sysno - 1 : 0) + 0, r[i].sysno ? f : "-", otype(r[i].wtype), t, c);
    }
    return 0;
}

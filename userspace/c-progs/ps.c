// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// ps: list processes (everything in the system job the shell passes on,
// and its child jobs)
//
//   PID    process id (koid)       JOB   the job it is in
//   THR    running threads         MEM   memory it uses (KiB)
//   TIME   CPU time used           NAME  program name
//
// ps -T (or -L; 2026-12-21): a line per thread, as Linux's ps -T: TID,
// the thread's state and CPU time, and its own name (pthread_setname_np,
// Rust's thread names; the process's when it has none). The records are
// threads(1)'s (RX_INFO_PROCESS_THREAD_STATES).

#include "tasks.h"
#include <pwd.h>
#include <stdio.h>
#include <string.h>

static int count, json, per_thread;

#define RX_INFO_PROCESS_THREAD_STATES 0x1003
struct rec {
    uint64_t koid;
    uint32_t tid, state, sysno, wtype;
    uint64_t ns, until, cpu;
    char name[32];
};
_Static_assert(sizeof(struct rec) == 80, "the kernel's record");

static const char *state_name(uint32_t s) { return s == 0 ? "run" : s == 1 ? "ready" : s == 2 ? "wait" : "other"; }

static void show_threads(rx_handle_t p, uint64_t koid, const char *user, const char *pname) {
    static struct rec r[512];
    uint64_t n = 0, avail = 0;
    if (rx_object_get_info(p, RX_INFO_PROCESS_THREAD_STATES, r, sizeof r, &n, &avail) != RX_OK) return;
    for (uint64_t i = 0; i < n; i++) {
        r[i].name[31] = 0;
        const char *name = r[i].name[0] ? r[i].name : pname;
        long long ms = r[i].cpu / 1000000;
        if (json) {
            printf("{\"pid\":%llu,\"tid\":%llu,\"user\":\"%s\",\"state\":\"%s\",\"cpu_ns\":%llu,\"name\":\"%s\",\"process\":\"%s\"}\n",
                   (unsigned long long)koid, (unsigned long long)r[i].koid, user, state_name(r[i].state),
                   (unsigned long long)r[i].cpu, name, pname);
        } else {
            printf("%6llu %6llu %-8s %-5s %4lld:%02lld.%03lld %s\n", (unsigned long long)koid, (unsigned long long)r[i].koid, user,
                   state_name(r[i].state), ms / 60000, ms / 1000 % 60, ms % 1000, name);
        }
        count++;
    }
}

static void show(rx_handle_t p, uint64_t koid, uint64_t job, void *ctx) {
    (void)ctx;
    char name[RX_MAX_NAME_LEN] = "?";
    rx_info_task_stats_t st = { 0, 0, 0, 0 };
    rx_info_task_runtime_t rt = { 0, 0, 0, 0 };
    rx_info_process_t info = { 0, 0, 0, 0 };
    uint64_t threads[64], nt = 0, avail = 0;
    rx_object_get_property(p, RX_PROP_NAME, name, sizeof name);
    rx_object_get_info(p, RX_INFO_TASK_STATS, &st, sizeof st, 0, 0);
    rx_object_get_info(p, RX_INFO_TASK_RUNTIME, &rt, sizeof rt, 0, 0);
    rx_object_get_info(p, RX_INFO_PROCESS, &info, sizeof info, 0, 0);
    rx_object_get_info(p, RX_INFO_PROCESS_THREADS, threads, sizeof threads, &nt, &avail);
    if (info.flags & RX_INFO_PROCESS_FLAG_EXITED) return;
    long long ms = rt.cpu_time / 1000000;
    // Who it runs as (step 17)
    rx_creds_t cr;
    char user[16];
    uint32_t uid = rx_process_get_creds(p, &cr) == RX_OK ? cr.euid : 0;
    struct passwd *pw = getpwuid(uid);
    if (pw) snprintf(user, sizeof user, "%.8s", pw->pw_name);
    else snprintf(user, sizeof user, "%u", uid);
    if (per_thread) {
        show_threads(p, koid, user, name);
        return;
    }
    if (json) {
        printf("{\"pid\":%llu,\"user\":\"%s\",\"uid\":%u,\"job\":%llu,\"threads\":%llu,\"memory\":%llu,\"cpu_ns\":%llu,\"name\":\"%s\"}\n",
               (unsigned long long)koid, user, uid, (unsigned long long)job, (unsigned long long)avail,
               (unsigned long long)st.mem_private_bytes, (unsigned long long)rt.cpu_time, name);
        count++;
        return;
    }
    printf("%6llu %-8s %6llu %3llu %8llu %4lld:%02lld.%03lld %s\n", (unsigned long long)koid, user, (unsigned long long)job,
           (unsigned long long)avail, (unsigned long long)(st.mem_private_bytes / 1024),
           ms / 60000, ms / 1000 % 60, ms % 1000, name);
    count++;
}

int main(int argc, char **argv) {
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--json")) {
            json = 1;
        } else if (!strcmp(argv[i], "-T") || !strcmp(argv[i], "-L")) {
            per_thread = 1;
        } else {
            printf("Usage: ps [-T] [--json]\nList processes: PID, JOB (the job it runs in), THR (threads), MEM (KiB),\n"
                   "TIME (CPU time), NAME. -T (or -L): a line per thread, with its own name.\n"
                   "--json: one object per process (per thread with -T).\n");
            return strcmp(argv[i], "--help") ? 2 : 0;
        }
    }
    if (!json && per_thread) printf("%6s %6s %-8s %-5s %12s %s\n", "PID", "TID", "USER", "STATE", "TIME", "NAME");
    if (!json && !per_thread) printf("%6s %-8s %6s %3s %8s %12s %s\n", "PID", "USER", "JOB", "THR", "MEM(KiB)", "TIME", "NAME");
    rx_walk_job(rx_system_job(), rx_koid_of(rx_system_job()), show, 0);
    return count ? 0 : 1;
}

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// sysinfod: what System Monitor shows, written for sandboxed apps to read
// (0.2.61, A3; docs/SERVICES.md "sysinfod"). Every two seconds, into
// /run/sysinfo/ (each file written aside, then renamed over the old one):
//
//   processes  PID USER THREADS MEMORY(bytes) CPU(ns) NAME, tab-separated,
//              a line a process (what ps lists)
//   disks      MOUNT DEVICE TYPE TOTAL FREE (bytes), a line a mount
//              (/etc/mtab, statvfs)
//   net        the network service's "links" lines (NAME DRIVER MAC STATE
//              mtu N rx F tx F RXBYTES TXBYTES)
//
// An app sees the folder, read-only, only with the `monitor` permission
// (appctl): it gets these snapshots and no handle to any process, so it
// can look and never touch. It runs all the time (a sandboxed reader
// cannot say it is there): every two seconds, one walk of the job tree,
// a statvfs a mount and one question to netd.

#include "tasks.h"
#include <pwd.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/statvfs.h>
#include <rustux/netsock.h>
#include <unistd.h>

#define DIR "/run/sysinfo"

static FILE *out;

static void proc_line(rx_handle_t p, uint64_t koid, uint64_t job, void *ctx) {
    (void)job;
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
    rx_creds_t cr;
    char user[32];
    uint32_t uid = rx_process_get_creds(p, &cr) == RX_OK ? cr.euid : 0;
    struct passwd *pw = getpwuid(uid);
    if (pw) snprintf(user, sizeof user, "%s", pw->pw_name);
    else snprintf(user, sizeof user, "%u", uid);
    for (char *c = name; *c; c++)
        if (*c == '\t' || *c == '\n') *c = ' ';
    fprintf(out, "%llu\t%s\t%llu\t%llu\t%llu\t%s\n", (unsigned long long)koid, user, (unsigned long long)avail,
            (unsigned long long)st.mem_private_bytes, (unsigned long long)rt.cpu_time, name);
}

// Write NAME through a file beside it, then rename (a reader never sees
// half of one)
static FILE *begin(const char *name) {
    char p[96];
    snprintf(p, sizeof p, DIR "/.%s.new", name);
    return fopen(p, "w");
}

static void finish(FILE *f, const char *name) {
    if (!f) return;
    fclose(f);
    char a[96], b[96];
    snprintf(a, sizeof a, DIR "/.%s.new", name);
    snprintf(b, sizeof b, DIR "/%s", name);
    rename(a, b);
}

static void processes(void) {
    out = begin("processes");
    if (!out) return;
    rx_walk_job(rx_system_job(), rx_koid_of(rx_system_job()), proc_line, 0);
    finish(out, "processes");
}

static void disks(void) {
    FILE *m = fopen("/etc/mtab", "r");
    if (!m) return;
    FILE *f = begin("disks");
    if (!f) {
        fclose(m);
        return;
    }
    char line[512];
    while (fgets(line, sizeof line, m)) {
        char dev[160], mnt[160], type[32];
        if (sscanf(line, "%159s %159s %31s", dev, mnt, type) != 3) continue;
        struct statvfs sv;
        if (statvfs(mnt, &sv) != 0) continue;
        unsigned long long bs = sv.f_frsize ? sv.f_frsize : sv.f_bsize;
        fprintf(f, "%s\t%s\t%s\t%llu\t%llu\n", mnt, dev, type, (unsigned long long)sv.f_blocks * bs,
                (unsigned long long)sv.f_bavail * bs);
    }
    fclose(m);
    finish(f, "disks");
}

static void net(void) {
    static char buf[16384];
    int n = rx_net_control("links", buf, sizeof buf - 1);
    FILE *f = begin("net");
    if (!f) return;
    if (n > 0) {
        buf[n] = 0;
        // Its lines, without the closing "ok"
        for (char *l = strtok(buf, "\n"); l; l = strtok(0, "\n"))
            if (strcmp(l, "ok")) fprintf(f, "%s\n", l);
    }
    finish(f, "net");
}

int main(int argc, char **argv) {
    int once = argc > 1 && !strcmp(argv[1], "--once");
    if (argc > 1 && !once) {
        printf("usage: sysinfod [--once]\nWrites /run/sysinfo/processes, disks and net every two seconds (--once: once).\n");
        return strcmp(argv[1], "--help") ? 2 : 0;
    }
    mkdir("/run", 0755);
    mkdir(DIR, 0755);
    chmod(DIR, 0755);
    printf("sysinfod: writing " DIR "/processes, disks and net every 2 s\n");
    fflush(stdout);
    for (;;) {
        processes();
        disks();
        net();
        if (once) return 0;
        sleep(2);
    }
}

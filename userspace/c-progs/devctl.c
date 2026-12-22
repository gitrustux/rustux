// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// devctl: the devices' drivers, as devmgr runs them (FoxLabs AI0,
// 2026-12-10, docs/LAB.md, man devctl).
//
//   devctl [status] [WHERE] [--json]   each device's driver: state, restarts, status line
//   devctl lines WHERE                 its driver's last 20 lines
//   devctl events [-n N] [--json]      the hardware events devmgr keeps (last 500)
//   devctl unbind WHERE                stop its driver, leave the device idle (root)
//   devctl bind WHERE PROGRAM          run PROGRAM as its driver (root)
//   devctl restore WHERE               back to the configured driver (root)
//   devctl rescan                      read the drivers files again (root)
//
// WHERE: a PCI address (00:1f.3), usb:ID, or display.

#include "hwclient.h"
#include <time.h>

static const char *prog = "devctl";

static void when(int64_t ns, char *buf, size_t n) {
    if (!ns) {
        snprintf(buf, n, "-");
        return;
    }
    time_t t = (time_t)(ns / 1000000000);
    struct tm tm;
    localtime_r(&t, &tm);
    strftime(buf, n, "%Y-%m-%d %H:%M:%S", &tm);
}

static int status(const char *where, int json) {
    rx_drv_state_t *s;
    int n = hw_states(&s);
    if (n < 0) {
        fprintf(stderr, "%s: cannot reach devmgr: %s\n", prog, strerror(-n));
        return 1;
    }
    int shown = 0;
    if (json) printf("[");
    for (int k = 0; k < n; k++) {
        rx_drv_state_t *d = &s[k];
        if (where && strcmp(where, d->where)) continue;
        if (!where && !d->driver[0] && d->state == RX_DRV_NONE) continue;  // nothing to say
        char t[32];
        when(d->started, t, sizeof t);
        if (json) {
            printf("%s\n {\"where\": ", shown ? "," : "");
            hw_json_str(stdout, d->where);
            printf(", \"driver\": ");
            hw_json_str(stdout, d->driver);
            printf(", \"program\": ");
            hw_json_str(stdout, d->program);
            printf(", \"source\": ");
            hw_json_str(stdout, d->source);
            printf(", \"state\": \"%s\", \"pid\": %llu, \"started\": %lld, \"restarts\": %u, \"endings\": %u, \"last_code\": %lld, "
                   "\"by_hand\": %s, \"override\": %s, \"package\": %s, \"fallback\": %s, \"status\": ",
                   hw_state_name(d->state), (unsigned long long)d->koid, (long long)(d->started / 1000000000), d->restarts,
                   d->endings, (long long)d->last_code, d->flags & RX_DRV_FLAG_BY_HAND ? "true" : "false",
                   d->flags & RX_DRV_FLAG_OVERRIDE ? "true" : "false", d->flags & RX_DRV_FLAG_PACKAGE ? "true" : "false",
                   d->flags & RX_DRV_FLAG_FALLBACK ? "true" : "false");
            hw_json_str(stdout, d->status);
            printf("}");
        } else {
            if (!shown) printf("%-10s %-14s %-9s %5s %-19s %s\n", "WHERE", "DRIVER", "STATE", "RESTA", "STARTED", "STATUS");
            printf("%-10s %-14s %-9s %5u %-19s %s\n", d->where, d->driver[0] ? d->driver : "-", hw_state_name(d->state),
                   d->restarts, t, d->status[0] ? d->status : "");
            if (where) {
                printf("  program: %s\n  from:    %s%s%s%s\n  pid:     %llu\n  ended:   %u times, last with code %lld\n",
                       d->program[0] ? d->program : "-", d->source[0] ? d->source : "-",
                       d->flags & RX_DRV_FLAG_OVERRIDE ? " (override)" : "", d->flags & RX_DRV_FLAG_PACKAGE ? " (a driver package)" : "",
                       d->flags & RX_DRV_FLAG_FALLBACK ? " (a fallback: the driver package's kept failing; devctl events)" : "",
                       (unsigned long long)d->koid, d->endings, (long long)d->last_code);
            }
        }
        shown++;
    }
    if (json) printf("\n]\n");
    free(s);
    if (where && !shown) {
        fprintf(stderr, "%s: no device %s (lspci, lsusb, devctl status)\n", prog, where);
        return 1;
    }
    return 0;
}

static int events(int last, int json) {
    rx_hw_event_t *e;
    int n = hw_events(0, &e);
    if (n < 0) {
        fprintf(stderr, "%s: cannot reach devmgr: %s\n", prog, strerror(-n));
        return 1;
    }
    int from = last > 0 && n > last ? n - last : 0;
    if (json) printf("[");
    for (int k = from; k < n; k++) {
        char t[32];
        when(e[k].time, t, sizeof t);
        if (json) {
            printf("%s\n {\"seq\": %llu, \"time\": %lld, \"where\": ", k > from ? "," : "", (unsigned long long)e[k].seq,
                   (long long)(e[k].time / 1000000000));
            hw_json_str(stdout, e[k].where);
            printf(", \"driver\": ");
            hw_json_str(stdout, e[k].driver);
            printf(", \"text\": ");
            hw_json_str(stdout, e[k].text);
            printf("}");
        } else {
            printf("%s  %-12s %-12s %s\n", t, e[k].where, e[k].driver[0] ? e[k].driver : "-", e[k].text);
        }
    }
    if (json) printf("\n]\n");
    free(e);
    return 0;
}

static int simple(uint32_t op, const char *where, const char *program) {
    char req[256];
    size_t len = (size_t)snprintf(req, sizeof req, "%s", where ? where : "");
    if (program) len += (size_t)snprintf(req + len + 1, sizeof req - len - 1, "%s", program) + 1;
    if (hw_connect() < 0) {
        fprintf(stderr, "%s: cannot reach devmgr\n", prog);
        return 1;
    }
    char out[8192];
    size_t got = 0;
    int r = rx_dev_call(hw_dm, op, req, op == RX_DM_OP_RESCAN ? 0 : len, 0, out, sizeof out - 1, &got, 0);
    if (r == -EPERM) {
        fprintf(stderr, "%s: only root may do that (sudo devctl ...)\n", prog);
        return 1;
    }
    if (r == -EBUSY) {
        fprintf(stderr, "%s: %s is the display's or the kernel's own: left alone\n", prog, where);
        return 1;
    }
    if (r == -EACCES) {
        fprintf(stderr, "%s: %s must be root's and not writable by others (an absolute path)\n", prog, program);
        return 1;
    }
    if (r == -ENOTSUP) {
        fprintf(stderr, "%s: only PCI devices can be bound by hand for now\n", prog);
        return 1;
    }
    if (r < 0) {
        fprintf(stderr, "%s: %s: %s\n", prog, where && where[0] ? where : "rescan", strerror(-r));
        return 1;
    }
    if (op == RX_DM_OP_DRIVER_LINES) {
        out[got] = 0;
        fputs(out, stdout);
    } else if (op == RX_DM_OP_RESCAN) {
        uint32_t n = 0;
        if (got >= 4) memcpy(&n, out, 4);
        printf("%u driver%s started\n", n, n == 1 ? "" : "s");
    }
    return 0;
}

static int usage(void) {
    fprintf(stderr,
            "usage: devctl [status] [WHERE] [--json]\n"
            "       devctl lines WHERE\n"
            "       devctl events [-n N] [--json]\n"
            "       devctl unbind|restore WHERE      (root)\n"
            "       devctl bind WHERE PROGRAM        (root)\n"
            "       devctl rescan                    (root)\n"
            "WHERE: a PCI address (00:1f.3), usb:ID or display\n");
    return 2;
}

int main(int argc, char **argv) {
    int json = 0, last = 0;
    char *args[8];
    int na = 0;
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--json") || !strcmp(argv[i], "-j")) json = 1;
        else if (!strcmp(argv[i], "-n") && i + 1 < argc) last = atoi(argv[++i]);
        else if (!strcmp(argv[i], "--help") || !strcmp(argv[i], "-h")) return usage() - 2;
        else if (na < 8) args[na++] = argv[i];
    }
    const char *cmd = na ? args[0] : "status";
    if (!strcmp(cmd, "status")) return status(na > 1 ? args[1] : 0, json);
    if (strchr(cmd, ':') || !strcmp(cmd, "display")) return status(cmd, json);
    if (!strcmp(cmd, "events")) return events(last, json);
    if (!strcmp(cmd, "lines") && na == 2) return simple(RX_DM_OP_DRIVER_LINES, args[1], 0);
    if (!strcmp(cmd, "unbind") && na == 2) return simple(RX_DM_OP_UNBIND, args[1], 0);
    if (!strcmp(cmd, "restore") && na == 2) return simple(RX_DM_OP_RESTORE, args[1], 0);
    if (!strcmp(cmd, "bind") && na == 3) return simple(RX_DM_OP_BIND, args[1], args[2]);
    if (!strcmp(cmd, "rescan")) return simple(RX_DM_OP_RESCAN, 0, 0);
    return usage();
}

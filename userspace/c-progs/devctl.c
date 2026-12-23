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
//   devctl dump WHERE [--private] [--regs FILE] [--json]
//                                      its registers and configuration space (root;
//                                      FoxLabs AI2b, R1: /usr/share/hwdb/regs)
//
// WHERE: a PCI address (00:1f.3), usb:ID, or display. unbind, bind and
// restore take PCI devices and the USB devices devmgr drives (usb:ID; the
// kernel's own hubs, keyboards and pointers are not among them).

#include "hwclient.h"
#include "tasks.h"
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

static int device_counts(uint64_t koid, rx_info_process_device_t *c);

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
            rx_info_process_device_t c;
            if (d->state == RX_DRV_RUNNING && device_counts(d->koid, &c))
                printf(", \"interrupts\": %llu, \"irq_fired\": %llu, \"dma_ranges\": %llu, \"dma_bytes\": %llu",
                       (unsigned long long)c.interrupts, (unsigned long long)c.fired, (unsigned long long)c.pmts,
                       (unsigned long long)c.pinned_bytes);
            printf("}");
        } else {
            if (!shown) printf("%-10s %-14s %-9s %5s %-19s %s\n", "WHERE", "DRIVER", "STATE", "RESTA", "STARTED", "STATUS");
            printf("%-10s %-14s %-9s %5u %-19s %s\n", d->where, d->driver[0] ? d->driver : "-", hw_state_name(d->state),
                   d->restarts, t, d->status[0] ? d->status : "");
            if (where) {
                printf("  program: %s\n  from:    %s%s%s%s\n  pid:     %llu\n  ended:   %u times, last with code %lld\n",
                       d->program[0] ? d->program : "-", d->source[0] ? d->source : "-",
                       d->flags & RX_DRV_FLAG_OVERRIDE ? " (override)" : "", !(d->flags & RX_DRV_FLAG_PACKAGE) ? "" : !strncmp(d->program, "/boot/drivers/", 14) ? " (a driver package, the image's copy)" : " (a driver package)",
                       d->flags & RX_DRV_FLAG_FALLBACK ? " (a fallback: the driver package's kept failing; devctl events)" : "",
                       (unsigned long long)d->koid, d->endings, (long long)d->last_code);
                rx_info_process_device_t c;
                if (device_counts(d->koid, &c))
                    printf("  device:  %llu interrupt%s (fired %llu times), DMA %llu pinned range%s (%llu KiB)\n",
                           (unsigned long long)c.interrupts, c.interrupts == 1 ? "" : "s", (unsigned long long)c.fired,
                           (unsigned long long)c.pmts, c.pmts == 1 ? "" : "s", (unsigned long long)(c.pinned_bytes / 1024));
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

// The driver's interrupts and pinned DMA memory (the kernel's counts, AI7)
struct devc { uint64_t koid; int found; rx_info_process_device_t c; };
static void devc_match(rx_handle_t p, uint64_t koid, uint64_t job, void *ctx) {
    (void)job;
    struct devc *d = ctx;
    if (koid == d->koid && !d->found && rx_object_get_info(p, RX_INFO_PROCESS_DEVICE, &d->c, sizeof d->c, 0, 0) == RX_OK) d->found = 1;
}

static int device_counts(uint64_t koid, rx_info_process_device_t *c) {
    struct devc d = { koid, 0, { 0, 0, 0, 0, 0 } };
    if (koid) rx_walk_job(rx_system_job(), 0, devc_match, &d);
    *c = d.c;
    return d.found;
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
    char req[32 + RX_DRV_PATH_MAX];
    if ((where && strlen(where) >= 32) || (program && strlen(program) >= RX_DRV_PATH_MAX)) {
        fprintf(stderr, "%s: %s is too long (%d bytes at most)\n", prog, program && strlen(program) >= RX_DRV_PATH_MAX ? "the program's path" : "the address",
                program && strlen(program) >= RX_DRV_PATH_MAX ? RX_DRV_PATH_MAX - 1 : 31);
        return 1;
    }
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
    if (r == -ENAMETOOLONG) {
        fprintf(stderr, "%s: the program's path is too long (%d bytes at most)\n", prog, RX_DRV_PATH_MAX - 1);
        return 1;
    }
    if (r == -ENOTSUP) {
        fprintf(stderr, "%s: the display is not bound by hand\n", prog);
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

// devctl dump (FoxLabs AI2b, R1): the registers its driver's list names
// (/usr/share/hwdb/regs/DRIVER.regs, or --regs FILE), read by devmgr
// while the driver runs, and the configuration space
#define REGS_DIR "/usr/share/hwdb/regs"

struct regline {
    char name[32], flags[48];
};

static int dump(const char *where, const char *regs_file, int private_too, int json) {
    rx_drv_state_t *s;
    int n = hw_states(&s);
    if (n < 0) {
        fprintf(stderr, "%s: cannot reach devmgr: %s\n", prog, strerror(-n));
        return 1;
    }
    rx_drv_state_t *d = 0;
    for (int k = 0; k < n; k++)
        if (!strcmp(s[k].where, where) && s[k].bus == 0) d = &s[k];
    if (!d) {
        fprintf(stderr, "%s: no PCI device %s (lspci)\n", prog, where);
        return 1;
    }
    char path[160];
    if (regs_file) snprintf(path, sizeof path, "%s", regs_file);
    else snprintf(path, sizeof path, REGS_DIR "/%s.regs", d->driver);
    static struct {
        rx_dm_dump_req_t h;
        rx_dm_reg_t r[256];
    } req;
    static struct regline names[256];
    uint32_t nr = 0;
    char linux_names[96] = "";
    FILE *f = (regs_file || d->driver[0]) ? fopen(path, "r") : 0;
    if (f) {
        char line[256];
        while (fgets(line, sizeof line, f) && nr < 256) {
            unsigned bar, width;
            unsigned long off;
            char name[32], fl[3][16] = { "", "", "" };
            if (line[0] == '#') continue;
            if (!strncmp(line, "linux", 5) && (line[5] == ' ' || line[5] == '\n')) {
                snprintf(linux_names, sizeof linux_names, "%s", line + 5 + (line[5] == ' '));
                linux_names[strcspn(linux_names, "\n")] = 0;
                continue;
            }
            int got = sscanf(line, "%u %lx %u %31s %15s %15s %15s", &bar, &off, &width, name, fl[0], fl[1], fl[2]);
            if (got < 4) continue;
            req.r[nr] = (rx_dm_reg_t){ (uint8_t)bar, (uint8_t)width, 0, (uint32_t)off };
            snprintf(names[nr].name, sizeof names[nr].name, "%s", name);
            snprintf(names[nr].flags, sizeof names[nr].flags, "%s%s%s%s%s", fl[0], fl[1][0] ? " " : "", fl[1], fl[2][0] ? " " : "", fl[2]);
            nr++;
        }
        fclose(f);
    } else if (regs_file) {
        fprintf(stderr, "%s: %s: %s\n", prog, regs_file, strerror(errno));
        return 1;
    }
    snprintf(req.h.where, sizeof req.h.where, "%s", where);
    req.h.n = nr;
    static char out[65536];
    size_t got = 0;
    int r = rx_dev_call(hw_dm, RX_DM_OP_DUMP, &req, sizeof req.h + nr * sizeof(rx_dm_reg_t), 0, out, sizeof out, &got, 0);
    if (r == -EPERM) {
        fprintf(stderr, "%s: only root may read a device's registers (sudo devctl dump ...)\n", prog);
        return 1;
    }
    if (r < 0 || got < 8) {
        fprintf(stderr, "%s: dump %s: %s\n", prog, where, strerror(r < 0 ? -r : EIO));
        return 1;
    }
    uint32_t cfg_len, nv;
    memcpy(&cfg_len, out, 4);
    memcpy(&nv, out + 4, 4);
    if (nv != nr || 8 + nv * sizeof(rx_dm_regval_t) + cfg_len > got) {
        fprintf(stderr, "%s: dump %s: a short reply\n", prog, where);
        return 1;
    }
    rx_dm_regval_t *vals = (rx_dm_regval_t *)(out + 8);
    uint8_t *cfg = (uint8_t *)(vals + nv);
    // The PCIe Device Serial Number (extended capability 3) is a serial:
    // zeros unless --private
    int dsn_hidden = 0;
    for (uint32_t off = 0x100, hops = 0; !private_too && off && off + 12 <= cfg_len && hops < 64; hops++) {
        uint32_t h;
        memcpy(&h, cfg + off, 4);
        if (h == 0 || h == 0xffffffffu) break;
        if ((h & 0xffff) == 3) {
            memset(cfg + off + 4, 0, 8);
            dsn_hidden = 1;
        }
        uint32_t next = h >> 20;
        if (next <= off) break;
        off = next;
    }
    if (json) {
        printf("{\"where\": \"%s\", \"vendor\": \"%04x\", \"device\": \"%04x\", \"driver\": ", where, d->vendor, d->device);
        hw_json_str(stdout, d->driver);
        printf(", \"linux\": ");
        hw_json_str(stdout, linux_names);
        printf(", \"registers\": [");
        for (uint32_t k = 0; k < nr; k++) {
            int priv = strstr(names[k].flags, "private") != 0;
            printf("%s\n  {\"name\": ", k ? "," : "");
            hw_json_str(stdout, names[k].name);
            printf(", \"bar\": %u, \"offset\": \"%x\", \"width\": %u, \"flags\": ", req.r[k].bar, req.r[k].offset, req.r[k].width);
            hw_json_str(stdout, names[k].flags);
            if (vals[k].status) printf(", \"error\": \"%s\"}", strerror(-vals[k].status));
            else if (priv && !private_too) printf(", \"value\": null}");
            else printf(", \"value\": \"%0*llx\"}", req.r[k].width / 4, (unsigned long long)vals[k].value);
        }
        printf("\n], \"serial_hidden\": %s, \"config\": \"", dsn_hidden ? "true" : "false");
        for (uint32_t k = 0; k < cfg_len; k++) printf("%02x", cfg[k]);
        printf("\"}\n");
        return 0;
    }
    printf("device %s %04x:%04x, driver %s; registers from %s%s%s\n", where, d->vendor, d->device, d->driver[0] ? d->driver : "-",
           nr ? path : "(no list)", linux_names[0] ? "; Linux: " : "", linux_names);
    for (uint32_t k = 0; k < nr; k++) {
        char val[24];
        int priv = strstr(names[k].flags, "private") != 0;
        if (vals[k].status) snprintf(val, sizeof val, "(%s)", strerror(-vals[k].status));
        else if (priv && !private_too) snprintf(val, sizeof val, "(private)");
        else snprintf(val, sizeof val, "0x%0*llx", req.r[k].width / 4, (unsigned long long)vals[k].value);
        printf("  %-22s bar%u+0x%04x %2u  %-12s %s\n", names[k].name, req.r[k].bar, req.r[k].offset, req.r[k].width, val, names[k].flags);
    }
    printf("configuration space (%u bytes%s):\n", cfg_len, dsn_hidden ? "; its serial number zeros: --private shows it" : "");
    for (uint32_t off = 0; off < cfg_len; off += 16) {
        int zero = 1;
        for (int b = 0; b < 16; b++) zero &= cfg[off + b] == 0 || cfg[off + b] == 0xff;
        if (zero && off >= 256) continue;   // (lspci -xxxx prints all; empty extended rows left out)
        printf("%03x:", off);
        for (int b = 0; b < 16; b++) printf(" %02x", cfg[off + b]);
        printf("\n");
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
            "       devctl dump WHERE [--private] [--regs FILE] [--json]   (root)\n"
            "WHERE: a PCI address (00:1f.3), usb:ID or display\n");
    return 2;
}

int main(int argc, char **argv) {
    int json = 0, last = 0, private_too = 0;
    const char *regs_file = 0;
    char *args[8];
    int na = 0;
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--json") || !strcmp(argv[i], "-j")) json = 1;
        else if (!strcmp(argv[i], "-n") && i + 1 < argc) last = atoi(argv[++i]);
        else if (!strcmp(argv[i], "--private")) private_too = 1;
        else if (!strcmp(argv[i], "--regs") && i + 1 < argc) regs_file = argv[++i];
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
    if (!strcmp(cmd, "dump") && na == 2) return dump(args[1], regs_file, private_too, json);
    return usage();
}

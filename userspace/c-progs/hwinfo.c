// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// hwinfo: the hardware inventory (FoxLabs AI1, 2026-12-10, docs/LAB.md,
// man hwinfo). Every device with its driver, the driver's state and the
// support level from the hardware database; the processor, memory,
// disks, network cards, sound and the display. Reads only; sends nothing.
//
//   hwinfo [--json]              everything
//   hwinfo --unsupported         what has no driver or only part of one
//   hwinfo --plain               the same in plain words, a line each (the
//                                installer's "This computer"; as Settings >
//                                About > Hardware, rustica-apps' hw.rs)
//   hwinfo --device WHERE        one device (00:1f.3, usb:3, display) with its driver's last lines
//   hwinfo --events [-n N]       the hardware events (as devctl events)
//
// devmgr keeps the drivers' states and the events (the "hwdiag" role in
// LABS.md); this program puts them together with the rest.

#include "hwclient.h"
#if defined(__x86_64__)
#include <cpuid.h>
#endif
#include <rustux/service.h>
#include <rustux/sound.h>
#include <sys/ioctl.h>
#include <time.h>
#include <unistd.h>

typedef struct {
    char bus[8], where[24], vendor[8], device[8], cls[12], name[96], family[16], driver[32], state[12], status[96];
    char support[12], works[160], missing[200], tested[96], extra[96];
    uint32_t restarts;
    int ok_level;   // 0 none/unknown, 1 partial, 2 full (for sorting and --unsupported)
} dev_t_;

static dev_t_ devs[512];
static int ndevs;

static const char *class_text(uint8_t c, uint8_t s) {
    switch (c) {
    case 0x01: return s == 0x08 ? "NVMe controller" : s == 0x06 ? "SATA controller" : s == 0x00 ? "SCSI controller" : "Storage controller";
    case 0x02: return s == 0x00 ? "Ethernet controller" : s == 0x80 ? "Network controller" : "Network controller";
    case 0x03: return s == 0x00 ? "VGA compatible controller" : s == 0x02 ? "3D controller" : "Display controller";
    case 0x04: return s == 0x03 ? "Audio device" : s == 0x01 ? "Audio controller" : "Multimedia controller";
    case 0x05: return "Memory controller";
    case 0x06: return s == 0x00 ? "Host bridge" : s == 0x01 ? "ISA bridge" : s == 0x04 ? "PCI bridge" : "Bridge";
    case 0x07: return "Communication controller";
    case 0x08: return "System peripheral";
    case 0x09: return "Input device controller";
    case 0x0c: return s == 0x03 ? "USB controller" : s == 0x05 ? "SMBus" : "Serial bus controller";
    case 0x0d: return "Wireless controller";
    case 0x10: return "Encryption controller";
    case 0x11: return "Signal processing controller";
    case 0x12: return "Processing accelerator";
    case 0x13: return "Non-essential instrumentation";
    default: return "Device";
    }
}

static int level(const char *support) {
    return !strcmp(support, "full") ? 2 : !strcmp(support, "partial") ? 1 : 0;
}

static void fill_support(dev_t_ *d, const hw_entry_t *e, int exact) {
    if (!e) {
        snprintf(d->support, sizeof d->support, "unknown");
        return;
    }
    // A rule for its class, maker or driver named it: its own IDs too
    if (e->name[0] && !exact && d->vendor[0]) snprintf(d->name, sizeof d->name, "%s (%s:%s)", e->name, d->vendor, d->device);
    else if (e->name[0]) snprintf(d->name, sizeof d->name, "%s", e->name);
    snprintf(d->family, sizeof d->family, "%s", e->family);
    snprintf(d->support, sizeof d->support, "%s", e->support);
    snprintf(d->works, sizeof d->works, "%s", e->works);
    snprintf(d->missing, sizeof d->missing, "%s", e->missing);
    snprintf(d->tested, sizeof d->tested, "%s", e->tested);
}

static void gather(void) {
    rx_pci_info_t *pci;
    rx_drv_state_t *st;
    rx_usb_dev_t *usb;
    int np = hw_pci(&pci), ns = hw_states(&st), nu = hw_usb(&usb);
    if (np < 0) np = 0;
    if (ns < 0) ns = 0;
    if (nu < 0) nu = 0;
    for (int k = 0; k < np && ndevs < 512; k++) {
        rx_pci_info_t *i = &pci[k];
        dev_t_ *d = &devs[ndevs++];
        memset(d, 0, sizeof *d);
        snprintf(d->bus, sizeof d->bus, "pci");
        snprintf(d->where, sizeof d->where, "%02x:%02x.%x", i->bus, i->dev, i->func);
        snprintf(d->vendor, sizeof d->vendor, "%04x", i->vendor);
        snprintf(d->device, sizeof d->device, "%04x", i->device);
        snprintf(d->cls, sizeof d->cls, "%02x:%02x:%02x", i->class_code, i->subclass, i->prog_if);
        snprintf(d->name, sizeof d->name, "%s %04x:%04x", class_text(i->class_code, i->subclass), i->vendor, i->device);
        snprintf(d->state, sizeof d->state, "none");
        for (int j = 0; j < ns; j++) {
            if (strcmp(st[j].where, d->where)) continue;
            snprintf(d->driver, sizeof d->driver, "%s", st[j].driver);
            snprintf(d->state, sizeof d->state, "%s", hw_state_name(st[j].state));
            snprintf(d->status, sizeof d->status, "%s", st[j].status);
            d->restarts = st[j].restarts;
        }
        if (i->flags & RX_PCI_FLAG_KERNEL) {
            snprintf(d->driver, sizeof d->driver, "%s", i->class_code == 0x03 ? "kernel (framebuffer)" : "kernel (xHCI)");
            snprintf(d->state, sizeof d->state, "running");
        }
        {
            const hw_entry_t *e = hw_lookup(0, i->vendor, i->device, i->class_code, i->subclass, i->prog_if, d->driver);
            // bridges and the like stay plain: "Bridge" says enough
            fill_support(d, e, hw_exact(e, 0, i->vendor, i->device) || (e && strcmp(e->family, "bridge") == 0));
        }
        // A configured driver that is not running is worth saying
        d->ok_level = level(d->support);
        // A driver that gave up is a problem whatever the device's support
        if (!strcmp(d->state, "gave up")) {
            snprintf(d->extra, sizeof d->extra, "its driver gave up (devctl lines %s)", d->where);
            d->ok_level = 0;
        }
    }
    for (int k = 0; k < nu && ndevs < 512; k++) {
        rx_usb_dev_t *u = &usb[k];
        dev_t_ *d = &devs[ndevs++];
        memset(d, 0, sizeof *d);
        int c, s, p;
        hw_usb_class(u, &c, &s, &p);
        snprintf(d->bus, sizeof d->bus, "usb");
        char up[24];
        hw_usb_path(u, up, sizeof up);
        snprintf(d->where, sizeof d->where, "usb@%u-%s", u->controller, up);
        snprintf(d->vendor, sizeof d->vendor, "%04x", u->vid);
        snprintf(d->device, sizeof d->device, "%04x", u->pid);
        snprintf(d->cls, sizeof d->cls, "%02x:%02x:%02x", c, s, p);
        snprintf(d->name, sizeof d->name, "USB %s %04x:%04x", hw_usb_kind(u->kind), u->vid, u->pid);
        const char *drv = u->kind == RX_USB_KIND_HUB || u->kind == RX_USB_KIND_KEYBOARD || u->kind == RX_USB_KIND_POINTER ? "kernel" : "";
        snprintf(d->driver, sizeof d->driver, "%s", drv);
        snprintf(d->state, sizeof d->state, "%s", drv[0] ? "running" : u->kind == RX_USB_KIND_FAILED ? "failed" : "none");
        if (u->kind == RX_USB_KIND_STORAGE) {
            char w[24];
            snprintf(w, sizeof w, "usb:%u", u->storage_id);
            snprintf(d->where, sizeof d->where, "%s", w);
            for (int j = 0; j < ns; j++) {
                if (strcmp(st[j].where, w)) continue;
                snprintf(d->driver, sizeof d->driver, "%s", st[j].driver);
                snprintf(d->state, sizeof d->state, "%s", hw_state_name(st[j].state));
                snprintf(d->status, sizeof d->status, "%s", st[j].status);
                d->restarts = st[j].restarts;
            }
        }
        {
            const hw_entry_t *e = hw_lookup(1, u->vid, u->pid, (uint8_t)c, (uint8_t)s, (uint8_t)p, d->driver);
            fill_support(d, e, hw_exact(e, 1, u->vid, u->pid));
        }
        d->ok_level = level(d->support);
        if (u->kind == RX_USB_KIND_FAILED) {
            snprintf(d->extra, sizeof d->extra, "the kernel could not set it up (dmesg | grep USB)");
            d->ok_level = 0;
        }
    }
    for (int j = 0; j < ns && ndevs < 512; j++) {
        if (strcmp(st[j].where, "display")) continue;
        dev_t_ *d = &devs[ndevs++];
        memset(d, 0, sizeof *d);
        snprintf(d->bus, sizeof d->bus, "display");
        snprintf(d->where, sizeof d->where, "display");
        snprintf(d->name, sizeof d->name, "The firmware's framebuffer (GOP): one screen, drawn by the CPU");
        snprintf(d->family, sizeof d->family, "gpu");
        snprintf(d->driver, sizeof d->driver, "%s", st[j].driver);
        snprintf(d->state, sizeof d->state, "%s", hw_state_name(st[j].state));
        snprintf(d->status, sizeof d->status, "%s", st[j].status);
        snprintf(d->support, sizeof d->support, "partial");
        snprintf(d->works, sizeof d->works, "the desktop at the firmware's resolution");
        snprintf(d->missing, sizeof d->missing, "a GPU driver: other modes, a second monitor, acceleration");
        d->restarts = st[j].restarts;
        d->ok_level = 1;
    }
    free(pci);
    free(st);
    free(usb);
}

// ---- the rest of the machine ----

// The processor's maker, name and model: CPUID on x86-64; other
// architectures keep their ID registers to the kernel (empty here until
// it passes them on)
static void cpu(char *vendor, size_t vn, char *brand, size_t bn, unsigned *fam, unsigned *model, unsigned *step) {
    vendor[0] = brand[0] = 0;
    *fam = *model = *step = 0;
#if !defined(__x86_64__)
    (void)vn;
    (void)bn;
#else
    unsigned a, b, c, d;
    if (!__get_cpuid(0, &a, &b, &c, &d)) return;
    char v[13];
    memcpy(v, &b, 4);
    memcpy(v + 4, &d, 4);
    memcpy(v + 8, &c, 4);
    v[12] = 0;
    snprintf(vendor, vn, "%s", v);
    if (__get_cpuid(1, &a, &b, &c, &d)) {
        unsigned f = (a >> 8) & 0xF, m = (a >> 4) & 0xF;
        if (f == 0xF) f += (a >> 20) & 0xFF;
        if (f >= 6) m |= ((a >> 16) & 0xF) << 4;
        *fam = f;
        *model = m;
        *step = a & 0xF;
    }
    unsigned r[12];
    if (__get_cpuid(0x80000000, &a, &b, &c, &d) && a >= 0x80000004) {
        for (unsigned k = 0; k < 3; k++) __get_cpuid(0x80000002 + k, &r[4 * k], &r[4 * k + 1], &r[4 * k + 2], &r[4 * k + 3]);
        char s[49];
        memcpy(s, r, 48);
        s[48] = 0;
        char *p = s;
        while (*p == ' ') p++;
        snprintf(brand, bn, "%s", p);
    }
#endif
}

// netd's "links" answer (one line a card), without exiting if netd is away
static int net_links(char *out, size_t cap) {
    rx_handle_t ch;
    out[0] = 0;
    if (rx_service_connect("/svc/net", &ch) < 0) return -1;
    if (rx_channel_write(ch, 0, "links", 5, 0, 0) != RX_OK) return -1;
    uint32_t seen = 0, nb = 0;
    rx_object_wait_one(ch, RX_CHANNEL_READABLE | RX_PEER_CLOSED, rx_clock_get_monotonic() + 3000000000ull, &seen);
    if (rx_channel_read(ch, 0, out, 0, (uint32_t)cap - 1, 0, &nb, 0) != RX_OK) nb = 0;
    out[nb] = 0;
    rx_handle_close(ch);
    char *ok = strstr(out, "\nok");
    if (ok) ok[1] = 0;
    else if (!strncmp(out, "ok", 2)) out[0] = 0;
    return 0;
}

static void json_lines(const char *text) {
    printf("[");
    int first = 1;
    const char *p = text;
    while (*p) {
        const char *e = strchr(p, '\n');
        size_t n = e ? (size_t)(e - p) : strlen(p);
        if (n && strncmp(p, "ok", n)) {
            char line[512];
            snprintf(line, sizeof line, "%.*s", (int)n, p);
            printf("%s", first ? "" : ", ");
            hw_json_str(stdout, line);
            first = 0;
        }
        p += n + (e ? 1 : 0);
    }
    printf("]");
}

static void dev_json(const dev_t_ *d, int first) {
    printf("%s\n  {", first ? "" : ",");
    const char *keys[] = { "bus", "where", "vendor", "device", "class", "name", "family", "driver", "state", "status",
                           "support", "works", "missing", "tested", "note" };
    const char *vals[] = { d->bus, d->where, d->vendor, d->device, d->cls, d->name, d->family, d->driver, d->state, d->status,
                           d->support, d->works, d->missing, d->tested, d->extra };
    for (size_t k = 0; k < sizeof keys / sizeof *keys; k++) {
        printf("%s\"%s\": ", k ? ", " : "", keys[k]);
        hw_json_str(stdout, vals[k]);
    }
    printf(", \"restarts\": %u}", d->restarts);
}

static int cmp_dev(const void *a, const void *b) {
    const dev_t_ *x = a, *y = b;
    int bx = !strcmp(x->bus, "pci") ? 0 : !strcmp(x->bus, "display") ? 1 : 2;
    int by = !strcmp(y->bus, "pci") ? 0 : !strcmp(y->bus, "display") ? 1 : 2;
    return bx != by ? bx - by : strcmp(x->where, y->where);
}

// A family's name for people (as hw.rs's family_name)
static const char *family_name(const char *f) {
    static const char *const names[][2] = {
        {"network", "Wired network"}, {"wifi", "Wi-Fi"}, {"gpu", "Graphics"}, {"audio", "Sound"}, {"storage", "Storage"},
        {"usb", "USB"}, {"input", "Keyboard and mouse"}, {"bluetooth", "Bluetooth"}, {"video", "Camera and video"},
        {"bridge", "Bridge"}, {"system", "System device"}, {"security", "Security"}, {"test", "Test device"},
    };
    for (size_t i = 0; i < sizeof names / sizeof names[0]; i++)
        if (!strcmp(f, names[i][0])) return names[i][1];
    return "Other";
}

// What does not fully work, in plain words: "Wi-Fi: Intel AX201: not
// supported yet (missing: firmware and WPA)"; nothing printed when all
// works. Exit status 0 either way.
static int plain(void) {
    gather();
    qsort(devs, (size_t)ndevs, sizeof *devs, cmp_dev);
    for (int k = 0; k < ndevs; k++) {
        dev_t_ *d = &devs[k];
        if (d->ok_level == 2 && !d->extra[0]) continue;
        const char *how = d->ok_level == 1 ? "works in part" : !strcmp(d->support, "none") ? "not supported yet" : "not known to Rustica";
        if (d->ok_level == 2) how = "works, but";
        char name[112];
        snprintf(name, sizeof name, "%s", d->name[0] ? d->name : d->device);
        printf("%s: %s: %s", family_name(d->family), name, how);
        const char *miss = d->extra[0] ? d->extra : d->missing;
        if (miss[0]) printf(" (%s%s)", d->extra[0] ? "" : "missing: ", miss);
        printf("\n");
    }
    return 0;
}

// The firmware's names (system_get_firmware, the kernel's smbios.rs):
// "key=value" lines; one value, or ""
static char fw[1536];
static const char *fw_get(const char *key) {
    static char v[8][160];
    static int k;
    char *out = v[k++ % 8];
    out[0] = 0;
    size_t kl = strlen(key);
    for (const char *l = fw; *l;) {
        const char *e = strchr(l, '\n');
        size_t n = e ? (size_t)(e - l) : strlen(l);
        if (n > kl && !strncmp(l, key, kl) && l[kl] == '=') {
            snprintf(out, 160, "%.*s", (int)(n - kl - 1), l + kl + 1);
            break;
        }
        l += n + (e ? 1 : 0);
    }
    return out;
}

// "A B C" from the values that are there
static void join3(char *out, size_t cap, const char *a, const char *b, const char *c) {
    snprintf(out, cap, "%s%s%s%s%s", a, a[0] && b[0] ? " " : "", b, (a[0] || b[0]) && c[0] ? " " : "", c);
}

static void read_firmware(void) {
    uint64_t n = 0;
    if (rx_system_get_firmware(fw, sizeof fw - 1, &n) < 0) fw[0] = 0;
    else fw[n < sizeof fw - 1 ? n : sizeof fw - 1] = 0;
}

static int everything(int json, int unsupported_only) {
    gather();
    read_firmware();
    qsort(devs, (size_t)ndevs, sizeof *devs, cmp_dev);
    char version[128] = "", vendor[16], brand[64];
    unsigned fam, model, step;
    rx_system_get_version(version, sizeof version);
    cpu(vendor, sizeof vendor, brand, sizeof brand, &fam, &model, &step);
    rx_system_stats_t s;
    memset(&s, 0, sizeof s);
    rx_system_get_stats(&s);
    rx_block_info_t *blk = 0;
    int nb = rx_block_list(&blk);
    if (nb < 0) nb = 0;
    static char links[16384], sound[4096];
    net_links(links, sizeof links);
    if (rx_sound_control("status", sound, sizeof sound) < 0) snprintf(sound, sizeof sound, "(the sound service is not running)");

    if (json) {
        printf("{\"system\": {\"version\": ");
        hw_json_str(stdout, version);
        printf(", \"cpu\": {\"vendor\": ");
        hw_json_str(stdout, vendor);
        printf(", \"name\": ");
        hw_json_str(stdout, brand);
        printf(", \"family\": %u, \"model\": %u, \"stepping\": %u, \"cpus\": %llu}", fam, model, step, (unsigned long long)s.cpus);
        printf(", \"memory\": %llu, \"memory_free\": %llu, \"uptime\": %llu, \"firmware\": {",
               (unsigned long long)s.total_bytes, (unsigned long long)s.free_bytes, (unsigned long long)(s.uptime / 1000000000ull));
        // Every line of system_get_firmware, its key as it is
        int ff = 1;
        for (const char *l = fw; *l;) {
            const char *e = strchr(l, '\n');
            size_t n = e ? (size_t)(e - l) : strlen(l);
            const char *eq = memchr(l, '=', n);
            if (eq) {
                char k[64], v[160];
                snprintf(k, sizeof k, "%.*s", (int)(eq - l), l);
                snprintf(v, sizeof v, "%.*s", (int)(n - (size_t)(eq - l) - 1), eq + 1);
                printf("%s", ff ? "" : ", ");
                hw_json_str(stdout, k);
                printf(": ");
                hw_json_str(stdout, v);
                ff = 0;
            }
            l += n + (e ? 1 : 0);
        }
        printf("}},\n");
        printf(" \"devices\": [");
        int first = 1;
        for (int k = 0; k < ndevs; k++) {
            if (unsupported_only && devs[k].ok_level == 2) continue;
            dev_json(&devs[k], first);
            first = 0;
        }
        printf("\n ],\n \"disks\": [");
        for (int k = 0; k < nb; k++) {
            printf("%s\n  {\"name\": ", k ? "," : "");
            hw_json_str(stdout, blk[k].name);
            printf(", \"size\": %llu, \"driver\": ", (unsigned long long)blk[k].block_count * blk[k].block_size);
            hw_json_str(stdout, blk[k].driver);
            printf(", \"model\": ");
            hw_json_str(stdout, blk[k].model);
            printf(", \"parent\": ");
            hw_json_str(stdout, blk[k].parent);
            printf("}");
        }
        printf("\n ],\n \"network\": ");
        json_lines(links);
        printf(",\n \"sound\": ");
        json_lines(sound);
        printf("\n}\n");
        free(blk);
        return 0;
    }

    if (!unsupported_only) {
        printf("System     %s\n", version);
        printf("Processor  %s (%s, family %u model %u stepping %u), %llu CPUs\n", brand[0] ? brand : "?", vendor, fam, model, step,
               (unsigned long long)s.cpus);
        printf("Memory     %llu MiB (%llu MiB free)\n", (unsigned long long)(s.total_bytes >> 20), (unsigned long long)(s.free_bytes >> 20));
        char a[200], b[200];
        join3(a, sizeof a, fw_get("bios.vendor"), fw_get("bios.version"), "");
        printf("Firmware   %s (UEFI %s)%s%s%s%s\n", fw_get("firmware.vendor")[0] ? fw_get("firmware.vendor") : "UEFI", fw_get("uefi.version"),
               a[0] ? ", BIOS " : "", a, fw_get("bios.date")[0] ? " of " : "", fw_get("bios.date"));
        join3(a, sizeof a, fw_get("system.manufacturer"), fw_get("system.product"), fw_get("system.version"));
        if (a[0]) printf("Computer   %s%s%s%s\n", a, fw_get("system.family")[0] ? " (" : "", fw_get("system.family"), fw_get("system.family")[0] ? ")" : "");
        join3(b, sizeof b, fw_get("board.manufacturer"), fw_get("board.product"), fw_get("board.version"));
        if (b[0]) printf("Board      %s\n", b);
        if (!fw_get("smbios.version")[0]) printf("           (no SMBIOS tables from the firmware)\n");
        printf("\n");
    }
    // Fitted to the terminal (2026-12-10): the device's name narrower on a
    // narrow one, what is missing cut at its right edge (--json has it all)
    int cols = 0;
    struct winsize ws;
    if (isatty(1) && ioctl(1, TIOCGWINSZ, &ws) == 0) cols = ws.ws_col;
    int dw = cols && cols < 130 ? 34 : 46;
    int fixed = 13 + 9 + dw + 1 + 15 + 9;
    int mw = cols ? (cols - fixed > 10 ? cols - fixed - 1 : 10) : 1000;
    printf("%-12s %-8s %-*s %-14s %-8s %s\n", "WHERE", "SUPPORT", dw, "DEVICE", "DRIVER", "STATE", "MISSING");
    for (int k = 0; k < ndevs; k++) {
        dev_t_ *d = &devs[k];
        if (unsupported_only && d->ok_level == 2) continue;
        const char *miss = d->extra[0] ? d->extra : d->ok_level == 2 ? "" : d->missing;
        int long_ = (int)strlen(miss) > mw;
        printf("%-12s %-8s %-*.*s %-14.14s %-8s %.*s%s\n", d->where, d->support, dw, dw, d->name, d->driver[0] ? d->driver : "-",
               d->state, long_ ? mw - 3 : mw, miss, long_ ? "..." : "");
    }
    if (unsupported_only) return 0;
    printf("\nDisks\n");
    for (int k = 0; k < nb; k++) {
        if (blk[k].parent[0]) continue;
        printf("  %-10s %8llu MiB  %-14s %s\n", blk[k].name, (unsigned long long)((blk[k].block_count * blk[k].block_size) >> 20),
               blk[k].driver, blk[k].model);
    }
    printf("\nNetwork (ip link)\n");
    for (char *l = strtok(links, "\n"); l; l = strtok(0, "\n")) printf("  %s\n", l);
    printf("\nSound (soundctl status)\n");
    for (char *l = strtok(sound, "\n"); l; l = strtok(0, "\n")) if (strcmp(l, "ok")) printf("  %s\n", l);
    free(blk);
    return 0;
}

static int one(const char *where, int json) {
    gather();
    for (int k = 0; k < ndevs; k++) {
        dev_t_ *d = &devs[k];
        if (strcmp(d->where, where)) continue;
        if (json) {
            dev_json(d, 1);
            printf("\n");
            return 0;
        }
        printf("%s  %s\n", d->where, d->name);
        printf("  IDs       %s:%s  class %s  (%s)\n", d->vendor, d->device, d->cls, d->bus);
        printf("  driver    %s (%s)\n", d->driver[0] ? d->driver : "none", d->state);
        if (d->restarts) printf("  restarts  %u\n", d->restarts);
        if (d->status[0]) printf("  status    %s\n", d->status);
        printf("  support   %s%s%s\n", d->support, d->family[0] ? ", " : "", d->family);
        if (d->works[0]) printf("  works     %s\n", d->works);
        if (d->missing[0]) printf("  missing   %s\n", d->missing);
        if (d->tested[0]) printf("  tested on %s\n", d->tested);
        if (d->extra[0]) printf("  note      %s\n", d->extra);
        if (hw_connect() == 0) {
            char out[8192];
            size_t got = 0;
            if (rx_dev_call(hw_dm, RX_DM_OP_DRIVER_LINES, where, strlen(where), 0, out, sizeof out - 1, &got, 0) == 0 && got) {
                out[got] = 0;
                printf("  its driver's last lines:\n");
                for (char *l = strtok(out, "\n"); l; l = strtok(0, "\n")) printf("    %s\n", l);
            }
        }
        return 0;
    }
    fprintf(stderr, "hwinfo: no device %s (hwinfo lists them)\n", where);
    return 1;
}

static int events(int last, int json) {
    rx_hw_event_t *e;
    int n = hw_events(0, &e);
    if (n < 0) {
        fprintf(stderr, "hwinfo: cannot reach devmgr: %s\n", strerror(-n));
        return 1;
    }
    int from = last > 0 && n > last ? n - last : 0;
    if (json) printf("[");
    for (int k = from; k < n; k++) {
        time_t t = (time_t)(e[k].time / 1000000000);
        struct tm tm;
        localtime_r(&t, &tm);
        char ts[32];
        strftime(ts, sizeof ts, "%Y-%m-%d %H:%M:%S", &tm);
        if (json) {
            printf("%s\n {\"seq\": %llu, \"time\": %lld, \"where\": ", k > from ? "," : "", (unsigned long long)e[k].seq, (long long)t);
            hw_json_str(stdout, e[k].where);
            printf(", \"driver\": ");
            hw_json_str(stdout, e[k].driver);
            printf(", \"text\": ");
            hw_json_str(stdout, e[k].text);
            printf("}");
        } else {
            printf("%s  %-12s %-12s %s\n", ts, e[k].where, e[k].driver[0] ? e[k].driver : "-", e[k].text);
        }
    }
    if (json) printf("\n]\n");
    free(e);
    return 0;
}

int main(int argc, char **argv) {
    int json = 0, unsupported = 0, ev = 0, last = 0, plain_words = 0;
    const char *where = 0;
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--json") || !strcmp(argv[i], "-j")) json = 1;
        else if (!strcmp(argv[i], "--unsupported") || !strcmp(argv[i], "-u")) unsupported = 1;
        else if (!strcmp(argv[i], "--plain")) plain_words = 1;
        else if (!strcmp(argv[i], "--events") || !strcmp(argv[i], "-e")) ev = 1;
        else if (!strcmp(argv[i], "-n") && i + 1 < argc) last = atoi(argv[++i]);
        else if ((!strcmp(argv[i], "--device") || !strcmp(argv[i], "-d")) && i + 1 < argc) where = argv[++i];
        else {
            fprintf(stderr, "usage: hwinfo [--json] [--unsupported | --plain] [--device WHERE] [--events [-n N]]\n");
            return strcmp(argv[i], "--help") ? 2 : 0;
        }
    }
    if (ev) return events(last, json);
    if (where) return one(where, json);
    if (plain_words) return plain();
    return everything(json, unsupported);
}

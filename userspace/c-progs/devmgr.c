// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// devmgr: the PCI bus driver and device manager (step 12,
// docs/DRIVERS.md, protocols in <rustux/device.h>).
//
// - Reads PCI configuration space through ECAM (the ACPI MCFG table, one
//   uncached physical VMO mapped a bus at a time) or, without MCFG,
//   through ports 0xCF8/0xCFC; walks bus 0 and every bus behind a bridge.
// - Records each function: IDs, class, BARs (sized, except for devices
//   the kernel itself uses: display and USB controllers), MSI/MSI-X;
//   INTx (the pin) for a driver that asks for it where there is no MSI
//   (riscv64 with the PLIC alone).
// - Starts a driver for each device that /etc/drivers names, giving it
//   one channel (the device channel) through which it gets only its own
//   device's resources; restarts a driver that ends (up to 5 quick
//   failures in a row).
// - Serves /svc/devmgr: the device list (lspci), block devices (publish,
//   list for lsblk, connect).
// - USB mass storage (step 13): the kernel's xHCI driver sets up the
//   devices; devmgr looks for new and vanished ones every second
//   (rx_usb_list), starts the driver /etc/drivers names for them
//   ("usb=08:06:50 ...") with a USB handle, and stops the driver of an
//   unplugged one.
// - FoxLabs AI0 (2026-12-10, docs/LAB.md): each driver's output comes
//   through a pipe (forwarded to the kernel log as before), so devmgr keeps
//   its last 20 lines and its "status: ..." line; a log of the last 500
//   hardware events; drivers from /etc/drivers.d/*.conf and driver
//   packages (/drivers/ID/drivers.conf); unbind, bind, restore and rescan
//   (devctl); every USB device listed (lsusb).
//
// init starts it with the root resource; nobody else holds that.

#include <dirent.h>
#include <errno.h>
#include <rustux/block.h>
#include <rustux/device.h>
#include <rustux/process.h>
#include <rustux/service.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define MAX_PCI     256
#define MAX_CLIENTS 64
#define MAX_BLOCK   128

static rx_handle_t resource;

// ---- drivers' output and hardware events (FoxLabs AI0) ----

#define TAIL_LINES 20
#define LINE_LEN   160

struct drvout {
    rx_handle_t sock;           // our end of the driver's stdout and stderr
    char part[LINE_LEN];        // a line still being written
    size_t plen;
    char tail[TAIL_LINES][LINE_LEN];
    int ntail, tpos;
    char status[96];
    int64_t started;            // UTC ns
    int64_t last_code;
    uint32_t endings;
};

static rx_handle_t ring_log;    // into the kernel log, as drivers' own handles wrote
// Drivers' lines go into the log only, not on the screen (0.3.0: the PC's
// igc wrote "no link yet" over the installer's questions); `logs`, hwinfo
// and the debug port have them. drivers=screen on the kernel command line
// puts them on the screen too, as before
static uint32_t ring_opts = RX_LOG_WRITE_NO_SCREEN;
// iommu=on (the owner, 0.3.0): every driver's device confined by the
// IOMMU, not only those bound by hand; iommu=off wins, as in the kernel.
// Off by default (the Lab session turns the IOMMU on, but confines only
// the drivers bound by hand)
static int confine_all;

static void ring_opts_read(void) {
    FILE *f = fopen("/run/cmdline", "r");
    if (!f) return;
    char line[1024];
    int on = 0, off = 0;
    if (fgets(line, sizeof line, f))
        for (char *save = 0, *w = strtok_r(line, " \n", &save); w; w = strtok_r(0, " \n", &save)) {
            if (!strcmp(w, "drivers=screen")) ring_opts = 0;
            on |= !strcmp(w, "iommu=on");
            off |= !strcmp(w, "iommu=off");
        }
    confine_all = on && !off;
    fclose(f);
}

#define MAX_EVENTS 500
static rx_hw_event_t events[MAX_EVENTS];
static uint64_t ev_seq;

static void event(const char *where, const char *drv, const char *fmt, ...) {
    rx_hw_event_t *e = &events[ev_seq % MAX_EVENTS];
    memset(e, 0, sizeof *e);
    e->seq = ++ev_seq;
    e->time = rx_clock_get_utc();
    snprintf(e->where, sizeof e->where, "%s", where ? where : "");
    snprintf(e->driver, sizeof e->driver, "%s", drv ? drv : "");
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(e->text, sizeof e->text, fmt, ap);
    va_end(ap);
}

static void out_line(struct drvout *o, const char *where, const char *drv, const char *line) {
    if (ring_log) {
        char buf[LINE_LEN + 2];
        int n = snprintf(buf, sizeof buf, "%s\n", line);
        uint64_t len = (uint64_t)(n < (int)sizeof buf ? n : (int)sizeof buf - 1);
        // (a kernel older than the option refuses it: then as before)
        if (rx_debuglog_write(ring_log, ring_opts, buf, len) == RX_ERR_INVALID_ARGS && ring_opts) {
            ring_opts = 0;
            rx_debuglog_write(ring_log, 0, buf, len);
        }
    } else {
        printf("%s\n", line);
    }
    snprintf(o->tail[o->tpos], LINE_LEN, "%s", line);
    o->tpos = (o->tpos + 1) % TAIL_LINES;
    if (o->ntail < TAIL_LINES) o->ntail++;
    // The status line convention: "status: WORDS" (after the driver's
    // own "name: " prefix, if it prints one)
    const char *st = strstr(line, "status: ");
    if (st && (st == line || st[-1] == ' ')) {
        st += 8;
        if (strncmp(o->status, st, sizeof o->status - 1)) {
            snprintf(o->status, sizeof o->status, "%s", st);
            event(where, drv, "status: %s", o->status);
        }
    }
}

// Read what the driver wrote (all of it); at the end of its output, the
// line it left unfinished and the pipe closed
static void out_read(struct drvout *o, const char *where, const char *drv) {
    char buf[2048];
    for (;;) {
        uint64_t got = 0;
        rx_status_t st = o->sock ? rx_socket_read(o->sock, 0, buf, sizeof buf, &got) : RX_ERR_PEER_CLOSED;
        if (st == RX_OK && got) {
            for (uint64_t i = 0; i < got; i++) {
                char c = buf[i];
                if (c == '\n' || o->plen >= LINE_LEN - 1) {
                    o->part[o->plen] = 0;
                    if (o->plen) out_line(o, where, drv, o->part);
                    o->plen = 0;
                    if (c == '\n') continue;
                }
                if (c != '\r') o->part[o->plen++] = c;
            }
            continue;
        }
        if (st == RX_ERR_SHOULD_WAIT) return;
        if (o->plen) {
            o->part[o->plen] = 0;
            out_line(o, where, drv, o->part);
            o->plen = 0;
        }
        if (o->sock) rx_handle_close(o->sock);
        o->sock = 0;
        return;
    }
}

static void out_text(const struct drvout *o, char *buf, size_t cap, size_t *len) {
    size_t n = 0;
    for (int k = 0; k < o->ntail; k++) {
        const char *l = o->tail[(o->tpos - o->ntail + k + TAIL_LINES) % TAIL_LINES];
        int w = snprintf(buf + n, cap - n, "%s\n", l);
        if (w < 0 || (size_t)w >= cap - n) break;
        n += (size_t)w;
    }
    *len = n;
}

// ---- configuration space ----

static int use_ecam;
static uint64_t ecam_phys;
static uint8_t ecam_start, ecam_end;
static rx_handle_t ecam_vmo;
static volatile uint8_t *ecam_bus[256]; // mapped 1 MiB windows

struct pci {
    rx_pci_info_t info;
    uint32_t bar_raw[6];
    char prog[RX_DRV_PATH_MAX];  // driver from /etc/drivers ("" if none)
    rx_handle_t chan;       // our end of the device channel
    rx_handle_t proc;       // the driver process
    uint64_t started;       // when it was (re)started, ns
    int quick_fails;
    int given_up;
    int display;            // the driver serves the screen ("display" in /etc/drivers)
    char source[RX_DRV_PATH_MAX]; // the file that named its driver
    int override, package;  // from a later file with "override"; from /drivers/ID
    int by_hand, unbound;   // devctl bind; devctl unbind
    int pending;            // when its process ends: 1 stay idle, 2 start prog (bind, restore)
    char failed[RX_DRV_PATH_MAX]; // a driver package's program that kept failing (FoxLabs AI9): the
    struct stat failed_st;  //   next line's driver runs instead, until that file changes
    uint8_t pm;             // the power management capability's offset (0 if none)
    uint32_t resets;        // function resets between its drivers (AI0, AI7)

    struct drvout out;
};

static struct pci devs[MAX_PCI];
static int ndevs;

static volatile uint8_t *ecam_addr(const rx_pci_info_t *d, uint16_t off) {
    if (d->bus < ecam_start || d->bus > ecam_end) return 0;
    volatile uint8_t *b = ecam_bus[d->bus];
    if (!b) {
        uint64_t addr = 0;
        if (rx_vmar_map(rx_vmar_root, RX_VM_PERM_READ | RX_VM_PERM_WRITE, 0, ecam_vmo,
                        (uint64_t)(d->bus - ecam_start) << 20, 1 << 20, &addr) != RX_OK) return 0;
        b = ecam_bus[d->bus] = (volatile uint8_t *)addr;
    }
    return b + ((uint32_t)d->dev << 15 | (uint32_t)d->func << 12 | off);
}

#ifdef RX_ARCH_HAS_PORT_IO
static uint32_t cf8(const rx_pci_info_t *d, uint16_t off) {
    return 0x80000000u | (uint32_t)d->bus << 16 | (uint32_t)d->dev << 11 | (uint32_t)d->func << 8 | (off & 0xFC);
}
#endif

static uint32_t cfg_read(const rx_pci_info_t *d, uint16_t off, int width) {
    if (use_ecam) {
        volatile uint8_t *p = ecam_addr(d, off);
        if (!p) return 0xFFFFFFFF;
        if (width == 1) return *p;
        if (width == 2) return *(volatile uint16_t *)p;
        return *(volatile uint32_t *)p;
    }
#ifdef RX_ARCH_HAS_PORT_IO
    if (off >= 256) return 0xFFFFFFFF;
    rx_outl(0xCF8, cf8(d, off));
    if (width == 1) return rx_inb(0xCFC + (off & 3));
    if (width == 2) return rx_inw(0xCFC + (off & 2));
    return rx_inl(0xCFC);
#else
    (void)width;
    return 0xFFFFFFFF; // no I/O ports here: PCI only through ECAM
#endif
}

static void cfg_write(const rx_pci_info_t *d, uint16_t off, int width, uint32_t v) {
    if (use_ecam) {
        volatile uint8_t *p = ecam_addr(d, off);
        if (!p) return;
        if (width == 1) *p = (uint8_t)v;
        else if (width == 2) *(volatile uint16_t *)p = (uint16_t)v;
        else *(volatile uint32_t *)p = v;
        return;
    }
#ifdef RX_ARCH_HAS_PORT_IO
    if (off >= 256) return;
    rx_outl(0xCF8, cf8(d, off));
    if (width == 1) rx_outb(0xCFC + (off & 3), (uint8_t)v);
    else if (width == 2) rx_outw(0xCFC + (off & 2), (uint16_t)v);
    else rx_outl(0xCFC, v);
#else
    (void)width; (void)v;
#endif
}

#define R8(d, o)  ((uint8_t)cfg_read((d), (o), 1))
#define R16(d, o) ((uint16_t)cfg_read((d), (o), 2))
#define R32(d, o) cfg_read((d), (o), 4)

static int setup_ecam(void) {
    static unsigned char mcfg[4096];
    int64_t n = rx_acpi_table_read(resource, "MCFG", 0, mcfg, sizeof mcfg);
    if (n < 44 + 16) return 0;
    // Header (36) + 8 reserved, then 16-byte entries; use segment 0
    for (int64_t off = 44; off + 16 <= n && off + 16 <= (int64_t)sizeof mcfg; off += 16) {
        uint64_t base;
        uint16_t seg;
        memcpy(&base, mcfg + off, 8);
        memcpy(&seg, mcfg + off + 8, 2);
        if (seg != 0) continue;
        ecam_start = mcfg[off + 10];
        ecam_end = mcfg[off + 11];
        ecam_phys = base + ((uint64_t)ecam_start << 20);
        uint64_t size = ((uint64_t)ecam_end - ecam_start + 1) << 20;
        if (rx_vmo_create_physical(resource, ecam_phys, size, &ecam_vmo) != RX_OK) {
            printf("devmgr: cannot map ECAM at %#llx\n", (unsigned long long)ecam_phys);
            return 0;
        }
        return 1;
    }
    return 0;
}

// ---- enumeration ----

// The kernel drives the USB keyboard (xHCI) and draws on the screen
// (display controllers): leave those devices alone
static int kernel_owned(const rx_pci_info_t *i) {
    // A virtio GPU has a driver of its own (step F8): its BARs are sized
    // like any device's (virtio-vga's VGA framebuffer is not among them)
    if (i->class_code == 0x03 && i->vendor == 0x1AF4) return 0;
    return i->class_code == 0x03 || (i->class_code == 0x0C && i->subclass == 0x03);
}

static void size_bars(struct pci *p) {
    rx_pci_info_t *i = &p->info;
    int nbars = (i->header_type & 0x7F) == 0 ? 6 : (i->header_type & 0x7F) == 1 ? 2 : 0;
    int can_size = !(i->flags & RX_PCI_FLAG_KERNEL) && i->class_code != 0x06;
    uint16_t cmd = R16(i, 4);
    if (can_size) cfg_write(i, 4, 2, cmd & ~3u); // decoding off while sizing
    for (int b = 0; b < nbars; b++) {
        uint16_t off = (uint16_t)(0x10 + 4 * b);
        uint32_t raw = R32(i, off);
        p->bar_raw[b] = raw;
        rx_pci_bar_t *bar = &i->bars[b];
        if (raw & 1) {
            bar->type = RX_PCI_BAR_IO;
            bar->address = raw & ~3u;
            if (can_size) {
                cfg_write(i, off, 4, 0xFFFFFFFF);
                uint32_t m = R32(i, off) & ~3u;
                cfg_write(i, off, 4, raw);
                if (!(m & 0xFFFF0000u)) m |= 0xFFFF0000u;
                bar->size = m ? (uint32_t)(~m + 1) : 0;
            }
        } else {
            int t = (raw >> 1) & 3;
            bar->type = RX_PCI_BAR_MEM;
            bar->address = raw & ~0xFu;
            if (raw & 8) bar->flags |= RX_PCI_BAR_PREFETCH;
            uint32_t hi = 0;
            if (t == 2 && b + 1 < nbars) {
                bar->flags |= RX_PCI_BAR_64BIT;
                hi = R32(i, off + 4);
                bar->address |= (uint64_t)hi << 32;
            }
            if (can_size) {
                cfg_write(i, off, 4, 0xFFFFFFFF);
                uint64_t m = R32(i, off) & ~0xFu;
                cfg_write(i, off, 4, raw);
                if (bar->flags & RX_PCI_BAR_64BIT) {
                    cfg_write(i, off + 4, 4, 0xFFFFFFFF);
                    m |= (uint64_t)R32(i, off + 4) << 32;
                    cfg_write(i, off + 4, 4, hi);
                } else if (m) {
                    m |= 0xFFFFFFFF00000000ull;
                }
                // No writable address bits: the BAR is not implemented
                bar->size = m ? ~m + 1 : 0;
            }
            if (bar->flags & RX_PCI_BAR_64BIT) {
                b++; // the upper half
                p->bar_raw[b] = hi;
            }
        }
        if (bar->address == 0 && bar->size == 0) bar->type = RX_PCI_BAR_NONE;
    }
    if (can_size) cfg_write(i, 4, 2, cmd);
}

static void read_caps(rx_pci_info_t *i) {
    if (!(R16(i, 6) & 0x10)) return;
    uint8_t ptr = R8(i, (i->header_type & 0x7F) == 2 ? 0x14 : 0x34) & ~3u;
    for (int guard = 0; ptr >= 0x40 && guard < 48; guard++) {
        uint8_t id = R8(i, ptr);
        if (id == RX_PCI_CAP_MSI && !i->msi) {
            i->msi = ptr;
            i->msi_count = (uint16_t)(1u << ((R16(i, ptr + 2) >> 1) & 7));
        } else if (id == RX_PCI_CAP_MSIX && !i->msix) {
            i->msix = ptr;
            i->msix_count = (uint16_t)((R16(i, ptr + 2) & 0x7FF) + 1);
        } else if (id == RX_PCI_CAP_PCIE && !i->pcie) {
            i->pcie = ptr;
        }
        ptr = R8(i, ptr + 1) & ~3u;
    }
}

static void scan_bus(uint8_t bus, int depth);
static uint8_t find_pm(const rx_pci_info_t *i);

static void add_function(uint8_t bus, uint8_t dev, uint8_t fn, int depth) {
    if (ndevs >= MAX_PCI) return;
    struct pci *p = &devs[ndevs];
    memset(p, 0, sizeof *p);
    rx_pci_info_t *i = &p->info;
    i->bus = bus;
    i->dev = dev;
    i->func = fn;
    uint32_t id = R32(i, 0);
    if ((id & 0xFFFF) == 0xFFFF || id == 0) return;
    ndevs++;
    i->vendor = (uint16_t)id;
    i->device = (uint16_t)(id >> 16);
    uint32_t cls = R32(i, 8);
    i->revision = (uint8_t)cls;
    i->prog_if = (uint8_t)(cls >> 8);
    i->subclass = (uint8_t)(cls >> 16);
    i->class_code = (uint8_t)(cls >> 24);
    i->header_type = R8(i, 0x0E);
    if ((i->header_type & 0x7F) == 0) {
        i->subsystem_vendor = R16(i, 0x2C);
        i->subsystem = R16(i, 0x2E);
    }
    i->irq_line = R8(i, 0x3C);
    i->irq_pin = R8(i, 0x3D);
    if (use_ecam) i->flags |= RX_PCI_FLAG_ECAM;
    if (kernel_owned(i)) i->flags |= RX_PCI_FLAG_KERNEL;
    read_caps(i);
    p->pm = find_pm(i);
    size_bars(p);
    i->command = R16(i, 4);
    i->status = R16(i, 6);
    // A PCI-to-PCI bridge: scan the bus behind it
    if ((i->header_type & 0x7F) == 1 && depth < 16) {
        uint8_t secondary = R8(i, 0x19);
        if (secondary > bus) scan_bus(secondary, depth + 1);
    }
}

static void scan_bus(uint8_t bus, int depth) {
    for (uint8_t dev = 0; dev < 32; dev++) {
        rx_pci_info_t probe = { .bus = bus, .dev = dev, .func = 0 };
        uint32_t id = R32(&probe, 0);
        if ((id & 0xFFFF) == 0xFFFF || id == 0) continue;
        int multi = R8(&probe, 0x0E) & 0x80;
        for (uint8_t fn = 0; fn < (multi ? 8 : 1); fn++) add_function(bus, dev, fn, depth);
    }
}

// ---- /etc/drivers ----

// Up to `max` hex numbers separated by ':' (returns how many)
static int hex_list(const char *s, unsigned long *v, int max) {
    int n = 0;
    while (n < max) {
        char *end;
        v[n] = strtoul(s, &end, 16);
        if (end == s) break;
        n++;
        if (*end != ':') break;
        s = end + 1;
    }
    return n;
}

static int matches(const char *pat, const rx_pci_info_t *i) {
    unsigned long v[3];
    if (!strncmp(pat, "class=", 6)) {
        int n = hex_list(pat + 6, v, 3);
        if (n < 1 || v[0] != i->class_code) return 0;
        if (n >= 2 && v[1] != i->subclass) return 0;
        if (n >= 3 && v[2] != i->prog_if) return 0;
        return 1;
    }
    return hex_list(pat, v, 2) == 2 && v[0] == i->vendor && v[1] == i->device;
}

// The next blank-separated word of *s into out (cap bytes); 0 if none
static int word(char **s, char *out, size_t cap) {
    char *p = *s;
    while (*p == ' ' || *p == '\t') p++;
    size_t n = 0;
    while (*p && *p != ' ' && *p != '\t' && *p != '\n' && *p != '\r') {
        if (n + 1 < cap) out[n++] = *p;
        p++;
    }
    out[n] = 0;
    *s = p;
    return n > 0;
}

// The drivers files (FoxLabs AI0): /etc/drivers (the image's), then
// /etc/drivers.d/*.conf, /drivers/ID/drivers.conf (driver packages) and
// /boot/drivers/ID/drivers.conf (the image's copies of the boot-critical
// packages, AI9: conf_boot), each in name order, same format. For a device, the first matching line
// of /etc/drivers wins; a later file's line wins only where it says
// "override", or where nothing earlier names the device. A program that
// is not root's, or that others may change, is refused (outside /bin).
struct conf_line {
    char pat[64], prog[RX_DRV_PATH_MAX], src[RX_DRV_PATH_MAX];
    int display, override, package;
};
#define MAX_CONF 256
static struct conf_line conf[MAX_CONF];
static int nconf;

// USB drivers: "usb=CC:SS:PP PROGRAM" lines (class, subclass, protocol)
struct usb_rule {
    unsigned long v[3];
    int n;
    char prog[RX_DRV_PATH_MAX];
};
static struct usb_rule usb_rules[32];
static int nusb_rules;

static int prog_ok(const char *path) {
    // the boot image's (/bin, /boot/drivers), read-only
    if (!strncmp(path, "/bin/", 5) || !strncmp(path, "/boot/drivers/", 14)) return 1;
    struct stat st;
    if (stat(path, &st) < 0 || !S_ISREG(st.st_mode)) return 0;
    return st.st_uid == 0 && !(st.st_mode & 022);
}

// demote: the lines only as a fallback (no "override": conf_boot)
static void conf_file(const char *path, int package, int demote) {
    // (paths whole, never cut: devctl shows them as they are)
    if (strlen(path) >= RX_DRV_PATH_MAX) {
        printf("devmgr: %.60s...: its path is longer than %d bytes; not read\n", path, RX_DRV_PATH_MAX - 1);
        return;
    }
    FILE *f = fopen(path, "r");
    if (!f) return;
    char line[512];
    while (fgets(line, sizeof line, f)) {
        if (!strchr(line, '\n') && !feof(f)) {   // a line too long: left out, whole
            int c;
            while ((c = fgetc(f)) != EOF && c != '\n') {}
            printf("devmgr: %s: a line longer than %zu bytes; left out\n", path, sizeof line - 2);
            continue;
        }
        char pat[64], prog[RX_DRV_PATH_MAX], flag[16], *s = line;
        if (line[0] == '#' || !word(&s, pat, sizeof pat)) continue;
        while (*s == ' ' || *s == '\t') s++;
        if (strcspn(s, " \t\r\n") >= sizeof prog) {
            printf("devmgr: %s: a program path longer than %zu bytes; left out\n", path, sizeof prog - 1);
            continue;
        }
        if (!word(&s, prog, sizeof prog)) continue;
        int display = 0, override = 0;
        while (word(&s, flag, sizeof flag)) {
            if (!strcmp(flag, "display")) display = 1;
            else if (!strcmp(flag, "override")) override = !demote;
        }
        if (strcmp(path, "/etc/drivers") && !prog_ok(prog)) {
            printf("devmgr: %s: %s is not root's or others may change it; not used\n", path, prog);
            continue;
        }
        if (!strncmp(pat, "usb=", 4)) {
            struct usb_rule u = { .n = hex_list(pat + 4, u.v, 3) };
            snprintf(u.prog, sizeof u.prog, "%s", prog);
            if (u.n <= 0) continue;
            // override: in front of the rules before it
            if (override && nusb_rules < 32) {
                memmove(&usb_rules[1], &usb_rules[0], sizeof usb_rules[0] * (size_t)nusb_rules);
                usb_rules[0] = u;
                nusb_rules++;
            } else if (nusb_rules < 32) {
                usb_rules[nusb_rules++] = u;
            }
            continue;
        }
        if (nconf >= MAX_CONF) continue;
        struct conf_line *c = &conf[nconf++];
        snprintf(c->pat, sizeof c->pat, "%s", pat);
        snprintf(c->prog, sizeof c->prog, "%s", prog);
        snprintf(c->src, sizeof c->src, "%s", path);
        c->display = display;
        c->override = override;
        c->package = package;
    }
    fclose(f);
}

static int cmp_names(const void *a, const void *b) { return strcmp(*(char *const *)a, *(char *const *)b); }

// Each entry of dir (in name order): for drivers.d the *.conf files, for
// /drivers each package folder's drivers.conf
static int boot_same(const char *name);

static void conf_dir(const char *dir, int package) {
    DIR *d = opendir(dir);
    if (!d) return;
    char *names[128];
    int n = 0;
    struct dirent *e;
    while ((e = readdir(d)) && n < 128) {
        if (e->d_name[0] == '.') continue;
        size_t l = strlen(e->d_name);
        if (!package && (l < 6 || strcmp(e->d_name + l - 5, ".conf"))) continue;
        names[n++] = strdup(e->d_name);
    }
    closedir(d);
    qsort(names, (size_t)n, sizeof names[0], cmp_names);
    for (int k = 0; k < n; k++) {
        char path[256];
        if (package) snprintf(path, sizeof path, "%s/%s/drivers.conf", dir, names[k]);
        else snprintf(path, sizeof path, "%s/%s", dir, names[k]);
        // (a package the image carries, the same version: the image's copy
        // drives it, conf_boot; a restart for the same driver is none)
        if (!package || !boot_same(names[k])) conf_file(path, package, 0);
        free(names[k]);
    }
}

// A file's first line, without its newline ("" if none)
static void first_line(const char *path, char *out, size_t n) {
    out[0] = 0;
    FILE *f = fopen(path, "r");
    if (!f) return;
    if (fgets(out, (int)n, f)) out[strcspn(out, "\r\n")] = 0;
    fclose(f);
}

// Is package NAME's installed version (/drivers/NAME/VERSION) the one the
// image carries (/boot/drivers/NAME/VERSION)?
static int boot_same(const char *name) {
    char p[256], a[64], b[64];
    snprintf(p, sizeof p, "/boot/drivers/%s/VERSION", name);
    first_line(p, a, sizeof a);
    if (!a[0]) return 0;
    snprintf(p, sizeof p, "/drivers/%s/VERSION", name);
    first_line(p, b, sizeof b);
    return !strcmp(a, b);
}

// The image's copies of the boot-critical driver packages (FoxLabs AI9,
// docs/DRIVERS.md "Drivers needed to boot": scripts/boot-drivers.sh at the
// image's build): /boot/drivers/NAME, its lines naming its programs
// there. They drive the system disk and the display before the root disk
// (and /drivers on it) is mounted. With the package installed too: the
// same version, the image's copy stays (conf_dir left the package's lines
// out); another (an update, or a rollback), the package's lines win and
// the image's are only a fallback, after them and without "override"
static void conf_boot(void) {
    DIR *d = opendir("/boot/drivers");
    if (!d) return;
    char *names[64];
    int n = 0;
    struct dirent *e;
    while ((e = readdir(d)) && n < 64)
        if (e->d_name[0] != '.') names[n++] = strdup(e->d_name);
    closedir(d);
    qsort(names, (size_t)n, sizeof names[0], cmp_names);
    for (int k = 0; k < n; k++) {
        char path[256], pkg[256];
        struct stat st;
        snprintf(path, sizeof path, "/boot/drivers/%s/drivers.conf", names[k]);
        snprintf(pkg, sizeof pkg, "/drivers/%s/drivers.conf", names[k]);
        int other = stat(pkg, &st) == 0 && !boot_same(names[k]);
        conf_file(path, 1, other);
        free(names[k]);
    }
}

static void conf_read(void) {
    nconf = 0;
    nusb_rules = 0;
    conf_file("/etc/drivers", 0, 0);
    conf_dir("/etc/drivers.d", 0);
    conf_dir("/drivers", 1);
    conf_boot();
}

static const struct conf_line *conf_for(const rx_pci_info_t *i) {
    const struct conf_line *best = 0;
    for (int k = 0; k < nconf; k++) {
        const struct conf_line *c = &conf[k];
        if (!matches(c->pat, i)) continue;
        if (!best) best = c;
        else if (c->override && strcmp(c->src, best->src)) best = c;
    }
    return best;
}

// The line that comes next for the device when a driver package's driver
// keeps failing (FoxLabs AI9): the image's copy of a boot-critical package
// (/boot/drivers: what it booted with) first; else the same rule, without
// the lines of that package's file or for that program (the image's
// /etc/drivers line, or another package's)
static const struct conf_line *conf_fallback(const rx_pci_info_t *i, const char *src, const char *prog) {
    const struct conf_line *best = 0;
    for (int k = 0; k < nconf; k++) {
        const struct conf_line *c = &conf[k];
        if (matches(c->pat, i) && strcmp(c->src, src) && strcmp(c->prog, prog) && !strncmp(c->src, "/boot/drivers/", 14))
            return c;
    }
    for (int k = 0; k < nconf; k++) {
        const struct conf_line *c = &conf[k];
        if (!matches(c->pat, i) || !strcmp(c->src, src) || !strcmp(c->prog, prog)) continue;
        if (!best) best = c;
        else if (c->override && strcmp(c->src, best->src)) best = c;
    }
    return best;
}

static void use_line(struct pci *p, const struct conf_line *c);

// The device's configured driver (none if nothing names it)
static void apply_conf(struct pci *p) {
    p->prog[0] = 0;
    p->info.driver[0] = 0;
    p->source[0] = 0;
    p->display = p->override = p->package = 0;
    if (p->info.flags & RX_PCI_FLAG_KERNEL) return;
    const struct conf_line *c = conf_for(&p->info);
    if (!c) return;
    // (a fallback stays while the failing program's file is the same one)
    struct stat st;
    if (p->failed[0] && !strcmp(c->prog, p->failed) && stat(p->failed, &st) == 0 && st.st_ino == p->failed_st.st_ino &&
        st.st_mtime == p->failed_st.st_mtime && st.st_size == p->failed_st.st_size) {
        const struct conf_line *f = conf_fallback(&p->info, c->src, c->prog);
        if (f) c = f;
    } else {
        p->failed[0] = 0;
    }
    use_line(p, c);
}

static void use_line(struct pci *p, const struct conf_line *c) {
    snprintf(p->prog, sizeof p->prog, "%s", c->prog);
    snprintf(p->source, sizeof p->source, "%s", c->src);
    p->display = c->display;
    p->override = c->override;
    p->package = c->package;
    const char *base = strrchr(c->prog, '/');
    snprintf(p->info.driver, sizeof p->info.driver, "%s", base ? base + 1 : c->prog);
}

static void read_drivers(void) {
    conf_read();
    for (int k = 0; k < ndevs; k++) apply_conf(&devs[k]);
}

// ---- drivers ----

static uint64_t now_ns(void) { return rx_clock_get_monotonic(); }

static void bdf_name(const rx_pci_info_t *i, char *buf, size_t n) {
    snprintf(buf, n, "%02x:%02x.%x", i->bus, i->dev, i->func);
}

static void start_display(void);

// A driver's standard input, output and error: our stdin, and for output
// a pipe to us (FoxLabs AI0, 2026-12-10; it was a debug log handle into
// the kernel log since 2026-11-26): devmgr forwards every line to the
// kernel log (so dmesg and logs -k have them, as before) and keeps the
// last 20 and the status line. Falls back to a debug log handle. Added to
// hs; returns the new count.
static char *driver_env[] = { "RX_STDOUT_LINES=1", "PATH=/bin", 0 };

static int driver_stdio(rx_spawn_handle_t *hs, int n, struct drvout *o) {
    int kind = 0;
    rx_handle_t in = rx_fd_export(0, &kind);
    if (in) hs[n++] = (rx_spawn_handle_t){ RX_FD_INFO(0, kind), in };
    rx_handle_t ours, theirs, theirs2;
    if (o && rx_socket_create(0, &ours, &theirs) == RX_OK) {
        if (rx_handle_duplicate(theirs, RX_RIGHT_SAME_RIGHTS, &theirs2) == RX_OK) {
            if (o->sock) rx_handle_close(o->sock);  // (drained when the last one ended)
            o->sock = ours;
            o->plen = 0;
            hs[n++] = (rx_spawn_handle_t){ RX_FD_INFO(1, RX_FD_PIPE), theirs };
            hs[n++] = (rx_spawn_handle_t){ RX_FD_INFO(2, RX_FD_PIPE), theirs2 };
            return n;
        }
        rx_handle_close(ours);
        rx_handle_close(theirs);
    }
    for (int fd = 1; fd <= 2; fd++) {
        rx_handle_t lg;
        if (rx_debuglog_create(resource, RX_LOG_FLAG_RING, &lg) == RX_OK) {
            hs[n++] = (rx_spawn_handle_t){ RX_FD_INFO(fd, RX_FD_LOG), lg };
        } else {
            rx_handle_t h = rx_fd_export(fd, &kind);
            if (h) hs[n++] = (rx_spawn_handle_t){ RX_FD_INFO(fd, kind), h };
        }
    }
    return n;
}

static void start_driver(struct pci *p) {
    rx_handle_t ours, theirs;
    if (rx_channel_create(0, &ours, &theirs) != RX_OK) return;
    char bdf[16];
    bdf_name(&p->info, bdf, sizeof bdf);
    char *argv[10] = { p->info.driver, bdf, 0 };
    rx_spawn_handle_t hs[8] = { { RX_PA_USER0, theirs } };
    int nh = 1;
    // A display driver (step F8) gets the UEFI framebuffer, if there is
    // one, as /bin/display would: the text console's
    char g[7][12];
    if (p->display) {
        rx_display_info_t info;
        rx_handle_t vmo, claim;
        if (rx_display_claim(resource, &info, &vmo, &claim) == RX_OK) {
            snprintf(g[0], 12, "%u", info.width);
            snprintf(g[1], 12, "%u", info.height);
            snprintf(g[2], 12, "%u", info.stride);
            snprintf(g[3], 12, "%x", info.red);
            snprintf(g[4], 12, "%x", info.green);
            snprintf(g[5], 12, "%x", info.blue);
            snprintf(g[6], 12, "%u", (unsigned)(info.phys & 0xFFF));
            for (int k = 0; k < 7; k++) argv[2 + k] = g[k];
            argv[9] = 0;
            hs[nh++] = (rx_spawn_handle_t){ RX_PA_USER1, vmo };
            hs[nh++] = (rx_spawn_handle_t){ RX_PA_USER2, claim };
        } else if (rx_display_claim_console(resource, &claim) == RX_OK) {
            // No framebuffer from the firmware (virtio-gpu-pci; aarch64):
            // the claim alone, so that the driver can say when graphics
            // have the screen (the input service sends keys there then)
            hs[nh++] = (rx_spawn_handle_t){ RX_PA_USER2, claim };
        }
    }
    nh = driver_stdio(hs, nh, &p->out);
    rx_handle_t proc;
    if (rx_spawn(p->prog, argv, driver_env, RX_SPAWN_CLONE_NS, hs, (uint32_t)nh, &proc) != RX_OK) {
        printf("devmgr: cannot start %s for %s\n", p->prog, bdf);
        event(bdf, p->info.driver, "cannot start %s", p->prog);
        rx_handle_close(ours);
        p->given_up = 1;
        return;
    }
    p->out.started = rx_clock_get_utc();
    p->out.status[0] = 0;
    event(bdf, p->info.driver, "started %s", p->prog);
    p->chan = ours;
    p->proc = proc;
    p->started = now_ns();
    rx_info_handle_basic_t hb;
    if (rx_object_get_info(proc, RX_INFO_HANDLE_BASIC, &hb, sizeof hb, 0, 0) == RX_OK) p->info.driver_koid = hb.koid;
}

// Put the device back to rest after its driver is gone: no MSI, no DMA
static void quiesce(struct pci *p) {
    rx_pci_info_t *i = &p->info;
    if (i->msi) cfg_write(i, i->msi + 2, 2, R16(i, i->msi + 2) & ~1u);
    if (i->msix) cfg_write(i, i->msix + 2, 2, R16(i, i->msix + 2) & ~0x8000u);
    cfg_write(i, 4, 2, R16(i, 4) & ~4u);
}

// The power management capability (for a D3hot reset), 0 if none
static uint8_t find_pm(const rx_pci_info_t *i) {
    if (!(R16(i, 6) & 0x10)) return 0;
    uint8_t ptr = R8(i, 0x34) & ~3u;
    for (int guard = 0; ptr >= 0x40 && guard < 48; guard++) {
        if (R8(i, ptr) == 0x01) return ptr;
        ptr = R8(i, ptr + 1) & ~3u;
    }
    return 0;
}

// A function-level reset between drivers (FoxLabs AI0 and AI7,
// 2026-12-23): what one driver left in the device (its registers, a DMA
// ring, a wedged state) is not the next one's start. PCIe's FLR when the
// device offers it (Device Capabilities bit 28), else a D3hot -> D0
// power state change when that resets it (No_Soft_Reset clear); then the
// header is put back as it was (BARs, ROM, interrupt line, decoding; bus
// mastering stays off until a driver starts). Not a display (its screen
// is the firmware's), not a bridge. The way used, or 0 for none
static const char *reset_function(struct pci *p) {
    rx_pci_info_t *i = &p->info;
    if (p->display || i->class_code == 0x03 || (i->header_type & 0x7F) != 0) return 0;
    uint32_t save[16];
    for (int k = 0; k < 16; k++) save[k] = cfg_read(i, (uint16_t)(k * 4), 4);
    uint16_t devctl = 0, devctl2 = 0;
    const char *how = 0;
    if (i->pcie && (cfg_read(i, i->pcie + 4, 4) & (1u << 28))) {
        devctl = R16(i, i->pcie + 8);
        devctl2 = R16(i, i->pcie + 0x28);
        // its transactions finished first (Device Status bit 5), 100 ms at most
        for (int t = 0; t < 10 && (R16(i, i->pcie + 0xA) & 0x20); t++) usleep(10000);
        cfg_write(i, i->pcie + 8, 2, devctl | 0x8000u);
        usleep(100000);     // the specification's 100 ms
        how = "FLR";
    } else if (p->pm && !(R16(i, p->pm + 4) & 8)) {
        uint16_t cs = R16(i, p->pm + 4);
        cfg_write(i, p->pm + 4, 2, (cs & ~3u) | 3);
        usleep(10000);
        cfg_write(i, p->pm + 4, 2, cs & ~3u);
        usleep(10000);
        how = "D3hot";
    } else {
        return 0;
    }
    // ready again: its vendor ID reads back (1 s at most)
    for (int t = 0; t < 100 && (cfg_read(i, 0, 4) & 0xFFFF) != i->vendor; t++) usleep(10000);
    for (int k = 4; k <= 9; k++) cfg_write(i, (uint16_t)(k * 4), 4, save[k]);
    cfg_write(i, 0x30, 4, save[12]);
    cfg_write(i, 0x0C, 1, save[3] & 0xFF);
    cfg_write(i, 0x3C, 1, save[15] & 0xFF);
    if (devctl) {
        cfg_write(i, i->pcie + 8, 2, devctl & ~0x8000u);
        cfg_write(i, i->pcie + 0x28, 2, devctl2);
    }
    cfg_write(i, 4, 2, save[1] & 0xFFFFu & ~4u);
    p->resets++;
    return how;
}

static void driver_ended(struct pci *p) {
    char bdf[16];
    bdf_name(&p->info, bdf, sizeof bdf);
    out_read(&p->out, bdf, p->info.driver);    // its last words
    int64_t code = rx_wait_process(p->proc);
    rx_handle_close(p->proc);
    p->proc = 0;
    p->info.driver_koid = 0;
    if (p->chan) rx_handle_close(p->chan);
    p->chan = 0;
    quiesce(p);
    const char *how = reset_function(p);
    if (how) event(bdf, p->info.driver, "reset (%s) after its driver ended", how);
    else if (!p->display && p->info.class_code != 0x03 && p->out.endings == 0)    // (said once)
        event(bdf, p->info.driver, "not reset: the device offers neither FLR nor a D3hot reset");
    p->out.last_code = code;
    p->out.endings++;
    if (p->pending == 1) {
        p->pending = 0;
        event(bdf, p->info.driver, "unbound (stopped by hand)");
        return;
    }
    if (p->pending == 2) {
        p->pending = 0;
        if (p->prog[0]) start_driver(p);
        return;
    }
    if (now_ns() - p->started < 5000000000ull) p->quick_fails++;
    else p->quick_fails = 0;
    if (p->quick_fails >= 5 && p->package && !p->by_hand) {
        // A driver package's: the next line's driver instead (FoxLabs AI9)
        const struct conf_line *f = conf_fallback(&p->info, p->source, p->prog);
        if (f && p->failed[0] && !strcmp(f->prog, p->failed)) f = 0;   // (no going round)
        if (f) {
            printf("devmgr: %s for %s keeps failing (code %lld); %s instead\n", p->info.driver, bdf, (long long)code, f->prog);
            event(bdf, p->info.driver, "gave up: ended 5 times in a row (code %lld); falling back to %s (%s)", (long long)code, f->prog, f->src);
            snprintf(p->failed, sizeof p->failed, "%s", p->prog);
            if (stat(p->failed, &p->failed_st) < 0) memset(&p->failed_st, 0, sizeof p->failed_st);
            use_line(p, f);
            p->quick_fails = 0;
            p->info.restarts = 0;
            start_driver(p);
            return;
        }
    }
    if (p->quick_fails >= 5) {
        printf("devmgr: %s for %s keeps failing (code %lld); not restarting it\n", p->info.driver, bdf, (long long)code);
        event(bdf, p->info.driver, "gave up: ended 5 times in a row (code %lld)", (long long)code);
        p->given_up = 1;
        if (p->display) start_display(); // back to the UEFI framebuffer
        return;
    }
    printf("devmgr: %s for %s ended (code %lld); restarting it\n", p->info.driver, bdf, (long long)code);
    event(bdf, p->info.driver, "ended (code %lld); restarting", (long long)code);
    p->info.restarts++;
    start_driver(p);
}

// ---- USB devices ----

#define MAX_USB 8

struct usbdev {
    rx_usb_info_t info;
    char prog[RX_DRV_PATH_MAX];
    rx_handle_t proc;
    uint64_t started;
    int quick_fails, given_up, present;
    int unbound, by_hand, pending;  // devctl unbind, bind (pending: as struct pci's)
    uint32_t restarts;
    struct drvout out;
};

static void usb_where(const struct usbdev *u, char *buf, size_t n) { snprintf(buf, n, "usb:%u", u->info.id); }
static const char *base_name(const char *path) {
    const char *b = strrchr(path, '/');
    return b ? b + 1 : path;
}
static struct usbdev usbs[MAX_USB];
static int nusbs;

static void start_usb_driver(struct usbdev *u) {
    rx_handle_t h;
    if (rx_usb_open(resource, u->info.id, &h) != RX_OK) return;  // gone already
    char where[24], ifc[8];
    usb_where(u, where, sizeof where);
    snprintf(ifc, sizeof ifc, "%u", u->info.interface);
    const char *base = strrchr(u->prog, '/');
    char *argv[] = { (char *)(base ? base + 1 : u->prog), where, ifc, 0 };
    rx_spawn_handle_t hs[6] = { { RX_PA_USER0, h } };
    int nh = driver_stdio(hs, 1, &u->out);
    if (rx_spawn(u->prog, argv, driver_env, RX_SPAWN_CLONE_NS, hs, (uint32_t)nh, &u->proc) != RX_OK) {
        printf("devmgr: cannot start %s for USB device %04x:%04x\n", u->prog, u->info.vid, u->info.pid);
        event(where, base_name(u->prog), "cannot start %s", u->prog);
        u->given_up = 1;
        u->proc = 0;
        return;
    }
    u->started = now_ns();
    u->out.started = rx_clock_get_utc();
    u->out.status[0] = 0;
    event(where, base_name(u->prog), "started %s for %04x:%04x", u->prog, u->info.vid, u->info.pid);
}

// The program the drivers files name for a USB device (0: none)
static const char *usb_rule_prog(const rx_usb_info_t *i) {
    const uint8_t have[3] = { i->class_code, i->subclass, i->protocol };
    for (int r = 0; r < nusb_rules; r++) {
        struct usb_rule *u = &usb_rules[r];
        int ok = 1;
        for (int j = 0; j < u->n; j++) ok &= u->v[j] == have[j];
        if (ok) return u->prog;
    }
    return 0;
}

// New devices get their driver; the driver of a vanished one is stopped
// (it would notice only at its next transfer)
static void usb_scan(void) {
    if (!nusb_rules) return;
    rx_usb_info_t list[MAX_USB];
    int64_t n = rx_usb_list(resource, list, MAX_USB);
    if (n < 0) return;
    if (n > MAX_USB) n = MAX_USB;
    for (int k = 0; k < nusbs; k++) usbs[k].present = 0;
    for (int64_t i = 0; i < n; i++) {
        int found = -1;
        for (int k = 0; k < nusbs; k++) if (usbs[k].info.id == list[i].id) found = k;
        if (found >= 0) {
            usbs[found].present = 1;
            continue;
        }
        if (nusbs >= MAX_USB) continue;
        const char *prog = usb_rule_prog(&list[i]);
        struct usbdev *u = &usbs[nusbs++];
        memset(u, 0, sizeof *u);
        u->info = list[i];
        u->present = 1;
        if (prog) {
            snprintf(u->prog, sizeof u->prog, "%s", prog);
            start_usb_driver(u);
        }
    }
    for (int k = 0; k < nusbs; k++) {
        if (!usbs[k].present && usbs[k].proc) rx_task_kill(usbs[k].proc);
    }
    // Forget devices that are gone and have no driver running
    for (int k = nusbs - 1; k >= 0; k--) {
        if (!usbs[k].present && !usbs[k].proc) {
            if (usbs[k].out.sock) rx_handle_close(usbs[k].out.sock);
            usbs[k] = usbs[--nusbs];
        }
    }
}

static void usb_driver_ended(struct usbdev *u) {
    char where[24];
    usb_where(u, where, sizeof where);
    out_read(&u->out, where, base_name(u->prog));
    int64_t code = rx_wait_process(u->proc);
    rx_handle_close(u->proc);
    u->proc = 0;
    u->out.last_code = code;
    u->out.endings++;
    // Still plugged in? (an unplugged device's driver exits normally)
    rx_usb_info_t list[MAX_USB];
    int64_t n = rx_usb_list(resource, list, MAX_USB);
    int present = 0;
    for (int64_t i = 0; i < n && i < MAX_USB; i++) present |= list[i].id == u->info.id;
    if (!present) {
        event(where, base_name(u->prog), "ended (code %lld): the device was unplugged", (long long)code);
        if (u->out.sock) rx_handle_close(u->out.sock);
        *u = usbs[--nusbs];
        return;
    }
    if (u->pending == 1) {
        u->pending = 0;
        event(where, base_name(u->prog), "unbound (stopped by hand)");
        return;
    }
    if (u->pending == 2) {
        u->pending = 0;
        if (u->prog[0]) start_usb_driver(u);
        return;
    }
    if (now_ns() - u->started < 5000000000ull) u->quick_fails++;
    else u->quick_fails = 0;
    if (u->quick_fails >= 5) {
        printf("devmgr: %s for USB device %04x:%04x keeps failing (code %lld); not restarting it\n", u->prog,
               u->info.vid, u->info.pid, (long long)code);
        event(where, base_name(u->prog), "gave up: ended 5 times in a row (code %lld)", (long long)code);
        u->given_up = 1;
        return;
    }
    event(where, base_name(u->prog), "ended (code %lld); restarting", (long long)code);
    u->restarts++;
    start_usb_driver(u);
}

// ---- the device channel ----

static char req[65536], rep[65536];

static int protected_reg(const rx_pci_info_t *i, uint16_t off, int width) {
    uint16_t end = (uint16_t)(off + width);
    if (off < 0x28 && end > 0x10) return 1;          // BARs
    if (off < 0x34 && end > 0x30) return 1;          // expansion ROM
    if (i->msi && off < i->msi + 24 && end > i->msi) return 1;
    if (i->msix && off < i->msix + 12 && end > i->msix) return 1;
    return 0;
}

static rx_handle_t get_bar(struct pci *p, uint32_t index, rx_pci_bar_t *out, int *err) {
    rx_pci_info_t *i = &p->info;
    *err = 0;
    if (index >= 6 || i->bars[index].type == RX_PCI_BAR_NONE) { *err = -ENOENT; return 0; }
    rx_pci_bar_t *b = &i->bars[index];
    *out = *b;
    rx_handle_t h = 0;
    if (b->type == RX_PCI_BAR_MEM) {
        if (!b->size) { *err = -ENOTSUP; return 0; }
        uint64_t base = b->address & ~0xFFFull;
        uint64_t len = (b->address + b->size - base + 0xFFF) & ~0xFFFull;
        rx_status_t s = rx_vmo_create_physical(resource, base, len, &h);
        if (s != RX_OK) { *err = -rx_status_to_errno(s); return 0; }
        cfg_write(i, 4, 2, R16(i, 4) | 2);
    } else {
        if (!b->size) { *err = -ENOTSUP; return 0; }
        rx_status_t s = rx_resource_create_range(resource, RX_RSRC_KIND_IOPORT, b->address, b->size, &h);
        if (s != RX_OK) { *err = -rx_status_to_errno(s); return 0; }
        cfg_write(i, 4, 2, R16(i, 4) | 1);
    }
    return h;
}

static int setup_msi(rx_pci_info_t *i, const rx_info_msi_t *m) {
    uint16_t c = R16(i, i->msi + 2);
    int is64 = c & 0x80, maskable = c & 0x100;
    cfg_write(i, i->msi + 4, 4, (uint32_t)m->address);
    if (is64) {
        cfg_write(i, i->msi + 8, 4, (uint32_t)(m->address >> 32));
        cfg_write(i, i->msi + 12, 2, m->data);
    } else {
        cfg_write(i, i->msi + 8, 2, m->data);
    }
    if (maskable) cfg_write(i, i->msi + (is64 ? 16 : 12), 4, 0);
    c = (uint16_t)((c & ~0x70u) | 1); // one vector, enabled
    cfg_write(i, i->msi + 2, 2, c);
    return 0;
}

static int setup_msix(struct pci *p, uint32_t index, const rx_info_msi_t *m) {
    rx_pci_info_t *i = &p->info;
    if (index >= i->msix_count) return -EINVAL;
    uint32_t t = R32(i, i->msix + 4);
    uint32_t bir = t & 7, toff = t & ~7u;
    if (bir >= 6 || i->bars[bir].type != RX_PCI_BAR_MEM || !i->bars[bir].size) return -EIO;
    uint64_t entry = i->bars[bir].address + toff + 16ull * index;
    uint64_t page = entry & ~0xFFFull;
    rx_handle_t vmo;
    if (rx_vmo_create_physical(resource, page, 4096, &vmo) != RX_OK) return -EIO;
    uint64_t addr = 0;
    rx_status_t s = rx_vmar_map(rx_vmar_root, RX_VM_PERM_READ | RX_VM_PERM_WRITE, 0, vmo, 0, 4096, &addr);
    rx_handle_close(vmo);
    if (s != RX_OK) return -EIO;
    cfg_write(i, 4, 2, R16(i, 4) | 2);
    uint16_t c = R16(i, i->msix + 2);
    cfg_write(i, i->msix + 2, 2, c | 0x8000 | 0x4000); // enable, all masked
    volatile uint32_t *e = (volatile uint32_t *)(addr + (entry & 0xFFF));
    e[0] = (uint32_t)m->address;
    e[1] = (uint32_t)(m->address >> 32);
    e[2] = m->data;
    e[3] = e[3] & ~1u; // unmask this entry
    cfg_write(i, i->msix + 2, 2, (R16(i, i->msix + 2) | 0x8000) & ~0x4000u);
    rx_vmar_unmap(rx_vmar_root, addr, 4096);
    return 0;
}

// The device's wired interrupt (INTx, its pin): where the kernel has no
// MSI (riscv64 with the PLIC alone). Level-triggered: the kernel turns
// the device's pin off (Interrupt Disable) when it asserts it, until the
// driver acks
static rx_handle_t get_intx(struct pci *p, uint32_t index, uint32_t *used, int *err) {
    rx_pci_info_t *i = &p->info;
    if (index != 0 || i->irq_pin < 1 || i->irq_pin > 4) { *err = -ENOTSUP; return 0; }
    uint32_t rid = (uint32_t)i->bus << 8 | (uint32_t)i->dev << 3 | i->func;
    rx_handle_t irq;
    rx_status_t s = rx_interrupt_create(resource, rid | (uint32_t)i->irq_pin << 16, RX_INTERRUPT_PCI_INTX, &irq);
    if (s != RX_OK) { *err = -rx_status_to_errno(s); return 0; }
    // MSI and MSI-X off, INTx on (command bit 10 clear)
    if (i->msi) cfg_write(i, i->msi + 2, 2, R16(i, i->msi + 2) & ~1u);
    if (i->msix) cfg_write(i, i->msix + 2, 2, R16(i, i->msix + 2) & ~0x8000u);
    cfg_write(i, 4, 2, R16(i, 4) & ~0x400u);
    *err = 0;
    *used = RX_DEV_IRQ_INTX;
    return irq;
}

static rx_handle_t get_interrupt(struct pci *p, uint32_t mode, uint32_t index, uint32_t *used, int *err) {
    rx_pci_info_t *i = &p->info;
    *err = 0;
    // (RX_DEV_IRQ_OR_INTX: the driver takes the wired interrupt when the
    // message one is not to be had)
    int or_intx = (mode & RX_DEV_IRQ_OR_INTX) != 0;
    mode &= ~RX_DEV_IRQ_OR_INTX;
    if (mode == RX_DEV_IRQ_INTX) return get_intx(p, index, used, err);
    if (mode == RX_DEV_IRQ_ANY) mode = i->msix ? RX_DEV_IRQ_MSIX : RX_DEV_IRQ_MSI;
    if ((mode == RX_DEV_IRQ_MSI && (!i->msi || index != 0)) || (mode == RX_DEV_IRQ_MSIX && !i->msix) ||
        (mode != RX_DEV_IRQ_MSI && mode != RX_DEV_IRQ_MSIX)) {
        if (or_intx) return get_intx(p, index, used, err);
        *err = -ENOTSUP;
        return 0;
    }
    rx_handle_t irq;
    uint32_t rid = (uint32_t)i->bus << 8 | (uint32_t)i->dev << 3 | i->func;
    rx_status_t s = rx_interrupt_create(resource, rid, RX_INTERRUPT_MSI, &irq);
    if (s == RX_ERR_NOT_SUPPORTED && or_intx) return get_intx(p, index, used, err);
    if (s != RX_OK) { *err = -rx_status_to_errno(s); return 0; }
    rx_info_msi_t m;
    if (rx_object_get_info(irq, RX_INFO_INTERRUPT_MSI, &m, sizeof m, 0, 0) != RX_OK) {
        rx_handle_close(irq);
        *err = -EIO;
        return 0;
    }
    int r = mode == RX_DEV_IRQ_MSI ? setup_msi(i, &m) : setup_msix(p, index, &m);
    if (r < 0) {
        rx_handle_close(irq);
        *err = r;
        return 0;
    }
    // Messages need bus mastering; INTx off
    cfg_write(i, 4, 2, R16(i, 4) | 4 | 0x400);
    *used = mode;
    return irq;
}

static void reply(rx_handle_t ch, uint32_t txid, int status, const void *data, size_t len, rx_handle_t h) {
    rx_dev_reply_t r = { txid, status };
    memcpy(rep, &r, sizeof r);
    if (status < 0) len = 0;
    if (len) memcpy(rep + sizeof r, data, len);
    if (rx_channel_write(ch, 0, rep, (uint32_t)(sizeof r + len), h ? &h : 0, h ? 1 : 0) != RX_OK && h)
        rx_handle_close(h);
}

static void device_request(struct pci *p) {
    rx_handle_t h = 0;
    uint32_t nb = 0, nh = 0;
    rx_status_t s = rx_channel_read(p->chan, 0, req, &h, sizeof req, 1, &nb, &nh);
    if (s != RX_OK) return; // PEER_CLOSED: the process-ended path cleans up
    if (nh) rx_handle_close(h);
    if (nb < sizeof(rx_dev_hdr_t)) return;
    rx_dev_hdr_t hdr;
    memcpy(&hdr, req, sizeof hdr);
    const char *body = req + sizeof hdr;
    size_t blen = nb - sizeof hdr;
    rx_pci_info_t *i = &p->info;
    switch (hdr.op) {
    case RX_DEV_OP_GET_INFO:
        i->command = R16(i, 4);
        i->status = R16(i, 6);
        reply(p->chan, hdr.txid, 0, i, sizeof *i, 0);
        break;
    case RX_DEV_OP_CONFIG_READ:
    case RX_DEV_OP_CONFIG_WRITE: {
        uint16_t f[2];
        uint32_t v = 0;
        if (blen < 4 + (hdr.op == RX_DEV_OP_CONFIG_WRITE ? 4u : 0u)) { reply(p->chan, hdr.txid, -EINVAL, 0, 0, 0); break; }
        memcpy(f, body, 4);
        int w = f[1];
        if ((w != 1 && w != 2 && w != 4) || f[0] % w || f[0] + w > (use_ecam ? 4096 : 256)) {
            reply(p->chan, hdr.txid, -EINVAL, 0, 0, 0);
            break;
        }
        if (hdr.op == RX_DEV_OP_CONFIG_READ) {
            v = cfg_read(i, f[0], w);
            reply(p->chan, hdr.txid, 0, &v, 4, 0);
        } else if (protected_reg(i, f[0], w)) {
            reply(p->chan, hdr.txid, -EPERM, 0, 0, 0);
        } else {
            memcpy(&v, body + 4, 4);
            cfg_write(i, f[0], w, v);
            reply(p->chan, hdr.txid, 0, 0, 0, 0);
        }
        break;
    }
    case RX_DEV_OP_GET_BAR: {
        uint32_t idx = 0;
        if (blen >= 4) memcpy(&idx, body, 4);
        rx_pci_bar_t b;
        int err;
        rx_handle_t bh = get_bar(p, idx, &b, &err);
        reply(p->chan, hdr.txid, err, &b, sizeof b, bh);
        break;
    }
    case RX_DEV_OP_GET_INTERRUPT: {
        uint32_t a[2] = { 0, 0 }, used = 0;
        if (blen >= 8) memcpy(a, body, 8);
        int err;
        rx_handle_t ih = get_interrupt(p, a[0], a[1], &used, &err);
        reply(p->chan, hdr.txid, err, &used, 4, ih);
        break;
    }
    case RX_DEV_OP_GET_BTI: {
        rx_handle_t bti;
        uint64_t id = (uint64_t)i->bus << 8 | (uint64_t)i->dev << 3 | i->func;
        rx_status_t st = RX_ERR_NOT_SUPPORTED;
        // A driver bound by hand (a FoxLabs candidate, devctl bind), or any
        // with iommu=on, gets its device confined by the IOMMU when one is
        // on (AI7b): its DMA reaches only the pages it pins; told in its
        // lines either way
        if (p->by_hand || confine_all) {
            char w[16], line[160];
            bdf_name(i, w, sizeof w);
            st = rx_bti_create(resource, RX_BTI_CONFINED, id, &bti);
            snprintf(line, sizeof line, "devmgr: %s", st == RX_OK ? "DMA confined by the IOMMU: only the memory the driver pins"
                                                                    : "DMA not confined (no IOMMU in use): the driver can reach all memory");
            out_line(&p->out, w, p->info.driver, line);
        }
        if (st != RX_OK) st = rx_bti_create(resource, 0, id, &bti);
        reply(p->chan, hdr.txid, st == RX_OK ? 0 : -rx_status_to_errno(st), 0, 0, st == RX_OK ? bti : 0);
        break;
    }
    case RX_DEV_OP_BUS_MASTER: {
        uint32_t en = 0;
        if (blen >= 4) memcpy(&en, body, 4);
        uint16_t c = R16(i, 4);
        cfg_write(i, 4, 2, en ? (c | 4) : (c & ~4u));
        reply(p->chan, hdr.txid, 0, 0, 0, 0);
        break;
    }
    default:
        reply(p->chan, hdr.txid, -ENOSYS, 0, 0, 0);
    }
}

// ---- block devices ----

struct block {
    rx_block_info_t info;
    rx_handle_t server; // connection requests go here
};

static struct block blocks[MAX_BLOCK];
static int nblocks;

static int publish_block(const rx_block_info_t *in, rx_handle_t server, rx_block_info_t *out) {
    if (nblocks >= MAX_BLOCK) return -ENOSPC;
    struct block *b = &blocks[nblocks];
    b->info = *in;
    // The name asked for: '#' becomes the first free number (ram# -> ram0),
    // '@' the first free letter (vd@ -> vda); without either it is taken
    // as it is (partitions: vda1, nvme0n1p2) and must be free
    char want[32];
    snprintf(want, sizeof want, "%.24s", in->name[0] ? in->name : "blk#");
    char *mark = strpbrk(want, "#@");
    int taken = 1;
    for (int n = 0; taken && n < (mark ? (*mark == '@' ? 26 : 1000) : 1); n++) {
        if (mark) {
            char num[8];
            if (*mark == '@') snprintf(num, sizeof num, "%c", 'a' + n);
            else snprintf(num, sizeof num, "%d", n);
            snprintf(b->info.name, sizeof b->info.name, "%.*s%s%s", (int)(mark - want), want, num, mark + 1);
        } else {
            snprintf(b->info.name, sizeof b->info.name, "%s", want);
        }
        taken = 0;
        for (int k = 0; k < nblocks; k++) taken |= !strcmp(blocks[k].info.name, b->info.name);
    }
    if (taken) return -EEXIST;
    b->server = server;
    nblocks++;
    *out = b->info;
    return 0;
}

static void drop_block(int k) {
    rx_handle_close(blocks[k].server);
    blocks[k] = blocks[--nblocks];
}

// ---- state, binding (FoxLabs AI0) ----

// The display service's process (DESKTOP.md step F2; below)
static struct {
    rx_handle_t proc;
    uint64_t started;
    int quick_fails, given_up, none;
    uint32_t restarts;
    struct drvout out;
} disp;
static int display_driver(void);

static void state_common(rx_drv_state_t *d, const struct drvout *o) {
    d->started = o->started;
    d->last_code = o->last_code;
    d->endings = o->endings;
    snprintf(d->status, sizeof d->status, "%s", o->status);
}

static void state_pci(struct pci *p, rx_drv_state_t *d) {
    memset(d, 0, sizeof *d);
    bdf_name(&p->info, d->where, sizeof d->where);
    snprintf(d->driver, sizeof d->driver, "%s", p->info.driver);
    snprintf(d->program, sizeof d->program, "%s", p->prog);
    snprintf(d->source, sizeof d->source, "%s", p->by_hand ? "bound by hand" : p->source);
    d->koid = p->info.driver_koid;
    state_common(d, &p->out);
    d->state = p->proc ? RX_DRV_RUNNING : p->unbound ? RX_DRV_UNBOUND : p->given_up ? RX_DRV_GAVE_UP
             : p->prog[0] ? RX_DRV_STOPPED : RX_DRV_NONE;
    d->flags = (p->by_hand ? RX_DRV_FLAG_BY_HAND : 0) | (p->override ? RX_DRV_FLAG_OVERRIDE : 0) |
               (p->display ? RX_DRV_FLAG_DISPLAY : 0) | (p->package ? RX_DRV_FLAG_PACKAGE : 0) |
               (p->failed[0] ? RX_DRV_FLAG_FALLBACK : 0) |
               ((p->info.flags & RX_PCI_FLAG_KERNEL) ? RX_DRV_FLAG_KERNEL : 0);
    d->restarts = p->info.restarts;
    d->vendor = p->info.vendor;
    d->device = p->info.device;
    d->class_code = p->info.class_code;
    d->subclass = p->info.subclass;
    d->prog_if = p->info.prog_if;
    d->bus = 0;
}

static void state_usb(struct usbdev *u, rx_drv_state_t *d) {
    memset(d, 0, sizeof *d);
    usb_where(u, d->where, sizeof d->where);
    snprintf(d->driver, sizeof d->driver, "%s", base_name(u->prog));
    snprintf(d->program, sizeof d->program, "%s", u->prog);
    snprintf(d->source, sizeof d->source, "%s", u->by_hand ? "bound by hand" : "drivers files (usb=)");
    state_common(d, &u->out);
    d->state = u->proc ? RX_DRV_RUNNING : u->unbound ? RX_DRV_UNBOUND : u->given_up ? RX_DRV_GAVE_UP
             : u->prog[0] ? RX_DRV_STOPPED : RX_DRV_NONE;
    d->flags = u->by_hand ? RX_DRV_FLAG_BY_HAND : 0;
    d->restarts = u->restarts;
    d->vendor = u->info.vid;
    d->device = u->info.pid;
    d->class_code = u->info.class_code;
    d->subclass = u->info.subclass;
    d->prog_if = u->info.protocol;
    d->bus = 1;
}

static void state_display(rx_drv_state_t *d) {
    memset(d, 0, sizeof *d);
    snprintf(d->where, sizeof d->where, "display");
    snprintf(d->driver, sizeof d->driver, "display");
    snprintf(d->program, sizeof d->program, "/bin/display");
    snprintf(d->source, sizeof d->source, "the firmware's framebuffer (GOP)");
    state_common(d, &disp.out);
    d->state = disp.proc ? RX_DRV_RUNNING : disp.given_up ? RX_DRV_GAVE_UP
             : display_driver() ? RX_DRV_NONE : RX_DRV_STOPPED;
    d->flags = RX_DRV_FLAG_DISPLAY;
    d->restarts = disp.restarts;
    d->bus = 2;
}

static struct pci *find_pci(const char *where) {
    for (int k = 0; k < ndevs; k++) {
        char bdf[16];
        bdf_name(&devs[k].info, bdf, sizeof bdf);
        if (!strcmp(bdf, where)) return &devs[k];
    }
    return 0;
}

// devctl dump (FoxLabs AI2b, R1): registers read from the device's memory
// BARs, a page mapped read-only at a time (the driver keeps its own
// mapping), and its configuration space. The caller asks only for
// registers whose reading changes nothing (/usr/share/hwdb/regs)
static size_t dump_regs(struct pci *p, const rx_dm_reg_t *regs, uint32_t n, char *out, size_t cap) {
    rx_pci_info_t *i = &p->info;
    uint32_t cfg_len = use_ecam ? 4096 : 256;
    size_t need = 8 + (size_t)n * sizeof(rx_dm_regval_t) + cfg_len;
    if (need > cap) return 0;
    memcpy(out, &cfg_len, 4);
    memcpy(out + 4, &n, 4);
    rx_dm_regval_t *vals = (rx_dm_regval_t *)(out + 8);
    int decoding = R16(i, 4) & 2;
    uint64_t mapped_page = ~0ull, addr = 0;
    for (uint32_t k = 0; k < n; k++) {
        const rx_dm_reg_t *r = &regs[k];
        rx_dm_regval_t v = { 0, 0, 0 };
        unsigned w = r->width / 8;
        const rx_pci_bar_t *b = r->bar < 6 ? &i->bars[r->bar] : 0;
        if (!b || b->type == RX_PCI_BAR_NONE || !b->size) v.status = -ENOENT;
        else if (b->type != RX_PCI_BAR_MEM) v.status = -ENOTSUP;
        else if ((w != 1 && w != 2 && w != 4) || r->offset % w) v.status = -EINVAL;
        else if ((uint64_t)r->offset + w > b->size) v.status = -ERANGE;
        else if (!decoding) v.status = -ENODEV;
        else {
            uint64_t pa = b->address + r->offset, page = pa & ~0xFFFull;
            if (page != mapped_page) {
                if (addr) rx_vmar_unmap(rx_vmar_root, addr, 4096);
                addr = 0;
                mapped_page = ~0ull;
                rx_handle_t vmo;
                if (rx_vmo_create_physical(resource, page, 4096, &vmo) == RX_OK) {
                    if (rx_vmar_map(rx_vmar_root, RX_VM_PERM_READ, 0, vmo, 0, 4096, &addr) != RX_OK) addr = 0;
                    rx_handle_close(vmo);
                }
                if (addr) mapped_page = page;
            }
            if (!addr) v.status = -EIO;
            else {
                volatile uint8_t *q = (volatile uint8_t *)(addr + (pa & 0xFFF));
                v.value = w == 1 ? *q : w == 2 ? *(volatile uint16_t *)q : *(volatile uint32_t *)q;
            }
        }
        vals[k] = v;
    }
    if (addr) rx_vmar_unmap(rx_vmar_root, addr, 4096);
    uint8_t *cfg = (uint8_t *)(vals + n);
    for (uint32_t off = 0; off < cfg_len; off += 4) {
        uint32_t x = R32(i, (uint16_t)off);
        memcpy(cfg + off, &x, 4);
    }
    return need;
}

static struct drvout *find_out(const char *where) {
    if (!strcmp(where, "display")) return &disp.out;
    struct pci *p = find_pci(where);
    if (p) return &p->out;
    for (int k = 0; k < nusbs; k++) {
        char w[24];
        usb_where(&usbs[k], w, sizeof w);
        if (!strcmp(w, where)) return &usbs[k].out;
    }
    return 0;
}

// devctl unbind, bind, restore of a USB device with a driver program
// (not the kernel's HID and hubs: those are not in usbs[])
static int usb_bind_op(uint32_t op, const char *where, const char *prog) {
    struct usbdev *u = 0;
    for (int k = 0; k < nusbs && !u; k++) {
        char w[24];
        usb_where(&usbs[k], w, sizeof w);
        if (!strcmp(w, where)) u = &usbs[k];
    }
    if (!u) return -ENOENT;
    if (u->pending) return -EAGAIN;
    if (op == RX_DM_OP_BIND) {
        if (prog[0] != '/' || !prog_ok(prog)) return -EACCES;
        snprintf(u->prog, sizeof u->prog, "%s", prog);
        u->by_hand = 1;
        event(where, base_name(prog), "bound by hand to %s", prog);
    } else if (op == RX_DM_OP_RESTORE) {
        conf_read();
        const char *c = usb_rule_prog(&u->info);
        snprintf(u->prog, sizeof u->prog, "%s", c ? c : "");
        u->by_hand = 0;
        event(where, base_name(u->prog), "restored: %s", u->prog[0] ? u->prog : "no driver configured");
    } else {
        u->unbound = 1;
        if (!u->proc) {
            event(where, base_name(u->prog), "unbound (stopped by hand)");
            return 0;
        }
        u->pending = 1;
        rx_task_kill(u->proc);
        return 0;
    }
    u->unbound = 0;
    u->given_up = 0;
    u->quick_fails = 0;
    u->restarts = 0;
    if (u->proc) {
        u->pending = 2;     // usb_driver_ended starts the new one
        rx_task_kill(u->proc);
    } else if (u->prog[0]) {
        start_usb_driver(u);
    }
    return 0;
}

// devctl unbind, bind, restore (root's; checked by the caller)
static int bind_op(uint32_t op, const char *where, const char *prog) {
    if (!strncmp(where, "usb:", 4)) return usb_bind_op(op, where, prog);
    struct pci *p = find_pci(where);
    if (!p) return strcmp(where, "display") ? -ENOENT : -ENOTSUP;
    if ((p->info.flags & RX_PCI_FLAG_KERNEL) || p->display) return -EBUSY;
    if (p->pending) return -EAGAIN;  // a change is under way
    if (op == RX_DM_OP_BIND) {
        if (prog[0] != '/' || !prog_ok(prog)) return -EACCES;
        snprintf(p->prog, sizeof p->prog, "%s", prog);
        snprintf(p->info.driver, sizeof p->info.driver, "%s", base_name(prog));
        p->by_hand = 1;
        event(where, p->info.driver, "bound by hand to %s", prog);
    } else if (op == RX_DM_OP_RESTORE) {
        p->failed[0] = 0;   // (the package's driver tried again)
        conf_read();
        apply_conf(p);
        p->by_hand = 0;
        event(where, p->info.driver, "restored: %s", p->prog[0] ? p->prog : "no driver configured");
    } else {
        p->unbound = 1;
        if (!p->proc) {
            quiesce(p);
            event(where, p->info.driver, "unbound (stopped by hand)");
            return 0;
        }
        p->pending = 1;
        quiesce(p);         // no DMA from the device while its driver's memory goes
        rx_task_kill(p->proc);
        return 0;
    }
    p->unbound = 0;
    p->given_up = 0;
    p->quick_fails = 0;
    p->info.restarts = 0;   // a fresh start by hand: counted again from 0
    if (p->proc) {
        p->pending = 2;     // driver_ended starts the new one
        quiesce(p);         // no DMA from the device while its driver's memory goes
        rx_task_kill(p->proc);
    } else if (p->prog[0]) {
        start_driver(p);
    }
    return 0;
}

// The drivers files read again; drivers started for devices without one
static int rescan(void) {
    conf_read();
    int started = 0;
    for (int k = 0; k < ndevs; k++) {
        struct pci *p = &devs[k];
        if (p->failed[0] && p->proc && !p->pending && !p->unbound && !p->by_hand) {
            // On a fallback: the failing driver's file changed (a new
            // version, rpg rollback, removed): the configured one again
            char was[RX_DRV_PATH_MAX];
            snprintf(was, sizeof was, "%s", p->prog);
            apply_conf(p);
            if (!p->failed[0] && strcmp(was, p->prog)) {
                char where[16];
                bdf_name(&p->info, where, sizeof where);
                event(where, p->info.driver, "%s changed: trying it again", p->prog);
                p->quick_fails = 0;
                p->pending = 2;     // driver_ended starts it
                quiesce(p);
                rx_task_kill(p->proc);
                started++;
            }
            continue;
        }
        if (p->proc || p->unbound || p->by_hand || p->pending || (p->info.flags & RX_PCI_FLAG_KERNEL)) continue;
        char before[RX_DRV_PATH_MAX];
        snprintf(before, sizeof before, "%s", p->prog);
        apply_conf(p);
        if (!p->prog[0] || (p->given_up && !strcmp(before, p->prog))) continue;
        p->given_up = 0;
        p->quick_fails = 0;
        start_driver(p);
        if (p->proc) started++;
    }
    char where[] = "rescan";
    event(where, "", "drivers files read again: %d drivers started", started);
    return started;
}

// USB devices coming and going (all of them, driven or not)
static rx_usb_dev_t usb_seen[64];
static int nusb_seen;

static const char *usb_kind_name(uint8_t k) {
    switch (k) {
    case RX_USB_KIND_HUB: return "hub";
    case RX_USB_KIND_KEYBOARD: return "keyboard";
    case RX_USB_KIND_POINTER: return "mouse or tablet";
    case RX_USB_KIND_STORAGE: return "storage";
    case RX_USB_KIND_FAILED: return "its setup failed";
    default: return "no driver";
    }
}

static int same_usb(const rx_usb_dev_t *a, const rx_usb_dev_t *b) {
    return a->controller == b->controller && a->root_port == b->root_port && a->route == b->route &&
           a->vid == b->vid && a->pid == b->pid;
}

// "usb@1-4.2" (controller, root port, hub ports), as lsusb and hwinfo say
static void usb_path_name(const rx_usb_dev_t *d, char *buf, size_t n) {
    size_t o = (size_t)snprintf(buf, n, "usb@%u-%u", d->controller, d->root_port);
    for (int i = 0; i < d->depth && i < 5 && o < n; i++) o += (size_t)snprintf(buf + o, n - o, ".%u", (d->route >> (4 * i)) & 0xF);
}

static void usb_events(int quiet) {
    rx_usb_dev_t now[64];
    int64_t n = rx_usb_devices(resource, now, 64);
    if (n < 0) return;
    if (n > 64) n = 64;
    for (int64_t i = 0; i < n && !quiet; i++) {
        int was = 0;
        for (int k = 0; k < nusb_seen; k++) was |= same_usb(&now[i], &usb_seen[k]);
        if (!was) {
            char w[24];
            usb_path_name(&now[i], w, sizeof w);
            event(w, "", "USB device %04x:%04x appeared (%s)", now[i].vid, now[i].pid, usb_kind_name(now[i].kind));
        }
    }
    for (int k = 0; k < nusb_seen && !quiet; k++) {
        int is = 0;
        for (int64_t i = 0; i < n; i++) is |= same_usb(&now[i], &usb_seen[k]);
        if (!is) {
            char w[24];
            usb_path_name(&usb_seen[k], w, sizeof w);
            event(w, "", "USB device %04x:%04x went away", usb_seen[k].vid, usb_seen[k].pid);
        }
    }
    memcpy(usb_seen, now, sizeof now[0] * (size_t)n);
    nusb_seen = (int)n;
}

// ---- /svc/devmgr clients ----

static rx_handle_t clients[MAX_CLIENTS];
#define DISK_GID 6   // group "disk" (/etc/group)
static int nclients;

static void client_request(int c) {
    rx_handle_t ch = clients[c], h = 0;
    uint32_t nb = 0, nh = 0;
    rx_sender_t who;
    rx_status_t s = rx_channel_read_creds(ch, req, &h, sizeof req, 1, &nb, &nh, &who);
    if (s == RX_ERR_SHOULD_WAIT) return;
    if (s != RX_OK || nb < sizeof(rx_dev_hdr_t)) {
        if (nh) rx_handle_close(h);
        if (s != RX_OK) {
            rx_handle_close(ch);
            clients[c] = clients[--nclients];
        }
        return;
    }
    if (!nh) h = 0;
    rx_dev_hdr_t hdr;
    memcpy(&hdr, req, sizeof hdr);
    const char *body = req + sizeof hdr;
    size_t blen = nb - sizeof hdr;
    static char out[65536];
    switch (hdr.op) {
    case RX_DM_OP_LIST_PCI: {
        uint32_t n = 0;
        size_t off = 4;
        for (int k = 0; k < ndevs && off + sizeof(rx_pci_info_t) <= sizeof out - 64; k++) {
            rx_pci_info_t *i = &devs[k].info;
            i->command = R16(i, 4);
            i->status = R16(i, 6);
            memcpy(out + off, i, sizeof *i);
            off += sizeof *i;
            n++;
        }
        memcpy(out, &n, 4);
        reply(ch, hdr.txid, 0, out, off, 0);
        break;
    }
    case RX_DM_OP_LIST_BLOCK: {
        uint32_t n = (uint32_t)nblocks;
        memcpy(out, &n, 4);
        for (int k = 0; k < nblocks; k++) memcpy(out + 4 + k * sizeof(rx_block_info_t), &blocks[k].info, sizeof(rx_block_info_t));
        reply(ch, hdr.txid, 0, out, 4 + n * sizeof(rx_block_info_t), 0);
        break;
    }
    case RX_DM_OP_CONNECT_BLOCK: {
        // Whole disks and partitions: root's, and group disk's (step 17)
        if (who.euid != 0 && !rx_sender_in_group(&who, DISK_GID)) {
            if (h) rx_handle_close(h);
            reply(ch, hdr.txid, -EACCES, 0, 0, 0);
            break;
        }
        char name[32] = { 0 };
        memcpy(name, body, blen < 31 ? blen : 31);
        int found = -1;
        for (int k = 0; k < nblocks; k++) if (!strcmp(blocks[k].info.name, name)) found = k;
        if (found < 0 || !h) {
            if (h) rx_handle_close(h);
            reply(ch, hdr.txid, h ? -ENOENT : -EINVAL, 0, 0, 0);
            break;
        }
        rx_svc_connect_t m = { RX_SVC_CONNECT, 0 };
        int st = rx_channel_write(blocks[found].server, 0, &m, sizeof m, &h, 1) == RX_OK ? 0 : -ENXIO;
        reply(ch, hdr.txid, st, 0, 0, 0);
        break;
    }
    case RX_DM_OP_PUBLISH_BLOCK: {
        rx_block_info_t in, res;
        if (who.euid != 0) {
            if (h) rx_handle_close(h);
            reply(ch, hdr.txid, -EPERM, 0, 0, 0);
            break;
        }
        if (blen < sizeof in || !h) {
            if (h) rx_handle_close(h);
            reply(ch, hdr.txid, -EINVAL, 0, 0, 0);
            break;
        }
        memcpy(&in, body, sizeof in);
        int st = publish_block(&in, h, &res);
        if (st < 0) rx_handle_close(h);
        reply(ch, hdr.txid, st, &res, sizeof res, 0);
        break;
    }
    case RX_DM_OP_DRIVER_STATE: {
        uint32_t n = 0;
        size_t off = 4;
        rx_drv_state_t d;
        for (int k = 0; k < ndevs && off + sizeof d <= sizeof out; k++) {
            state_pci(&devs[k], &d);
            memcpy(out + off, &d, sizeof d);
            off += sizeof d;
            n++;
        }
        for (int k = 0; k < nusbs && off + sizeof d <= sizeof out; k++) {
            if (!usbs[k].prog[0]) continue;
            state_usb(&usbs[k], &d);
            memcpy(out + off, &d, sizeof d);
            off += sizeof d;
            n++;
        }
        if (!disp.none && off + sizeof d <= sizeof out) {
            state_display(&d);
            memcpy(out + off, &d, sizeof d);
            off += sizeof d;
            n++;
        }
        memcpy(out, &n, 4);
        reply(ch, hdr.txid, 0, out, off, 0);
        break;
    }
    case RX_DM_OP_EVENTS: {
        uint64_t after = 0;
        if (blen >= 8) memcpy(&after, body, 8);
        uint64_t first = ev_seq > MAX_EVENTS ? ev_seq - MAX_EVENTS + 1 : 1;
        if (after + 1 > first) first = after + 1;
        uint32_t n = 0;
        for (uint64_t q = first; q <= ev_seq && n < 256; q++, n++)
            memcpy(out + 4 + n * sizeof(rx_hw_event_t), &events[(q - 1) % MAX_EVENTS], sizeof(rx_hw_event_t));
        memcpy(out, &n, 4);
        reply(ch, hdr.txid, 0, out, 4 + n * sizeof(rx_hw_event_t), 0);
        break;
    }
    case RX_DM_OP_DRIVER_LINES: {
        char where[32] = { 0 };
        memcpy(where, body, blen < 31 ? blen : 31);
        struct drvout *o = find_out(where);
        if (!o) {
            reply(ch, hdr.txid, -ENOENT, 0, 0, 0);
            break;
        }
        size_t len = 0;
        out_text(o, out, sizeof out, &len);
        reply(ch, hdr.txid, 0, out, len, 0);
        break;
    }
    case RX_DM_OP_UNBIND:
    case RX_DM_OP_BIND:
    case RX_DM_OP_RESTORE: {
        if (h) rx_handle_close(h);
        if (who.euid != 0) {
            reply(ch, hdr.txid, -EPERM, 0, 0, 0);
            break;
        }
        char where[32] = { 0 }, prog[RX_DRV_PATH_MAX] = { 0 };
        size_t wl = strnlen(body, blen < 31 ? blen : 31);
        memcpy(where, body, wl);
        if (hdr.op == RX_DM_OP_BIND && wl + 1 < blen) {
            size_t pl = blen - wl - 1;
            if (pl > sizeof prog - 1) {   // (a path cut short would be another program)
                reply(ch, hdr.txid, -ENAMETOOLONG, 0, 0, 0);
                break;
            }
            memcpy(prog, body + wl + 1, pl);
        }
        reply(ch, hdr.txid, bind_op(hdr.op, where, prog), 0, 0, 0);
        break;
    }
    case RX_DM_OP_RESCAN: {
        if (h) rx_handle_close(h);
        if (who.euid != 0) {
            reply(ch, hdr.txid, -EPERM, 0, 0, 0);
            break;
        }
        uint32_t started = (uint32_t)rescan();
        reply(ch, hdr.txid, 0, &started, 4, 0);
        break;
    }
    case RX_DM_OP_DUMP: {
        if (h) rx_handle_close(h);
        if (who.euid != 0) {
            reply(ch, hdr.txid, -EPERM, 0, 0, 0);
            break;
        }
        rx_dm_dump_req_t dr;
        if (blen < sizeof dr) {
            reply(ch, hdr.txid, -EINVAL, 0, 0, 0);
            break;
        }
        memcpy(&dr, body, sizeof dr);
        dr.where[sizeof dr.where - 1] = 0;
        if (dr.n > 256 || blen < sizeof dr + dr.n * sizeof(rx_dm_reg_t)) {
            reply(ch, hdr.txid, -EINVAL, 0, 0, 0);
            break;
        }
        struct pci *p = find_pci(dr.where);
        if (!p) {
            reply(ch, hdr.txid, -ENOENT, 0, 0, 0);
            break;
        }
        static rx_dm_reg_t regs[256];
        memcpy(regs, body + sizeof dr, dr.n * sizeof(rx_dm_reg_t));
        size_t len = dump_regs(p, regs, dr.n, out, sizeof out);
        reply(ch, hdr.txid, len ? 0 : -E2BIG, out, len, 0);
        break;
    }
    case RX_DM_OP_LIST_USB: {
        if (h) rx_handle_close(h);
        int64_t n = rx_usb_devices(resource, (rx_usb_dev_t *)(out + 4), (sizeof out - 4) / sizeof(rx_usb_dev_t));
        if (n < 0) n = 0;
        if ((size_t)n > (sizeof out - 4) / sizeof(rx_usb_dev_t)) n = (int64_t)((sizeof out - 4) / sizeof(rx_usb_dev_t));
        uint32_t c = (uint32_t)n;
        memcpy(out, &c, 4);
        reply(ch, hdr.txid, 0, out, 4 + c * sizeof(rx_usb_dev_t), 0);
        break;
    }
    default:
        if (h) rx_handle_close(h);
        reply(ch, hdr.txid, -ENOSYS, 0, 0, 0);
    }
}

// The kernel must refuse device-memory VMOs over RAM, or a driver could
// read anything. Check with a page that is RAM for certain: our own
// pinned buffer. Silent unless something is wrong.
static void ram_check(void) {
    rx_handle_t bti, vmo, pmt, phys;
    uint64_t pa = 0;
    if (rx_bti_create(resource, 0, 0xFFFF, &bti) != RX_OK) return;
    if (rx_vmo_create_contiguous(bti, 4096, 0, &vmo) == RX_OK &&
        rx_bti_pin(bti, RX_BTI_PERM_READ, vmo, 0, 4096, &pa, &pmt) == RX_OK) {
        rx_status_t s = rx_vmo_create_physical(resource, pa, 4096, &phys);
        if (s != RX_ERR_ACCESS_DENIED) {
            printf("devmgr: WARNING: the kernel gave a device-memory VMO over RAM at %#llx (status %lld)\n",
                   (unsigned long long)pa, (long long)s);
            if (s == RX_OK) rx_handle_close(phys);
        }
        rx_pmt_unpin(pmt);
        rx_handle_close(vmo);
    }
    rx_handle_close(bti);
}

// ---- the display service (DESKTOP.md step F2) ----

// devmgr claims the boot framebuffer from the kernel and hands it to
// /bin/display, restarting it when it ends (like a driver)

// A display driver (virtio-gpu) that runs, or has not given up
static int display_driver(void) {
    for (int k = 0; k < ndevs; k++)
        if (devs[k].display && devs[k].prog[0] && !devs[k].given_up) return 1;
    return 0;
}

static void start_display(void) {
    if (display_driver()) return; // it has the screen (step F8)
    rx_display_info_t info;
    rx_handle_t vmo, claim;
    rx_status_t s = rx_display_claim(resource, &info, &vmo, &claim);
    if (s == RX_ERR_NOT_FOUND) {
        disp.none = 1;  // no framebuffer (serial console only)
        return;
    }
    if (s != RX_OK) {
        printf("devmgr: cannot claim the framebuffer (%d)\n", (int)s);
        disp.given_up = 1;
        return;
    }
    char w[12], h[12], st[12], r[12], g[12], b[12], off[12];
    snprintf(w, sizeof w, "%u", info.width);
    snprintf(h, sizeof h, "%u", info.height);
    snprintf(st, sizeof st, "%u", info.stride);
    snprintf(r, sizeof r, "%x", info.red);
    snprintf(g, sizeof g, "%x", info.green);
    snprintf(b, sizeof b, "%x", info.blue);
    snprintf(off, sizeof off, "%u", (unsigned)(info.phys & 0xFFF));
    char *argv[] = { "display", w, h, st, r, g, b, off, 0 };
    rx_spawn_handle_t hs[7] = { { RX_PA_USER0, vmo }, { RX_PA_USER1, claim } };
    int nh = driver_stdio(hs, 2, &disp.out);
    if (rx_spawn("/bin/display", argv, driver_env, RX_SPAWN_CLONE_NS, hs, (uint32_t)nh, &disp.proc) != RX_OK) {
        printf("devmgr: cannot start /bin/display\n");
        event("display", "display", "cannot start /bin/display");
        disp.proc = 0;
        disp.given_up = 1;
        return;
    }
    disp.started = now_ns();
    disp.out.started = rx_clock_get_utc();
    event("display", "display", "started /bin/display (%ux%u, the firmware's framebuffer)", info.width, info.height);
}

static void display_ended(void) {
    out_read(&disp.out, "display", "display");
    int64_t code = rx_wait_process(disp.proc);
    rx_handle_close(disp.proc);
    disp.proc = 0;
    disp.out.last_code = code;
    disp.out.endings++;
    if (now_ns() - disp.started < 5000000000ull) disp.quick_fails++;
    else disp.quick_fails = 0;
    if (disp.quick_fails >= 5) {
        printf("devmgr: display keeps failing (code %lld); not restarting it\n", (long long)code);
        event("display", "display", "gave up: ended 5 times in a row (code %lld)", (long long)code);
        disp.given_up = 1;
        return;
    }
    printf("devmgr: display ended (code %lld); restarting it\n", (long long)code);
    event("display", "display", "ended (code %lld); restarting", (long long)code);
    disp.restarts++;
    start_display();
}

// ---- main ----

int main(void) {
    rx_malloc_commit(1); // a system service: memory committed when mapped (step F1)
    resource = rx_take_startup_handle(RX_PA_ROOT_RESOURCE);
    if (!resource) {
        fprintf(stderr, "devmgr: no root resource\n");
        return 1;
    }
    use_ecam = setup_ecam();
    if (!use_ecam && rx_ioports_request(resource, 0xCF8, 8) != RX_OK) {
        fprintf(stderr, "devmgr: no access to PCI configuration space\n");
        return 1;
    }
    rx_debuglog_create(resource, RX_LOG_FLAG_RING, &ring_log);
    ring_opts_read();
    scan_bus(use_ecam ? ecam_start : 0, 0);
    read_drivers();
    event("devmgr", "", "%d PCI functions found", ndevs);
    ram_check();

    rx_handle_t svc, svc_theirs;
    rx_channel_create(0, &svc, &svc_theirs);
    int r = rx_service_publish("/svc/devmgr", svc_theirs);
    if (r < 0) fprintf(stderr, "devmgr: cannot publish /svc/devmgr (%s)\n", strerror(-r));

    // Quiet when all is well (the shell is starting on the same screen);
    // lspci shows what was found
    for (int k = 0; k < ndevs; k++) {
        if (devs[k].prog[0]) start_driver(&devs[k]);
    }

    usb_scan();
    usb_events(0);
    start_display();
    static rx_wait_item_t items[2 + MAX_CLIENTS + MAX_BLOCK + 3 * MAX_PCI + 2 * MAX_USB + 2];
    static int who[2 + MAX_CLIENTS + MAX_BLOCK + 3 * MAX_PCI + 2 * MAX_USB + 2]; // what each item is
    uint64_t next_usb_scan = now_ns() + 1000000000ull;
    for (;;) {
        int n = 0;
        items[n] = (rx_wait_item_t){ svc, RX_CHANNEL_READABLE, 0 };
        who[n++] = 0;
        for (int c = 0; c < nclients; c++) {
            items[n] = (rx_wait_item_t){ clients[c], RX_CHANNEL_READABLE | RX_PEER_CLOSED, 0 };
            who[n++] = 0x10000 | c;
        }
        for (int b = 0; b < nblocks; b++) {
            items[n] = (rx_wait_item_t){ blocks[b].server, RX_PEER_CLOSED, 0 };
            who[n++] = 0x20000 | b;
        }
        for (int k = 0; k < ndevs; k++) {
            if (devs[k].chan) {
                items[n] = (rx_wait_item_t){ devs[k].chan, RX_CHANNEL_READABLE, 0 };
                who[n++] = 0x30000 | k;
            }
            if (devs[k].proc) {
                items[n] = (rx_wait_item_t){ devs[k].proc, RX_PROCESS_TERMINATED, 0 };
                who[n++] = 0x40000 | k;
            }
        }
        for (int k = 0; k < nusbs; k++) {
            if (usbs[k].proc) {
                items[n] = (rx_wait_item_t){ usbs[k].proc, RX_PROCESS_TERMINATED, 0 };
                who[n++] = 0x50000 | k;
            }
        }
        if (disp.proc) {
            items[n] = (rx_wait_item_t){ disp.proc, RX_PROCESS_TERMINATED, 0 };
            who[n++] = 0x60000;
        }
        // Drivers' output last in the list: handled first (from the end),
        // so lines come before their driver's ending
        for (int k = 0; k < ndevs; k++) {
            if (devs[k].out.sock) {
                items[n] = (rx_wait_item_t){ devs[k].out.sock, RX_CHANNEL_READABLE | RX_PEER_CLOSED, 0 };
                who[n++] = 0x70000 | k;
            }
        }
        for (int k = 0; k < nusbs; k++) {
            if (usbs[k].out.sock) {
                items[n] = (rx_wait_item_t){ usbs[k].out.sock, RX_CHANNEL_READABLE | RX_PEER_CLOSED, 0 };
                who[n++] = 0x80000 | k;
            }
        }
        if (disp.out.sock) {
            items[n] = (rx_wait_item_t){ disp.out.sock, RX_CHANNEL_READABLE | RX_PEER_CLOSED, 0 };
            who[n++] = 0x90000;
        }
        // USB devices come and go: look every second (drivers for them,
        // and the hardware events)
        rx_status_t ws = rx_object_wait_many(items, (uint64_t)n, next_usb_scan);
        if (now_ns() >= next_usb_scan) {
            usb_scan();
            usb_events(0);
            next_usb_scan = now_ns() + 1000000000ull;
            continue;   // the USB table may have changed under the items
        }
        if (ws != RX_OK) continue;
        // Handle from the end so removals do not shift what is still to do
        for (int k = n - 1; k >= 0; k--) {
            uint32_t pend = items[k].pending;
            int kind = who[k] >> 16, idx = who[k] & 0xFFFF;
            if (!pend) continue;
            if (k == 0) {
                rx_svc_connect_t m;
                rx_handle_t h = 0;
                uint32_t nb = 0, nh = 0;
                while (rx_channel_read(svc, 0, &m, &h, sizeof m, 1, &nb, &nh) == RX_OK) {
                    if (!nh) continue;
                    if (nclients < MAX_CLIENTS) clients[nclients++] = h;
                    else rx_handle_close(h);
                    nh = 0;
                }
            } else if (kind == 1) {
                if (idx < nclients) client_request(idx);
            } else if (kind == 2) {
                if (idx < nblocks && (pend & RX_PEER_CLOSED)) drop_block(idx);
            } else if (kind == 3) {
                if (devs[idx].chan && (pend & RX_CHANNEL_READABLE)) device_request(&devs[idx]);
            } else if (kind == 4) {
                if (devs[idx].proc) driver_ended(&devs[idx]);
            } else if (kind == 5) {
                if (idx < nusbs && usbs[idx].proc) usb_driver_ended(&usbs[idx]);
            } else if (kind == 6) {
                if (disp.proc) display_ended();
            } else if (kind == 7) {
                if (devs[idx].out.sock) {
                    char bdf[16];
                    bdf_name(&devs[idx].info, bdf, sizeof bdf);
                    out_read(&devs[idx].out, bdf, devs[idx].info.driver);
                }
            } else if (kind == 8) {
                if (idx < nusbs && usbs[idx].out.sock) {
                    char w[24];
                    usb_where(&usbs[idx], w, sizeof w);
                    out_read(&usbs[idx].out, w, base_name(usbs[idx].prog));
                }
            } else if (kind == 9) {
                if (disp.out.sock) out_read(&disp.out, "display", "display");
            }
        }
    }
}

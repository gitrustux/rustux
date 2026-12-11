// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// What hwinfo, devctl and lsusb share (FoxLabs AI0/AI1, 2026-12-10,
// docs/LAB.md): devmgr's driver states, events and USB list, and the
// hardware database (/usr/share/hwdb/rustica.tsv).

#ifndef HWCLIENT_H
#define HWCLIENT_H

#include <errno.h>
#include <rustux/device.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static rx_handle_t hw_dm;

__attribute__((unused)) static int hw_connect(void) {
    if (hw_dm) return 0;
    return rx_devmgr_connect(&hw_dm);
}

// A reply of "u32 count, then count records of size sz" into *out (malloc'd)
__attribute__((unused)) static int hw_list(uint32_t op, const void *req, size_t len, size_t sz, void **out) {
    static char buf[65536];
    size_t got = 0;
    *out = 0;
    if (hw_connect() < 0) return -ENXIO;
    int r = rx_dev_call(hw_dm, op, req, len, 0, buf, sizeof buf, &got, 0);
    if (r < 0) return r;
    if (got < 4) return 0;
    uint32_t n;
    memcpy(&n, buf, 4);
    if (4 + (size_t)n * sz > got) n = (uint32_t)((got - 4) / sz);
    *out = malloc((size_t)n * sz + 1);
    if (!*out) return -ENOMEM;
    memcpy(*out, buf + 4, (size_t)n * sz);
    return (int)n;
}

__attribute__((unused)) static int hw_states(rx_drv_state_t **out) { return hw_list(RX_DM_OP_DRIVER_STATE, 0, 0, sizeof **out, (void **)out); }
__attribute__((unused)) static int hw_usb(rx_usb_dev_t **out) { return hw_list(RX_DM_OP_LIST_USB, 0, 0, sizeof **out, (void **)out); }
__attribute__((unused)) static int hw_pci(rx_pci_info_t **out) { return hw_list(RX_DM_OP_LIST_PCI, 0, 0, sizeof **out, (void **)out); }

// Every event devmgr keeps, after `after` (it pages by 256)
__attribute__((unused)) static int hw_events(uint64_t after, rx_hw_event_t **out) {
    rx_hw_event_t *all = 0;
    int total = 0;
    for (;;) {
        rx_hw_event_t *part;
        int n = hw_list(RX_DM_OP_EVENTS, &after, 8, sizeof *part, (void **)&part);
        if (n < 0) {
            free(all);
            return n;
        }
        if (n == 0) {
            free(part);
            break;
        }
        all = realloc(all, sizeof *all * (size_t)(total + n));
        memcpy(all + total, part, sizeof *part * (size_t)n);
        total += n;
        after = part[n - 1].seq;
        free(part);
        if (n < 256) break;
    }
    *out = all;
    return total;
}

static const char *hw_state_name(uint32_t s) {
    switch (s) {
    case RX_DRV_RUNNING: return "running";
    case RX_DRV_GAVE_UP: return "gave up";
    case RX_DRV_UNBOUND: return "unbound";
    case RX_DRV_STOPPED: return "stopped";
    default: return "none";
    }
}

// ---- the hardware database ----

typedef struct {
    char id[32], name[96], family[16], support[12], works[160], missing[200], tested[96];
} hw_entry_t;

static hw_entry_t *hwdb;
static int nhwdb;

__attribute__((unused)) static void hw_field(char **s, char *out, size_t cap) {
    char *t = strchr(*s, '\t');
    size_t n = t ? (size_t)(t - *s) : strlen(*s);
    while (n && ((*s)[n - 1] == '\n' || (*s)[n - 1] == '\r')) n--;
    snprintf(out, cap, "%.*s", (int)n, *s);
    *s = t ? t + 1 : *s + strlen(*s);
}

__attribute__((unused)) static void hw_db_load(void) {
    if (hwdb) return;
    hwdb = calloc(512, sizeof *hwdb);
    const char *files[] = { "/usr/share/hwdb/rustica.tsv", "/var/lib/hwdb/rustica.tsv" };
    for (int f = 0; f < 2; f++) {
        FILE *fp = fopen(files[f], "r");
        if (!fp) continue;
        char line[1024];
        while (fgets(line, sizeof line, fp) && nhwdb < 512) {
            if (line[0] == '#' || line[0] == '\n') continue;
            char *s = line;
            hw_entry_t *e = &hwdb[nhwdb];
            hw_field(&s, e->id, sizeof e->id);
            hw_field(&s, e->name, sizeof e->name);
            hw_field(&s, e->family, sizeof e->family);
            hw_field(&s, e->support, sizeof e->support);
            hw_field(&s, e->works, sizeof e->works);
            hw_field(&s, e->missing, sizeof e->missing);
            hw_field(&s, e->tested, sizeof e->tested);
            if (e->id[0]) nhwdb++;
        }
        fclose(fp);
    }
}

static const hw_entry_t *hw_db_find(const char *id) {
    // the downloaded file comes later and wins: search from the end
    for (int k = nhwdb - 1; k >= 0; k--) if (!strcmp(hwdb[k].id, id)) return &hwdb[k];
    return 0;
}

// The entry for a PCI device (usb: vid, pid, the first interface's class
// triple): the exact ID, the vendor and class, the driver, the class
__attribute__((unused)) static const hw_entry_t *hw_lookup(int usb, uint16_t v, uint16_t d, uint8_t c, uint8_t s, uint8_t p, const char *driver) {
    hw_db_load();
    char id[40];
    const hw_entry_t *e;
    if (usb) {
        snprintf(id, sizeof id, "usb=%04x:%04x", v, d);
        if ((e = hw_db_find(id))) return e;
        if (driver && driver[0] && (snprintf(id, sizeof id, "driver=%s", driver), (e = hw_db_find(id)))) return e;
        snprintf(id, sizeof id, "usbclass=%02x:%02x:%02x", c, s, p);
        if ((e = hw_db_find(id))) return e;
        snprintf(id, sizeof id, "usbclass=%02x:%02x", c, s);
        if ((e = hw_db_find(id))) return e;
        snprintf(id, sizeof id, "usbclass=%02x", c);
        return hw_db_find(id);
    }
    snprintf(id, sizeof id, "%04x:%04x", v, d);
    if ((e = hw_db_find(id))) return e;
    snprintf(id, sizeof id, "%04x:*:%02x:%02x", v, c, s);
    if ((e = hw_db_find(id))) return e;
    snprintf(id, sizeof id, "%04x:*:%02x", v, c);
    if ((e = hw_db_find(id))) return e;
    if (driver && driver[0]) {
        snprintf(id, sizeof id, "driver=%s", driver);
        if ((e = hw_db_find(id))) return e;
    }
    snprintf(id, sizeof id, "class=%02x:%02x:%02x", c, s, p);
    if ((e = hw_db_find(id))) return e;
    snprintf(id, sizeof id, "class=%02x:%02x", c, s);
    if ((e = hw_db_find(id))) return e;
    snprintf(id, sizeof id, "class=%02x", c);
    return hw_db_find(id);
}

// Whether e names this very device (its own ID line), rather than a rule
// for its maker's class, its driver or its class
__attribute__((unused)) static int hw_exact(const hw_entry_t *e, int usb, uint16_t v, uint16_t d) {
    char id[32];
    if (usb) snprintf(id, sizeof id, "usb=%04x:%04x", v, d);
    else snprintf(id, sizeof id, "%04x:%04x", v, d);
    return e && !strcmp(e->id, id);
}

// A USB device's class for the database: the device descriptor's, or the
// first interface's when the device leaves it to its interfaces (0x00) or
// is a composite of several (0xEF: webcams, headsets)
__attribute__((unused)) static void hw_usb_class(const rx_usb_dev_t *u, int *c, int *s, int *p) {
    int dev = u->class_code && u->class_code != 0xEF;
    *c = dev ? u->class_code : u->iclass;
    *s = dev ? u->subclass : u->isubclass;
    *p = dev ? u->protocol : u->iprotocol;
}

// A JSON string (quotes and escapes) to f
__attribute__((unused)) static void hw_json_str(FILE *f, const char *s) {
    fputc('"', f);
    for (; *s; s++) {
        unsigned char c = (unsigned char)*s;
        if (c == '"' || c == '\\') fprintf(f, "\\%c", c);
        else if (c == '\n') fputs("\\n", f);
        else if (c == '\t') fputs("\\t", f);
        else if (c < 0x20) fprintf(f, "\\u%04x", c);
        else fputc(c, f);
    }
    fputc('"', f);
}

__attribute__((unused)) static const char *hw_usb_kind(uint8_t k) {
    switch (k) {
    case RX_USB_KIND_HUB: return "hub";
    case RX_USB_KIND_KEYBOARD: return "keyboard";
    case RX_USB_KIND_POINTER: return "pointer";
    case RX_USB_KIND_STORAGE: return "storage";
    case RX_USB_KIND_FAILED: return "failed";
    default: return "other";
    }
}

// "4", "4.2", "4.2.1": the root port, then the hub ports below it
__attribute__((unused)) static void hw_usb_path(const rx_usb_dev_t *d, char *buf, size_t n) {
    size_t o = (size_t)snprintf(buf, n, "%u", d->root_port);
    for (int i = 0; i < d->depth && i < 5 && o < n; i++) o += (size_t)snprintf(buf + o, n - o, ".%u", (d->route >> (4 * i)) & 0xF);
}

__attribute__((unused)) static const char *hw_usb_speed(uint8_t s) {
    switch (s) {
    case 1: return "12M";
    case 2: return "1.5M";
    case 3: return "480M";
    case 4: return "5000M";
    case 5: return "10000M";
    default: return "?";
    }
}

#endif

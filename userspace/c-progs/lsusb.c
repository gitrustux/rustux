// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// lsusb: the USB devices the kernel enumerated, driven or not (FoxLabs
// AI0, 2026-12-10, docs/LAB.md, man lsusb).
//
//   lsusb [-t] [--json]
//
// Names come from the hardware database (/usr/share/hwdb/rustica.tsv);
// the kernel reads no string descriptors for this list.

#include "hwclient.h"

static int cmp_dev(const void *a, const void *b) {
    const rx_usb_dev_t *x = a, *y = b;
    if (x->controller != y->controller) return x->controller - y->controller;
    if (x->root_port != y->root_port) return x->root_port - y->root_port;
    // route: the hub ports, 4 bits each from the bottom; parents first
    for (int i = 0; i < 5; i++) {
        int px = (int)((x->route >> (4 * i)) & 0xF), py = (int)((y->route >> (4 * i)) & 0xF);
        if (px != py) return px - py;
    }
    return 0;
}

static const char *driver_of(const rx_usb_dev_t *d, rx_drv_state_t *st, int nst, char *buf, size_t n) {
    switch (d->kind) {
    case RX_USB_KIND_HUB: return "kernel (hub)";
    case RX_USB_KIND_KEYBOARD: return "kernel (HID keyboard)";
    case RX_USB_KIND_POINTER: return "kernel (HID pointer)";
    case RX_USB_KIND_FAILED: return "-- (setup failed)";
    case RX_USB_KIND_OTHER: return "--";
    }
    char w[24];
    snprintf(w, sizeof w, "usb:%u", d->storage_id);
    for (int k = 0; k < nst; k++) {
        if (!strcmp(st[k].where, w)) {
            snprintf(buf, n, "%s (%s, %s)", st[k].driver, w, hw_state_name(st[k].state));
            return buf;
        }
    }
    return "kernel (storage; no driver running)";
}

int main(int argc, char **argv) {
    int tree = 0, json = 0;
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "-t")) tree = 1;
        else if (!strcmp(argv[i], "--json") || !strcmp(argv[i], "-j")) json = 1;
        else {
            fprintf(stderr, "usage: lsusb [-t] [--json]\n");
            return strcmp(argv[i], "--help") ? 2 : 0;
        }
    }
    rx_usb_dev_t *d;
    int n = hw_usb(&d);
    if (n < 0) {
        fprintf(stderr, "lsusb: cannot reach devmgr: %s\n", strerror(-n));
        return 1;
    }
    rx_drv_state_t *st = 0;
    int nst = hw_states(&st);
    if (nst < 0) nst = 0;
    qsort(d, (size_t)n, sizeof *d, cmp_dev);
    if (json) printf("[");
    for (int k = 0; k < n; k++) {
        const rx_usb_dev_t *u = &d[k];
        int cls = u->class_code ? u->class_code : u->iclass;
        int sub = u->class_code ? u->subclass : u->isubclass, pro = u->class_code ? u->protocol : u->iprotocol;
        char dbuf[96], p[32];
        const char *drv = driver_of(u, st, nst, dbuf, sizeof dbuf);
        const hw_entry_t *e = hw_lookup(1, u->vid, u->pid, (uint8_t)cls, (uint8_t)sub, (uint8_t)pro, 0);
        hw_usb_path(u, p, sizeof p);
        if (json) {
            printf("%s\n {\"controller\": %u, \"port\": \"%s\", \"depth\": %u, \"vendor\": \"%04x\", \"product\": \"%04x\", "
                   "\"class\": \"%02x:%02x:%02x\", \"speed\": \"%s\", \"kind\": \"%s\", \"name\": ",
                   k ? "," : "", u->controller, p, u->depth, u->vid, u->pid, cls, sub, pro, hw_usb_speed(u->speed), hw_usb_kind(u->kind));
            hw_json_str(stdout, e ? e->name : "");
            printf(", \"driver\": ");
            hw_json_str(stdout, drv);
            printf(", \"support\": \"%s\"}", e ? e->support : "unknown");
        } else if (tree) {
            printf("%*s/: Bus %02u Port %s: ID %04x:%04x, %s, %s (driver: %s)\n", 4 * u->depth, "", u->controller, p, u->vid,
                   u->pid, e ? e->name : hw_usb_kind(u->kind), hw_usb_speed(u->speed), drv);
        } else {
            printf("Bus %03u Port %-7s ID %04x:%04x %s [%s] driver: %s\n", u->controller, p, u->vid, u->pid,
                   e ? e->name : "(not in the hardware database)", hw_usb_kind(u->kind), drv);
        }
    }
    if (json) printf("\n]\n");
    if (!json && !n) printf("(no USB devices: no xHCI controller, or nothing plugged in)\n");
    free(d);
    free(st);
    return 0;
}

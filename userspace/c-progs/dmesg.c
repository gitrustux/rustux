// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// dmesg: print the kernel log (the last 64 KiB of what the kernel printed
// for debugging since boot). dmesg --previous: the previous boot's, kept by
// the crash log (FoxLabs AI2b R3) when the firmware left memory alone
// across the restart, or the panic the firmware's variable kept.

#include <rustux/process.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

static char prev[65536];

int main(int argc, char **argv) {
    int previous = argc == 2 && (!strcmp(argv[1], "--previous") || !strcmp(argv[1], "-p"));
    if (argc > 1 && !previous) {
        printf("Usage: dmesg [--previous]\nPrint the kernel log (the last 64 KiB); --previous: the previous boot's,\n"
               "if the crash log kept it.\n");
        return strcmp(argv[1], "--help") ? 2 : 0;
    }
    rx_handle_t log;
    if (rx_debuglog_create(0, RX_LOG_FLAG_READABLE, &log) != RX_OK) return 1;
    if (previous) {
        rx_status_t n = rx_debuglog_read(log, RX_LOG_READ_PREVIOUS, prev, sizeof prev);
        if (n == RX_ERR_NOT_FOUND) {
            fprintf(stderr, "dmesg: no log of the previous boot (the first boot, nopstore, or the firmware cleared memory)\n");
            return 1;
        }
        if (n < 0) return 1;
        return write(1, prev, (size_t)n) == n ? 0 : 1;
    }
    char buf[4096];
    for (;;) {
        rx_status_t n = rx_debuglog_read(log, 0, buf, sizeof buf);
        if (n <= 0) break;
        if (write(1, buf, (size_t)n) != n) return 1;
    }
    return 0;
}

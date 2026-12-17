// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// labvar: FoxLabs' firmware variables (AI7, LB12 2026-12-16; docs/LAB.md
// "AI7"). A hardware test runs in the Lab session, where every disk is
// write-locked: what has to outlive it goes into UEFI variables (Rustica's
// own vendor GUID), which survive a restart and even a hung machine.
//
//   labvar get NAME            the value on stdout (exit 1 if there is none)
//   labvar set NAME FILE|-     the value from a file or stdin (root; 16 KB at most)
//   labvar del NAME            (root)
//   labvar entries             the boot menu's ids (LoaderEntries), one a line
//   labvar selected            the entry this boot started from (LoaderEntrySelected)
//
// Names used: LabTest (the test to run in the Lab session, a pointer to
// its files on the ESP), LabRunning (the marker: the step a test is at, so
// a hang still leaves evidence), LabResult (the result, for the next
// normal boot to put in the project).

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "efivar.h"

#define LAB_GUID "7a3c1f0e-2b6d-4e91-9f5a-52757374696c" // Rustica's FoxLabs

int main(int argc, char **argv) {
    if (argc < 2) goto usage;
    const char *cmd = argv[1];
    static unsigned char buf[16384 + 1];
    if (!strcmp(cmd, "entries")) {
        uint16_t w[4096];
        int n = ev_get(EFI_LOADER_GUID, "LoaderEntries", w, sizeof w, 0);
        if (n < 0) { fprintf(stderr, "labvar: no LoaderEntries (%s)\n", ev_strerror(-n)); return 1; }
        // NUL-separated UTF-16 strings
        size_t units = (size_t)n / 2, s = 0;
        for (size_t i = 0; i <= units; i++) {
            if (i == units || w[i] == 0) {
                if (i > s) {
                    char out[256];
                    ev_utf8(w + s, i - s, out, sizeof out);
                    puts(out);
                }
                s = i + 1;
            }
        }
        return 0;
    }
    if (!strcmp(cmd, "selected")) {
        char out[256];
        if (ev_get_str(EFI_LOADER_GUID, "LoaderEntrySelected", out, sizeof out) < 0) return 1;
        puts(out);
        return 0;
    }
    if (argc < 3) goto usage;
    const char *name = argv[2];
    if (strncmp(name, "Lab", 3) || strlen(name) > 40) { fprintf(stderr, "labvar: only FoxLabs' variables (Lab...)\n"); return 2; }
    if (!strcmp(cmd, "get")) {
        int n = ev_get(LAB_GUID, name, buf, sizeof buf - 1, 0);
        if (n < 0) return 1;
        fwrite(buf, 1, (size_t)n, stdout);
        return 0;
    }
    if (!strcmp(cmd, "del")) {
        int r = ev_delete(LAB_GUID, name);
        if (r < 0 && r != -ENOENT) { fprintf(stderr, "labvar: %s: %s\n", name, ev_strerror(-r)); return 1; }
        return 0;
    }
    if (!strcmp(cmd, "set") && argc >= 4) {
        FILE *f = strcmp(argv[3], "-") ? fopen(argv[3], "rb") : stdin;
        if (!f) { perror(argv[3]); return 1; }
        size_t n = fread(buf, 1, sizeof buf, f);
        if (f != stdin) fclose(f);
        if (n > 16384) { fprintf(stderr, "labvar: %s: more than 16 KB\n", name); return 1; }
        int r = ev_set(LAB_GUID, name, EV_DEFAULT, buf, n);
        if (r < 0) { fprintf(stderr, "labvar: %s: %s\n", name, ev_strerror(-r)); return 1; }
        return 0;
    }
usage:
    fprintf(stderr, "usage: labvar get NAME | set NAME FILE|- | del NAME | entries | selected\n");
    return 2;
}

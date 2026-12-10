// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// clip: the desktop's clipboard from the command line (2026-12-09): what
// Copy put there, or put text there for Paste.
//
//   clip              print it
//   clip TEXT...      set it (the words joined by spaces)
//   clip -            set it from standard input

#include <errno.h>
#include <rustux/window.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc > 1 && (!strcmp(argv[1], "-h") || !strcmp(argv[1], "--help"))) {
        printf("usage: clip            print the desktop's clipboard\n"
               "       clip TEXT...    put TEXT there\n"
               "       clip -          put standard input there\n");
        return 0;
    }
    static char buf[RX_WINDOW_MAX_CLIPBOARD + 1];
    if (argc == 1) {
        int n = rx_window_clipboard_get(0, buf, sizeof buf - 1);
        if (n < 0) {
            fprintf(stderr, "clip: no desktop: %s\n", strerror(-n));
            return 1;
        }
        fwrite(buf, 1, (size_t)n, stdout);
        if (n > 0 && buf[n - 1] != '\n') putchar('\n');
        return 0;
    }
    size_t len = 0;
    if (argc == 2 && !strcmp(argv[1], "-")) {
        size_t k;
        while (len < sizeof buf - 1 && (k = fread(buf + len, 1, sizeof buf - 1 - len, stdin)) > 0) len += k;
    } else {
        for (int i = 1; i < argc; i++) {
            size_t a = strlen(argv[i]);
            if (len + a + 1 >= sizeof buf) break;
            if (i > 1) buf[len++] = ' ';
            memcpy(buf + len, argv[i], a);
            len += a;
        }
    }
    buf[len] = 0;
    int r = rx_window_clipboard_set(0, buf);
    if (r < 0) {
        fprintf(stderr, "clip: no desktop: %s\n", strerror(-r));
        return 1;
    }
    return 0;
}

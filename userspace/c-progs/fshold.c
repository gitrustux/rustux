// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// fshold: a test tool (2026-12-21, docs/TESTS.md "fsd under load"). Opens
// PATH (default /usr) COUNT times and holds the files open until it is
// ended (or for SECONDS), to fill the filesystem service's connections as a heavy program
// (the browser: its fonts, /usr, its folders in a sandbox) does. Prints
// how many it got, and the error that stopped it if it got fewer.
//
//   fshold COUNT [PATH [SECONDS]]
//
// `df -i /run`'s IUsed is fsd's connections in use (/run is always fsd's).

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc < 2) {
        fprintf(stderr, "usage: fshold COUNT [PATH [SECONDS]]\n");
        return 2;
    }
    int want = atoi(argv[1]);
    const char *path = argc > 2 ? argv[2] : "/usr";
    int seconds = argc > 3 ? atoi(argv[3]) : 0;
    int got = 0, err = 0;
    for (; got < want; got++) {
        if (open(path, O_RDONLY) < 0) {
            err = errno;
            break;
        }
    }
    if (err) printf("fshold: %d of %d open (%s)\n", got, want, strerror(err));
    else printf("fshold: %d open\n", got);
    fflush(stdout);
    if (seconds > 0) {
        sleep((unsigned)seconds);
        return 0;   // (the files close as it ends)
    }
    for (;;) pause();
}

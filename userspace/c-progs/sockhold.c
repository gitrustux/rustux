// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// sockhold: a test program for netd under many sockets (docs/TESTS.md,
// the browser test's section 8).
//
//   sockhold N ADDRESS PORT [SECONDS]
//
// Opens N TCP connections to ADDRESS:PORT (without waiting for each to
// be accepted), prints "sockhold: N open", holds them SECONDS (60), then
// closes them and prints "sockhold: closed". A browser on a heavy site
// holds hundreds; netd must still answer everyone else meanwhile.

#include <arpa/inet.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc < 4) {
        fprintf(stderr, "usage: sockhold N ADDRESS PORT [SECONDS]\n");
        return 2;
    }
    int n = atoi(argv[1]);
    int secs = argc > 4 ? atoi(argv[4]) : 60;
    struct sockaddr_in a;
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_port = htons(atoi(argv[3]));
    if (inet_pton(AF_INET, argv[2], &a.sin_addr) != 1) {
        fprintf(stderr, "sockhold: %s: not an IPv4 address\n", argv[2]);
        return 2;
    }
    int *fds = calloc(n, sizeof(int));
    int open = 0;
    for (int i = 0; i < n; i++) {
        int fd = socket(AF_INET, SOCK_STREAM, 0);
        if (fd < 0) {
            perror("sockhold: socket");
            break;
        }
        fcntl(fd, F_SETFL, O_NONBLOCK);
        connect(fd, (struct sockaddr *)&a, sizeof a);  // EINPROGRESS
        fds[open++] = fd;
    }
    printf("sockhold: %d open\n", open);
    fflush(stdout);
    sleep(secs);
    for (int i = 0; i < open; i++)
        close(fds[i]);
    printf("sockhold: closed\n");
    return 0;
}

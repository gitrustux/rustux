// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// dnsrelay: a DNS relay for tests, not part of the system
// (run-browser-test.sh builds it and the guest fetches it). It answers
// on 127.0.0.1:53 in the guest and passes every query to SERVER:PORT,
// where the test's own DNS server listens on a high port of the host
// (QEMU's user network hands the guest's UDP for 10.0.2.2 to the host's
// loopback at the same port). So the test needs no port below 1024 on
// the host, and the guest's resolver is the system's, unchanged.
//
//   dnsrelay SERVER PORT
//
// Queries from many lookups at once each get an ID of the relay's own
// upstream, and the answer goes back to its asker with its ID restored.

#include <arpa/inet.h>
#include <netinet/in.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static struct {
    struct sockaddr_in from;
    unsigned char id[2];
    int used;
} pending[65536];

int main(int argc, char **argv) {
    if (argc != 3) {
        fprintf(stderr, "usage: dnsrelay SERVER PORT\n");
        return 2;
    }
    struct sockaddr_in server = { .sin_family = AF_INET, .sin_port = htons((unsigned short)atoi(argv[2])) };
    if (!inet_aton(argv[1], &server.sin_addr)) {
        fprintf(stderr, "dnsrelay: not an address: %s\n", argv[1]);
        return 2;
    }
    int local = socket(AF_INET, SOCK_DGRAM, 0);
    int up = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in here = { .sin_family = AF_INET, .sin_port = htons(53) };
    inet_aton("127.0.0.1", &here.sin_addr);
    if (local < 0 || up < 0 || bind(local, (struct sockaddr *)&here, sizeof here) < 0) {
        perror("dnsrelay: 127.0.0.1:53");
        return 1;
    }
    printf("dnsrelay: ready, to %s:%s\n", argv[1], argv[2]);
    fflush(stdout);
    unsigned short next = 0;
    unsigned long queries = 0, answers = 0;
    unsigned char buf[4096];
    for (;;) {
        struct pollfd pf[2] = { { local, POLLIN, 0 }, { up, POLLIN, 0 } };
        if (poll(pf, 2, -1) <= 0) continue;
        if (pf[0].revents & POLLIN) {
            struct sockaddr_in from;
            socklen_t fl = sizeof from;
            ssize_t k = recvfrom(local, buf, sizeof buf, 0, (struct sockaddr *)&from, &fl);
            if (k >= 12) {
                unsigned short n = next++;
                pending[n].from = from;
                memcpy(pending[n].id, buf, 2);
                pending[n].used = 1;
                buf[0] = (unsigned char)(n >> 8);
                buf[1] = (unsigned char)n;
                sendto(up, buf, (size_t)k, 0, (struct sockaddr *)&server, sizeof server);
                queries++;
            }
        }
        if (pf[1].revents & POLLIN) {
            ssize_t k = recvfrom(up, buf, sizeof buf, 0, 0, 0);
            if (k >= 12) {
                unsigned short n = (unsigned short)(buf[0] << 8 | buf[1]);
                if (pending[n].used) {
                    pending[n].used = 0;
                    memcpy(buf, pending[n].id, 2);
                    sendto(local, buf, (size_t)k, 0, (struct sockaddr *)&pending[n].from, sizeof pending[n].from);
                    if (++answers % 100 == 0) printf("dnsrelay: %lu queries, %lu answers\n", queries, answers);
                    fflush(stdout);
                }
            }
        }
    }
}

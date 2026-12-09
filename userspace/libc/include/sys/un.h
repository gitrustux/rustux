// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// <sys/un.h> (2026-12-03, sockets 2026-12-09): the address of a
// Unix-domain socket. Stream sockets bound to a path work (unix.c: the
// path is a service the file system publishes; accept, connect, poll,
// SO_PEERCRED and descriptors passed with SCM_RIGHTS). Datagram sockets
// and abstract names (a path starting with a zero byte) are not there yet.
#ifndef _SYS_UN_H
#define _SYS_UN_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#include <sys/socket.h>

struct sockaddr_un {
    sa_family_t sun_family;
    char sun_path[108];
};

#ifdef __cplusplus
}
#endif

#endif

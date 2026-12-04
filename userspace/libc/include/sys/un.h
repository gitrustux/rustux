// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// <sys/un.h> (2026-12-03): the address of a Unix-domain socket. Rustux's
// network has no Unix-domain sockets yet (socket(AF_UNIX) fails with
// EAFNOSUPPORT); the type is here so programs that can use them (nginx's
// "unix:" addresses) build and use TCP instead.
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

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

#ifndef _NETINET_TCP_H
#define _NETINET_TCP_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#define TCP_NODELAY   1
#define TCP_MAXSEG    2
#define TCP_KEEPIDLE  4
#define TCP_KEEPINTVL 5
#define TCP_KEEPCNT   6

#ifdef __cplusplus
}
#endif

#endif

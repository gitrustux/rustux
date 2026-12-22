/* Copyright 2026 The Rustux Authors
 *
 * Use of this source code is governed by a MIT-style
 * license that can be found in the LICENSE file or at
 * https://opensource.org/licenses/MIT
 */

/* <sys/param.h>: the old BSD constants and macros some ports include (2026-11-30,
 * NetSurf's Duktape) */
#ifndef _SYS_PARAM_H
#define _SYS_PARAM_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#include <endian.h>
#include <limits.h>

#define MAXPATHLEN  4096        /* PATH_MAX */
#define MAXSYMLINKS 40
#define MAXHOSTNAMELEN 64
#define NOFILE      1024        /* the C library's MAX_FDS */
#define NGROUPS     16
#define NBBY        8

#ifndef MIN
#define MIN(a, b) (((a) < (b)) ? (a) : (b))
#endif
#ifndef MAX
#define MAX(a, b) (((a) > (b)) ? (a) : (b))
#endif
#define howmany(x, y) (((x) + ((y) - 1)) / (y))
#define roundup(x, y) ((((x) + ((y) - 1)) / (y)) * (y))
#define powerof2(x) ((((x) - 1) & (x)) == 0)

#ifdef __cplusplus
}
#endif

#endif

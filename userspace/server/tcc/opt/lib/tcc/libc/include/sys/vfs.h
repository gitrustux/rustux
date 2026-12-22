// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// File system statistics (musl's layout)

#ifndef _SYS_VFS_H
#define _SYS_VFS_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

// The same as <sys/statfs.h> (2026-12-03: both defined struct statfs,
// so a program including both failed)
#include <sys/statfs.h>

#ifdef __cplusplus
}
#endif

#endif

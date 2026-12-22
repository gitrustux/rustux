// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// mbstate_t alone (2026-12-03, W3): <wchar.h>'s, and where libc++ looks
// for it as on glibc
#ifndef _BITS_TYPES_MBSTATE_T_H
#define _BITS_TYPES_MBSTATE_T_H

typedef struct {
    unsigned __opaque1, __opaque2;
} mbstate_t;

#endif

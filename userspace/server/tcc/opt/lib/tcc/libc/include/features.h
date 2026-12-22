// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// <features.h> (2026-12-03, W3): the C library says which features it
// offers in its own headers; this one is here because libc++ (and other
// programs written for Linux) include it to learn which C library they are
// on. Rustux's has musl's interface (libc++ is built for it as for musl).
#ifndef _FEATURES_H
#define _FEATURES_H

#define __RUSTUX_LIBC__ 1

#endif

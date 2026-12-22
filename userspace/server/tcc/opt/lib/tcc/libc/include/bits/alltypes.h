// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// <bits/alltypes.h> (2026-12-03, W3): musl's way of giving one type alone
// (#define __NEED_type before including it). libc++ built for musl's
// interface asks it for mbstate_t; the others come from the usual headers.
#ifdef __NEED_mbstate_t
#include <bits/types/mbstate_t.h>
#endif
#if defined(__NEED_size_t) || defined(__NEED_wchar_t)
#include <stddef.h>
#endif
#if defined(__NEED_locale_t)
#include <locale.h>
#endif

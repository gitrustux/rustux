// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

#ifndef _STRINGS_H
#define _STRINGS_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif
#include <string.h>
// (2026-12-09, SV3: the old BSD names of strchr and strrchr)
char *index(const char *s, int c);
char *rindex(const char *s, int c);
#ifdef __cplusplus
}
#endif

#endif

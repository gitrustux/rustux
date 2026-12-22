// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// <nl_types.h> (2026-12-03, W3): message catalogues. None exist yet
// (languages are phase L): catopen fails, catgets returns its default.
#ifndef _NL_TYPES_H
#define _NL_TYPES_H

#ifdef __cplusplus
extern "C" {
#endif

typedef void *nl_catd;
typedef int nl_item;
#define NL_SETD 1
#define NL_CAT_LOCALE 1

nl_catd catopen(const char *name, int flag);
char *catgets(nl_catd cat, int set, int msg, const char *s);
int catclose(nl_catd cat);

#ifdef __cplusplus
}
#endif

#endif

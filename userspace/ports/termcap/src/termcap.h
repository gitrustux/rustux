// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// <termcap.h>: the termcap functions, with one entry (xterm's)
#ifndef _TERMCAP_H
#define _TERMCAP_H

#ifdef __cplusplus
extern "C" {
#endif

extern char PC, *UP, *BC;
extern short ospeed;

int tgetent(char *bp, const char *name);
int tgetflag(const char *id);
int tgetnum(const char *id);
char *tgetstr(const char *id, char **area);
char *tgoto(const char *cap, int col, int row);
int tputs(const char *str, int affcnt, int (*putc)(int));

#ifdef __cplusplus
}
#endif

#endif

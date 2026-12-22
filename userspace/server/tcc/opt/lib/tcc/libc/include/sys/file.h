// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// <sys/file.h>: flock (2026-12-03, for the server stack's ports). Rustux
// has no locks between processes on files yet: flock checks its arguments
// and succeeds, so a program that locks a file it alone uses works as it
// would; two processes are not kept apart (SQLite uses its lock
// directories instead, ports/sqlite).
#ifndef _SYS_FILE_H
#define _SYS_FILE_H

#include <fcntl.h>

#define LOCK_SH 1
#define LOCK_EX 2
#define LOCK_NB 4
#define LOCK_UN 8

#ifdef __cplusplus
extern "C" {
#endif

int flock(int fd, int op);

#ifdef __cplusplus
}
#endif

#endif

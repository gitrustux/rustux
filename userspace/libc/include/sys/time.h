// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

#ifndef _SYS_TIME_H
#define _SYS_TIME_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#include <sys/types.h>

struct timeval { time_t tv_sec; long tv_usec; };
struct timezone { int tz_minuteswest; int tz_dsttime; };

#define timerisset(t) ((t)->tv_sec || (t)->tv_usec)
#define timerclear(t) ((t)->tv_sec = (t)->tv_usec = 0)
#define timercmp(a, b, CMP) ((a)->tv_sec == (b)->tv_sec ? (a)->tv_usec CMP (b)->tv_usec : (a)->tv_sec CMP (b)->tv_sec)
#define timeradd(a, b, r) ((r)->tv_sec = (a)->tv_sec + (b)->tv_sec + ((a)->tv_usec + (b)->tv_usec) / 1000000, \
                           (r)->tv_usec = ((a)->tv_usec + (b)->tv_usec) % 1000000)
#define timersub(a, b, r) ((r)->tv_sec = (a)->tv_sec - (b)->tv_sec - ((a)->tv_usec < (b)->tv_usec), \
                           (r)->tv_usec = (a)->tv_usec - (b)->tv_usec + ((a)->tv_usec < (b)->tv_usec) * 1000000)

// Interval timers: not yet (setitimer fails with ENOSYS, as alarm does
// nothing); nginx uses one only for "timer_resolution"
#define ITIMER_REAL 0
#define ITIMER_VIRTUAL 1
#define ITIMER_PROF 2
struct itimerval { struct timeval it_interval, it_value; };
int setitimer(int which, const struct itimerval *restrict nv, struct itimerval *restrict old);
int getitimer(int which, struct itimerval *cur);

int gettimeofday(struct timeval *restrict tv, void *restrict tz);
// root only: through init (time.c, clock_settime)
int settimeofday(const struct timeval *tv, const void *tz);
int utimes(const char *path, const struct timeval t[2]);
int lutimes(const char *path, const struct timeval t[2]);

#ifdef __cplusplus
}
#endif

#endif

// fd_set and select, as POSIX has sys/time.h give them (2026-11-26)
#include <sys/select.h>

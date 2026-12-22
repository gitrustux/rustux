// The service manager's schedules (S5, 0.2.62) on the build machine:
// scripts/test-svc-schedule.sh takes the schedule part of
// userspace/c-progs/svcmgr.h into sched.inc and builds this with it (the
// host's C library and time zones; Rustux's mktime is checked in QEMU).
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <stdint.h>
#include <time.h>
#include "sched.inc"
static int64_t at(const char *s) { struct tm tm = {0}; strptime(s, "%Y-%m-%d %H:%M", &tm); tm.tm_isdst = -1; return (int64_t)mktime(&tm) * 1000; }
static const char *fmt(int64_t ms) { static char b[8][40]; static int k; time_t t = ms / 1000; struct tm tm; localtime_r(&t, &tm); k = (k + 1) % 8; strftime(b[k], 40, "%Y-%m-%d %H:%M %a %Z", &tm); return b[k]; }
static int fails;
static void T(const char *spec, const char *after, const char *want) {
    sched_t s; char got[40] = "INVALID";
    if (sched_parse(spec, &s) == 0) { int64_t n = sched_next(&s, at(after)); snprintf(got, sizeof got, "%s", n < 0 ? "NONE" : fmt(n)); }
    int ok = !strncmp(got, want, strlen(want));
    if (!ok) fails++;
    printf("%s %-22s after %s -> %s%s%s\n", ok ? "ok  " : "FAIL", spec, after, got, ok ? "" : "  wanted ", ok ? "" : want);
}
int main(void) {
    setenv("TZ", "America/New_York", 1); tzset();
    T("hourly", "2026-12-22 10:15", "2026-12-22 11:00");
    T("daily", "2026-12-22 10:15", "2026-12-23 00:00");
    T("daily 03:15", "2026-12-22 03:14", "2026-12-22 03:15");
    T("daily 03:15", "2026-12-22 03:15", "2026-12-23 03:15");
    T("weekly sun 04:00", "2026-12-22 10:00", "2026-12-27 04:00 Sun");
    T("weekly", "2026-12-22 10:00", "2026-12-28 00:00 Mon");
    T("monthly 15 01:30", "2026-12-22 10:00", "2027-01-15 01:30");
    T("*/15 * * * *", "2026-12-22 10:16", "2026-12-22 10:30");
    T("0 9 * * mon-fri", "2026-12-25 10:00", "2026-12-28 09:00 Mon");
    T("0 0 29 2 *", "2026-03-01 00:00", "2028-02-29 00:00");
    T("0 12 13 * fri", "2026-12-22 00:00", "2026-12-25 12:00 Fri"); /* dom OR dow */
    T("30 2 * * *", "2027-03-14 00:00", "2027-03-14 03:30 Sun EDT"); /* 02:30 does not exist: an hour later */
    T("30 1 * * *", "2027-11-07 01:31 EDT", "2027-11-08 01:30");    /* repeated hour: not twice */
    T("every 15m", "2026-12-22 10:00", "2026-12-22 10:15");
    T("every 5s", "2026-12-22 10:00", "INVALID");
    T("61 * * * *", "2026-12-22 10:00", "INVALID");
    T("daily 25:00", "2026-12-22 10:00", "INVALID");
    T("bogus", "2026-12-22 10:00", "INVALID");
    printf("%d failed\n", fails);
    return fails != 0;
}

#!/bin/bash
# The service manager's schedules (S5, 0.2.62: docs/SERVICES.md, TESTS.md)
# on the build machine: hourly, daily, weekly, monthly, every and cron's
# five fields, the next run after a time in New York's zone, around the
# change to and from summer time (a time that does not exist, one that
# comes twice) and February 29. Needs gcc.
#
#   scripts/test-svc-schedule.sh
set -eu
cd "$(dirname "$0")/.."
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
awk '/^\/\/ ---- schedules \(S5/{p=1} /^static void unit_parse\(/{p=0} p' userspace/c-progs/svcmgr.h > "$W/sched.inc"
cp scripts/svc-schedule-test.c "$W/t.c"
gcc -Wall -Wextra -Werror -o "$W/t" "$W/t.c"
"$W/t"

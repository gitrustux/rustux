# Setting the clock (2026-12-22): date -s through the C library's
# clock_settime and init, which writes the hardware clock too; then back
old=$(date +%s)
TZ=UTC date -s '2031-05-06 07:08:09' > /dev/null && echo set
TZ=UTC date +%Y-%m-%d
# (the hardware clock: written on x86; elsewhere the log says it is not)
sleep 1
logs | grep -E -c 'clock set by uid 0 to 1935817689; the hardware clock (too|is not written)' | grep -q '^[1-9]' && echo logged
date -s @$((old + 2)) > /dev/null && echo back
test $(date +%Y) -lt 2031 && echo before-2031
date -s 'not a time' > /dev/null 2>&1 || echo not-a-time-refused

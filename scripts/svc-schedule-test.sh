# Scheduled units (S5, 0.2.62): run in the guest by
# scripts/run-svc-schedule-test.sh. Each check prints "SC ok WHAT" or
# "SC FAIL WHAT: ..."; the last line is "SC done FAILS".
fails=0
t() {
    if [ "$2" = "$3" ]; then echo "SC ok $1"; else echo "SC FAIL $1: got [$2], wanted [$3]"; fails=$((fails + 1)); fi
}
yes_if() { if "$@"; then echo yes; else echo no; fi; }
printf 'date +%%s >> /tmp/sc-$1.log\n' > /tmp/sc-job.sh
unit() {
    printf 'description=%s\ntype=oneshot\nschedule=%s\nexec=/bin/shell /tmp/sc-job.sh %s\n' "test: $2" "$2" "$1" > /etc/svc/sc-$1.svc
}
unit every "every 10s"
unit min "* * * * *"
unit daily "daily 03:15"
unit bad "every 5 minutes please"
svc reload > /dev/null
svc enable sc-every sc-min sc-daily > /dev/null
t "a scheduled unit is not started when enabled" "$(cat /tmp/sc-every.log 2>/dev/null | wc -l | tr -d ' ')" "0"
t "svc list shows its next run" "$(svc list | grep '^sc-every' | grep -c 'next run')" "1"
t "svc status shows its schedule" "$(svc status sc-daily | grep -c 'Schedule: daily 03:15   Next run: ')" "1"
t "a schedule not understood is left out" "$(svc status sc-bad | grep -c Schedule)" "0"
sleep 25
n=$(cat /tmp/sc-every.log 2>/dev/null | wc -l | tr -d ' ')
t "every 10s: two or three runs in 25 s" "$(yes_if [ "$n" -ge 2 -a "$n" -le 3 ])" "yes"
if [ "$n" -ge 2 ]; then
    a=$(head -1 /tmp/sc-every.log); b=$(head -2 /tmp/sc-every.log | tail -1)
    t "every 10s: 10 s apart" "$((b - a)) s" "10 s"
fi
svc disable sc-every > /dev/null
n=$(cat /tmp/sc-every.log | wc -l | tr -d ' ')
t "svc run: it runs at once" "$(svc run sc-daily > /dev/null; sleep 3; cat /tmp/sc-daily.log 2>/dev/null | wc -l | tr -d ' ')" "1"
t "svc run: its schedule goes on" "$(svc status sc-daily | grep -c 'Next run: ')" "1"
i=0
while [ ! -s /tmp/sc-min.log ] && [ $i -lt 75 ]; do sleep 1; i=$((i + 1)); done
t "* * * * *: it ran within a minute" "$(yes_if [ -s /tmp/sc-min.log ])" "yes"
t "* * * * *: at the start of a minute" "$(yes_if [ $(( $(cat /tmp/sc-min.log | head -1) % 60 )) -le 2 ])" "yes"
t "disabled: no more runs" "$(cat /tmp/sc-every.log | wc -l | tr -d ' ')" "$n"
logs > /tmp/sc-logs.txt 2>&1
t "its runs are in the log" "$(yes_if grep -q 'sc-min: scheduled run' /tmp/sc-logs.txt)" "yes"
grep -e 'sc-every' -e 'sc-min' /tmp/sc-logs.txt | tail -12 | while read -r l; do echo "SC info: $l"; done
echo "SC done $fails"

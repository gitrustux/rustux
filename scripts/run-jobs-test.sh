#!/bin/bash
# Job control's test (2026-12-23, docs/USERSPACE.md "Signals",
# docs/TESTS.md): Ctrl+Z, jobs, fg, bg on the text console. QEMU, the
# console shell:
#   sleep 300, Ctrl+Z: "[1]+  Stopped", $? 148, jobs lists it;
#   a loop writing a line a second (sh -c), Ctrl+Z: no more lines while it
#     is stopped; bg: lines again; fg, Ctrl+C: it ends, jobs is empty;
#   two stopped jobs: fg %1 (its number kept when stopped again), Ctrl+C
#     ends it, [2] left;
#   Ctrl+Z typed at the prompt does not stop the next command;
#   kill -STOP and -CONT accepted for a process started with &;
#   sigtest (no other x86 test runs it).
#
#   scripts/run-jobs-test.sh [KERNEL.efi]
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
OVMF=""
for f in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/OVMF/OVMF.fd; do [ -f "$f" ] && OVMF=$f && break; done
[ -n "$OVMF" ] || { echo "OVMF.fd not found"; exit 2; }
export PATH=$PATH:/sbin:/usr/sbin
for t in qemu-system-x86_64 mformat mcopy socat python3; do command -v $t >/dev/null || { echo "$t is needed"; exit 2; }; done
W=$(mktemp -d)
QPID=""
cleanup() { [ -n "$QPID" ] && kill $QPID 2>/dev/null; rm -rf "$W"; }
trap cleanup EXIT
fail=0

log() { sed 's/\x1b\[[0-9;]*[a-zA-Z]//g' "$W/dbg.log" 2>/dev/null; }
truncate -s 256M "$W/boot.img"; mformat -i "$W/boot.img" -F :: ; mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
qemu-system-x86_64 -machine q35 -m 1G -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw \
    -display none -debugcon file:"$W/dbg.log" -no-reboot -monitor unix:"$W/mon.sock",server,nowait >/dev/null 2>&1 &
QPID=$!

wait_for() {  # TEXT COUNT SECONDS
    for _ in $(seq $(($3 * 2))); do
        [ "$(log | grep -acF -- "$1")" -ge "$2" ] && return 0
        kill -0 $QPID 2>/dev/null || break
        sleep 0.5
    done
    echo "FAIL: no \"$1\" (x$2) within $3 s"; fail=1; return 1
}
keys() { for k in "$@"; do echo "sendkey $k" | socat - UNIX-CONNECT:"$W/mon.sock" >/dev/null; sleep 0.08; done; }
type_text() {
    keys $(python3 - "$1" <<'PY'
import sys
m={' ':'spc','\n':'ret','-':'minus','=':'equal',';':'semicolon','.':'dot','/':'slash',',':'comma',"'":'apostrophe'}
sh={'|':'shift-backslash','"':'shift-apostrophe',':':'shift-semicolon','_':'shift-minus','>':'shift-dot','&':'shift-7','$':'shift-4','(':'shift-9',')':'shift-0','*':'shift-8','%':'shift-5','+':'shift-equal','?':'shift-slash','!':'shift-1'}
print(' '.join('shift-'+c.lower() if c.isupper() else c if c.isalnum() else m.get(c) or sh[c] for c in sys.argv[1]))
PY
)
}
expect() { log | grep -aqF -- "$1" || { echo "FAIL: expected \"$1\""; fail=1; }; }
expect_re() { log | grep -aqE -- "$1" || { echo "FAIL: expected /$1/"; fail=1; }; }
count() { local n; n=$(log | grep -acF -- "$1"); [ "$n" = "$2" ] || { echo "FAIL: \"$1\" $n times, expected $2"; fail=1; }; }
lines() { log | grep -ac "^L=" ; }
PROMPT="rustux:/root > "

if ! wait_for "$PROMPT" 1 180; then exit 1; fi
sleep 3

echo "== sleep 300, Ctrl+Z"
type_text "sleep 300"$'\n'; sleep 2; keys ctrl-z
wait_for "[1]+  Stopped                 sleep 300" 1 10
type_text "echo S=\$?; jobs; echo J-DONE-\$((6*7))"$'\n'
wait_for "J-DONE-42" 1 20
expect "S=148"
expect_re "^\[1\]\+  Stopped +sleep 300"

echo "== a loop, stopped, bg, fg, Ctrl+C"
type_text "sh -c 'while true; do echo L=\$\$; sleep 1; done'"$'\n'
sleep 4; keys ctrl-z
wait_for "[2]+  Stopped" 1 10
sleep 2; a=$(lines); sleep 5; b=$(lines)
echo "lines while stopped: $a, then $b"
[ $((b - a)) -le 1 ] || { echo "FAIL: the stopped loop went on ($a -> $b lines)"; fail=1; }
type_text "bg"$'\n'
wait_for "[2]+ sh -c" 1 10
sleep 5; c=$(lines)
echo "lines after bg: $c"
[ $((c - b)) -ge 3 ] || { echo "FAIL: bg: the loop did not go on ($b -> $c lines)"; fail=1; }
type_text "fg %2"$'\n'; sleep 3; keys ctrl-c; sleep 2
d=$(lines); sleep 3; e=$(lines)
[ "$d" = "$e" ] || { echo "FAIL: fg, Ctrl+C: the loop did not end ($d -> $e lines)"; fail=1; }
type_text "jobs; echo K-DONE-\$((6*7))"$'\n'
wait_for "K-DONE-42" 1 20
count "[2]+  Stopped" 1
log | sed -n '/fg %2/,/K-DONE-42/p' | grep -aq "Running" && { echo "FAIL: the loop is still listed"; fail=1; }

echo "== two jobs, fg %1 keeps its number"
type_text "sleep 400"$'\n'; sleep 2; keys ctrl-z
wait_for "[2]+  Stopped                 sleep 400" 1 10
type_text "fg %1"$'\n'; sleep 2; keys ctrl-z
wait_for "[1]+  Stopped                 sleep 300" 2 10
type_text "fg %1"$'\n'; sleep 2; keys ctrl-c; sleep 1
type_text "jobs; echo M-DONE-\$((6*7))"$'\n'
wait_for "M-DONE-42" 1 20
log | sed -n '/fg %1/,$p' | tail -6 | grep -aE "^\[[12]\]" > "$W/jobs.txt"
cat "$W/jobs.txt"
grep -q "^\[2\]+  Stopped .*sleep 400" "$W/jobs.txt" && ! grep -q "sleep 300" "$W/jobs.txt" || { echo "FAIL: jobs after fg %1 and Ctrl+C: [2] alone"; fail=1; }

echo "== Ctrl+Z at the prompt"
keys ctrl-z; sleep 1
type_text "sleep 2; echo AFTER-\$((6*7))"$'\n'
wait_for "AFTER-42" 1 15
count "[3]+  Stopped" 0

echo "== kill -STOP, -CONT"
type_text "sleep 50 & kill -STOP \$!; echo R1=\$?; kill -CONT \$!; echo R2=\$?"$'\n'
wait_for "R2=" 1 15
expect "R1=0"
expect "R2=0"

echo "== sigtest (the signals' own checks, with SIGSTOP and SIGCONT now taken)"
type_text "sigtest 2>&1 | tail -1"$'\n'
wait_for "sigtest: all checks passed" 1 60

[ $fail = 0 ] && echo "run-jobs-test: all checks passed"
exit $fail

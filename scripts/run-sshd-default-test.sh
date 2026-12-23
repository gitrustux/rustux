#!/bin/bash
# sshd's defaults (2026-12-23, docs/NETWORK.md "SSH", docs/TESTS.md): on
# for the Server edition, off for the Desktop. QEMU x86-64, the live
# system, two boots:
#   1. multi-user (the Server's boot): sshd enabled and running; with
#      /var/lib/rustica/edition "desktop" (an installed Desktop's text
#      console) disabled;
#   2. "desktop" (graphical, the Desktop's boot), on the text console
#      (Ctrl+Alt+F1): the desktop running, sshd disabled and not started;
#      `svc enable sshd` marks it (/etc/svc/enabled/sshd, no disabled
#      mark) and it starts; `svc disable sshd` marks it disabled; with the
#      edition "server" the mark still wins, and without it sshd is
#      enabled.
# (sshd's refusal on aarch64 and riscv64: run-arm64-test.sh,
# run-riscv64-test.sh.)
#
#   scripts/run-sshd-default-test.sh [KERNEL.efi]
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
boot() {  # COMMAND-LINE
    [ -n "$QPID" ] && { kill $QPID 2>/dev/null; wait $QPID 2>/dev/null; }
    rm -f "$W/dbg.log" "$W/mon.sock"
    echo "$1" > "$W/cmdline.txt"
    mcopy -o -i "$W/boot.img" "$W/cmdline.txt" ::/EFI/BOOT/cmdline.txt
    qemu-system-x86_64 -machine q35 -m 1G -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw \
    -display none -debugcon file:"$W/dbg.log" -no-reboot -monitor unix:"$W/mon.sock",server,nowait >/dev/null 2>&1 &
    QPID=$!
}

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
st() {  # MARK: the unit's state on one line
    type_text "echo $1 E=\$(svc is-enabled sshd) A=\$(svc is-active sshd) D=\$(svc is-active desktop) M=\$(test -e /etc/svc/enabled/sshd && echo on)\$(test -e /etc/svc/disabled/sshd && echo off). DONE-$1-\$((6*7))"$'\n'
    wait_for "DONE-$1-42" 1 30
    log | grep -aF "DONE-$1-42" | sed 's/ DONE-.*//; s/^.*\($1 E=\)/  \1/' | tail -1
}

echo "== 1. multi-user"
boot "autologin=root"
wait_for "$PROMPT" 1 180 || exit 1
sleep 5
st one
expect "one E=enabled A=running D=inactive M=."
# an installed Desktop booted to its text console: the edition decides
type_text "mkdir -p /var/lib/rustica; echo desktop > /var/lib/rustica/edition; svc reload"$'\n'
st onb
expect "onb E=disabled A=running D=inactive M=."

echo "== 2. desktop"
boot "desktop autologin=root"
wait_for "$PROMPT" 1 240 || exit 1
sleep 20
keys ctrl-alt-f1
sleep 3
st two
expect "two E=disabled A=inactive D=running M=."
type_text "svc enable sshd; svc start sshd; sleep 3"$'\n'
st three
expect "three E=enabled A=running D=running M=on."
type_text "svc disable sshd; svc stop sshd; sleep 2"$'\n'
st four
expect "four E=disabled A=inactive D=running M=off."
# an installed Server booted to the desktop: the edition decides, the
# mark (disabled) still wins
type_text "mkdir -p /var/lib/rustica; echo server > /var/lib/rustica/edition; svc reload"$'\n'
st five
expect "five E=disabled A=inactive D=running M=off."
type_text "rm /etc/svc/disabled/sshd; svc reload"$'\n'
st six
expect "six E=enabled A=inactive D=running M=."

[ $fail = 0 ] && echo "run-sshd-default-test: all checks passed" || echo "run-sshd-default-test: FAILED"
exit $fail

#!/bin/bash
# LB13's test (AI7b, 2026-12-16, docs/LAB.md "AI7b", docs/TESTS.md): the
# IOMMU (AMD-Vi) confining a driver's DMA. QEMU with its amd-iommu and the
# edu device (a DMA engine). edu's self-test ends with a stray DMA: a page
# pinned, unpinned, then written by the device; it says whether the write
# reached memory.
#   boot 1, iommu=on (0.3.0, the owner: every driver confined): the
#     IOMMU on, the network confined and still getting its address; edu
#     confined from the start, bound by hand and restored: its checks pass
#     through pinned pages and the stray write is blocked each time (3)
#   boot 2, no option: the IOMMU found, not turned on; edu bound by hand:
#     "DMA not confined (no IOMMU in use)", the stray write reaches memory
# (QEMU's amd-iommu refuses DMA without logging a page fault, so the
# kernel log's "blocked a DMA write" is for real hardware only.)
# The Lab session (`lab`: the IOMMU on, only the candidate confined, the
# others untranslated; restored, untranslated again) is run-lb12-test.sh's.
# IOMMU=intel (run-lb13-vtd-test.sh, 2026-12-23): the same with QEMU's
# intel-iommu (VT-d, interrupt remapping off): every device passed
# through, and the blocked write is in the kernel log (QEMU records
# VT-d's faults).
#
#   [IOMMU=intel] scripts/run-lb13-test.sh [KERNEL.efi]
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
cleanup() { [ -n "$QPID" ] && kill $QPID 2>/dev/null; [ -n "${LOGDIR:-}" ] && [ -f "$W/dbg.log" ] && cp "$W/dbg.log" "$LOGDIR/last.log"; rm -rf "$W"; }
trap cleanup EXIT
fail=0
IOMMU=${IOMMU:-amd}
case $IOMMU in
    amd) QDEV="-device amd-iommu" ;;
    intel) QDEV="-device intel-iommu,intremap=off${VTD_OPTS:+,$VTD_OPTS}" ;;  # (VTD_OPTS=aw-bits=48: 4-level tables)
    *) echo "IOMMU=amd or intel"; exit 2 ;;
esac

log() { sed 's/\x1b\[[0-9;]*[a-zA-Z]//g' "$W/dbg.log" 2>/dev/null; }
N=0
boot() {  # CMDLINE
    [ -n "$QPID" ] && kill $QPID 2>/dev/null
    [ -n "${LOGDIR:-}" ] && [ -f "$W/dbg.log" ] && N=$((N + 1)) && cp "$W/dbg.log" "$LOGDIR/boot$N.log"
    rm -f "$W/boot.img" "$W/dbg.log" "$W/mon.sock"
    truncate -s 256M "$W/boot.img"; mformat -i "$W/boot.img" -F :: ; mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
    mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
    if [ -n "$1" ]; then echo "$1" > "$W/cmdline.txt"; mcopy -i "$W/boot.img" "$W/cmdline.txt" ::/EFI/BOOT/cmdline.txt; fi
    qemu-system-x86_64 -machine q35 -m 1G -smp 2 -bios "$OVMF" $QDEV \
        -drive file="$W/boot.img",format=raw -netdev user,id=n0 -device virtio-net-pci,netdev=n0 \
        -device edu,dma_mask=0xffffffff,addr=0x6 \
        -display none -debugcon file:"$W/dbg.log" -no-reboot -monitor unix:"$W/mon.sock",server,nowait >/dev/null 2>&1 &
    QPID=$!
}
wait_for() {  # TEXT COUNT SECONDS
    for _ in $(seq $(($3 * 2))); do
        [ "$(log | grep -ac -- "$1")" -ge "$2" ] && return 0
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
sh={'|':'shift-backslash','"':'shift-apostrophe',':':'shift-semicolon','_':'shift-minus','>':'shift-dot','&':'shift-7','$':'shift-4','(':'shift-9',')':'shift-0','*':'shift-8'}
print(' '.join('shift-'+c.lower() if c.isupper() else c if c.isalnum() else m.get(c) or sh[c] for c in sys.argv[1]))
PY
)
}
expect() { log | grep -aqF -- "$1" || { echo "FAIL: expected \"$1\""; fail=1; }; }
count() {  # TEXT N: exactly N lines
    local n; n=$(log | grep -acF -- "$1"); [ "$n" = "$2" ] || { echo "FAIL: \"$1\" $n times, expected $2"; fail=1; }
}
PROMPT="rustux:/root > "

echo "== boot 1: iommu=on: every driver confined"
boot "iommu=on"
if wait_for "$PROMPT" 1 180 && wait_for "edu 00:06.0: status: ready" 1 60; then
    sleep 4
    type_text " ip addr | grep inet; devctl bind 00:06.0 /bin/edu; sleep 6; devctl restore 00:06.0; sleep 6; echo B1-DONE-\$((6*7))"$'\n'
    wait_for "B1-DONE-42" 1 90
fi
log | grep -a "^iommu\|^devmgr\|^edu" | head -12
if [ $IOMMU = amd ]; then
    expect "iommu: AMD-Vi at 0x"
    expect "on: every device untranslated until one is confined"
else
    expect "iommu: VT-d on ("
    expect "every device passed through until one is confined"
    expect "iommu: 00:06.0: blocked a DMA write to 0x"
    count "iommu: VT-d did not complete" 0
fi
expect "inet 10.0.2.15/24"
# (the network's address: 00:03.0 with amd-iommu, 00:02.0 with intel-iommu)
NET=$(log | grep -aoE "^virtio-net [0-9a-f:.]+: status: ready" | head -1 | cut -d' ' -f2)
NET=${NET%:}
expect "iommu: $NET: confined (its DMA reaches only what its driver pins)"
expect "iommu: 00:06.0: confined (its DMA reaches only what its driver pins)"
n=$(log | grep -ac "devmgr: DMA confined by the IOMMU: only the memory the driver pins")
[ "$n" -ge 4 ] || { echo "FAIL: \"DMA confined\" $n times, expected the network and edu three times (4 or more)"; fail=1; }
count "edu: a DMA write to a page no longer pinned: blocked (the IOMMU confines this device)" 3
count "edu: a DMA write to a page no longer pinned: reached memory (not confined)" 0
count "DMA not confined" 0
count "no longer confined" 0
log | grep -aq "  FAIL " && { echo "FAIL: an edu check failed"; log | grep -a "  FAIL "; fail=1; }

echo "== boot 2: no option: found, not turned on"
boot ""
if wait_for "$PROMPT" 1 180 && wait_for "edu 00:06.0: status: ready" 1 60; then
    sleep 4
    type_text "devctl bind 00:06.0 /bin/edu; sleep 6; echo B2-DONE-\$((6*7))"$'\n'
    wait_for "B2-DONE-42" 1 60
fi
log | grep -a "^iommu\|^devmgr\|^edu" | head -6
[ $IOMMU = amd ] && expect "iommu: AMD-Vi found, not turned on" || expect "iommu: VT-d found, not turned on"
expect "devmgr: DMA not confined (no IOMMU in use): the driver can reach all memory"
count "edu: a DMA write to a page no longer pinned: reached memory (not confined)" 2
count "blocked (the IOMMU confines this device)" 0

[ $fail = 0 ] && echo "run-lb13-test: all checks passed ($IOMMU)"
exit $fail

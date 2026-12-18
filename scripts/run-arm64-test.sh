#!/bin/bash
# The aarch64 kernel in QEMU (docs/PORTING.md, 2026-12-17): built for
# aarch64-unknown-uefi, booted on the `virt` machine with EDK2 (AAVMF) from
# a FAT directory, its serial console read. Checks what the port does so
# far: A1 (firmware, ACPI, the debug console, ExitBootServices), A2 (the
# page allocator, the kernel's page tables, the move to KERNEL_VBASE, the
# exception vectors, the heap and their self-tests), A3 (the GIC, version
# 2 and 3 in two boots, and the generic timer: 100 ticks in about 1 s),
# A4 (four CPUs started through PSCI, each one's own timer ticking), A5b
# (the portable kernel's scheduler and system calls: six copies of an EL0
# test program, src/arch/arm64/eltest.c, demand-paged BSS, FP/SIMD state
# kept across preemption and moves between CPUs), A5c (/bin/init from the
# boot image, built by `ARCH=aarch64 userspace/build.sh`: the services,
# PCI through ECAM, a USB keyboard on QEMU's xHCI, the shell; the C test
# programs typed at it through QEMU's monitor, as the x86-64 tests do).
#
# Before it the portable code is compiled for every port
# (scripts/check-ports.sh --quick), so x86-only code cannot creep back.
#
# Needs qemu-system-aarch64 and the AAVMF firmware (Debian/Ubuntu:
# qemu-system-arm qemu-efi-aarch64), clang, lld, the aarch64 libgcc
# (libgcc-13-dev-arm64-cross), socat and python3.
#
# Usage: scripts/run-arm64-test.sh [KERNEL.efi]
set -u
cd "$(dirname "$0")/.." || exit 1
EFI=${1:-target/aarch64-unknown-uefi/release/rustux.efi}
CODE=/usr/share/AAVMF/AAVMF_CODE.no-secboot.fd
VARS=/usr/share/AAVMF/AAVMF_VARS.fd
command -v qemu-system-aarch64 >/dev/null || { echo "run-arm64-test: no qemu-system-aarch64"; exit 2; }
[ -f "$CODE" ] || { echo "run-arm64-test: no AAVMF firmware ($CODE)"; exit 2; }
bash scripts/check-ports.sh --quick || { echo "run-arm64-test: portable code no longer builds for every port"; exit 1; }
if [ "$#" -eq 0 ]; then
  ARCH=aarch64 bash userspace/build.sh >/dev/null 2>&1 || { echo "run-arm64-test: userspace/build.sh failed for aarch64"; exit 1; }
  RUSTC_BOOTSTRAP=1 cargo build --release --bin rustux --features uefi_kernel \
    --target aarch64-unknown-uefi -Zbuild-std=core,alloc,compiler_builtins \
    -Zbuild-std-features=compiler-builtins-mem >/dev/null 2>&1 || { echo "run-arm64-test: the build failed"; exit 1; }
fi
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
mkdir -p "$W/esp/EFI/BOOT"
cp "$EFI" "$W/esp/EFI/BOOT/BOOTAA64.EFI"
cp "$CODE" "$W/code.fd"
cp "$VARS" "$W/vars.fd"
fails=0
check() {
  if printf '%s\n' "$LOG" | grep -qE -- "$1"; then
    echo "  ok   $2"
  else
    echo "  FAIL $2"
    fails=$((fails + 1))
  fi
}
# The C test programs typed at the shell (A5c); each ends "NAME: N passed,
# 0 failed". (fstest and spawntest need /bin/true: Rust's coreutils, not
# built for aarch64 yet.)
TESTS="libctest objtest ipctest threadtest systest smptest"
keys() { # text -> QEMU key names
  python3 - "$1" <<'PY'
import sys
m={' ':'spc','\n':'ret','-':'minus','/':'slash','.':'dot'}
print(' '.join('shift-'+c.lower() if c.isupper() else c if c.isalnum() else m[c] for c in sys.argv[1]))
PY
}
type_line() {
  for k in $(keys "$1"$'\n'); do echo "sendkey $k" | socat - UNIX-CONNECT:"$W/mon" >/dev/null; sleep 0.05; done
}
boot() {
  cp "$VARS" "$W/vars.fd"
  rm -f "$W/mon" "$W/serial.log"
  qemu-system-aarch64 -machine virt,gic-version=$1 -cpu cortex-a72 -smp 4 -m 1024 -nographic \
    -drive if=pflash,format=raw,readonly=on,file="$W/code.fd" \
    -drive if=pflash,format=raw,file="$W/vars.fd" \
    -drive format=raw,file=fat:rw:"$W/esp" -net none -device qemu-xhci -device usb-kbd \
    -monitor unix:"$W/mon",server,nowait -serial file:"$W/serial.log" >/dev/null 2>&1 &
  local q=$!
  local t
  for t in $(seq 120); do grep -aq 'rustux:/root > ' "$W/serial.log" 2>/dev/null && break; sleep 1; done
  for t in $TESTS; do
    type_line "$t"
    local n
    for n in $(seq 60); do grep -aqE "^$t: [0-9]+ passed" "$W/serial.log" && break; sleep 1; done
  done
  echo quit | socat - UNIX-CONNECT:"$W/mon" >/dev/null 2>&1
  sleep 1
  kill $q 2>/dev/null
  wait $q 2>/dev/null
  LOG=$(sed 's/\x1b\[[0-9;]*[A-Za-z]//g' "$W/serial.log" | tr -d '\r')
}
for GV in 3 2; do
echo "== QEMU virt, GICv$GV"
boot $GV
check '^rustux: aarch64, EL1' 'A1: the kernel runs at EL1 under UEFI'
check 'ACPI RSDP 0x0*[1-9a-f]' 'A1: ACPI found'
check 'left the firmware' 'A1: ExitBootServices'
check '^\[MM\] page allocator: [0-9]+ MiB free' 'A2: the page allocator, from the memory map'
check 'kernel page tables on \(TTBR1\)' "A2: the kernel's page tables"
check '^\[MM\] running at 0xffffffff8' 'A2: the kernel runs from KERNEL_VBASE on its own stack'
check 'self-test breakpoint came back' 'A2: the exception vectors'
check 'identity map dropped' "A2: the firmware's identity map dropped"
check '^  ok   heap' 'A2: the heap'
check '^  ok   pages' 'A2: pages allocated and freed'
check '^  ok   direct map' 'A2: the direct map'
check '^  ok   ACPI through' 'A2: ACPI through the direct map'
check "^\\[IRQ\\] GICv$GV" "A3: the GIC found (version $GV)"
check '^\[TIMER\] generic timer at [0-9]+ Hz' 'A3: the generic timer'
check '^  ok   timer: 100 ticks' 'A3: 100 ticks in about a second'
check '^  ok   interrupts: none without a handler \(0 spurious\)' 'A3: no interrupt unhandled or spurious'
check '^\[SMP\] PSCI [0-9]' 'A4: PSCI found'
check '^\[SMP\] CPUs online: 4 of 4' 'A4: four CPUs online'
check "^  ok   every CPU's own timer ticks" "A4: every CPU's own timer ticks"
check '^\[USER\] started /eltest-5' 'A5b: six programs started at EL0'
n=$(printf '%s\n' "$LOG" | grep -cE '^eltest: boot channel [0-9]+, BSS ok, FP ok, ran on [0-9]+ CPUs \(set [0-9]+\), done$')
if [ "$n" -eq 6 ]; then echo "  ok   A5b: all six report BSS ok, FP ok, done"; else echo "  FAIL A5b: $n of six report BSS ok, FP ok, done"; fails=$((fails + 1)); fi
# the CPUs the programs ran on, together: more than one
set_all=0
for v in $(printf '%s\n' "$LOG" | sed -nE 's/^eltest: .*\(set ([0-9]+)\), done$/\1/p'); do set_all=$((set_all | v)); done
cpus=0; for i in 0 1 2 3; do [ $(((set_all >> i) & 1)) -eq 1 ] && cpus=$((cpus + 1)); done
if [ "$cpus" -ge 2 ]; then echo "  ok   A5b: the programs ran on $cpus CPUs"; else echo "  FAIL A5b: the programs ran on $cpus CPU"; fails=$((fails + 1)); fi
check '^\[USER\] all 6 test programs exited' 'A5b: every program exited'
check '^\[USB\]   00:[0-9a-f]+\.[0-9a-f] 1B36:000D xHCI' 'A5c: PCI through ECAM: the xHCI controller'
check '^\[USB\] 1 keyboard' 'A5c: a USB keyboard'
check '^Init process \(PID 1\) starting' 'A5c: /bin/init runs'
check 'rustux:/root > ' 'A5c: init started the services and the shell'
for t in $TESTS; do
  check "^$t: [0-9]+ passed, 0 failed" "A5c: $t typed at the shell passes"
done
if printf '%s\n' "$LOG" | grep -qE 'KERNEL EXCEPTION|PANIC|FATAL|\[FAULT\]|BSS WRONG|FP WRONG|  FAIL '; then
  echo "  FAIL no exception, panic or failed self-test"
  fails=$((fails + 1))
else
  echo "  ok   no exception, panic or failed self-test"
fi
done
if [ $fails -ne 0 ]; then
  printf '%s\n' "$LOG" | grep -a -A60 'Rustux (aarch64)' | head -80
  echo "run-arm64-test: $fails checks failed"
  exit 1
fi
echo "run-arm64-test: all checks passed"

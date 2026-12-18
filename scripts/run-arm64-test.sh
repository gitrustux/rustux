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
# kept across preemption and moves between CPUs, then power-off).
#
# Needs qemu-system-aarch64 and the AAVMF firmware (Debian/Ubuntu:
# qemu-system-arm qemu-efi-aarch64).
#
# Usage: scripts/run-arm64-test.sh [KERNEL.efi]
set -u
cd "$(dirname "$0")/.." || exit 1
EFI=${1:-target/aarch64-unknown-uefi/release/rustux.efi}
CODE=/usr/share/AAVMF/AAVMF_CODE.no-secboot.fd
VARS=/usr/share/AAVMF/AAVMF_VARS.fd
command -v qemu-system-aarch64 >/dev/null || { echo "run-arm64-test: no qemu-system-aarch64"; exit 2; }
[ -f "$CODE" ] || { echo "run-arm64-test: no AAVMF firmware ($CODE)"; exit 2; }
if [ "$#" -eq 0 ]; then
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
boot() {
  cp "$VARS" "$W/vars.fd"
  timeout 60 qemu-system-aarch64 -machine virt,gic-version=$1 -cpu cortex-a72 -smp 4 -m 1024 -nographic \
    -drive if=pflash,format=raw,readonly=on,file="$W/code.fd" \
    -drive if=pflash,format=raw,file="$W/vars.fd" \
    -drive format=raw,file=fat:rw:"$W/esp" -net none > "$W/serial.log" 2>&1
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
check '^\[USER\] all 6 test programs exited: powering off' 'A5b: every program exited; PSCI power-off'
if printf '%s\n' "$LOG" | grep -qE 'KERNEL EXCEPTION|PANIC|FATAL|\[FAULT\]|WRONG|  FAIL '; then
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

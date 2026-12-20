#!/bin/bash
# The riscv64 kernel in QEMU (docs/PORTING.md, the R steps): built for
# targets/riscv64gc-unknown-uefi-elf.json, made a UEFI application by
# scripts/elf2efi.py, booted on the `virt` machine with EDK2 and OpenSBI
# (QEMU's -kernel: the firmware runs it as a UEFI application), its
# serial console read, twice (two harts): with ACPI (QEMU's default) and
# with acpi=off (a device tree). Checks what the port does so far: R1 (the
# firmware's tables, SBI and its debug console, the boot hart, the harts
# and the timebase,
# ExitBootServices, the page allocator, the heap, the clock and the FP
# registers' self-tests, power off through SBI). Also that rboot builds
# for riscv64 and converts (R0); booting it comes with the image (R8).
#
# Before it the portable code is compiled for every port
# (scripts/check-ports.sh --quick), so x86-only code cannot creep back.
#
# Needs qemu-system-riscv64 (Debian/Ubuntu: qemu-system-misc) and EDK2's
# RISC-V firmware (qemu-efi-riscv64), python3.
#
# Usage: scripts/run-riscv64-test.sh [KERNEL.efi]
set -u
cd "$(dirname "$0")/.." || exit 1
T=$PWD/targets/riscv64gc-unknown-uefi-elf.json
ELF=target/riscv64gc-unknown-uefi-elf/release/rustux
EFI=${1:-$ELF.efi}
FW=${RISCV64_FIRMWARE:-/usr/share/qemu-efi-riscv64}
CODE=$FW/RISCV_VIRT_CODE.fd
VARS=$FW/RISCV_VIRT_VARS.fd
command -v qemu-system-riscv64 >/dev/null || { echo "run-riscv64-test: no qemu-system-riscv64"; exit 2; }
bash scripts/check-ports.sh --quick || { echo "run-riscv64-test: portable code no longer builds for every port"; exit 1; }
BUILD=(--release --target "$T" -Zbuild-std=core,alloc,compiler_builtins -Zbuild-std-features=compiler-builtins-mem)
fails=0
if [ "$#" -eq 0 ]; then
  RUSTC_BOOTSTRAP=1 cargo build "${BUILD[@]}" --bin rustux --features uefi_kernel >/dev/null 2>&1 \
    || { echo "run-riscv64-test: the kernel's build failed"; exit 1; }
  python3 scripts/elf2efi.py "$ELF" "$EFI" || { echo "run-riscv64-test: elf2efi failed"; exit 1; }
  # R0: the boot manager builds for riscv64 and converts
  if (cd rboot && RUSTC_BOOTSTRAP=1 cargo build "${BUILD[@]}" >/dev/null 2>&1) \
    && python3 scripts/elf2efi.py rboot/target/riscv64gc-unknown-uefi-elf/release/rboot \
         rboot/target/riscv64gc-unknown-uefi-elf/release/rboot.efi; then
    echo "  ok   rboot builds for riscv64 (BOOTRISCV64.EFI)"
  else
    echo "  FAIL rboot builds for riscv64 (BOOTRISCV64.EFI)"
    fails=$((fails + 1))
  fi
fi
[ -f "$CODE" ] || { echo "run-riscv64-test: no RISC-V UEFI firmware ($CODE; Debian/Ubuntu: qemu-efi-riscv64)"; exit 2; }
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
check() {
  if printf '%s\n' "$LOG" | grep -qE -- "$1"; then
    echo "  ok   $2"
  else
    echo "  FAIL $2"
    fails=$((fails + 1))
  fi
}
LOGS=""
# (OpenSBI starts on whichever hart wins its lottery: the boot hart is
# 0 or 1.) Two boots, two harts: with ACPI (QEMU's default: EDK2 then gives ACPI
# and no device tree) and with acpi=off (a device tree, as most boards)
boot() { # NAME MACHINE WHERE: the firmware tables the kernel must find
  local name=$1 machine=$2 where=$3
  echo "--- boot: $name"
  cp "$VARS" "$W/vars.fd"
  # Sv39 harts without Svadu, as the likely first board's (the
  # VisionFive 2's U74: no Sv48, A and D not set by the hardware)
  timeout 120 qemu-system-riscv64 -M "$machine" -cpu rv64,sv48=off,svadu=off -m 1G -smp 2 -nographic -no-reboot \
    -drive if=pflash,format=raw,unit=0,readonly=on,file="$CODE" \
    -drive if=pflash,format=raw,unit=1,file="$W/vars.fd" \
    -kernel "$EFI" -serial file:"$W/serial-$name.log" -monitor none >/dev/null 2>&1
  LOG=$(tr -d '\r\0' <"$W/serial-$name.log")
  LOGS+="--- $name"$'\n'"$LOG"$'\n'
  check 'Rustux \(riscv64\): starting' "the firmware runs the kernel (a UEFI application made by elf2efi)"
  check 'rustux: riscv64, SBI [0-9]+\.[0-9]+ .*debug console: (DBCN|legacy)' "SBI: its version and the debug console"
  if [ "$where" = acpi ]; then
    check 'ACPI RSDP 0x0*[1-9a-f][0-9a-f]*' "ACPI from UEFI's configuration table"
    check 'boot hart [01] \(EFI boot protocol\), 2 harts \(ACPI MADT\), timebase 10000000 Hz \(ACPI RHCT\)' "the boot hart, the harts and the timebase from ACPI"
  else
    check 'device tree 0x[0-9a-f]+ \([0-9]+ bytes, kept\)' "the device tree from UEFI's configuration table"
    check 'boot hart [01] \(EFI boot protocol\), 2 harts \(device tree\), timebase 10000000 Hz \(device tree\)' "the boot hart, the harts and the timebase from the device tree"
  fi
  check 'left the firmware \(ExitBootServices\)' "ExitBootServices"
  check '\[MM\] page allocator: [1-9][0-9]* MiB free' "the page allocator from the memory map"
  check '\[MM\] kernel page tables on \(satp: Sv39\): RAM mapped at 0xffffffc000000000 \([1-9][0-9]* ranges\), devices at 0xffffffe000000000' "R2: the kernel's page tables, Sv39 (the direct map, the device window)"
  check '\[MM\] kernel image relocated to 0xffffffff80000000' "R2: the image relocated to KERNEL_VBASE"
  check '\[MM\] running at 0xffffffff8[0-9a-f]{7} on the kernel stack' "R2: running high, on the kernel stack"
  check '\[MM\] firmware identity map dropped' "R2: the identity map dropped"
  check '\[MM\] heap: 32 MiB at 0xffffffc0' "the kernel heap (in the direct map)"
  check '  ok   heap: a 10 000-entry Vec' "self-test: the heap"
  check '  ok   pages: allocated and freed' "self-test: pages"
  check '  ok   clock: 50 ms by the time CSR' "self-test: the clock"
  check '  ok   FP registers: saved and restored' "self-test: the FP registers"
  check '  ok   the kernel runs at KERNEL_VBASE' "self-test: the kernel runs high"
  check '  ok   the image is mapped high, its load address no more' "self-test: the image's mappings"
  check '  ok   a page through the direct map and the device window' "self-test: the device window"
  check '  ok   a user address space: map, protect, unmap' "self-test: a user address space"
  check '  ok   a user address space.s tables freed' "self-test: its tables freed"
  check '\[R2\] done: powering off' "R2 done, power off asked"
  if printf '%s\n' "$LOG" | grep -qE 'FAIL|PANIC|FATAL|TRAP'; then
    echo "  FAIL no failures, panics or fatal errors in the log"
    fails=$((fails + 1))
  fi
}
boot acpi virt acpi
boot devicetree virt,acpi=off fdt
LOG=$LOGS
if [ "$fails" -ne 0 ]; then
  echo "--- serial log (last 40 lines)"
  printf '%s\n' "$LOG" | tail -40
  echo "run-riscv64-test: $fails failed"
  exit 1
fi
echo "run-riscv64-test: all passed"

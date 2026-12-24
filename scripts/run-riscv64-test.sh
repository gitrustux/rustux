#!/bin/bash
# The riscv64 kernel in QEMU (docs/PORTING.md, the R steps): built for
# targets/riscv64gc-unknown-uefi-elf.json, made a UEFI application by
# scripts/elf2efi.py, booted on the `virt` machine with EDK2 and OpenSBI
# (QEMU's -kernel: the firmware runs it as a UEFI application), its
# serial console read, three times (four Sv39 harts without Svadu, as
# the VisionFive 2's): with ACPI (QEMU's default), with acpi=off (a device
# tree), and with a device tree and no Sstc. Checks what the port does so
# far: R1 (the firmware's tables, SBI and its debug console, the boot hart,
# the harts and the timebase, ExitBootServices, the page allocator, the
# heap, the clock and the FP registers' self-tests), R2 (Sv39 page tables,
# the kernel high, user address spaces), R3 (traps, the tick, the PLIC),
# R4 (the other harts, IPIs, remote TLB flushes), R5 (six test programs
# in U-mode, then /bin/init from the boot image to the shell's prompt;
# the programs from ARCH=riscv64 userspace/build.sh), R6 so far (PCI:
# a virtio disk and network card, an NVMe disk (behind a PCIe root port,
# as on a board) and an AHCI (SATA) disk (behind a PCI bridge, at device
# 2: its pin swizzled), all on their wired interrupts through the PLIC; a USB keyboard on
# xHCI, polled on the tick as on the other ports, typed on through
# QEMU's monitor; commands typed on the serial terminal, by the UART's interrupt:
# lsblk, ip addr and ping (netd, a Rust program, on virtio-net), every
# service running, the command tests (runtests, with the Rust programs
# from ARCH=riscv64 build-rust.sh; faults as signals), mkfs.ext2 and
# fsck.ext2 on the disk; the NVMe disk read, the SATA disk written, read
# back, made ext2 and checked), R8 (the firmware's runtime services:
# efibootmgr reads and writes its variables; a live image as release.sh
# makes it: build-live-image.sh with a split_image kernel, rboot as
# BOOTRISCV64.EFI, its menu's server entry, the system image read from
# beside the kernel, the shell).
# Also that rboot builds for riscv64 and converts (R0); booting it comes
# with the image (R8).
#
# Before it the portable code is compiled for every port
# (scripts/check-ports.sh --quick), so x86-only code cannot creep back.
#
# Needs qemu-system-riscv64 (Debian/Ubuntu: qemu-system-misc) and EDK2's
# RISC-V firmware (qemu-efi-riscv64), python3, socat.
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
command -v socat >/dev/null || { echo "run-riscv64-test: no socat"; exit 2; }
bash scripts/check-ports.sh --quick || { echo "run-riscv64-test: portable code no longer builds for every port"; exit 1; }
BUILD=(--release --target "$T" -Zbuild-std=core,alloc,compiler_builtins -Zbuild-std-features=compiler-builtins-mem)
fails=0
if [ "$#" -eq 0 ]; then
  # (the C programs rebuilt first, as the aarch64 test does: the kernel
  # embeds them, and a stale threadtest failed runtests, 2026-12-24)
  ARCH=riscv64 bash userspace/build.sh >/dev/null 2>&1 || { echo "run-riscv64-test: userspace/build.sh failed for riscv64"; exit 1; }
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
# The kernel never uses gp (it is the program's: the trap entry saves and
# restores it, a new program starts with 0): no gp-relative code from
# linker relaxation, no __global_pointer$. Its only uses are the trap
# frame's save and restore and the new program's zero.
if [ -f "$ELF" ] && command -v llvm-objdump >/dev/null; then
  gp=$(llvm-objdump -d --no-show-raw-insn "$ELF" | grep -E '[[:space:]](gp,|.*[(, ]gp\b)' | grep -vE '[[:space:]](sd[[:space:]]+gp, 0x10\(sp\)|ld[[:space:]]+gp, 0x10\(sp\)|li[[:space:]]+gp, 0x0)$')
  if [ -z "$gp" ] && ! llvm-objdump -t "$ELF" | grep -q '__global_pointer\$'; then
    echo "  ok   the kernel does not use gp (only the trap frame's save and restore)"
  else
    echo "  FAIL the kernel uses gp:"; printf '%s\n' "$gp" | head -5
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
# The command tests typed in the device-tree boots: all but cxx (libc++ is
# not built for riscv64)
RUNTESTS_SKIP="cxx"
RUNTESTS=$(cd files/usr/share/tests && for f in *.sh; do n=${f%.sh}; [[ " $RUNTESTS_SKIP " == *" $n "* ]] || printf '%s ' "$n"; done)
# (OpenSBI starts on whichever hart wins its lottery: the boot hart is
# any of the four.) With ACPI (QEMU's default: EDK2 then gives ACPI and
# no device tree) and with acpi=off (a device tree, as most boards)
boot() { # NAME MACHINE WHERE [CPU-OPTIONS]: the firmware tables the kernel must find
  local name=$1 machine=$2 where=$3 cpuopt=${4:-}
  echo "--- boot: $name"
  cp "$VARS" "$W/vars.fd"
  # Sv39 harts without Svadu, as the likely first board's (the
  # VisionFive 2's U74: no Sv48, A and D not set by the hardware)
  # (in the background: the kernel runs until stopped. Up to 180 s for
  # the shell's prompt, or a failure; with a device tree, commands typed
  # on the serial terminal (a socket); then this QEMU is stopped.) A
  # virtio disk and network card on PCI (R6)
  local log="$W/serial-$name.log" sock="$W/serial-$name.sock" mon="$W/monitor-$name.sock" pid t
  # (the command tests' disk: disks.sh checks it, as vda and nvme0n1;
  # snapshot=on keeps it as made, so mkfs.ext2 below writes to the
  # snapshot. An empty SATA disk on QEMU's ich9-ahci)
  [ -f "$W/disk.img" ] || python3 scripts/make-test-disk.py make "$W/disk.img" >/dev/null
  rm -f "$W/sata.img"; truncate -s 64M "$W/sata.img"
  qemu-system-riscv64 -M "$machine" -cpu rv64,sv48=off,svadu=off$cpuopt -m 1G -smp 4 -nographic -no-reboot \
    -drive if=pflash,format=raw,unit=0,readonly=on,file="$CODE" \
    -drive if=pflash,format=raw,unit=1,file="$W/vars.fd" \
    -drive file="$W/disk.img",if=none,id=d0,format=raw,snapshot=on -device virtio-blk-pci,drive=d0 \
    -netdev user,id=n0 -device virtio-net-pci,netdev=n0 \
    -device pcie-root-port,id=rp1,chassis=1,addr=5 \
    -drive file="$W/disk.img",if=none,id=nv,format=raw,snapshot=on,file.locking=off -device nvme,drive=nv,serial=rustux,bus=rp1 \
    -device pci-bridge,id=br1,chassis_nr=2,addr=6 \
    -drive file="$W/sata.img",if=none,id=sa,format=raw -device ich9-ahci,id=ahci,bus=br1,addr=2 -device ide-hd,drive=sa,bus=ahci.0 \
    -device qemu-xhci,id=xhci -device usb-kbd,bus=xhci.0 \
    -chardev socket,id=c0,path="$sock",server=on,wait=off,logfile="$log" -serial chardev:c0 \
    -kernel "$EFI" -monitor unix:"$mon",server,nowait </dev/null >/dev/null 2>&1 &
  pid=$!
  for t in $(seq 180); do
    grep -aqE 'rustux.*:.*/root.* > |PANIC|FATAL|KERNEL EXCEPTION|\[TRAP\] early' "$log" 2>/dev/null && break
    kill -0 "$pid" 2>/dev/null || break
    sleep 1
  done
  sleep 2
  if [ "$where" != acpi ] && grep -aqE 'rustux.*:.*/root.* > ' "$log"; then
    # Commands typed on the serial terminal one at a time, each once the
    # shell's prompt is back (or SECONDS pass): typed earlier, the
    # characters would go to the program still running (runtests' tests
    # read the terminal)
    local mark
    typed() { # SECONDS COMMAND [WHAT ENDS IT: a pattern; the prompt]
      mark=$(wc -c <"$log")
      printf '%s\r' "$2" | socat - UNIX-CONNECT:"$sock" >/dev/null 2>&1
      for t in $(seq $(($1 * 5))); do tail -c +"$mark" "$log" | grep -aqE "${3:-rustux.*:.*/root.* > }" && break; sleep 0.2; done
    }
    # a command typed on the USB keyboard (QEMU's sendkey, key by key)
    local k
    for k in e c h o spc u s b minus k e y b o a r d minus o k ret; do
      printf 'sendkey %s\n' "$k" | socat - UNIX-CONNECT:"$mon" >/dev/null 2>&1; sleep 0.1
    done
    sleep 2
    # (the disk drivers ready first: the prompt may come before them)
    for t in $(seq 60); do
      grep -aqE '^ahci .*status: ready' "$log" && grep -aqE '^nvme .*status: ready' "$log" && break
      sleep 1
    done
    typed 10 'echo typed-on-the-serial-terminal'
    typed 20 'lsblk'
    typed 20 'ip addr'
    typed 30 'ping -c 3 10.0.2.2'
    typed 20 'echo failed-services: $(svc list | tr -s " " | cut -d" " -f1,2 | grep -v "^sshd " | grep -c " failed$")'
    # sshd refuses to run until the random numbers are strong enough for keys
    typed 20 'svc status sshd'
    typed 20 'logs -u sshd'
    typed 20 'efibootmgr -t 4; efibootmgr | head -1'
    typed 60 'echo nvme-md5: $(blk read nvme0n1 -n 4194304 | md5sum)'
    typed 60 'seq 1 30000 > /tmp/a; blk write sata0 < /tmp/a; echo sata-written'
    typed 60 'test "$(blk read sata0 -n $(wc -c < /tmp/a) | md5sum)" = "$(md5sum < /tmp/a)" && echo sata-read-back'
    typed 120 'mkfs.ext2 /dev/sata0 > /dev/null && echo sata-mkfs-done'
    typed 120 'fsck.ext2 /dev/sata0 && echo sata-fsck-done'
    # the command tests (as the aarch64 test: all but cxx), up to 25 min
    typed 1500 "runtests -v $RUNTESTS" '^runtests: [0-9]+ passed'
    sleep 2
    # then a filesystem made on the whole disk (-I: it has partitions;
    # the snapshot) and checked
    typed 120 'mkfs.ext2 -I /dev/vda && echo mkfs-done'
    typed 120 'fsck.ext2 /dev/vda && echo fsck-done'
  fi
  sleep 1
  kill "$pid" 2>/dev/null
  wait "$pid" 2>/dev/null
  LOG=$(sed 's/\x1b\[[0-9;]*[A-Za-z]//g' "$log" | tr -d '\r\0')
  LOGS+="--- $name"$'\n'"$LOG"$'\n'
  # each boot's console, for a look after a failure (LOGDIR: where; not
  # TMPDIR, which makes the sockets' paths too long for QEMU when long)
  cp "$log" "${LOGDIR:-/tmp}/run-riscv64-test-$name.log" 2>/dev/null
  check 'Rustux \(riscv64\): starting' "the firmware runs the kernel (a UEFI application made by elf2efi)"
  check 'rustux: riscv64, SBI [0-9]+\.[0-9]+ .*debug console: (DBCN|legacy)' "SBI: its version and the debug console"
  if [ "$where" = acpi ]; then
    check 'ACPI RSDP 0x0*[1-9a-f][0-9a-f]*' "ACPI from UEFI's configuration table"
    check 'boot hart [0-3] \(EFI boot protocol\), 4 harts \(ACPI MADT\), timebase 10000000 Hz \(ACPI RHCT\)' "the boot hart, the harts and the timebase from ACPI"
  else
    check 'device tree 0x[0-9a-f]+ \([0-9]+ bytes, kept\)' "the device tree from UEFI's configuration table"
    check 'boot hart [0-3] \(EFI boot protocol\), 4 harts \(device tree\), timebase 10000000 Hz \(device tree\)' "the boot hart, the harts and the timebase from the device tree"
  fi
  check 'left the firmware \(ExitBootServices\)' "ExitBootServices"
  check '\[EFI\] runtime services at kernel addresses' "R8: the firmware's runtime services at kernel addresses (SetVirtualAddressMap)"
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
  check '\[TRAP\] trap entry installed' "R3: the trap entry"
  if [ "$where" = acpi ]; then
    # (QEMU 8.2's MADT describes no PLIC: 9.0 added it)
    if printf '%s\n' "$LOG" | grep -q 'no PLIC in the device tree or the MADT: no device interrupts'; then
      echo "  --   no PLIC in QEMU's ACPI tables (QEMU before 9.0): device interrupts not tested with ACPI"
    else
      check '\[IRQ\] PLIC at 0x0*c000000 \(ACPI MADT\), [1-9][0-9]* sources; hart [0-3]: context [0-9]+' "R3: the PLIC and the boot hart's context from ACPI"
      check '  ok   the UART.s interrupt \(source [0-9]+\) through the PLIC' "self-test: a device's interrupt through the PLIC"
    fi
  else
    check '\[IRQ\] PLIC at 0x0*c000000 \(device tree\), [1-9][0-9]* sources; hart [0-3]: context [0-9]+' "R3: the PLIC and the boot hart's context from the device tree"
  fi
  if [ -n "$cpuopt" ]; then
    check '\[TIMER\] 100 ticks a second, armed by SBI TIME' "R3: the tick through SBI TIME (no Sstc)"
  else
    check '\[TIMER\] 100 ticks a second, armed by stimecmp \(Sstc\)' "R3: the tick through stimecmp (Sstc)"
  fi
  check '  ok   a breakpoint: trapped, stepped over' "self-test: a breakpoint through the trap entry"
  check '  ok   timer: 100 ticks in [0-9]+ ms' "self-test: 100 ticks in a second"
  [ "$where" = acpi ] || check '  ok   the UART.s interrupt \(source [0-9]+\) through the PLIC' "self-test: a device's interrupt through the PLIC"
  check '  ok   interrupts: none without a handler' "self-test: no interrupt without a handler"
  check '\[SMP\] CPUs online: 4 of 4 \(SBI HSM\)' "R4: the other harts started (SBI HSM)"
  check '  ok   every hart the firmware lists is online' "self-test: every hart online"
  check '  ok   every CPU.s own timer ticks' "self-test: every CPU's own tick"
  check '  ok   an IPI to every other CPU' "self-test: IPIs"
  check '  ok   a TLB flush on every hart' "self-test: a remote TLB flush"
  check '^\[USER\] started /eltest-5' "R5: six programs started in U-mode"
  check '^eltest: hello from U-mode' "R5: a program's system call (ecall)"
  local n set_all cpus v i
  n=$(printf '%s\n' "$LOG" | grep -cE '^eltest: boot channel [0-9]+, BSS ok, FP ok, ran on [0-9]+ CPUs \(set [0-9]+\), done$')
  if [ "$n" -eq 6 ]; then echo "  ok   R5: all six report BSS ok (demand paging), FP ok (kept across preemption), done"; else echo "  FAIL R5: $n of six report BSS ok, FP ok, done"; fails=$((fails + 1)); fi
  # the CPUs the programs ran on, together: more than one
  set_all=0
  for v in $(printf '%s\n' "$LOG" | sed -nE 's/^eltest: .*\(set ([0-9]+)\), done$/\1/p'); do set_all=$((set_all | v)); done
  cpus=0; for i in 0 1 2 3; do [ $(((set_all >> i) & 1)) -eq 1 ] && cpus=$((cpus + 1)); done
  if [ "$cpus" -ge 2 ]; then echo "  ok   R5: the programs ran on $cpus CPUs"; else echo "  FAIL R5: the programs ran on $cpus CPU"; fails=$((fails + 1)); fi
  check '^\[USER\] all 6 test programs exited' "R5: every program exited"
  check '\[PMM\] .*\(and [0-9]+ MiB of boot services memory held\)' "boot services memory held from the start"
  check '\[MM\] boot services memory: [1-9][0-9]* KiB given to the page allocator \([1-9][0-9]* ranges\), [0-9]+ KiB kept' "boot services memory released before init (bootmem.rs)"
  check '^\[INIT\] init started' "R5: /bin/init from the boot image"
  check '^Init process \(PID 1\) starting' "R5: init runs"
  check 'Welcome to Rustica OS' "R5: the shell started (fsd, the programs from /bin through it)"
  check 'rustux.*:.*/root.* > ' "R5: the shell's prompt"
  if [ "$where" = acpi ]; then
    # (QEMU 8.2's ACPI tables for riscv64 have no MCFG and no SPCR: 9.0
    # added them. With an MCFG the drivers would poll: no wired
    # interrupts without the device tree's interrupt-map, no MSI without
    # the IMSIC)
    if printf '%s\n' "$LOG" | grep -q '^\[PCI\] no PCI host'; then
      echo "  --   no MCFG in QEMU's ACPI tables (QEMU before 9.0): PCI not tested with ACPI"
    else
      check '\[PCI\] ECAM at 0x0*30000000, buses 0-255 \(ACPI MCFG' "R6: PCI from ACPI's MCFG"
      check 'virtio-blk 00:0[0-9a-f]\.0: [0-9]+ sectors, interrupts: none \(polled\)' "R6: the virtio disk (polled: no INTx routing from ACPI)"
      check 'virtio-net 00:0[0-9a-f]\.0: .*, link up \(polling\)' "R6: the virtio network card (polled)"
    fi
  else
    check '\[PCI\] ECAM at 0x0*30000000, buses 0-255 \(device tree' "R6: PCI from the device tree (an MCFG made for it)"
    check 'virtio-blk 00:0[0-9a-f]\.0: [0-9]+ sectors, interrupts: INTx' "R6: the virtio disk on its wired interrupt (PLIC, by the interrupt-map)"
    check 'virtio-net 00:0[0-9a-f]\.0: .*, link up \(INTx\)' "R6: the virtio network card on its wired interrupt"
    check '\[INPUT\] serial console: UART at 0x0*10000000, PLIC source 10' "R6: the serial console's input by the UART's interrupt"
    check '^typed-on-the-serial-terminal$' "R6: a command typed on the serial terminal ran"
    check '\[USB\] 1 keyboard and 0 pointing devices ready on 1 controller' "R6: the USB keyboard on QEMU's xHCI (the kernel's driver)"
    check '^usb-keyboard-ok$' "R6: a command typed on the USB keyboard ran"
    check '^vda +0 +[0-9]+M +0 disk' "R6: lsblk lists the virtio disk"
    check 'inet 10\.0\.2\.15/24 .*eth0' "R6: netd: eth0 has its address (DHCP over virtio-net, Rust programs)"
    check '^3 packets transmitted, 3 received' "R6: ping the gateway: 3 replies"
    check '^failed-services: 0$' "R6: no service failed (svc list) but sshd, which refuses to run"
    check 'Reason: it refused to run \(code 78' "sshd refused to run, not restarted (svc status)"
    check 'sshd: not started: on riscv64 .*no host key was made' "sshd says why: the random numbers (Zkr not read yet), no host key made"
    n=$(printf '%s\n' "$LOG" | grep -c 'sshd .*restarting it')
    if [ "$n" = 0 ]; then echo "  ok   sshd was not started again"; else echo "  FAIL sshd was started again ($n times)"; fails=$((fails + 1)); fi
    check '^Timeout: 4 seconds' "R8: efibootmgr writes a firmware variable and reads it back"
    check 'nvme 01:00\.0: interrupts: INTx' "R6: the NVMe disk behind a PCIe root port on its wired interrupt"
    check "^nvme-md5: $(head -c 4194304 "$W/disk.img" | md5sum | cut -d' ' -f1) " "R6: the NVMe disk's first 4 MiB read are the host's"
    check 'ahci 02:02\.0: AHCI [0-9.]+, [0-9]+ ports .*, INTx$' "R6: the AHCI controller behind a PCI bridge on its wired interrupt (the pin swizzled)"
    check 'ahci 02:02\.0: port 0: QEMU HARDDISK, 64 MiB .* as sata0' "R6: the SATA disk found"
    check '^sata-read-back$' "R6: the SATA disk written and read back (md5)"
    check '^sata-mkfs-done$' "R6: mkfs.ext2 on the SATA disk"
    check '^sata-fsck-done$' "R6: fsck.ext2 finds it clean"
    check '^runtests: [0-9]+ passed, 0 failed' "R6: the command tests (runtests, all but $RUNTESTS_SKIP: the Rust programs, faults as signals)"
    check '^mkfs-done$' "R6: mkfs.ext2 on the virtio disk (writes by interrupt)"
    check '^fsck-done$' "R6: fsck.ext2 finds it clean (reads by interrupt)"
    # (a driver whose interrupt never came falls back to polling, and says so)
    if printf '%s\n' "$LOG" | grep -qE 'no interrupt for 10 s|polling from now on'; then
      echo "  FAIL R6: every interrupt came (a driver fell back to polling)"
      fails=$((fails + 1))
    else
      echo "  ok   R6: every interrupt came (no driver fell back to polling)"
    fi
  fi
  if printf '%s\n' "$LOG" | grep -qE '^init: .*(cannot|failed)'; then
    echo "  FAIL init started all its services:"; printf '%s\n' "$LOG" | grep -E '^init: .*(cannot|failed)' | head -5 | sed 's/^/        /'
    fails=$((fails + 1))
  fi
  # (vmtest and sigtest fault on purpose: their programs' faults are theirs)
  if printf '%s\n' "$LOG" | grep -E 'FAIL|PANIC|FATAL|\[TRAP\] early|KERNEL EXCEPTION|\[FAULT\]' | grep -qvE '^\[FAULT\] user program (vmtest|sigtest): '; then
    echo "  FAIL no failures, panics or fatal errors in the log"
    fails=$((fails + 1))
  fi
}
boot acpi virt acpi
boot devicetree virt,acpi=off fdt
# no Sstc, as the U74: the tick through SBI TIME
boot devicetree-nosstc virt,acpi=off fdt ,sstc=off
# R8: a live image as release.sh makes it (build-live-image.sh): a
# split_image kernel, its system.img beside it, rboot as BOOTRISCV64.EFI,
# the system packages; booted from a virtio disk, the menu's server entry
# (2) chosen on the serial terminal
if [ "$#" -eq 0 ]; then
  echo "--- boot: live image"
  SPLIT=target/split-riscv64
  R=$SPLIT/riscv64gc-unknown-uefi-elf/release
  if RUSTC_BOOTSTRAP=1 cargo build "${BUILD[@]}" --target-dir "$SPLIT" --bin rustux --features "uefi_kernel split_image" >/dev/null 2>&1 \
     && python3 scripts/elf2efi.py "$R/rustux" "$R/rustux.efi" >/dev/null \
     && KERNEL="$R/rustux.efi" RUSTUX_ARCH=riscv64 RUSTUX_VERSION=0.0.1 PKG_VERSION=0.0.1 OUTPUT_DIR="$W/live" ./build-live-image.sh >/dev/null 2>&1; then
    log="$W/serial-live.log" sock="$W/serial-live.sock"
    cp "$VARS" "$W/vars.fd"
    qemu-system-riscv64 -M virt,acpi=off -cpu rv64,sv48=off,svadu=off -m 1G -smp 4 -nographic -no-reboot \
      -drive if=pflash,format=raw,unit=0,readonly=on,file="$CODE" -drive if=pflash,format=raw,unit=1,file="$W/vars.fd" \
      -drive file="$W/live/rustica-live-riscv64-0.0.1.img",format=raw,if=none,id=boot,snapshot=on -device virtio-blk-pci,drive=boot \
      -chardev socket,id=c0,path="$sock",server=on,wait=off,logfile="$log" -serial chardev:c0 -monitor none </dev/null >/dev/null 2>&1 &
    pid=$!
    for t in $(seq 120); do grep -aq 'R U S T I C A' "$log" 2>/dev/null && break; sleep 1; done
    sleep 2
    printf '2' | socat - UNIX-CONNECT:"$sock" >/dev/null 2>&1
    for t in $(seq 180); do grep -aqE 'rustux.*:.*/root.* > |PANIC|EXCEPTION' "$log" 2>/dev/null && break; sleep 1; done
    kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
    LOG=$(sed 's/\x1b\[[0-9;]*[A-Za-z]//g' "$log" | tr -d '\r\0')
    LOGS+="--- live image"$'\n'"$LOG"$'\n'
    check 'Try Rustica Server' "R8: the firmware starts rboot (BOOTRISCV64.EFI), its menu"
    check 'rboot: booting rustica ' "R8: the server entry chosen (2, on the serial terminal)"
    check '\[INIT\] boot image from bootfs=' "R8: the split kernel reads its system image from beside it"
    check 'rustux.*:.*/root.* > ' "R8: the image's system reaches the shell"
    if printf '%s\n' "$LOG" | grep -qE 'PANIC|FATAL|KERNEL EXCEPTION'; then echo "  FAIL R8: no panic"; fails=$((fails + 1)); fi
  else
    echo "  FAIL R8: the split kernel or the live image did not build"
    fails=$((fails + 1))
  fi
fi
LOG=$LOGS
if [ "$fails" -ne 0 ]; then
  echo "--- serial log (last 40 lines)"
  printf '%s\n' "$LOG" | tail -40
  echo "run-riscv64-test: $fails failed"
  exit 1
fi
echo "run-riscv64-test: all passed"

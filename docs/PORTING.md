# Porting Rustux to other architectures

Rustux runs on x86-64 today. The next architectures are **aarch64**
(first in QEMU's `virt` machine, then real boards) and **riscv64**. This
page says what is ready for them, the rules that keep it ready, and what
a port still has to do.

## What is ready

### The C library

Everything the library needs from the CPU is in one header per
architecture, `userspace/libc/include/rustux/arch/ARCH.h`, picked by
`<rustux/arch.h>`:

| | x86-64 | aarch64 | riscv64 |
|---|---|---|---|
| `rx_syscall()` | `int 0x80`: number in `rax`, arguments `rdi rsi rdx r10 r8 r9`, result `rax` | `svc #0`: number in `x8`, arguments `x0`–`x5`, result `x0` | `ecall`: number in `a7`, arguments `a0`–`a5`, result `a0` |
| `rx_arch_thread_pointer()` (the thread's `struct __pthread`) | `fs:0` | `tpidr_el0` | `tp` |
| `rx_arch_cycles()` | `rdtsc` | `cntvct_el0` | `rdtime` |
| `rx_arch_hw_random()` | `rdrand` | none yet (returns 0) | none yet (returns 0) |
| `rx_arch_barrier()` (DMA) | `mfence` | `dmb sy` | `fence iorw, iorw` |
| `rx_cpu_relax()` | `pause` | `yield` | `nop` |
| I/O ports (`rx_inb()` ...) | yes, `RX_ARCH_HAS_PORT_IO` | none | none |

`docs/SYSCALL.md` has the full calling conventions. Every architecture
keeps all registers but the result unchanged across a system call.

A new thread starts in `__thread_entry`, a few instructions in
`userspace/libc/src/arch/ARCH.c` that pass the thread to `__thread_start()`
in C. `string.c` uses `rep movsb`/`stosb` on x86-64 and plain loops
elsewhere. `math.c` uses the x87 unit on x86-64 and plain C elsewhere
(`log`, `exp`, `pow`, `fmod`, `sin`, `cos`, `atan2`, within about 3 units
in the last place; testable on x86 with `-DRX_PORTABLE_MATH`).
`userspace/build.sh` builds `libc/src/arch/x86_64.c`; a port's build
takes its own.

### The Rust programs

No Rust program has assembly. They make system calls through the C
library's `__rx_syscall(n, a, b, c, d, e, f)` (`rpg`, `netd`, the System
Monitor), so the instruction is written once per architecture, in C. All
of them (and the toolkit, the desktop, the apps, FoxDen) pass `cargo
check` for `aarch64-unknown-linux-musl` and `riscv64gc-unknown-linux-musl`.

### The C programs

All build for aarch64 and riscv64 except `ps2kbd` (the PS/2 controller is
a PC device): `userspace/X86-ONLY`. `devmgr` reaches PCI through ECAM
there (I/O port configuration is x86-only); `drvtest` skips its I/O port
check; `smptest`'s register test uses the FP registers of each
architecture.

### Packages and FoxDen

`rpg` knows `x86_64`, `aarch64` and `riscv64` (`ARCHS` in
`userspace/rust/rpg/src/control.rs`); a package is for one of them or
`all`. A repository has an index for each, so a computer of any
architecture finds its own (an empty one lists the packages for `all`).
A computer installs only its own architecture's packages. Apps are
built for x86-64 only for now: `scripts/build-outside-app.sh` and the
foxden-apps checks accept `Architecture: x86_64`; when a port runs, the
apps repository builds each app once per architecture.

### The kernel

The kernel calls the CPU through `crate::arch::cpu` (`src/arch/cpu.rs`):
interrupts on and off, waiting and halting, the fault address, the page
table root, the FPU save area, the user thread pointer and the debug
console. On x86-64 that is `src/arch/amd64/cpu.rs`; a port adds its own
file and one `pub use` line. `src/arch/arm64` is the aarch64 port (below);
`src/arch/riscv64` the start of riscv64's (R1, below).

User memory is copied by `crate::arch::usercopy` (`src/arch/usercopy.rs`,
0.3.0): a small copy routine per architecture, and `fixup(pc)`, which
each architecture's exception handler asks for a fault in kernel mode
(x86-64's page and protection faults, aarch64's data aborts at EL1,
riscv64's load and store faults in S-mode): in the copy, the handler
resumes at its failure exit and the syscall fails instead of the machine
stopping. A port adds the routine (a leaf: every load and store between
`rx_user_copy` and `rx_user_copy_end`) and the handler's three lines.

## The rules

These are checked, so the work above stays done:

- **No assembly in the kernel outside `src/arch`.** `build.rs` counts
  `asm!` and `global_asm!` in every other file and fails the build on one
  more than `src/arch/NOT-YET-MOVED` allows. That list holds what is left
  (main.rs's stack switch and interrupt stubs, process/run.rs's user entry
  and context switch, the PS/2 driver); its numbers may only go down.
- **No assembly in the Rust programs**, and **every C program builds for
  aarch64 and riscv64** unless `userspace/X86-ONLY` lists it:
  `scripts/check-ports.sh` (in the regression run; `--quick` skips Rust).
- New CPU-specific code goes in `src/arch/amd64` (kernel) or
  `rustux/arch/x86_64.h` / `libc/src/arch/x86_64.c` (library), behind a
  portable name, with the other architectures' versions or an `#error`
  that names what is missing.

## aarch64: where it is (2026-12-17)

`src/arch/arm64/kmain.rs` boots a UEFI application on QEMU's `virt`
machine (EDK2/AAVMF); `scripts/run-arm64-test.sh` checks it (GICv3 and
GICv2, four CPUs). Build: `cargo build --release --bin rustux --features
uefi_kernel --target aarch64-unknown-uefi` with `-Zbuild-std` as for
x86-64.

- **A1** the firmware, ACPI (`arm64/acpi.rs`: SPCR, MADT, GTDT, FADT), the
  PL011 debug console, ExitBootServices.
- **A2** the portable page allocator (`mm::pmm`) from the UEFI map;
  `arm64/mmu.rs`: TTBR1 with the x86-64 layout (direct map of RAM only,
  device window, the image moved to `KERNEL_VBASE` by its PE relocations),
  the firmware's identity map dropped; `arm64/exceptions.rs`: the vectors
  and a full register frame; the portable heap.
- **A3** `arm64/gic.rs` (GICv2 and v3) and `arm64/timer.rs` (CNTV, 100 Hz).
- **A4** `arm64/smp.rs`: the other CPUs through PSCI CPU_ON.
- **A5a** the portable kernel (scheduler, processes, kernel objects,
  system calls, drivers) builds for aarch64: its x86 uses went behind
  `arch::{cpu, mmu, percpu, smp, platform, context}`, which re-export
  `amd64` or `arm64`. `arm64/context.rs`: the stack switch (x19–x30, TTBR0
  with a local TLB flush; no ASIDs yet) and the first entry to EL0;
  `arm64/mmu.rs`: user page tables, taking the x86 flag bits the generic
  code uses (writable, user, no-execute, cache) and writing AP/UXN/PXN/nG
  and the attribute index, with I-cache sync for executable pages. Still
  x86-only: `interrupt`, `acpi`, `init`.
- **A5b** programs at EL0: `svc #0` (number in x8, arguments x0–x5,
  result x0) goes to the portable `syscall_dispatch`; user page faults to
  the address space's `fault_in` (demand paging, copy on write); an IRQ
  taken from EL0 may preempt. The exception frame keeps q0–q31,
  FPCR/FPSR on every entry (the kernel uses SIMD). The test,
  `src/arch/eltest.c` (no libc, built by `build.rs` with clang), runs six
  copies on four CPUs: BSS demand-paged, FP results kept across
  preemption and moves between CPUs; after the last exit the kernel powers
  off through PSCI. Two lessons: CPUs started by PSCI have FP/SIMD off
  (CPACR_EL1) until the trampoline enables it, and the firmware's TCR
  T0SZ is not 48 bits, so the kernel sets the user half's size itself.
- **A5c** the C library and the C programs for aarch64: `ARCH=aarch64
  userspace/build.sh` (clang, lld, the cross libgcc; output in
  `userspace/build/aarch64/`, not committed), which `build.rs` puts in an
  aarch64 kernel's boot image. After the test programs the kernel starts
  `/bin/init` as on x86-64; the services, `devmgr` (PCI through ECAM from
  ACPI's MCFG), the drivers it finds (virtio-blk) and the shell run. The
  kernel's own PCI access (`drivers/usb/pci.rs`) uses ECAM off x86-64,
  mapping a bus at a time and following bridges, so QEMU's xHCI and a
  USB keyboard work, polled on CPU 0's tick. `libctest`, `objtest`,
  `ipctest`, `threadtest`, `systest` and `smptest` pass. What it took:
  - `<rustux/arch.h>` gained the ELF machine, the first stack pointer
    (16-byte aligned off x86-64, in the kernel's loader too) and the TLS
    layout: aarch64 is variant I (thread pointer, 16 reserved bytes,
    then the TLS block), so the control block sits below the thread
    pointer (`__self`, `__tp_of` in libc.h).
  - The kernel lets programs read the virtual counter (CNTKCTL_EL1),
    reads UEFI's clock at boot, and masks interrupts before every
    exception return: an idle CPU's `wfi` had left them on, and an
    interrupt between the ELR/SPSR writes and `eret` sent a thread to a
    kernel address (`smptest` found it).
  - `free()` read the block's size class after overwriting it with the
    free-list link: on x86-64 (heap below 4 GiB) every freed block went
    to the 32-byte list, wasting space; on aarch64 (heap above 4 GiB)
    blocks were handed out overlapping. Fixed for both.
  - clang found what gcc's `-w` hid in the musl files (an alias macro not
    included, aliases of functions removed); atomics are built inline
    (`-mno-outline-atomics`: libgcc's ask Linux's getauxval).
- **A5d** the Rust programs: `ARCH=aarch64 userspace/build-rust.sh`
  (`aarch64-unknown-linux-musl`, `rxld.sh` with ld.lld) builds every
  package but the browser, `servotest` and `jstest` (C++ through the
  libcxx and mozjs ports, not yet built for aarch64). It took musl's
  aarch64 ABI in the C library's headers (docs/RUST.md "Other
  architectures": `struct stat`, four `O_*` flags, the syscall numbers
  std uses, `<fenv.h>`), `__getauxval`, and the scripts of
  `userspace/bin/` (runtests) in an aarch64 boot image. The command tests
  pass but three: `cxx` (libc++), `devices` (edu's MSI) and `signals`
  (faults as signals).
- **A6a** device interrupts: `arch::msi` (`prepare`, `release`) behind
  `kobj::interrupt`'s MSI slots. x86-64 keeps its local APIC message;
  aarch64 (`arm64/msi.rs`) uses the MSI controller the MADT names: a
  GICv2m frame (each slot one of its SPIs, edge-triggered) or a GICv3 ITS
  (each slot an LPI: the redistributor's LPI tables, the ITS's device and
  collection tables and command queue, MAPD per device, MAPTI per slot).
  `interrupt_create` with MSI takes the device's PCI requester ID (devmgr
  passes it), which the ITS translates by; the ID is taken as the ITS
  device ID, as QEMU's IORT maps it (reading IORT for boards that map
  otherwise: later). `edu` passes (MSI and DMA) through both; the storage
  and network drivers get MSI-X the same way instead of polling. GICv2
  SPIs had been left in group 1, which GICv2's CPU interface was not
  enabled for: no SPI could reach a CPU until this step found it.
- **A6b** faults as signals: `arm64/uexc.rs` hands a fault demand paging
  does not resolve to the entry `exception_entry` set, with every register
  (the SIMD ones too) in a frame below the stack; `exception_return`
  takes them back. The C library's part moved behind three hooks per
  architecture (`__rx_fault_signal`, `__rx_fault_to_context`,
  `__rx_context_to_fault` in `arch/*.c`; `RX_ARCH_FAULT_SIGNALS`), with
  aarch64's `ucontext_t` as musl's (`mcontext_t` with `regs`, `sp`, `pc`,
  `pstate`, an FPSIMD record). `sigtest` passes on both (its checks named
  for any architecture; x86-64's division by zero, which aarch64 does not
  trap, tagged and left out of `signals.out`). The command tests now pass
  on aarch64 but `cxx`.
- **A7a** the desktop: the kernel reads its command line from UEFI's load
  options (QEMU's `-append` with `-kernel`) and passes it to init, as on
  x86-64; with `desktop`, the session runs on virtio-gpu-pci. A machine
  whose firmware leaves no framebuffer (aarch64's QEMU virt; x86-64 with
  virtio-gpu-pci alone) had no display claim to give the driver, so the
  kernel counted the text console as shown and the input service sent
  every key there, none to the desktop: `display_claim` with neither info
  nor VMO now gives the claim alone, which devmgr hands such a driver.
  `ARCH=aarch64 scripts/run-desktop-test.sh` passes (28 checks).
- **A7b** an image: rboot builds for aarch64 (`cd rboot && cargo build
  --release --target aarch64-unknown-uefi`, with `-Zbuild-std` as the
  kernel); its x86-only debug port output and the Linux loaders' names
  (`shimaa64.efi`, `grubaa64.efi`, `systemd-bootaa64.efi`) follow the
  architecture. `RUSTUX_ARCH=arm64 build-live-image.sh` makes
  `rustica-live-arm64-VERSION.img` (rboot as `\EFI\BOOT\BOOTAA64.EFI`,
  the kernel in `\EFI\Rustica`, the same menu), with the system packages
  since A8. The firmware,
  rboot's menu, the entry's kernel and options, the desktop: checked by
  `run-arm64-test.sh` (an mtools image) and by hand with the menu. Released
  only with `scripts/release.sh --arm64` (A8), a preview until an aarch64
  image has run on a real board.
- **A8** installing, and packages per architecture:
  - `make-system-packages.sh` with `RUSTUX_ARCH=arm64` makes the aarch64
    image, rboot and metapackage (`Architecture: aarch64`; the editions
    stay `all`); `build-live-image.sh` puts them on the arm64 medium.
  - `publish-repo.sh --arm64` publishes them beside the x86-64 ones under
    the same version, one pool, one signed `Release`, an index per
    architecture (its check: `rpg update` as this computer sees it, and
    each other index counted from its file). `release.sh --arm64` (off
    unless given; the toolchain checked first) builds the aarch64
    programs, rboot and kernel, publishes them, and makes
    `testing/arm64/rustica-live-arm64-V.img`, a preview line on the page.
  - `rustica-install` takes the fallback program (`BOOTAA64.EFI`), the
    Linux loaders' names and the medium's packages from the architecture
    it is built for (another architecture's package is skipped).
  - UEFI runtime services on aarch64 (`efi.rs`, the same code as x86-64):
    the runtime regions are mapped into the device window by
    `mmu::map_firmware` (the direct map is not executable there; code
    executable and writable, as SetVirtualAddressMap relocates it), before
    the firmware's identity map goes. `efibootmgr` and the installer's
    firmware entry work; `noefi` skips them as on x86-64.
  - rboot's log goes to the firmware's serial port (Serial I/O, opened
    shared) where x86-64 uses QEMU's debug port.
  - `crash=boot` and `panic=N` (restart after N seconds through PSCI) as
    on x86-64; inputd no longer starts the PS/2 driver off x86-64.
  - `ARCH=aarch64 scripts/run-install-test.sh` (`PARTS=` picks parts):
    every part passes: the NVMe install from the menu, the disk booting
    alone, upgrades, boot counting and the fall back after three failed
    starts, a replace from the live session, alongside a stand-in
    Windows (its files unchanged), a power cut, a too-small EFI
    partition refused; `e2fsck` clean.
  - Found on the way, both architectures: the kernel (over 100 MB) no
    longer fits the 100 MiB EFI partition Windows' installer makes on
    most disks, so alongside is refused there (as it says, before writing
    anything); the test's Windows has 300 MiB now. INSTALL.md "Not done".
  - Also both architectures: two FAT driver fixes (FS.md: cached copies
    of sectors dropped when their clusters are freed, zeroed or written
    directly; a dirty sector whose write-back fails is kept, the request
    failing with EIO). Parked, not fixed: an upgrade's 160 MB image on the
    EFI partition is sometimes not found when rpg sets its permissions
    right after writing it (about 1 run in 3 of `run-install-test.sh`
    A2; transient: the file is there and removable a moment later, the
    filesystem is clean; rpg stops with "nothing was changed", a retry
    works; its errors now name the step). Found 2026-12-18: every FAT
    write walked the file's cluster chain from its start (quadratic;
    FS.md); fixed, a 168 MB copy takes 33 s instead of 399 s (ext4: 34 s),
    `run-fat-test.sh` finishes in 75 s (it never did within its 10
    minutes), and 12 upgrade-like rounds (write, chmod, read back, rename,
    remove; 2 GB) show no failure. The transient "not found" has not come
    back since; its window was those minutes-long writes.
  - Next: the boot partition (XBOOTLDR) architecture: kernels, system
    images and entries off the EFI partition (BOOT.md, to come).
- **A9 (next)** the ports (libc++, then the browser's) for aarch64; the
  apps' packages for aarch64 (FoxDen: each app built per architecture);
  INTx from ACPI's `_PRT` and IORT; the text
  console on a machine without a firmware framebuffer (Ctrl+Alt+F1 turns
  the screen off there: the console takes the keys, its text goes to the
  serial port only, as the kernel's console has no framebuffer to draw
  into; virtio-gpu could give it one).

Shared names the port added: `arch::types` (PAddr, VAddr, PAGE_SIZE,
RxStatus, RxResult) and `arch::mmu` (phys_to_virt, virt_to_phys); the
x86-64 boot flow moved from `src/main.rs` to `src/arch/amd64/kmain.rs`.

## riscv64: where it is (2026-12-20)

The plan follows aarch64's steps, on QEMU's `virt` machine with EDK2
(RISC-V UEFI, on OpenSBI) first, then boards with UEFI (U-Boot's or
EDK2's). Machines describe themselves with a device tree (EDK2 on `virt`
gives ACPI too). The kernel runs in S-mode; what M-mode does (the timer,
other harts, power off) is asked of the firmware through SBI.

- **R0 the toolchain** (done). Rust has no riscv64 UEFI target and LLVM
  cannot write RISC-V COFF, so a riscv64 UEFI program is linked as a
  static-PIE ELF with `targets/riscv64gc-unknown-uefi-elf.json` (the
  bare-metal target's ISA, RV64GC, lp64d; PIC, linked at 0x1000 with its
  relocations applied in place) and made a PE32+ by
  `scripts/elf2efi.py` (machine 0x5064, subsystem 10, one section per
  segment, `.reloc` DIR64 from R_RISCV_RELATIVE; reproducible), as EDK2's
  GenFw and systemd's elf2efi do. rboot builds this way
  (`BOOTRISCV64.EFI`; the Linux loaders' names end in `riscv64`):

      cd rboot && cargo build --release \
        --target ../targets/riscv64gc-unknown-uefi-elf.json \
        -Zbuild-std=core,alloc,compiler_builtins \
        -Zbuild-std-features=compiler-builtins-mem
      python3 ../scripts/elf2efi.py \
        target/riscv64gc-unknown-uefi-elf/release/rboot \
        target/riscv64gc-unknown-uefi-elf/release/rboot.efi

  The kernel the same way, from the top: `cargo build --release --bin
  rustux --features uefi_kernel --target
  targets/riscv64gc-unknown-uefi-elf.json` with the same `-Z` options,
  then `elf2efi.py target/riscv64gc-unknown-uefi-elf/release/rustux
  ….efi`. The target has `os` "none" (rustc allows "uefi" only with
  Windows-like PE linking); the uefi crate does not depend on it.
- **R1 the boot** (done 2026-12-20: boots on QEMU 8.2's `virt` with
  EDK2 2024.02 and OpenSBI 1.3). `src/arch/riscv64/kmain.rs`:
  SBI's version and the debug console (`sbi.rs`: DBCN's write_byte, or
  the legacy console byte), the firmware's tables: the device tree from
  UEFI's configuration table copied before ExitBootServices (`fdt.rs`:
  properties by path, the harts), or ACPI (`acpi.rs`: RHCT's timebase,
  MADT's RINTC entries; EDK2 on QEMU's `virt` gives ACPI and no device
  tree unless `acpi=off`), the boot hart from EFI's RISC-V boot protocol
  (else the tree's `/chosen boot-hartid`; OpenSBI may boot on any hart,
  so CPU 0 is not always hart 0), the timebase (`timer.rs` reads the
  `time` CSR), the command line, ExitBootServices, the page
  allocator and the heap through the firmware's identity map, self-tests
  (heap, pages, the clock, the FP registers), power off through SBI SRST.
  The facades (`cpu`, `percpu`, `platform`, `smp`, `mmu`, `context`,
  `msi`) have riscv64 versions, so the whole portable kernel builds for
  riscv64; what later steps bring fails clearly until then (user page
  tables return "page tables come with step R2", the context switch
  panics "threads come with step R5", MSI is "not supported"). In the
  kernel `tp` holds the CPU's number; a program's `tp` and the kernel
  stack for traps are per-CPU fields the trap entry will use (R5). The
  kernel is built with the D extension, so `sstatus.FS` is turned on
  first; `FpuArea::restore` tells the compiler every FP register changes
  (the self-test found a value kept in one across it). `build.rs` takes a non-x86 kernel's programs from
  `userspace/build/ARCH/bin` (it took aarch64's for any non-x86 kernel);
  riscv64 builds without them until R5. Test:
  `scripts/run-riscv64-test.sh` (builds both, converts both, boots the
  kernel with `-kernel` on two harts, with ACPI and with a device tree;
  needs `qemu-efi-riscv64`, exits 2 without it). rboot itself is not
  booted on riscv64 yet (R8, with an image).
- **R2** page tables (done 2026-12-20; the owner's decision: **Sv39**
  is the baseline, as the likely first board, the StarFive VisionFive 2
  (JH7110, SiFive U74 cores), has Sv39 only; no board is chosen yet).
  The virtual memory layout is a per-architecture setting: each
  `arch/*/mmu.rs` gives its own `HHDM_BASE`, `MMIO_BASE`, `KERNEL_VBASE`
  and `USER_TOP`, and the portable code takes the user top from there
  (`vmar::ROOT_END`, the syscall checks), not from x86-64's 48 bits.
  riscv64's (`src/arch/riscv64/mmu.rs`): user space below
  `0x40_0000_0000`, the kernel half from `0xffff_ffc0_0000_0000` with
  the direct map there (128 GiB), the device window at
  `0xffff_ffe0_0000_0000` (64 GiB), the image at `0xffff_ffff_8000_0000`
  (moved there by its PE relocations, on a stack of its own, as on
  aarch64). riscv64 has one `satp` for both halves, so the kernel's root
  entries are all made at boot (a table under each one of the window and
  the image) and never change; each process's root copies them. Until
  the kernel runs high its root maps RAM at its physical addresses too
  (the firmware's identity map is gone once `satp` changes); that half
  is cleared afterwards. Leaves always have A and D set (the U74 has no
  Svadu: a clear bit faults); Svpbmt's memory types only where the ISA
  string (the device tree's, or ACPI RHCT's) has it. `sstatus.SUM` is
  on: the kernel reads user memory directly, as on x86-64 without SMAP.
  User page tables take the x86 flag bits as on aarch64. Until R3 a trap
  reports scause, stval and sepc and powers off. Tested on QEMU's `virt`
  with `-cpu rv64,sv48=off,svadu=off` (Sv39 only, no Svadu, as the U74),
  so the tests match real boards; with `svpbmt=on` by hand. The device
  tree (`-machine virt,acpi=off`) is the configuration that counts, as
  the first board's: its PLIC, timebase and harts; the ACPI boot checks
  only that ACPI's tables are read (its PLIC path is untested). Sv48 on
  boards that have it: later (a second layout, chosen at boot).
- **R3** traps and the timer (done 2026-12-20): `src/arch/riscv64/trap.rs`,
  one `stvec` entry for exceptions and interrupts that saves every
  register (x1-x31, sepc, sstatus, the FP registers: 528 bytes, the
  kernel's own code uses FP) on the kernel stack and calls the handler,
  which may change the frame; the return `sret`s. The hart does not
  switch stacks: while a program runs `sscratch` holds its CPU's `Cpu`
  (`percpu.rs`, `repr(C)`), in the kernel 0, so a trap from U-mode
  swaps it with `tp`, takes `Cpu::kernel_sp` and keeps the program's `sp`
  and `tp` in the frame; the return to U-mode puts them back (this half
  is used from R5). The tick, every 10 ms: Sstc's `stimecmp` where the
  ISA string has `sstc`, else SBI TIME (the U74 has no Sstc);
  `scounteren.TM` lets programs read `time`. The PLIC
  (`src/arch/riscv64/plic.rs`) from the device tree (`riscv,plic0`, each
  hart's S-mode context from `interrupts-extended`: on the JH7110 hart 0
  has none) or ACPI's MADT (the PLIC structure and the RINTCs' external
  interrupt controller IDs); every source to the boot hart for now. QEMU
  8.2's MADT has RINTCs only (9.0 added the PLIC, APLIC and IMSIC
  structures), so under ACPI there the kernel runs without device
  interrupts (drivers poll) and the MADT path is untested. The AIA's
  APLIC and IMSIC: with MSI (R6).
- **R4** the other harts (done 2026-12-20): `src/arch/riscv64/smp.rs`
  starts each hart the device tree or the MADT lists with SBI HSM's
  `hart_start`: it comes up in S-mode with paging off at the physical
  address of `rx_secondary_entry`, loads a root with the kernel's half
  and RAM at its physical addresses (`mmu::identity_root`), turns FP and
  SUM on, jumps high on its own stack, loads the kernel's root, and sets
  up its trap entry, PLIC context and tick. Wake-ups are SBI IPIs;
  `tlb_shootdown` flushes the other online harts with SBI RFENCE (every
  entry: no ASIDs yet), which returns once they are done.
- **R5** U-mode (done 2026-12-20): `ecall` (number in a7,
  arguments a0-a5, result a0, as `rustux/arch/riscv64.h` makes them; sepc
  moved past it first, so a fork's copy of the frame returns there) to
  `syscall_dispatch`; page faults (causes 12, 13, 15) to `fault_in`, any
  other exception ends the program; an interrupt from U-mode may preempt.
  `src/arch/riscv64/context.rs`: the switch keeps ra, s0-s11 and fs0-fs11
  and loads the next root into satp; a new thread enters U-mode through
  `rustux_enter_user` (fresh registers), a forked one returns through the
  trap exit. A program's `tp` is the thread pointer the kernel keeps for
  it (the C library sets it with the REGISTER_FS property; the scheduler
  puts it in `Cpu::user_tp`, and every return to U-mode writes it into
  the frame); its `gp` is its own, saved and restored with the frame.
  The kernel never uses gp (no gp relaxation: lld does it only with
  `--relax-gp`; the test checks the binary). The first test program,
  `src/arch/eltest.c` (shared with aarch64; built by `build.rs` with
  clang), runs six copies on four harts: system calls, a BSS paged in on
  demand, FP kept across preemption, all CPUs used, exit. Then
  `/bin/init` from the boot image built in (with the root resource, the
  kernel input channel and the boot image's VMO, as on the other ports),
  which starts fsd, devmgr, logd, authd and the rest, and the shell's
  prompt comes. The C programs: `ARCH=riscv64 userspace/build.sh` (clang
  and lld as aarch64, the cross libgcc: `libgcc-13-dev-riscv64-cross`)
  into `build/riscv64/`; the C library's riscv64 `_start` and
  `__thread_entry` set gp from a weak `__global_pointer$` (0 without it;
  for programs linked with GNU ld, which relaxes to gp). The end of user
  space is `RX_ARCH_USER_TOP` in `<rustux/arch/*.h>`, the kernel's
  `USER_TOP` (the stack goes below it). Not yet: faults delivered to a
  program's handler (exception_entry: `RX_ARCH_FAULT_SIGNALS` is 0).
- **R6** devices and the Rust programs (third part done 2026-12-20), by interrupt, not polled,
  as on the first board (`-machine virt,acpi=off`: the device tree's
  PLIC, timer and harts). PCI through ECAM: the device tree's
  `pci-host-ecam-generic`, for which the kernel makes an MCFG
  (`src/arch/riscv64/pci.rs`), so the kernel's PCI code and devmgr find it
  as on the other ports; or ACPI's MCFG (QEMU 8.2's riscv64 ACPI tables
  have none: 9.0 added it, as the PLIC; untested). No MSI without the
  AIA, so PCI devices interrupt by their pin (INTx): the kernel finds the
  PLIC source in the host's `interrupt-map` (behind bridges, as a
  board's PCIe root port, the pin swizzled at each; no `_PRT` with
  ACPI) and gives a level-triggered interrupt object
  (`RX_INTERRUPT_PCI_INTX`, `arch::intx`). Sources are shared (QEMU's
  four, a root port's one): when one fires, each device asserting it has
  its pin turned off (PCI 2.3's Interrupt Status, Interrupt Disable)
  until its driver's ack, and only its object fires, so an idle driver
  holds up no other (the first design masked the source until every
  object on it had been acked: an idle NVMe driver starved virtio-blk on
  the same source). A device without Interrupt Status: the source masked
  (its priority 0) until all have acked. devmgr gives INTx to a driver that asks for it
  (`RX_DEV_IRQ_OR_INTX`: virtio-blk and virtio-net, which read the ISR
  register before the ack, nvme and ahci; DRIVERS.md). The serial console takes input:
  the UART's receive interrupt (`src/arch/riscv64/uart.rs`: a 16550, or
  the JH7110's DesignWare UART, untested) sends what is typed as text
  records over the kernel input channel (INPUT.md), so commands can be
  typed on the board's serial terminal. The Rust programs:
  `ARCH=riscv64 build-rust.sh` (RUST.md: riscv64's open flags, its
  `<fenv.h>`, the linker's small-data sections, `-z norelro`): netd,
  sshd, coreutils, tools and the apps (not the browser, jstest and
  servotest: the ports are x86-64's). Faults as signals
  (`src/arch/riscv64/uexc.rs`, the C library's trampoline;
  SYSCALL.md "Exceptions"). The command tests (runtests, all but cxx:
  libc++ is not built for riscv64) pass, with the network (DHCP, ping)
  on virtio-net. NVMe and AHCI disks work on INTx (the
  test reads the NVMe disk and writes, reads back, formats and checks a
  SATA disk). USB keyboards and mice: the kernel's xHCI driver, polled
  on CPU 0's tick as on x86-64 and aarch64 (the test types on QEMU's
  usb-kbd). Still to do: xHCI by interrupt (on every port: the driver is
  polled by design, USB's state touched from the tick alone), MSI through the IMSIC (QEMU's
  `aia=aplic-imsic`; the JH7110 has none: its PCIe bridge has an MSI
  controller of its own, not driven yet), and DMA on the JH7110, whose peripherals are not cache
  coherent (QEMU's are).
- **R7** the desktop (done 2026-12-20): nothing to change but the test.
  `ARCH=riscv64 scripts/run-desktop-test.sh` passes its 28 checks on
  virtio-gpu-pci with a USB keyboard and tablet (the kernel's xHCI
  driver, R6), on `virt,acpi=off`: the session, the launcher, windows,
  notifications, logging out and in, the lock screen, the console
  (Ctrl+Alt+F1). Untested: a board's display. The JH7110's is not
  virtio-gpu; the firmware's GOP framebuffer is the first step there
  (done 2026-12-20, below).
- **R8** the image (done 2026-12-20): rboot as
  `\EFI\BOOT\BOOTRISCV64.EFI` on a live image
  (`RUSTUX_ARCH=riscv64 build-live-image.sh`), the split kernel
  (`split_image`: `system.img` from beside it, or `bootfs=`, as on
  x86-64), the firmware's runtime services after ExitBootServices
  (`SetVirtualAddressMap`, `efibootmgr`; `noefi` skips them), packages
  for riscv64 (`make-system-packages.sh`, `publish-repo.sh --riscv64`),
  the installer (`rustica-install`: `BOOTRISCV64.EFI`, the riscv64
  kernel package), and `release.sh --riscv64` (the programs, rboot and
  both kernels built for the target file and converted by elf2efi; the
  image into `testing/riscv64/`, made with the first one). Tests:
  `run-riscv64-test.sh` boots such an image through rboot's menu, and
  `ARCH=riscv64 run-install-test.sh` passes all its parts (A1-H) on
  `virt,acpi=off`. EDK2's RISC-V firmware has no USB keyboard driver,
  so rboot's menu (and the firmware's) is used on the serial terminal
  there; a board's firmware (U-Boot's UEFI on the VisionFive 2) is
  untested.
- **The firmware's framebuffer on aarch64 and riscv64** (done
  2026-12-20): x86-64's GOP code (the mode by `video=` or the screen's
  EDID, the outputs logged as `[gop]`, the framebuffer recorded for
  `display_claim`) moved from its kmain to `src/bootfb.rs`, which every
  architecture calls before ExitBootServices. aarch64 and riscv64 map
  the framebuffer into the device window for the kernel's text console
  with `mmu::map_wc`: Normal non-cacheable on aarch64 (the firmware's
  MAIR index for it, or a free index claimed once its identity map is
  gone; Device memory would fault on the console's unaligned copies),
  Svpbmt's NC on riscv64 (without Svpbmt the platform's attributes
  decide). The display service maps it write-combining as on x86-64
  (the same portable cache policy). Tests: QEMU's `ramfb` with each
  firmware: the console (boot messages, the shell) on the screen, and
  `GPU=ramfb run-desktop-test.sh`'s 28 checks on both. Untested: a
  board's firmware framebuffer (U-Boot's GOP on the VisionFive 2), and
  a framebuffer whose display engine does not snoop caches (the
  direct map still maps a RAM framebuffer cacheable beside the
  non-cacheable mapping; nothing writes it through the direct map).

## What a port still has to do

In the order of the aarch64 step:

1. **Build the kernel for the target.** `cargo check --target
   aarch64-unknown-uefi` stops at the `x86_64` crate today (39 errors, all
   inside it): make it a dependency for x86-64 only and put `arch::amd64`
   and its users behind `#[cfg(target_arch = "x86_64")]`.
2. **Move what `NOT-YET-MOVED` lists** behind `arch::cpu` or into
   `src/arch/amd64`: the interrupt stubs and the context switch become one
   file per architecture.
3. **The boot path.** UEFI on both (`aarch64-unknown-uefi`, QEMU `virt`
   with EDK2), so the boot manager and the image layout stay the same;
   the device tree or ACPI for memory, the GIC/PLIC and the timer.
4. **Exceptions and system calls**: `svc`/`ecall` entry, saving the
   registers `docs/SYSCALL.md` promises to keep.
5. **Page tables, the timer, SMP** (PSCI on aarch64, SBI on riscv64).
6. **Userspace**: a linker script and `build.sh` for the target, the
   Rust programs built for it, and the system and apps repositories
   published for it. Drivers: virtio over MMIO or PCI (ECAM), PL011 or
   the SBI console.
7. **Tests**: the QEMU scripts run with `qemu-system-aarch64`.

`rx_arch_hw_random()` returns 0 on aarch64 and riscv64 until the port
reads the CPU's generator (`RNDR`, `Zkr`) or asks the kernel; `getrandom`
then mixes only the cycle counter and the clocks, which is not enough
for keys. Until then `sshd` refuses to run there (2026-12-23, it exits
with 78 before making a host key, `NETWORK.md` "SSH"): reading the
generator lifts that, in `random_strong_enough()` of `rust/sshd`.

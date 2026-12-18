# Rustux Kernel: Architecture

Rustux is the kernel of Rustica: a capability-based microkernel in Rust,
modelled on Zircon (Fuchsia). It boots from UEFI on x86-64 and aarch64.
Programs reach every kernel resource through **handles** with **rights**;
drivers, filesystems, the network stack and the desktop run in user mode.

This page is the map: what is where, and which document has the detail.
Updated 2026-12-18, after the cleanup that removed the early design's
unused layers (`HISTORY.md` tells how the tree got here).

## What the kernel does, and what it leaves to programs

| In the kernel | In user mode |
|---------------|--------------|
| Processes, threads, jobs; the scheduler on every CPU | Program loading (the C library loads ELF files; the kernel loads only `bin/init`) |
| Address spaces, VMOs, VMARs, the page allocator, the kernel heap | Filesystems (`FS.md`), the network stack (`NETWORK.md`) |
| Kernel objects and handles: channels, sockets, events, timers | PCI and device drivers under devmgr (`DRIVERS.md`) |
| Interrupts and MSIs routed to driver processes; DMA through BTIs and the IOMMU | The desktop, windows and keyboard layouts (`GUI.md`, `INPUT.md`) |
| The display console, USB keyboards (xHCI), the kernel log | Users, sessions and services (`USERS.md`, `SERVICES.md`) |
| UEFI runtime services (boot entries) | The boot manager, rboot (`BOOT.md`) |

The kernel keeps USB keyboards and the console because both must work
before any program does.

## Source tree

```text
src/
├── main.rs          the UEFI entry: calls arch/<arch>/kmain.rs
├── lib.rs           the module list
├── arch/            what differs between architectures
│   ├── cpu, mmu, percpu, smp, platform, context, msi, types
│   │                facades: the rest of the kernel uses only these
│   ├── amd64/       x86-64: kmain (boot flow), init (page allocator,
│   │                kernel stack, heap), descriptor/idt (GDT, TSS, IDT),
│   │                apic, smp (AP trampoline, IPIs, TLB shootdowns),
│   │                mm/kernel_map (page tables), mmu (PAT), tsc, msi,
│   │                uexc (faults to signals), ioport, fork, context
│   └── arm64/       aarch64: kmain, mmu, exceptions, gic (v2/v3), msi
│                    (GICv2m, ITS), timer, smp (PSCI), acpi, uexc
├── process/         the scheduler side of threads
│   ├── run.rs       switching, blocking, waking, killing, idle loops
│   ├── table.rs     one entry per thread (kernel stack, saved state)
│   └── launch.rs    new processes and threads; starting bin/init
├── kobj/            kernel objects: task (jobs, processes, threads),
│                    channel, socket, event, timer, vmo, vmar, handle,
│                    interrupt, bti, usb, display, debuglog
├── syscall/         the system calls, by area (SYSCALL.md)
├── mm/              pmm (page allocator), allocator (kernel heap), dma
├── drivers/         usb (xHCI, hubs, HID keyboards), keyboard (the
│                    kernel input channel; PS/2 on x86-64), display
│                    (frame buffer, text console), iommu (AMD-Vi)
├── sync/            SpinMutex, IrqMutex, BootCell (CONCURRENCY.md)
├── klog.rs          the kernel log (debug port and the dmesg ring)
├── efi.rs           UEFI runtime services after ExitBootServices
└── time.rs          calendar arithmetic for the boot clocks
```

`build.rs` builds the boot image (bootfs: `bin/init` and what it needs
before a disk is mounted) into the kernel, and fails the build if a
`static mut` appears.

## Boot

UEFI loads the kernel, directly or through rboot. On x86-64,
`arch/amd64/kmain.rs`:

1. records the firmware's memory map and ACPI tables, and leaves boot
   services;
2. builds the page allocator from the memory map (`init::pmm_init`);
3. builds the kernel's own page tables (a direct map of physical memory
   at `HHDM_BASE`, `mm/kernel_map.rs`), moves the image there and switches
   to a kernel stack from the page allocator;
4. loads the PAT and starts the heap (`init::kernel_init_rest`), then the
   GDT, TSS, IDT, local APIC and timer (10 ms tick);
5. starts the display console, the USB keyboard driver and the other CPUs;
6. starts `bin/init` from the boot image with a bootstrap channel, the
   root resource and the kernel input channel (`[boot] starting /bin/init`).

`arch/arm64/kmain.rs` follows the same order with the aarch64 pieces
(TTBR1 page tables, VBAR_EL1 vectors, the GIC, PSCI). `PORTING.md` has
the details and what is still missing there.

## Threads and scheduling

Every thread has its own kernel stack. Switching saves the callee-saved
registers on the current stack, loads the next thread's page tables and
stack, and returns into wherever that thread stopped. Each CPU has an
idle context on its own boot stack. Kernel code runs with interrupts off
and is never preempted; the timer preempts user mode on every CPU. A
blocked thread is woken by an atomic flag plus an IPI to idle CPUs.
Details are in `process/run.rs` and `CONCURRENCY.md`.

Faults in user mode become signals on both architectures (`uexc.rs`, the
C library's `signal.h`). A program can catch them; one that does not is
killed, with a report in the kernel log.

## Memory

- **Physical:** arenas built from the UEFI memory map, a record per page,
  allocation from a per-arena hint; memory below 4 GiB is kept for DMA
  (`mm/pmm.rs`).
- **Kernel virtual:** the direct map (HHDM) of all RAM and MMIO, the
  same in every address space. The kernel heap is one region from the
  page allocator (1/16 of RAM, 16–256 MB, on x86-64).
- **User:** each process has an address space (`kobj/vmar.rs`) made of
  VMO mappings. The lower half is the program's, apart from the kernel
  image, which is mapped supervisor-only.

## System calls and objects

x86-64 enters the kernel with `int 0x80` (number in `rax`, arguments in
`rdi, rsi, rdx, r10, r8, r9`); aarch64 with `svc #0` (number in `x8`,
arguments in `x0`–`x5`). The numbers and their meaning are the same on
both. `SYSCALL.md` lists the calls; `OBJECTS.md` describes the objects,
handles and rights.

## Porting

`PORTING.md` has the rules that keep the kernel portable (facades in
`arch/`, no architecture code outside it, per-architecture C library
headers) and the state of each port. riscv64 comes after aarch64.

## Tests

`TESTS.md` describes the QEMU tests for both architectures: commands,
services, the desktop, packages, the boot manager and the aarch64 runs.

## References

- Zircon kernel concepts: https://fuchsia.dev/fuchsia-src/concepts/kernel/concepts
- UEFI specification: https://uefi.org/specifications
- Intel SDM and AMD64 manuals; the Arm Architecture Reference Manual (A-profile)

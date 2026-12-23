// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! # Rustux - a capability-based microkernel in Rust
//!
//! The kernel of Rustica (docs/ARCHITECTURE.md): processes, threads and
//! kernel objects reached through handles; drivers, filesystems and
//! services run in user mode.
//!
//! ```text
//! src/
//! ├── main.rs        the UEFI entry: picks arch/<arch>/kmain.rs
//! ├── arch/          what differs between architectures, behind
//! │   │              arch::{cpu, mmu, percpu, smp, platform, context, msi}
//! │   ├── amd64/     x86-64 (APIC, ACPI)
//! │   ├── arm64/     aarch64 (GICv2/v3, PSCI; docs/PORTING.md)
//! │   └── riscv64/   riscv64 (SBI, the device tree; docs/PORTING.md, R steps)
//! ├── process/       processes, the run queue and scheduler (run.rs), loading
//! ├── kobj/          kernel objects (channels, events, VMOs, VMARs, ...)
//! ├── syscall/       the system calls (docs/SYSCALL.md)
//! ├── mm/            the page allocator and the kernel heap
//! ├── drivers/       the kernel's own drivers (USB keyboards, the console)
//! ├── sync/          locks
//! └── klog.rs        the kernel log
//! ```

#![no_std]
#![cfg_attr(target_arch = "x86_64", feature(abi_x86_interrupt))]
// No `static mut`: globals are locked, per-CPU, boot-once or atomic (see
// sync::irq). build.rs also rejects new `static mut` declarations.
#![deny(static_mut_refs)]

// Alloc crate for heap allocations
extern crate alloc;

// Architecture-specific modules
pub mod arch;

// System call interface
pub mod syscall;

// Memory management
pub mod mm;

// Synchronization primitives
pub mod sync;

// Process management
pub mod process;

/// Kernel log (debug port and ring buffer for dmesg)
pub mod klog;

/// Calendar arithmetic for the boot clocks
pub mod time;

// Device drivers
pub mod drivers;

/// Kernel objects reached through handles (events, timers, channels, ...)
pub mod kobj;

/// UEFI runtime services: the firmware's variables (step 19)
#[cfg(feature = "uefi")]
pub mod efi;

// The crash log that survives a reset (FoxLabs AI2b, R3)
#[cfg(feature = "uefi")]
pub mod pstore;
pub mod smbios;

/// The system image from a file (bootfs=), read through the firmware
#[cfg(feature = "uefi")]
pub mod bootfs;

/// The firmware's framebuffer (GOP) and the text console on it
#[cfg(feature = "uefi")]
pub mod bootfb;

/// The firmware's boot services memory: held at boot, released late
#[cfg(feature = "uefi")]
pub mod bootmem;

// Note: Panic handler is provided by the binary (main.rs) when building as a kernel.
// When using this library as a dependency, users must provide their own panic handler.

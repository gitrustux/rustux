// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! riscv64 (docs/PORTING.md, the R steps): SBI (the firmware's calls),
//! the CPU and the clock, each CPU's state, the device tree and ACPI. The
//! rest of the kernel reaches them through the same `arch::*` facades as
//! x86-64 and aarch64; page tables (R2: Sv39), traps, the timer and the
//! PLIC (R3); the other CPUs (R4), user programs (R5); PCI from the
//! device tree with wired interrupts through the PLIC (R6); MSI (the
//! IMSIC) still to come.

#[cfg(target_arch = "riscv64")]
pub mod sbi;
#[cfg(target_arch = "riscv64")]
pub mod cpu;
#[cfg(target_arch = "riscv64")]
pub mod timer;
#[cfg(target_arch = "riscv64")]
pub mod percpu;
#[cfg(target_arch = "riscv64")]
pub mod platform;
#[cfg(target_arch = "riscv64")]
pub mod acpi;
#[cfg(target_arch = "riscv64")]
pub mod fdt;
#[cfg(target_arch = "riscv64")]
pub mod mmu;
#[cfg(target_arch = "riscv64")]
pub mod context;
#[cfg(target_arch = "riscv64")]
pub mod smp;
#[cfg(target_arch = "riscv64")]
pub mod trap;
#[cfg(target_arch = "riscv64")]
pub mod plic;
#[cfg(target_arch = "riscv64")]
pub mod pci;
#[cfg(target_arch = "riscv64")]
pub mod uart;
#[cfg(target_arch = "riscv64")]
pub mod uexc;
/// Message-signalled interrupts: the IMSIC (R6)
#[cfg(target_arch = "riscv64")]
pub mod msi;

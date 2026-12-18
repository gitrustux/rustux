// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! aarch64 (docs/PORTING.md): the boot flow (kmain), page tables (mmu),
//! exceptions and system calls, the GIC (v2 and v3) and message-signalled
//! interrupts, the generic timer, PSCI for the other CPUs, and ACPI's
//! MADT/MCFG/SPCR. The rest of the kernel reaches them through the same
//! `arch::*` facades as x86-64.

#[cfg(target_arch = "aarch64")]
pub mod cpu;
#[cfg(target_arch = "aarch64")]
pub mod mmu;
#[cfg(target_arch = "aarch64")]
pub mod exceptions;
#[cfg(target_arch = "aarch64")]
pub mod acpi;
#[cfg(target_arch = "aarch64")]
pub mod gic;
/// Message-signalled interrupts: GICv2m or the GICv3 ITS (A6)
#[cfg(target_arch = "aarch64")]
pub mod msi;
/// A program's own faults: exception_entry, exception_return (A6b)
#[cfg(target_arch = "aarch64")]
pub mod uexc;
#[cfg(target_arch = "aarch64")]
pub mod timer;
#[cfg(target_arch = "aarch64")]
pub mod smp;
#[cfg(target_arch = "aarch64")]
pub mod percpu;
#[cfg(target_arch = "aarch64")]
pub mod platform;
#[cfg(target_arch = "aarch64")]
pub mod context;


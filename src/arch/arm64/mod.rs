// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! ARM64 architecture-specific code
//!
//! This module contains all ARM64-specific implementations.
//!
//! # Modules
//!
//! - [`arch`] - Architecture definitions and CPU features
//! - [`interrupt`] - GIC (Generic Interrupt Controller) support
//! - [`mm`] - Memory management unit (MMU) and page tables

pub mod arch;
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
pub mod interrupt;
pub mod mm;

// Re-exports
pub use arch::{Arm64ArchInfo, Arm64Features, Arm64SpInfo, Arm64InterruptController, ARM64_MAX_CPUS, ARM64_PAGE_SIZE};
pub use interrupt::{GicV2, GicV3, GicVersion, GicInfo};
pub use mm::{PAddr};

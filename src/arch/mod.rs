// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Architecture-specific modules
//!
//! This module provides organization for architecture-specific code.
//! Each architecture (amd64, arm64, riscv64) has its own subdirectory
//! with architecture-specific implementations of common interfaces.

#[cfg(target_arch = "x86_64")]
pub mod amd64;
pub mod cpu;
pub mod types;
pub mod mmu;
pub mod percpu;
pub mod smp;
pub mod platform;
/// Message-signalled interrupts (arch::msi)
pub mod msi;
pub mod context;
pub mod arm64;
pub mod riscv64;

// Re-export the interrupt controllers for each architecture
#[cfg(target_arch = "x86_64")]
pub use amd64::X86_64InterruptController;
pub use arm64::arch::Arm64InterruptController;
pub use riscv64::arch::RiscvInterruptController as Riscv64InterruptController;

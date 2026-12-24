// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! What differs between architectures. The rest of the kernel uses the
//! facades here (cpu, mmu, percpu, smp, platform, context, msi, intx, types);
//! each picks the implementation from amd64/, arm64/ or riscv64/
//! (docs/PORTING.md).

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
/// PCI wired interrupts (arch::intx)
pub mod intx;
pub mod context;
/// The copy to and from user memory, fault-safe (arch::usercopy)
pub mod usercopy;
pub mod arm64;
pub mod riscv64;


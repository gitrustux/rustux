// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The kernel's address space as the portable kernel sees it: physical
//! memory through the direct map (docs/PORTING.md). Each architecture keeps
//! the same layout: the direct map at 0xffff_8000_0000_0000, device
//! registers above it, the kernel image at 0xffff_ffff_8000_0000.

#[cfg(target_arch = "x86_64")]
pub use super::amd64::mm::kernel_map::{phys_to_virt, virt_to_phys, hhdm_ready, HHDM_BASE};
#[cfg(target_arch = "aarch64")]
pub use super::arm64::mmu::{phys_to_virt, virt_to_phys, hhdm_ready, HHDM_BASE};

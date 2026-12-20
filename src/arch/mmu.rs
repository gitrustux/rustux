// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The kernel's address space as the portable kernel sees it: physical
//! memory through the direct map (docs/PORTING.md). The layout is each
//! architecture's (`HHDM_BASE`, `MMIO_BASE`, `KERNEL_VBASE`, `USER_TOP`):
//! x86-64 and aarch64 have 48-bit addresses (the direct map at
//! 0xffff_8000_0000_0000, user space below 0x8000_0000_0000), riscv64
//! Sv39's 39 bits (the kernel half from 0xffff_ffc0_0000_0000, user space
//! below 0x40_0000_0000); portable code takes them from here. The user
//! page-table calls are the same everywhere (`new_user_pml4`, `map_4k`,
//! `unmap_4k`, `protect_4k`, `user_access_ok`, ...), with the same flag
//! bits (`PTE_WRITABLE`, `PTE_USER`, `PTE_NO_EXECUTE`, the cache bits
//! 0x18), which aarch64 and riscv64 translate to their own entries.

#[cfg(target_arch = "x86_64")]
pub use super::amd64::mm::kernel_map::*;
#[cfg(target_arch = "aarch64")]
pub use super::arm64::mmu::*;
#[cfg(target_arch = "riscv64")]
pub use super::riscv64::mmu::*;

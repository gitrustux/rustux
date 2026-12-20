// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Page tables on riscv64: the calls of x86-64's `kernel_map`, as
//! `src/arch/arm64/mmu.rs` gives them. R1: the firmware's identity map
//! only (physical addresses are the kernel's); the kernel's own tables
//! (Sv48 with the x86-64 layout: the direct map at `HHDM_BASE`, the
//! device window, the image at `KERNEL_VBASE`) and user address spaces
//! come with R2. Until then the user-space calls fail, and
//! `not_yet` says which step brings them.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const HHDM_BASE: u64 = 0xffff_8000_0000_0000;
pub const MMIO_BASE: u64 = 0xffff_8080_0000_0000;
/// Where the kernel image runs once relocated (R2)
pub const KERNEL_VBASE: u64 = 0xffff_ffff_8000_0000;

static HHDM_READY: AtomicBool = AtomicBool::new(false);
static KERNEL_IMAGE_BASE: AtomicU64 = AtomicU64::new(0);
static KERNEL_IMAGE_SIZE: AtomicU64 = AtomicU64::new(0);

pub type AllocFn = fn() -> Option<u64>;

const NOT_YET: &str = "riscv64: page tables come with step R2 (docs/PORTING.md)";

pub fn hhdm_ready() -> bool {
    HHDM_READY.load(Ordering::Acquire)
}

/// A physical address the kernel can use: through the direct map once it
/// is up, the firmware's identity map before
pub fn phys_to_virt(paddr: u64) -> u64 {
    if hhdm_ready() {
        HHDM_BASE + paddr
    } else {
        paddr
    }
}

/// The physical address of a direct-map address (or an identity-mapped one)
pub fn virt_to_phys(vaddr: u64) -> u64 {
    if hhdm_ready() && (HHDM_BASE..MMIO_BASE).contains(&vaddr) {
        vaddr - HHDM_BASE
    } else {
        vaddr
    }
}

pub fn set_kernel_image(base: u64, size: u64) {
    KERNEL_IMAGE_BASE.store(base, Ordering::Relaxed);
    KERNEL_IMAGE_SIZE.store(size, Ordering::Relaxed);
}

pub fn kernel_image() -> (u64, u64) {
    (KERNEL_IMAGE_BASE.load(Ordering::Relaxed), KERNEL_IMAGE_SIZE.load(Ordering::Relaxed))
}

pub fn direct_map_end() -> u64 {
    MMIO_BASE - HHDM_BASE
}

/// The kernel's root table (satp); the firmware's until R2
pub fn kernel_pml4() -> u64 {
    crate::arch::cpu::page_table_root()
}

/// A device's registers: identity mapped by the firmware until R2
pub unsafe fn map_mmio(paddr: u64, _size: u64, _alloc: AllocFn) -> Result<u64, &'static str> {
    if hhdm_ready() {
        return Err(NOT_YET);
    }
    Ok(paddr)
}

/// The firmware's runtime services: identity mapped until R2
pub unsafe fn map_firmware(paddr: u64, _size: u64, _code: bool, _alloc: AllocFn) -> Result<u64, &'static str> {
    if hhdm_ready() {
        return Err(NOT_YET);
    }
    Ok(paddr)
}

// ---------------------------------------------------------------------
// User address spaces: the calls and flag bits of x86-64's kernel_map,
// so the portable VMAR/VMO code is the same (translated to Sv48 in R2).

/// Flag bits as the portable code passes them (x86-64's PTE bits)
pub const PTE_PRESENT: u64 = 1 << 0;
pub const PTE_WRITABLE: u64 = 1 << 1;
pub const PTE_USER: u64 = 1 << 2;
pub const PTE_PWT: u64 = 1 << 3;
pub const PTE_PCD: u64 = 1 << 4;
pub const PTE_NO_EXECUTE: u64 = 1 << 63;

/// No-execute is always there on riscv64 (a page is executable only with X)
pub fn nx_flag() -> u64 {
    PTE_NO_EXECUTE
}

pub unsafe fn new_user_pml4(_alloc: AllocFn) -> Result<u64, &'static str> {
    Err(NOT_YET)
}

pub unsafe fn map_4k(_root: u64, _vaddr: u64, _paddr: u64, _flags: u64, _alloc: AllocFn) -> Result<(), &'static str> {
    Err(NOT_YET)
}

pub unsafe fn unmap_4k(_root: u64, _vaddr: u64) -> Option<u64> {
    None
}

pub unsafe fn protect_4k(_root: u64, _vaddr: u64, _flags: u64) -> bool {
    false
}

pub unsafe fn user_access_ok(_root: u64, _vaddr: u64, _write: bool) -> bool {
    false
}

/// (no user address spaces before R2: nothing to swap)
pub unsafe fn swap_user_halves(_a: u64, _b: u64) {}

/// (no user address spaces before R2: nothing to free)
pub unsafe fn free_user_tables(_root: u64, _free: fn(u64)) {}

pub unsafe fn translate(_root: u64, _vaddr: u64) -> Option<u64> {
    None
}

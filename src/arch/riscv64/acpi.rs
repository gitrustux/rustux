// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! ACPI tables on riscv64, read in place (physical addresses through
//! `phys_to_virt`), when the firmware gives them (EDK2 on QEMU's `virt`
//! does; most boards give only a device tree, `fdt`). The portable kernel
//! asks for MCFG (PCI) through `smp::find_table`; RHCT, MADT (RINTC,
//! IMSIC, APLIC, PLIC) come with R3.

use core::sync::atomic::{AtomicU64, Ordering};

use super::mmu::phys_to_virt;

static RSDP: AtomicU64 = AtomicU64::new(0);

pub fn set_rsdp(p: u64) {
    RSDP.store(p, Ordering::Relaxed);
}

pub fn rsdp() -> u64 {
    RSDP.load(Ordering::Relaxed)
}

unsafe fn rd32(a: u64) -> u32 {
    core::ptr::read_unaligned(phys_to_virt(a) as *const u32)
}
unsafe fn rd64(a: u64) -> u64 {
    core::ptr::read_unaligned(phys_to_virt(a) as *const u64)
}

/// The `n`th table with this signature (physical address), through the XSDT
pub unsafe fn table_nth(sig: &[u8; 4], mut n: usize) -> Option<u64> {
    let r = rsdp();
    if r == 0 {
        return None;
    }
    let xsdt = rd64(r + 24);
    if xsdt == 0 {
        return None;
    }
    let count = (rd32(xsdt + 4) as u64).saturating_sub(36) / 8;
    for i in 0..count {
        let t = rd64(xsdt + 36 + i * 8);
        if t != 0 && core::ptr::read_unaligned(phys_to_virt(t) as *const [u8; 4]) == *sig {
            if n == 0 {
                return Some(t);
            }
            n -= 1;
        }
    }
    None
}

pub unsafe fn table(sig: &[u8; 4]) -> Option<u64> {
    table_nth(sig, 0)
}

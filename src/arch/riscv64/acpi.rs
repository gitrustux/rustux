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

/// The timebase frequency from RHCT (the RISC-V Hart Capabilities
/// Table: flags at 36, the frequency at 40)
pub unsafe fn rhct_timebase() -> Option<u64> {
    let t = table(b"RHCT")?;
    let hz = rd64(t + 40);
    (hz > 0).then_some(hz)
}

/// The harts the MADT lists as enabled (its RINTC entries, type 0x18:
/// flags at 4, bit 0 enabled; the hart ID at 8): (count, the first few
/// hart IDs)
pub unsafe fn harts() -> (usize, [u64; super::percpu::MAX_CPUS]) {
    let mut ids = [u64::MAX; super::percpu::MAX_CPUS];
    let mut n = 0;
    let Some(t) = table(b"APIC") else { return (0, ids) };
    let end = t + rd32(t + 4) as u64;
    let mut at = t + 44;
    while at + 2 <= end {
        let p = phys_to_virt(at) as *const u8;
        let (ty, len) = (core::ptr::read(p), core::ptr::read(p.add(1)) as u64);
        if len < 2 {
            break;
        }
        if ty == 0x18 && len >= 16 && rd32(at + 4) & 1 != 0 {
            if n < ids.len() {
                ids[n] = rd64(at + 8);
            }
            n += 1;
        }
        at += len;
    }
    (n, ids)
}

/// Whether RHCT's ISA string nodes (type 0: its length at 6, the string
/// at 8) name the extension `ext`, all of them; false without RHCT
pub unsafe fn rhct_isa_has(ext: &str) -> bool {
    let Some(t) = table(b"RHCT") else { return false };
    let len = rd32(t + 4) as u64;
    let count = rd32(t + 48) as u64;
    let mut at = t + rd32(t + 52) as u64;
    let (mut seen, mut with) = (0, 0);
    for _ in 0..count {
        if at + 8 > t + len {
            break;
        }
        let p = phys_to_virt(at) as *const u8;
        let ty = core::ptr::read_unaligned(p as *const u16);
        let nlen = core::ptr::read_unaligned(p.add(2) as *const u16) as u64;
        if nlen < 6 {
            break;
        }
        if ty == 0 {
            let slen = core::ptr::read_unaligned(p.add(6) as *const u16) as usize;
            let s = core::slice::from_raw_parts(p.add(8), slen.min(nlen as usize - 8));
            seen += 1;
            if super::fdt::isa_string_has(s, ext) {
                with += 1;
            }
        }
        at += nlen;
    }
    seen > 0 && with == seen
}

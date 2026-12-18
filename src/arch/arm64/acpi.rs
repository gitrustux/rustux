// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The few ACPI tables the aarch64 boot needs, read in place (physical
//! addresses through `phys_to_virt`): SPCR (the debug UART), MADT (the GIC
//! and the CPUs), GTDT (the timer's interrupts), FADT (PSCI: SMC or HVC).

use core::sync::atomic::{AtomicU64, Ordering};

use super::mmu::phys_to_virt;

static RSDP: AtomicU64 = AtomicU64::new(0);

pub fn set_rsdp(p: u64) {
    RSDP.store(p, Ordering::Relaxed);
}

pub fn rsdp() -> u64 {
    RSDP.load(Ordering::Relaxed)
}

pub unsafe fn rd8(a: u64) -> u8 {
    core::ptr::read_unaligned(phys_to_virt(a) as *const u8)
}
pub unsafe fn rd16(a: u64) -> u16 {
    core::ptr::read_unaligned(phys_to_virt(a) as *const u16)
}
pub unsafe fn rd32(a: u64) -> u32 {
    core::ptr::read_unaligned(phys_to_virt(a) as *const u32)
}
pub unsafe fn rd64(a: u64) -> u64 {
    core::ptr::read_unaligned(phys_to_virt(a) as *const u64)
}

/// A table's physical address by signature, through the XSDT
pub unsafe fn table(sig: &[u8; 4]) -> Option<u64> {
    let r = rsdp();
    if r == 0 {
        return None;
    }
    let xsdt = rd64(r + 24);
    if xsdt == 0 {
        return None;
    }
    let n = (rd32(xsdt + 4) as u64).saturating_sub(36) / 8;
    for i in 0..n {
        let t = rd64(xsdt + 36 + i * 8);
        if t != 0 && core::ptr::read_unaligned(phys_to_virt(t) as *const [u8; 4]) == *sig {
            return Some(t);
        }
    }
    None
}

/// The debug console's UART from SPCR, if it is a PL011 (or SBSA UART)
/// in memory space
pub unsafe fn spcr_uart() -> Option<u64> {
    let t = table(b"SPCR")?;
    let kind = rd8(t + 36);
    let space = rd8(t + 40);
    let addr = rd64(t + 44);
    if space == 0 && addr != 0 && (kind == 0x03 || kind == 0x0e) {
        Some(addr)
    } else {
        None
    }
}

/// One CPU from the MADT's GICC entries
#[derive(Clone, Copy, Default)]
pub struct Cpu {
    pub mpidr: u64,
    /// GICv2's CPU interface (physical)
    pub gicc: u64,
    /// GICv3's redistributor for this CPU, when the MADT gives it per CPU
    pub gicr: u64,
    pub enabled: bool,
}

pub const MAX_CPUS: usize = 64;

/// What the MADT says about the interrupt controller
pub struct Madt {
    pub gicd: u64,
    /// 1-4 (0: the firmware did not say)
    pub gic_version: u8,
    /// GICv3: a redistributor region (base, length), if given as one
    pub gicr_region: (u64, u32),
    pub cpus: [Cpu; MAX_CPUS],
    pub ncpus: usize,
    /// GICv3: the first ITS (physical base; 0: none)
    pub its: u64,
    /// GICv2m: the first MSI frame (physical base; 0: none) and, when the
    /// firmware overrides the frame's own MSI_TYPER, its SPI base and count
    pub v2m: u64,
    pub v2m_spis: Option<(u32, u32)>,
}

pub unsafe fn madt() -> Option<Madt> {
    let t = table(b"APIC")?;
    let len = rd32(t + 4) as u64;
    let mut m = Madt { gicd: 0, gic_version: 0, gicr_region: (0, 0), cpus: [Cpu::default(); MAX_CPUS], ncpus: 0, its: 0, v2m: 0, v2m_spis: None };
    let mut p = t + 44;
    while p + 2 <= t + len {
        let ty = rd8(p);
        let l = rd8(p + 1) as u64;
        if l < 2 {
            break;
        }
        match ty {
            // GICC: CPU interface (one per CPU)
            0x0b if l >= 76 => {
                if m.ncpus < MAX_CPUS {
                    let flags = rd32(p + 12);
                    m.cpus[m.ncpus] = Cpu {
                        gicc: rd64(p + 32),
                        gicr: rd64(p + 60),
                        mpidr: rd64(p + 68),
                        enabled: flags & 1 != 0,
                    };
                    m.ncpus += 1;
                }
            }
            // GICD: the distributor
            0x0c => {
                m.gicd = rd64(p + 8);
                m.gic_version = rd8(p + 20);
            }
            // GICR: a redistributor region
            0x0e => m.gicr_region = (rd64(p + 4), rd32(p + 12)),
            // GIC MSI frame (GICv2m): base; flags bit 0: SPI base and count
            // given here
            0x0d if l >= 24 && m.v2m == 0 => {
                m.v2m = rd64(p + 8);
                if rd32(p + 16) & 1 != 0 {
                    m.v2m_spis = Some((rd16(p + 22) as u32, rd16(p + 20) as u32));
                }
            }
            // GIC ITS (GICv3)
            0x0f if l >= 16 && m.its == 0 => m.its = rd64(p + 8),
            _ => {}
        }
        p += l;
    }
    Some(m)
}

/// The generic timer's virtual EL1 interrupt (GTDT; QEMU and most
/// machines: PPI 27)
pub unsafe fn virtual_timer_intid() -> u32 {
    match table(b"GTDT") {
        Some(t) if rd32(t + 4) >= 80 => {
            let g = rd32(t + 64);
            if g != 0 {
                g
            } else {
                27
            }
        }
        _ => 27,
    }
}

/// Whether PSCI is there and calls it with HVC (else SMC): the FADT's ARM
/// boot architecture flags (bit 0 PSCI compliant, bit 1 use HVC)
pub unsafe fn psci() -> Option<bool> {
    let t = table(b"FACP")?;
    if rd32(t + 4) < 131 {
        return None;
    }
    let flags = rd16(t + 129);
    if flags & 1 == 0 {
        return None;
    }
    Some(flags & 2 != 0)
}

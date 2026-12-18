// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! PCI configuration access and the search for an xHCI controller.
//! x86-64 uses mechanism #1 (ports 0xCF8/0xCFC); other architectures have
//! no I/O ports and use ECAM, the memory-mapped configuration space the
//! ACPI MCFG table describes (segment 0), mapped a bus (1 MiB) at a time
//! as it is first used.

use super::{log, log_hex};
#[cfg(not(target_arch = "x86_64"))]
use core::sync::atomic::{AtomicU64, Ordering};

#[cfg(target_arch = "x86_64")]
mod access {
    const CONFIG_ADDRESS: u16 = 0xCF8;
    const CONFIG_DATA: u16 = 0xCFC;

    fn address(bus: u8, dev: u8, func: u8, reg: u8) -> u32 {
        0x8000_0000 | (bus as u32) << 16 | (dev as u32) << 11 | (func as u32) << 8 | (reg as u32 & 0xFC)
    }

    pub fn read32(bus: u8, dev: u8, func: u8, reg: u8) -> u32 {
        unsafe {
            crate::arch::cpu::outl(CONFIG_ADDRESS, address(bus, dev, func, reg));
            crate::arch::cpu::inl(CONFIG_DATA)
        }
    }

    pub fn write32(bus: u8, dev: u8, func: u8, reg: u8, value: u32) {
        unsafe {
            crate::arch::cpu::outl(CONFIG_ADDRESS, address(bus, dev, func, reg));
            crate::arch::cpu::outl(CONFIG_DATA, value);
        }
    }

    /// Every bus number (mechanism #1 answers all ones for absent ones)
    pub fn buses() -> alloc::vec::Vec<u8> {
        (0..=255).collect()
    }
}

#[cfg(not(target_arch = "x86_64"))]
mod access {
    use super::{AtomicU64, Ordering};

    /// MCFG's segment 0: (physical base, first bus, last bus); base 0
    /// until read, u64::MAX when there is none
    static BASE: AtomicU64 = AtomicU64::new(0);
    static BUS_RANGE: AtomicU64 = AtomicU64::new(0);
    /// Each bus's mapped 1 MiB window (0: not mapped yet)
    static BUS_VIRT: [AtomicU64; 256] = [const { AtomicU64::new(0) }; 256];

    fn ecam() -> Option<(u64, u8, u8)> {
        let mut base = BASE.load(Ordering::Acquire);
        if base == 0 {
            base = u64::MAX;
            // SAFETY: ACPI tables stay mapped through the direct map
            if let Some(t) = unsafe { crate::arch::smp::find_table(b"MCFG") } {
                let v = crate::arch::mmu::phys_to_virt(t);
                let len = unsafe { core::ptr::read_unaligned((v + 4) as *const u32) } as u64;
                // entries of 16 bytes from offset 44: base, segment, first
                // and last bus
                let mut off = 44;
                while off + 16 <= len {
                    let e = v + off;
                    let (b, seg) = unsafe { (core::ptr::read_unaligned(e as *const u64), core::ptr::read_unaligned((e + 8) as *const u16)) };
                    if seg == 0 && b != 0 {
                        let (first, last) = unsafe { (*((e + 10) as *const u8), *((e + 11) as *const u8)) };
                        BUS_RANGE.store((first as u64) << 8 | last as u64, Ordering::Release);
                        base = b;
                        break;
                    }
                    off += 16;
                }
            }
            BASE.store(base, Ordering::Release);
        }
        let r = BUS_RANGE.load(Ordering::Acquire);
        (base != u64::MAX).then(|| (base, (r >> 8) as u8, r as u8))
    }

    /// The register's address, mapping its bus first; None outside MCFG
    fn reg_addr(bus: u8, dev: u8, func: u8, reg: u8) -> Option<u64> {
        let (base, first, last) = ecam()?;
        if bus < first || bus > last || dev > 31 || func > 7 {
            return None;
        }
        let slot = &BUS_VIRT[bus as usize];
        let mut v = slot.load(Ordering::Acquire);
        if v == 0 {
            // (ECAM addresses count buses from 0, whatever the first is)
            let pa = base + ((bus as u64) << 20);
            v = unsafe { crate::arch::mmu::map_mmio(pa, 1 << 20, || crate::mm::pmm::pmm_alloc_kernel_page().ok()) }.ok()?;
            if let Err(other) = slot.compare_exchange(0, v, Ordering::AcqRel, Ordering::Acquire) {
                v = other; // mapped by another CPU meanwhile (this window is left unused)
            }
        }
        Some(v + ((dev as u64) << 15) + ((func as u64) << 12) + (reg as u64 & 0xFC))
    }

    pub fn read32(bus: u8, dev: u8, func: u8, reg: u8) -> u32 {
        match reg_addr(bus, dev, func, reg) {
            // SAFETY: a device mapping of this function's configuration space
            Some(a) => unsafe { core::ptr::read_volatile(a as *const u32) },
            None => u32::MAX,
        }
    }

    pub fn write32(bus: u8, dev: u8, func: u8, reg: u8, value: u32) {
        if let Some(a) = reg_addr(bus, dev, func, reg) {
            // SAFETY: as for read32
            unsafe { core::ptr::write_volatile(a as *mut u32, value) }
        }
    }

    /// The buses that exist: MCFG's first, then each bridge's secondary
    /// bus, so that only those are mapped
    pub fn buses() -> alloc::vec::Vec<u8> {
        let Some((_, first, _)) = ecam() else { return alloc::vec::Vec::new() };
        let mut out = alloc::vec![first];
        let mut i = 0;
        while i < out.len() {
            let bus = out[i];
            i += 1;
            for dev in 0..32u8 {
                for func in 0..8u8 {
                    let id = read32(bus, dev, func, 0);
                    if id & 0xFFFF == 0xFFFF {
                        if func == 0 {
                            break;
                        }
                        continue;
                    }
                    let hdr = read32(bus, dev, func, 0x0C) >> 16;
                    if hdr & 0x7F == 1 {
                        let secondary = (read32(bus, dev, func, 0x18) >> 8) as u8;
                        if secondary > bus && !out.contains(&secondary) {
                            out.push(secondary);
                        }
                    }
                    if func == 0 && hdr & 0x80 == 0 {
                        break; // not multi-function
                    }
                }
            }
        }
        out
    }
}

/// Read a 32-bit configuration register (all ones if there is none)
pub fn read32(bus: u8, dev: u8, func: u8, reg: u8) -> u32 {
    access::read32(bus, dev, func, reg)
}

/// Write a 32-bit configuration register
pub fn write32(bus: u8, dev: u8, func: u8, reg: u8, value: u32) {
    access::write32(bus, dev, func, reg, value)
}

/// An xHCI controller found on the bus
#[derive(Clone, Copy)]
pub struct XhciFunction {
    pub bus: u8,
    pub dev: u8,
    pub func: u8,
    pub vendor: u16,
    pub device: u16,
    pub mmio_phys: u64,
}

/// Memory BAR 0 (32 or 64 bit)
fn bar0(bus: u8, dev: u8, func: u8) -> Option<u64> {
    let lo = read32(bus, dev, func, 0x10);
    if lo & 1 != 0 {
        return None; // I/O BAR
    }
    let base = match (lo >> 1) & 3 {
        0 => (lo & 0xFFFF_FFF0) as u64,
        2 => ((read32(bus, dev, func, 0x14) as u64) << 32) | (lo & 0xFFFF_FFF0) as u64,
        _ => return None,
    };
    if base == 0 { None } else { Some(base) }
}

/// Scan every bus/device/function for xHCI controllers (class 0C/03/30),
/// print them, enable memory decoding and bus mastering on each, and
/// return them all, the chipset's (bus 0) first. A laptop's chipset
/// controller owns its USB-A ports and built-in devices; a desktop board
/// (AMD: the CPU's and the chipset's controllers sit behind bridges) has
/// its ports spread over several, so every one is used.
pub fn find_xhci_all() -> alloc::vec::Vec<XhciFunction> {
    let mut all = alloc::vec::Vec::new();
    for bus in access::buses() {
        for dev in 0..32u8 {
            let id = read32(bus, dev, 0, 0);
            if id & 0xFFFF == 0xFFFF {
                continue;
            }
            let multi = (read32(bus, dev, 0, 0x0C) >> 16) & 0x80 != 0;
            for func in 0..if multi { 8 } else { 1 } {
                let id = read32(bus, dev, func, 0);
                if id & 0xFFFF == 0xFFFF {
                    continue;
                }
                let class = read32(bus, dev, func, 0x08) >> 8; // class:subclass:prog-if
                if class != 0x0C0330 {
                    continue;
                }
                let mmio = match bar0(bus, dev, func) {
                    Some(m) => m,
                    None => continue,
                };
                let f = XhciFunction { bus, dev, func, vendor: id as u16, device: (id >> 16) as u16, mmio_phys: mmio };
                log("[USB]   ");
                log_bdf(&f);
                log(" ");
                log_hex(f.vendor as u64, 4);
                log(":");
                log_hex(f.device as u64, 4);
                log(" xHCI at 0x");
                log_hex(mmio, 16);
                log("\n");
                // Memory space + bus master; status bits written as 0
                // (RW1C: no effect)
                let cmd = read32(bus, dev, func, 0x04) & 0xFFFF;
                write32(bus, dev, func, 0x04, cmd | 0x6);
                all.push(f);
            }
        }
    }
    // Stable: bus 0 first, then in bus order
    all.sort_by_key(|f| (f.bus != 0, f.bus, f.dev, f.func));
    all
}

pub fn log_bdf(f: &XhciFunction) {
    log_hex(f.bus as u64, 2);
    log(":");
    log_hex(f.dev as u64, 2);
    log(".");
    log_hex(f.func as u64, 1);
}

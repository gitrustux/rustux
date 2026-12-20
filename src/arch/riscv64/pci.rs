// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! PCI on riscv64 (step R6): the host bridge from the device tree
//! (`pci-host-ecam-generic`: QEMU's `virt`; the VisionFive 2's JH7110 has
//! a bridge of its own, not driven yet), or ACPI's MCFG.
//!
//! - ECAM: with a device tree and no MCFG, the kernel makes an MCFG of
//!   its own from the node (`reg`, `bus-range`), so the kernel's PCI code
//!   (`drivers/usb/pci.rs`) and devmgr (`acpi_table_read("MCFG")`) find
//!   it as on the other ports.
//! - Wired interrupts (INTx): there is no MSI controller without the AIA
//!   (the PLIC alone), so a device interrupts through its pin: the node's
//!   `interrupt-map` (masked by `interrupt-map-mask`) gives the PLIC
//!   source for (device, pin) on the root bus; behind bridges (a board's
//!   PCIe root port) the pin is swizzled at each bridge up to it. With
//!   ACPI the map is in AML (`_PRT`): not read, so no INTx there.
//!
//! INTx is level-triggered and may be shared (behind a board's root port
//! every device shares one line): `intx` keeps, per source, the interrupt
//! objects on it. When it fires, each device asserting its pin (PCI 2.3's
//! Interrupt Status) has the pin turned off (Interrupt Disable) and its
//! object triggered; the driver quiets its device and acks, which turns
//! the pin on again. So a driver that is not serving holds up no other.
//! A firing no device owns up to (a device without Interrupt Status)
//! masks the source until every object on it has been acked.

use core::sync::atomic::{AtomicU64, Ordering};

use super::fdt;
use super::mmu::{self, AllocFn};

/// The MCFG made from the device tree (physical; 0: none)
static MADE_MCFG: AtomicU64 = AtomicU64::new(0);

/// The ECAM node of the device tree
fn host() -> Option<fdt::Node> {
    fdt::find_compatible(&["pci-host-ecam-generic"])
}

/// With a device tree that has an ECAM host and no MCFG: an MCFG made from
/// it, which `smp::find_table` then gives. (base, first bus, last bus)
pub fn init(alloc: AllocFn) -> Option<(u64, u8, u8)> {
    if unsafe { super::acpi::table(b"MCFG") }.is_some() {
        return None;
    }
    let node = host()?;
    let (reg, size) = node.reg()?;
    let range = node.prop("bus-range");
    let first = range.and_then(|r| fdt::cell(r, 0)).unwrap_or(0).min(255) as u8;
    let last = range.and_then(|r| fdt::cell(r, 1)).unwrap_or(((size >> 20).max(1) - 1) as u32).min(255) as u8;
    if last < first || ((last - first) as u64 + 1) << 20 > size {
        return None;
    }
    // (MCFG's base is bus 0's, whatever the first bus is; reg starts at
    // the first's)
    let base = reg - ((first as u64) << 20);
    let page = alloc()?;
    let t = mmu::phys_to_virt(page) as *mut u8;
    let mut table = [0u8; 60];
    table[0..4].copy_from_slice(b"MCFG");
    table[4..8].copy_from_slice(&60u32.to_le_bytes());
    table[8] = 1;
    table[10..16].copy_from_slice(b"RUSTUX");
    table[16..24].copy_from_slice(b"DEVTREE ");
    table[44..52].copy_from_slice(&base.to_le_bytes());
    table[54] = first;
    table[55] = last;
    let sum = table.iter().fold(0u8, |a, &b| a.wrapping_add(b));
    table[9] = 0u8.wrapping_sub(sum);
    unsafe { core::ptr::copy_nonoverlapping(table.as_ptr(), t, table.len()) };
    MADE_MCFG.store(page, Ordering::Release);
    Some((base, first, last))
}

/// The MCFG made from the device tree, if any
pub fn made_mcfg() -> Option<u64> {
    Some(MADE_MCFG.load(Ordering::Acquire)).filter(|&p| p != 0)
}

/// The bridge whose secondary bus is `bus` (its rid), on a bus from
/// `first` up to `bus` (a bridge's secondary bus is above its own)
fn bridge_to(first: u32, bus: u32) -> Option<u32> {
    use crate::drivers::usb::pci::read32;
    for b in first..bus {
        for dev in 0..32u8 {
            for func in 0..8u8 {
                let id = read32(b as u8, dev, func, 0);
                if id & 0xFFFF == 0xFFFF {
                    if func == 0 {
                        break;
                    }
                    continue;
                }
                let hdr = read32(b as u8, dev, func, 0x0C) >> 16;
                if hdr & 0x7F == 1 && (read32(b as u8, dev, func, 0x18) >> 8) & 0xFF == bus {
                    return Some(b << 8 | (dev as u32) << 3 | func as u32);
                }
                if func == 0 && hdr & 0x80 == 0 {
                    break; // not multi-function
                }
            }
        }
    }
    None
}

/// The PLIC source of a device's pin (1-4: INTA-INTD), by the host's
/// `interrupt-map`; `rid` is bus << 8 | device << 3 | function. Behind
/// bridges (a PCIe root port, a switch) the pin is swizzled at each one
/// up to the root bus (the PCI-to-PCI bridge specification: by the
/// device number below it), whose devices the map describes. None
/// without a device tree, or when the map names another interrupt
/// controller
pub fn intx_source(rid: u32, pin: u32) -> Option<u32> {
    if !(1..=4).contains(&pin) {
        return None;
    }
    let node = host()?;
    let first = node.prop("bus-range").and_then(|r| fdt::cell(r, 0)).unwrap_or(0);
    let (mut rid, mut pin) = (rid, pin);
    for _ in 0..8 {
        if rid >> 8 == first {
            break;
        }
        let bridge = bridge_to(first, rid >> 8)?;
        pin = (pin - 1 + ((rid >> 3) & 0x1F)) % 4 + 1;
        rid = bridge;
    }
    if rid >> 8 != first {
        return None;
    }
    let map = node.prop("interrupt-map")?;
    let mask = node.prop("interrupt-map-mask");
    let m = |i: usize, d: u32| mask.and_then(|v| fdt::cell(v, i)).unwrap_or(d);
    // a child's unit address is 3 cells (phys.hi: bus, device, function)
    // and its interrupt 1 cell (the pin)
    let want = [(rid << 8) & m(0, 0xffff_ff00), 0, 0, pin & m(3, 7)];
    let plic = super::plic::phandle();
    let mut at = 0;
    while fdt::cell(map, at + 4).is_some() {
        let child = [fdt::cell(map, at)?, fdt::cell(map, at + 1)?, fdt::cell(map, at + 2)?, fdt::cell(map, at + 3)?];
        let parent = fdt::cell(map, at + 4)?;
        let pnode = fdt::node_with_phandle(parent)?;
        let pac = pnode.prop("#address-cells").and_then(fdt::number).unwrap_or(0) as usize;
        let pic = pnode.prop("#interrupt-cells").and_then(fdt::number).unwrap_or(1) as usize;
        let spec = at + 5 + pac;
        let masked = [child[0] & m(0, 0xffff_ff00), child[1] & m(1, 0), child[2] & m(2, 0), child[3] & m(3, 7)];
        if masked == want {
            return if Some(parent) == plic { fdt::cell(map, spec) } else { None };
        }
        at = spec + pic;
    }
    None
}

/// The INTx interrupt objects' bookkeeping (kobj::interrupt asks it)
pub mod intx {
    use crate::arch::types::RxStatus;
    use crate::drivers::usb::pci::{read32, write32};
    use crate::sync::IrqMutex;

    const SLOTS: usize = 64;
    /// The Command register's Interrupt Disable and the Status register's
    /// Interrupt Status (PCI 2.3; every PCIe function has them), in the
    /// dword at 0x04
    const INTX_DISABLE: u32 = 1 << 10;
    const INTX_STATUS: u32 = 1 << 19;

    /// One object on a source
    #[derive(Clone, Copy)]
    struct Bound {
        source: u32,
        /// its interrupt-table slot
        vector: u32,
        /// its device: bus << 8 | device << 3 | function
        rid: u32,
        /// its device's pin turned off (Interrupt Disable) until the ack
        disabled: bool,
        /// the source masked until this one's ack (a firing no device
        /// owned up to)
        held: bool,
    }

    static BOUND: IrqMutex<[Option<Bound>; SLOTS]> = IrqMutex::new([None; SLOTS]);

    fn cfg(rid: u32) -> (u8, u8, u8) {
        ((rid >> 8) as u8, ((rid >> 3) & 0x1F) as u8, (rid & 7) as u8)
    }

    /// The device's Command register with Interrupt Disable set or clear
    /// (a write of the Command half alone: the Status half's bits are
    /// cleared by writing ones)
    fn set_disable(rid: u32, on: bool) {
        let (b, d, f) = cfg(rid);
        let cmd = read32(b, d, f, 0x04) & 0xFFFF;
        write32(b, d, f, 0x04, if on { cmd | INTX_DISABLE } else { cmd & !INTX_DISABLE });
    }

    fn on_source(source: u32) {
        let mut fire: [u32; SLOTS] = [0; SLOTS];
        let mut n = 0;
        {
            // A shared line (the devices behind a board's root port share
            // one) must not wait on a driver that is not serving: the
            // devices asserting it (Interrupt Status) have their pin
            // turned off until their driver's ack, and only their objects
            // fire; the others' lines stay open. A firing no device owns
            // up to (one without Interrupt Status) masks the source until
            // every object on it has been acked. Under the lock, so an ack
            // cannot come between the marks and the masking
            let mut b = BOUND.lock();
            // (by the Command register itself, not `disabled`: a write of
            // it by devmgr or the driver may have turned the pin on again)
            for e in b.iter_mut().flatten() {
                if e.source == source {
                    let (bus, d, f) = cfg(e.rid);
                    let w = read32(bus, d, f, 0x04);
                    if w & INTX_STATUS != 0 && w & INTX_DISABLE == 0 {
                        set_disable(e.rid, true);
                        e.disabled = true;
                        fire[n] = e.vector;
                        n += 1;
                    }
                }
            }
            if n == 0 {
                for e in b.iter_mut().flatten() {
                    if e.source == source {
                        e.held = true;
                        fire[n] = e.vector;
                        n += 1;
                    }
                }
                super::super::plic::set_masked(source, true);
            }
        }
        for &v in &fire[..n] {
            crate::kobj::interrupt::Interrupt::dispatch_vector(v);
        }
    }

    /// The device `rid`'s pin, as the interrupt-table slot `vector`
    pub fn bind(rid: u32, pin: u32, vector: u32) -> Result<(), RxStatus> {
        let source = super::intx_source(rid, pin).ok_or(RxStatus::ERR_NOT_SUPPORTED)?;
        // (its configuration space mapped now, not first in the interrupt)
        let (b, d, f) = cfg(rid);
        if read32(b, d, f, 0) & 0xFFFF == 0xFFFF {
            return Err(RxStatus::ERR_NOT_FOUND);
        }
        // (the first object on a source turns it on; a later one leaves
        // it as it is: masked while another's ack is owed)
        let first = {
            let mut b = BOUND.lock();
            let first = !b.iter().flatten().any(|e| e.source == source);
            let slot = b.iter_mut().find(|e| e.is_none()).ok_or(RxStatus::ERR_NO_RESOURCES)?;
            *slot = Some(Bound { source, vector, rid, disabled: false, held: false });
            first
        };
        if first && super::super::plic::enable(source, on_source).is_err() {
            release(vector);
            return Err(RxStatus::ERR_NOT_SUPPORTED);
        }
        Ok(())
    }

    /// interrupt_ack: the device's pin on again (if it still asserts it,
    /// the source fires again at once); a masked source let through once
    /// every object on it has been acked
    pub fn ack(vector: u32) {
        let mut b = BOUND.lock();
        let Some(e) = b.iter_mut().flatten().find(|e| e.vector == vector) else { return };
        let source = e.source;
        e.held = false;
        if e.disabled {
            e.disabled = false;
            set_disable(e.rid, false);
        }
        if !b.iter().flatten().any(|e| e.source == source && e.held) {
            super::super::plic::set_masked(source, false);
        }
    }

    /// The object is gone: its source off when no other is on it (its
    /// device's pin left as it is: off if it was, the driver gone)
    pub fn release(vector: u32) {
        let mut b = BOUND.lock();
        let Some(source) = b.iter().flatten().find(|e| e.vector == vector).map(|e| e.source) else { return };
        for e in b.iter_mut() {
            if e.is_some_and(|e| e.vector == vector) {
                *e = None;
            }
        }
        let others = b.iter().flatten().filter(|e| e.source == source).count();
        let held = b.iter().flatten().any(|e| e.source == source && e.held);
        if others == 0 {
            super::super::plic::disable(source);
        } else if !held {
            super::super::plic::set_masked(source, false);
        }
    }
}

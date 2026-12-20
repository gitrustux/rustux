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
//!   source for (device, pin). Devices on the root bus only: one behind
//!   a bridge would need the pin swizzled at each bridge (not done; none
//!   on QEMU's `virt`). With ACPI the map is in AML (`_PRT`): not read,
//!   so no INTx there.
//!
//! INTx is level-triggered and may be shared: `intx` keeps, per source,
//! the interrupt objects on it; when it fires the source is masked and
//! each of them triggered, and once every one of those has been acked
//! (its driver having quieted its device) it is let through again.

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

/// The PLIC source of a device's pin (1-4: INTA-INTD), by the host's
/// `interrupt-map`; `rid` is bus << 8 | device << 3 | function. None
/// without a device tree, for a device behind a bridge, or when the map
/// names another interrupt controller
pub fn intx_source(rid: u32, pin: u32) -> Option<u32> {
    if !(1..=4).contains(&pin) {
        return None;
    }
    let node = host()?;
    let first = node.prop("bus-range").and_then(|r| fdt::cell(r, 0)).unwrap_or(0);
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
    use crate::sync::IrqMutex;

    const SLOTS: usize = 64;

    /// One object on a source: (source, interrupt-table slot, waiting for its ack)
    #[derive(Clone, Copy)]
    struct Bound {
        source: u32,
        vector: u32,
        pending: bool,
    }

    static BOUND: IrqMutex<[Option<Bound>; SLOTS]> = IrqMutex::new([None; SLOTS]);

    fn on_source(source: u32) {
        let mut fire: [u32; SLOTS] = [0; SLOTS];
        let mut n = 0;
        {
            // held back until each object's driver has acked (level-
            // triggered); masked under the lock, so an ack cannot come
            // between the pending marks and the mask
            let mut b = BOUND.lock();
            for e in b.iter_mut().flatten() {
                if e.source == source {
                    e.pending = true;
                    fire[n] = e.vector;
                    n += 1;
                }
            }
            super::super::plic::set_masked(source, true);
        }
        for &v in &fire[..n] {
            crate::kobj::interrupt::Interrupt::dispatch_vector(v);
        }
    }

    /// The device `rid`'s pin, as the interrupt-table slot `vector`
    pub fn bind(rid: u32, pin: u32, vector: u32) -> Result<(), RxStatus> {
        let source = super::intx_source(rid, pin).ok_or(RxStatus::ERR_NOT_SUPPORTED)?;
        // (the first object on a source turns it on; a later one leaves
        // it as it is: masked while another's ack is owed)
        let first = {
            let mut b = BOUND.lock();
            let first = !b.iter().flatten().any(|e| e.source == source);
            let slot = b.iter_mut().find(|e| e.is_none()).ok_or(RxStatus::ERR_NO_RESOURCES)?;
            *slot = Some(Bound { source, vector, pending: false });
            first
        };
        if first && super::super::plic::enable(source, on_source).is_err() {
            release(vector);
            return Err(RxStatus::ERR_NOT_SUPPORTED);
        }
        Ok(())
    }

    /// interrupt_ack: once every object on the source has been acked
    /// since it fired, the source is let through again
    pub fn ack(vector: u32) {
        let mut source = 0;
        let mut b = BOUND.lock();
        for e in b.iter_mut().flatten() {
            if e.vector == vector {
                e.pending = false;
                source = e.source;
            }
        }
        if source != 0 && !b.iter().flatten().any(|e| e.source == source && e.pending) {
            super::super::plic::set_masked(source, false);
        }
    }

    /// The object is gone: its source off when no other is on it
    pub fn release(vector: u32) {
        let mut b = BOUND.lock();
        let Some(source) = b.iter().flatten().find(|e| e.vector == vector).map(|e| e.source) else { return };
        for e in b.iter_mut() {
            if e.is_some_and(|e| e.vector == vector) {
                *e = None;
            }
        }
        let others = b.iter().flatten().filter(|e| e.source == source).count();
        let pending = b.iter().flatten().any(|e| e.source == source && e.pending);
        if others == 0 {
            super::super::plic::disable(source);
        } else if !pending {
            super::super::plic::set_masked(source, false);
        }
    }
}

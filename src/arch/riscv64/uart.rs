// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The console UART's input (step R6): what is typed on the serial
//! terminal, by the UART's receive interrupt through the PLIC, to the
//! kernel input channel as text (`drivers::keyboard::send_text`; inputd
//! gives it to the console). Output stays with SBI's debug console.
//!
//! A 16550 (QEMU's `virt`: `ns16550a`) or the VisionFive 2's DesignWare
//! UART (`snps,dw-apb-uart`: the same registers, `reg-shift` 2 and
//! `reg-io-width` 4; its "busy" interrupt, IIR 7, is cleared by reading
//! USR: untested), from the device tree, or ACPI's SPCR (a 16550 at
//! byte offsets).

use core::sync::atomic::{AtomicU64, Ordering};

use super::mmu::{self, AllocFn};

const RBR: u64 = 0;
const IER: u64 = 1;
const IIR: u64 = 2;
const LSR: u64 = 5;
/// DesignWare: the UART status register (reading it ends a busy interrupt)
const USR: u64 = 31;

/// The registers (virtual), reg-shift, reg-io-width (1 or 4)
static REGS: AtomicU64 = AtomicU64::new(0);
static SHIFT: AtomicU64 = AtomicU64::new(0);
static WIDTH: AtomicU64 = AtomicU64::new(1);
/// Bytes received
static RECEIVED: AtomicU64 = AtomicU64::new(0);

/// The console UART: (physical base, PLIC source, reg-shift, reg-io-width)
pub fn find() -> Option<(u64, u32, u64, u64)> {
    if let Some(n) = super::fdt::find_compatible(&["ns16550a", "ns16550", "snps,dw-apb-uart"]) {
        let irq = n.prop("interrupts").and_then(super::fdt::number)? as u32;
        let shift = n.prop("reg-shift").and_then(super::fdt::number).unwrap_or(0);
        let width = n.prop("reg-io-width").and_then(super::fdt::number).unwrap_or(1);
        return Some((n.reg()?.0, irq, shift, if width == 4 { 4 } else { 1 }));
    }
    // ACPI SPCR: the base address (a GAS, its address at 44), the GSI at 54
    let t = unsafe { super::acpi::table(b"SPCR") }?;
    let rd = |off: u64, n: usize| -> u64 {
        let p = mmu::phys_to_virt(t + off) as *const u8;
        (0..n).rev().fold(0u64, |v, i| (v << 8) | unsafe { core::ptr::read(p.add(i)) } as u64)
    };
    let irq = super::plic::source_of_gsi(rd(54, 4) as u32)?;
    Some((rd(44, 8), irq, 0, 1))
}

/// Map the UART's registers (once)
pub fn map(base: u64, shift: u64, width: u64, alloc: AllocFn) -> Option<()> {
    if REGS.load(Ordering::Acquire) == 0 {
        let va = unsafe { mmu::map_mmio(base, 0x1000, alloc) }.ok()?;
        SHIFT.store(shift, Ordering::Relaxed);
        WIDTH.store(width, Ordering::Relaxed);
        REGS.store(va, Ordering::Release);
    }
    Some(())
}

/// Register `r` read (0 before `map`)
pub fn read(r: u64) -> u32 {
    let va = REGS.load(Ordering::Acquire);
    if va == 0 {
        return 0;
    }
    let a = va + (r << SHIFT.load(Ordering::Relaxed));
    // SAFETY: the UART's mapped registers
    unsafe { if WIDTH.load(Ordering::Relaxed) == 4 { core::ptr::read_volatile(a as *const u32) } else { core::ptr::read_volatile(a as *const u8) as u32 } }
}

/// Register `r` written
pub fn write(r: u64, v: u32) {
    let va = REGS.load(Ordering::Acquire);
    if va == 0 {
        return;
    }
    let a = va + (r << SHIFT.load(Ordering::Relaxed));
    // SAFETY: as for read
    unsafe {
        if WIDTH.load(Ordering::Relaxed) == 4 {
            core::ptr::write_volatile(a as *mut u32, v)
        } else {
            core::ptr::write_volatile(a as *mut u8, v as u8)
        }
    }
}

/// The UART's interrupt: every byte waiting, to the input channel
fn on_interrupt(_irq: u32) {
    let mut buf = [0u8; 64];
    let mut n = 0;
    for _ in 0..1024 {
        let iir = read(IIR);
        if iir & 0xf == 7 {
            let _ = read(USR);
        }
        if read(LSR) & 1 == 0 {
            break;
        }
        buf[n] = read(RBR) as u8;
        n += 1;
        if n == buf.len() {
            crate::drivers::keyboard::send_text(&buf);
            RECEIVED.fetch_add(n as u64, Ordering::Relaxed);
            n = 0;
        }
    }
    crate::drivers::keyboard::send_text(&buf[..n]);
    RECEIVED.fetch_add(n as u64, Ordering::Relaxed);
}

/// The console's input on: the receive interrupt through the PLIC.
/// (physical base, PLIC source)
pub fn start_input(alloc: AllocFn) -> Result<(u64, u32), &'static str> {
    let (base, irq, shift, width) = find().ok_or("no console UART in the device tree or SPCR")?;
    map(base, shift, width, alloc).ok_or("cannot map the UART")?;
    // (what came before is the firmware's)
    while read(LSR) & 1 != 0 {
        let _ = read(RBR);
    }
    super::plic::enable(irq, on_interrupt)?;
    write(IER, 0x01); // received data available
    Ok((base, irq))
}

/// Bytes received since start_input
pub fn received() -> u64 {
    RECEIVED.load(Ordering::Relaxed)
}

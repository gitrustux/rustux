// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The Platform-Level Interrupt Controller (step R3): devices' wired
//! interrupts (QEMU's `virt` without the AIA; the VisionFive 2's JH7110).
//! Found in the device tree (`riscv,plic0` or `sifive,plic-1.0.0`; each
//! hart's S-mode context from `interrupts-extended`, the pairs whose cause
//! is 9: on the JH7110 hart 0, the S7 core, has none), or in ACPI's MADT
//! (the PLIC structure, and each RINTC's external interrupt controller
//! ID: the PLIC's ID and the context). QEMU 8.2's MADT has no PLIC
//! structure (9.0 added it), so under ACPI there the kernel has no
//! external interrupts and devices are polled; the MADT path is
//! untested against real tables.
//!
//! Registers: a priority per source (4 bytes each from 0), an enable
//! bitmap per context (0x2000 + 0x80 * context), and per context the
//! priority threshold and the claim/complete register (0x20_0000 +
//! 0x1000 * context). Every source goes to the boot hart for now (R4
//! may spread them); a source's handler runs between claim and complete.

use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::mmu::{self, AllocFn};
use super::percpu::MAX_CPUS;

const MAX_SOURCES: usize = 1024;
const ENABLE: u64 = 0x2000;
const CONTEXTS: u64 = 0x20_0000;

static BASE_PHYS: AtomicU64 = AtomicU64::new(0);
/// The priority and enable registers (the first 2 MiB), mapped
static REGS: AtomicU64 = AtomicU64::new(0);
static SOURCES: AtomicU32 = AtomicU32::new(0);
/// ACPI's global system interrupt number of source 0 (0 from a device tree)
static GSI_BASE: AtomicU32 = AtomicU32::new(0);
/// The device tree node's phandle (0: none, or from ACPI)
static PHANDLE: AtomicU32 = AtomicU32::new(0);
/// Each hart's S-mode context (by hart ID, `u32::MAX` none), and each
/// CPU's context registers, mapped
static HART_CONTEXT: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(u32::MAX) }; MAX_CPUS];
static CPU_CONTEXT: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static CPU_CONTEXT_ID: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(u32::MAX) }; MAX_CPUS];
static HANDLERS: [AtomicU64; MAX_SOURCES] = [const { AtomicU64::new(0) }; MAX_SOURCES];
static SPURIOUS: AtomicU64 = AtomicU64::new(0);
/// The enable words' read, change and write (sources are turned on and
/// off from system calls on any hart: drivers binding their interrupts)
static ENABLE_LOCK: crate::sync::IrqMutex<()> = crate::sync::IrqMutex::new(());
static UNHANDLED: AtomicU64 = AtomicU64::new(0);

/// Where the PLIC was described
pub struct Info {
    pub base: u64,
    pub sources: u32,
    pub from: &'static str,
}

unsafe fn w32(a: u64, v: u32) {
    core::ptr::write_volatile(a as *mut u32, v);
}

unsafe fn r32(a: u64) -> u32 {
    core::ptr::read_volatile(a as *const u32)
}

fn note_context(hart: u64, context: u32) {
    if let Some(c) = HART_CONTEXT.get(hart as usize) {
        c.store(context, Ordering::Relaxed);
    }
}

/// From the device tree: (base, sources)
fn from_fdt() -> Option<(u64, u32)> {
    let node = super::fdt::find_compatible(&["riscv,plic0", "sifive,plic-1.0.0", "starfive,jh7110-plic"])?;
    let (base, _) = node.reg()?;
    let sources = node.prop("riscv,ndev").and_then(super::fdt::number).unwrap_or(0) as u32;
    if let Some(ph) = node.prop("phandle").or_else(|| node.prop("linux,phandle")).and_then(|v| super::fdt::cell(v, 0)) {
        PHANDLE.store(ph, Ordering::Relaxed);
    }
    let ie = node.prop("interrupts-extended")?;
    // (phandle, cause) pairs, one per context; cause 9 is S-mode
    for (context, pair) in ie.chunks_exact(8).enumerate() {
        let phandle = u32::from_be_bytes([pair[0], pair[1], pair[2], pair[3]]);
        let cause = u32::from_be_bytes([pair[4], pair[5], pair[6], pair[7]]);
        if cause == 9 {
            if let Some(hart) = super::fdt::hart_of_intc(phandle) {
                note_context(hart, context as u32);
            }
        }
    }
    Some((base, sources))
}

/// From ACPI's MADT: the PLIC structure (type 0x1b) and the RINTCs
/// (type 0x18) naming it: (base, sources)
unsafe fn from_acpi() -> Option<(u64, u32)> {
    let t = super::acpi::table(b"APIC")?;
    let rd = |a: u64, n: usize| -> u64 {
        let p = mmu::phys_to_virt(a) as *const u8;
        let mut v = 0u64;
        for i in (0..n).rev() {
            v = (v << 8) | core::ptr::read(p.add(i)) as u64;
        }
        v
    };
    let end = t + rd(t + 4, 4);
    let (mut plic, mut base, mut sources) = (None, 0, 0);
    let mut at = t + 44;
    while at + 2 <= end {
        let (ty, len) = (rd(at, 1), rd(at + 1, 1));
        if len < 2 {
            break;
        }
        if ty == 0x1b && len >= 36 && plic.is_none() {
            plic = Some(rd(at + 3, 1));
            sources = rd(at + 12, 2) as u32;
            base = rd(at + 24, 8);
            GSI_BASE.store(rd(at + 32, 4) as u32, Ordering::Relaxed);
        }
        at += len;
    }
    let plic = plic?;
    let mut at = t + 44;
    while at + 2 <= end {
        let (ty, len) = (rd(at, 1), rd(at + 1, 1));
        if len < 2 {
            break;
        }
        if ty == 0x18 && len >= 24 && rd(at + 4, 4) & 1 != 0 {
            let ext = rd(at + 20, 4) as u32;
            if (ext >> 24) as u64 == plic {
                note_context(rd(at + 8, 8), ext & 0xffff);
            }
        }
        at += len;
    }
    Some((base, sources))
}

/// Find the PLIC and map its priority and enable registers; every source
/// off, its priority 0
pub unsafe fn init(alloc: AllocFn) -> Result<Info, &'static str> {
    let (base, sources, from) = if let Some((b, n)) = from_fdt() {
        (b, n, "device tree")
    } else if let Some((b, n)) = from_acpi() {
        (b, n, "ACPI MADT")
    } else {
        return Err("no PLIC in the device tree or the MADT");
    };
    let sources = if sources == 0 || sources as usize >= MAX_SOURCES { MAX_SOURCES as u32 - 1 } else { sources };
    let regs = mmu::map_mmio(base, CONTEXTS, alloc)?;
    BASE_PHYS.store(base, Ordering::Relaxed);
    REGS.store(regs, Ordering::Release);
    SOURCES.store(sources, Ordering::Relaxed);
    for irq in 1..=sources as u64 {
        w32(regs + 4 * irq, 0);
    }
    Ok(Info { base, sources, from })
}

/// The source of ACPI global system interrupt `gsi`
pub fn source_of_gsi(gsi: u32) -> Option<u32> {
    gsi.checked_sub(GSI_BASE.load(Ordering::Relaxed)).filter(|&s| s >= 1 && s <= sources())
}

/// The PLIC's phandle in the device tree (what an `interrupt-map` names)
pub fn phandle() -> Option<u32> {
    Some(PHANDLE.load(Ordering::Relaxed)).filter(|&p| p != 0)
}

pub fn sources() -> u32 {
    SOURCES.load(Ordering::Relaxed)
}

/// This CPU (hart `hart`) takes external interrupts: its context's
/// registers mapped, every source off for it, threshold 0, sie.SEIE on.
/// Its context number comes back.
pub unsafe fn init_cpu(cpu: usize, hart: u64, alloc: AllocFn) -> Result<u32, &'static str> {
    let context = HART_CONTEXT.get(hart as usize).map(|c| c.load(Ordering::Relaxed)).unwrap_or(u32::MAX);
    if context == u32::MAX {
        return Err("plic: no S-mode context for this hart");
    }
    let base = BASE_PHYS.load(Ordering::Relaxed);
    let regs = REGS.load(Ordering::Acquire);
    if regs == 0 || cpu >= MAX_CPUS {
        return Err("plic: not set up");
    }
    let ctx = mmu::map_mmio(base + CONTEXTS + 0x1000 * context as u64, 0x1000, alloc)?;
    for word in 0..(sources() as u64 + 32) / 32 {
        w32(regs + ENABLE + 0x80 * context as u64 + 4 * word, 0);
    }
    w32(ctx, 0);
    CPU_CONTEXT.get_unchecked(cpu).store(ctx, Ordering::Release);
    CPU_CONTEXT_ID.get_unchecked(cpu).store(context, Ordering::Release);
    core::arch::asm!("csrs sie, {}", in(reg) 1u64 << 9, options(nomem, nostack, preserves_flags));
    Ok(context)
}

/// Source `irq` on, to the boot CPU, with its handler (called with the
/// source's number)
pub fn enable(irq: u32, handler: fn(u32)) -> Result<(), &'static str> {
    let regs = REGS.load(Ordering::Acquire);
    let context = CPU_CONTEXT_ID[0].load(Ordering::Acquire);
    if regs == 0 || context == u32::MAX {
        return Err("plic: not set up");
    }
    if irq == 0 || irq > sources() {
        return Err("plic: no such source");
    }
    HANDLERS[irq as usize].store(handler as usize as u64, Ordering::Release);
    let _held = ENABLE_LOCK.lock();
    unsafe {
        w32(regs + 4 * irq as u64, 1);
        let word = regs + ENABLE + 0x80 * context as u64 + 4 * (irq as u64 / 32);
        w32(word, r32(word) | 1 << (irq % 32));
    }
    Ok(())
}

/// Source `irq` off
pub fn disable(irq: u32) {
    let regs = REGS.load(Ordering::Acquire);
    let context = CPU_CONTEXT_ID[0].load(Ordering::Acquire);
    if regs == 0 || context == u32::MAX || irq == 0 || irq > sources() {
        return;
    }
    let _held = ENABLE_LOCK.lock();
    unsafe {
        let word = regs + ENABLE + 0x80 * context as u64 + 4 * (irq as u64 / 32);
        w32(word, r32(word) & !(1 << (irq % 32)));
        w32(regs + 4 * irq as u64, 0);
    }
}

/// Source `irq` held back (priority 0: never delivered) or let through
/// again, its handler and enable bit kept: a level-triggered source's
/// mask until its driver has quieted the device (PCI INTx). The priority
/// is a register of its own per source, so no other source's bits are
/// read and written back (as the enable words would be)
pub fn set_masked(irq: u32, masked: bool) {
    let regs = REGS.load(Ordering::Acquire);
    if regs == 0 || irq == 0 || irq > sources() {
        return;
    }
    unsafe { w32(regs + 4 * irq as u64, if masked { 0 } else { 1 }) };
}

/// An external interrupt (from the trap handler): every pending source
/// claimed, handled and completed
pub fn on_interrupt() {
    let me = super::smp::cpu_number();
    let ctx = CPU_CONTEXT.get(me).map(|c| c.load(Ordering::Acquire)).unwrap_or(0);
    if ctx == 0 {
        SPURIOUS.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let mut any = false;
    loop {
        let irq = unsafe { r32(ctx + 4) };
        if irq == 0 {
            break;
        }
        any = true;
        let h = HANDLERS.get(irq as usize).map(|h| h.load(Ordering::Acquire)).unwrap_or(0);
        if h != 0 {
            let f: fn(u32) = unsafe { core::mem::transmute(h as usize) };
            f(irq);
        } else {
            UNHANDLED.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { w32(ctx + 4, irq) };
    }
    if !any {
        SPURIOUS.fetch_add(1, Ordering::Relaxed);
    }
}

/// (spurious, without a handler)
pub fn counts() -> (u64, u64) {
    (SPURIOUS.load(Ordering::Relaxed), UNHANDLED.load(Ordering::Relaxed))
}


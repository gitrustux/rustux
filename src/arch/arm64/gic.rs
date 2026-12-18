// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The ARM Generic Interrupt Controller (step A3), version 2 (QEMU virt's
//! default, GIC-400 on a Raspberry Pi 4) or 3 (most current machines),
//! found through ACPI's MADT. Interrupt IDs: 0-15 SGIs (between CPUs),
//! 16-31 PPIs (one per CPU: the timer), 32-1019 SPIs (devices).
//!
//! [`handle_irq`] is the exception vectors' interrupt hook: it takes each
//! pending interrupt, runs its handler and signals the end of it.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, AtomicU8, Ordering};

use super::acpi;
use super::exceptions::{Frame, IRQ_HANDLER};
use super::mmu;

static VERSION: AtomicU8 = AtomicU8::new(0);
/// The distributor (both versions), mapped
static GICD: AtomicU64 = AtomicU64::new(0);
/// GICv2: the CPU interface, mapped
static GICC: AtomicU64 = AtomicU64::new(0);
/// GICv3: the redistributor region, mapped, and its length
static GICR: AtomicU64 = AtomicU64::new(0);
static GICR_LEN: AtomicU64 = AtomicU64::new(0);
/// The redistributors' physical base (the ITS's MAPC may name one by it)
static GICR_PHYS: AtomicU64 = AtomicU64::new(0);

pub const MAX_IRQ: usize = 1020;
/// A handler per interrupt ID (0: none)
static HANDLERS: [AtomicU64; MAX_IRQ] = [const { AtomicU64::new(0) }; MAX_IRQ];
static SPURIOUS: AtomicU64 = AtomicU64::new(0);
/// The first LPI (GICv3: message-signalled interrupts through the ITS)
pub const LPI_FIRST: u32 = 8192;
/// Called with the INTID of each LPI (arm64/msi.rs)
pub static LPI_HANDLER: AtomicU64 = AtomicU64::new(0);
static UNHANDLED: AtomicU64 = AtomicU64::new(0);

unsafe fn w32(a: u64, v: u32) {
    core::ptr::write_volatile(a as *mut u32, v)
}
unsafe fn r32(a: u64) -> u32 {
    core::ptr::read_volatile(a as *const u32)
}

// Distributor registers
const GICD_CTLR: u64 = 0x000;
const GICD_TYPER: u64 = 0x004;
const GICD_IGROUPR: u64 = 0x080;
const GICD_ISENABLER: u64 = 0x100;
const GICD_ICENABLER: u64 = 0x180;
const GICD_IPRIORITYR: u64 = 0x400;
const GICD_ITARGETSR: u64 = 0x800;
const GICD_IROUTER: u64 = 0x6000;
// GICv2 CPU interface
const GICC_CTLR: u64 = 0x00;
const GICC_PMR: u64 = 0x04;
const GICC_IAR: u64 = 0x0c;
const GICC_EOIR: u64 = 0x10;

pub fn version() -> u8 {
    VERSION.load(Ordering::Relaxed)
}

/// Find the GIC in the MADT, map it, turn on the distributor and this
/// CPU's interface, and hook the exception vectors' IRQ entry
pub unsafe fn init(alloc: mmu::AllocFn) -> Result<u8, &'static str> {
    let m = acpi::madt().ok_or("gic: no MADT")?;
    if m.gicd == 0 {
        return Err("gic: the MADT has no distributor");
    }
    let mut ver = m.gic_version;
    if ver == 0 {
        // not said: a redistributor means version 3
        ver = if m.gicr_region.0 != 0 || m.cpus[..m.ncpus].iter().any(|c| c.gicr != 0) { 3 } else { 2 };
    }
    let gicd = mmu::map_mmio(m.gicd, 0x10000, alloc)?;
    GICD.store(gicd, Ordering::Relaxed);
    match ver {
        2 => {
            let c = m.cpus[..m.ncpus].iter().find(|c| c.gicc != 0).ok_or("gic: no CPU interface")?;
            GICC.store(mmu::map_mmio(c.gicc, 0x2000, alloc)?, Ordering::Relaxed);
        }
        3 | 4 => {
            let (base, len) = if m.gicr_region.0 != 0 {
                (m.gicr_region.0, m.gicr_region.1 as u64)
            } else {
                // per-CPU redistributors: map from the lowest to the highest
                let lo = m.cpus[..m.ncpus].iter().map(|c| c.gicr).filter(|&g| g != 0).min().ok_or("gic: no redistributor")?;
                let hi = m.cpus[..m.ncpus].iter().map(|c| c.gicr).max().unwrap_or(lo);
                (lo, hi - lo + 0x20000)
            };
            GICR.store(mmu::map_mmio(base, len, alloc)?, Ordering::Relaxed);
            GICR_PHYS.store(base, Ordering::Relaxed);
            GICR_LEN.store(len, Ordering::Relaxed);
        }
        _ => return Err("gic: unknown version"),
    }
    VERSION.store(ver, Ordering::Relaxed);
    init_distributor();
    init_cpu()?;
    IRQ_HANDLER.store(handle_irq as *const () as usize as u64, Ordering::Release);
    Ok(ver)
}

/// How many interrupt IDs the distributor has
pub fn lines() -> usize {
    let typer = unsafe { r32(GICD.load(Ordering::Relaxed) + GICD_TYPER) };
    (((typer & 0x1f) as usize + 1) * 32).min(MAX_IRQ)
}

unsafe fn init_distributor() {
    let d = GICD.load(Ordering::Relaxed);
    let v3 = version() >= 3;
    w32(d + GICD_CTLR, 0);
    if v3 {
        wait_rwp(d);
    }
    // every SPI: off, middle priority, to this CPU; the group the CPU
    // interface delivers: group 1 non-secure on v3 (ICC_IGRPEN1_EL1), group
    // 0 on v2 (GICC_CTLR and GICD_CTLR enable group 0 only: an SPI left in
    // group 1 there stays pending forever, as the first GICv2m MSIs did)
    for i in (32..lines()).step_by(32) {
        w32(d + GICD_ICENABLER + (i / 32) as u64 * 4, 0xffff_ffff);
        w32(d + GICD_IGROUPR + (i / 32) as u64 * 4, if v3 { 0xffff_ffff } else { 0 });
    }
    for i in (32..lines()).step_by(4) {
        w32(d + GICD_IPRIORITYR + i as u64, 0xa0a0_a0a0);
        if !v3 {
            w32(d + GICD_ITARGETSR + i as u64, 0x0101_0101);
        }
    }
    if v3 {
        // affinity routing (ARE_NS), group 1 non-secure on
        w32(d + GICD_CTLR, (1 << 4) | (1 << 1));
        wait_rwp(d);
    } else {
        w32(d + GICD_CTLR, 1);
    }
}

unsafe fn wait_rwp(d: u64) {
    for _ in 0..1_000_000 {
        if r32(d + GICD_CTLR) & (1 << 31) == 0 {
            return;
        }
    }
}

fn mpidr() -> u64 {
    let v: u64;
    unsafe { asm!("mrs {}, mpidr_el1", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

/// GICv3: this CPU's redistributor (its RD frame; SGI frame at +64 KiB)
unsafe fn my_redistributor() -> Option<u64> {
    let base = GICR.load(Ordering::Relaxed);
    let len = GICR_LEN.load(Ordering::Relaxed);
    let m = mpidr();
    let aff = ((m >> 32) & 0xff) << 24 | (m & 0x00ff_ffff);
    let mut off = 0;
    while off < len {
        let rd = base + off;
        let typer = core::ptr::read_volatile((rd + 0x08) as *const u64);
        if (typer >> 32) as u64 == aff {
            return Some(rd);
        }
        if typer & (1 << 4) != 0 {
            break; // Last
        }
        // 128 KiB a frame (256 KiB with virtual LPIs, GICv4)
        off += if typer & (1 << 1) != 0 { 0x40000 } else { 0x20000 };
    }
    None
}

/// This CPU's side: its redistributor awake (v3) and its interface on,
/// every priority let through. Each CPU runs this (A4).
pub unsafe fn init_cpu() -> Result<(), &'static str> {
    if version() >= 3 {
        let rd = my_redistributor().ok_or("gic: no redistributor for this CPU")?;
        // wake it: ProcessorSleep off, wait for ChildrenAsleep to clear
        let waker = rd + 0x14;
        w32(waker, r32(waker) & !(1 << 1));
        for _ in 0..1_000_000 {
            if r32(waker) & (1 << 2) == 0 {
                break;
            }
        }
        let sgi = rd + 0x10000;
        w32(sgi + 0x080, 0xffff_ffff); // SGIs and PPIs group 1
        for i in (0..32).step_by(4) {
            w32(sgi + 0x400 + i, 0xa0a0_a0a0);
        }
        // the system register interface
        let mut sre: u64;
        asm!("mrs {}, S3_0_C12_C12_5", out(reg) sre, options(nomem, nostack)); // ICC_SRE_EL1
        sre |= 1;
        asm!("msr S3_0_C12_C12_5, {}", "isb", in(reg) sre, options(nostack)); // ICC_SRE_EL1
        asm!("msr S3_0_C4_C6_0, {}", in(reg) 0xffu64, options(nostack)); // ICC_PMR_EL1
        asm!("msr S3_0_C12_C12_3, {}", in(reg) 0u64, options(nostack)); // ICC_BPR1_EL1
        asm!("msr S3_0_C12_C12_7, {}", "isb", in(reg) 1u64, options(nostack)); // ICC_IGRPEN1_EL1
    } else {
        let c = GICC.load(Ordering::Relaxed);
        let d = GICD.load(Ordering::Relaxed);
        for i in (0..32).step_by(4) {
            w32(d + GICD_IPRIORITYR + i, 0xa0a0_a0a0);
        }
        w32(c + GICC_PMR, 0xff);
        w32(c + GICC_CTLR, 1);
        // this CPU's own target bit (ITARGETSR0 reads back as it)
        let me = r32(d + GICD_ITARGETSR) as u8;
        if let Some(m) = CPU_IF_MASK.get(super::smp::cpu_number()) {
            m.store(me, Ordering::Relaxed);
        }
    }
    Ok(())
}

/// An SPI edge-triggered (GICD_ICFGR; level is the reset state): the
/// SPIs of a GICv2m frame, which a device's message only pulses
pub unsafe fn set_edge(intid: u32) {
    if intid < 32 || intid as usize >= MAX_IRQ {
        return;
    }
    let d = GICD.load(Ordering::Relaxed);
    let reg = d + 0xc00 + (intid / 16) as u64 * 4;
    w32(reg, r32(reg) | 2 << ((intid % 16) * 2));
}

/// GICv3: the boot CPU's redistributor (its RD frame), for the LPI tables
/// (its mapped address, and its physical one)
pub unsafe fn boot_redistributor() -> Option<(u64, u64)> {
    let rd = my_redistributor()?;
    Some((rd, GICR_PHYS.load(Ordering::Relaxed) + (rd - GICR.load(Ordering::Relaxed))))
}

/// Turn an interrupt on, with its handler (PPIs and SGIs on this CPU)
pub unsafe fn enable(intid: u32, handler: fn(u32)) {
    if intid as usize >= MAX_IRQ {
        return;
    }
    HANDLERS[intid as usize].store(handler as usize as u64, Ordering::Release);
    let bit = 1u32 << (intid % 32);
    if version() >= 3 && intid < 32 {
        if let Some(rd) = my_redistributor() {
            w32(rd + 0x10000 + 0x100, bit);
        }
    } else {
        let d = GICD.load(Ordering::Relaxed);
        if version() >= 3 {
            // SPIs to this CPU by affinity
            let m = mpidr();
            let aff = ((m >> 32) & 0xff) << 32 | (m & 0x00ff_ffff);
            core::ptr::write_volatile((d + GICD_IROUTER + intid as u64 * 8) as *mut u64, aff);
        }
        w32(d + GICD_ISENABLER + (intid / 32) as u64 * 4, bit);
    }
}

unsafe fn acknowledge() -> u32 {
    if version() >= 3 {
        let v: u64;
        asm!("mrs {}, S3_0_C12_C12_0", out(reg) v, options(nomem, nostack)); // ICC_IAR1_EL1
        v as u32 & 0xff_ffff
    } else {
        r32(GICC.load(Ordering::Relaxed) + GICC_IAR)
    }
}

unsafe fn end(iar: u32) {
    if version() >= 3 {
        asm!("msr S3_0_C12_C12_1, {}", in(reg) iar as u64, options(nostack)); // ICC_EOIR1_EL1
    } else {
        w32(GICC.load(Ordering::Relaxed) + GICC_EOIR, iar);
    }
}

/// The exception vectors' IRQ hook: every pending interrupt, handled
pub fn handle_irq(_frame: &mut Frame) {
    let mut handled = 0;
    loop {
        let iar = unsafe { acknowledge() };
        // (the whole ID: LPIs, from 8192, are MSIs through the ITS)
        let intid = if version() >= 3 { iar } else { iar & 0x3ff };
        if intid >= LPI_FIRST {
            handled += 1;
            let h = LPI_HANDLER.load(Ordering::Acquire);
            if h != 0 {
                let f: fn(u32) = unsafe { core::mem::transmute(h as usize) };
                f(intid);
            } else {
                UNHANDLED.fetch_add(1, Ordering::Relaxed);
            }
            unsafe { end(iar) };
            continue;
        }
        if (1020..1024).contains(&intid) {
            // (1023 after the last one is the normal end; spurious only
            // when the exception came with nothing pending)
            if intid == 1023 && handled == 0 {
                SPURIOUS.fetch_add(1, Ordering::Relaxed);
            }
            return;
        }
        handled += 1;
        let h = HANDLERS[intid as usize].load(Ordering::Acquire);
        if h != 0 {
            let f: fn(u32) = unsafe { core::mem::transmute(h as usize) };
            f(intid);
        } else {
            UNHANDLED.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { end(iar) };
    }
}

/// GICv2: each CPU's own bit in the target lists (by CPU number)
static CPU_IF_MASK: [AtomicU8; super::smp::MAX_CPUS] = [const { AtomicU8::new(0) }; super::smp::MAX_CPUS];

/// Send software interrupt `intid` (0-15) to CPU number `cpu`
pub unsafe fn send_sgi(intid: u32, cpu: usize, mpidr: u64) {
    if version() >= 3 {
        let aff0 = mpidr & 0xff;
        let v = ((mpidr >> 32) & 0xff) << 48 | ((mpidr >> 16) & 0xff) << 32 | ((mpidr >> 8) & 0xff) << 16
            | (intid as u64 & 0xf) << 24 | (1u64 << (aff0 & 0xf));
        asm!("dsb ishst", "msr S3_0_C12_C11_5, {}", "isb", in(reg) v, options(nostack)); // ICC_SGI1R_EL1
    } else {
        let mask = CPU_IF_MASK.get(cpu).map_or(0, |m| m.load(Ordering::Relaxed)) as u32;
        if mask != 0 {
            asm!("dsb ishst", options(nostack, preserves_flags));
            w32(GICD.load(Ordering::Relaxed) + 0xf00, (mask << 16) | (intid & 0xf));
        }
    }
}

pub fn counts() -> (u64, u64) {
    (SPURIOUS.load(Ordering::Relaxed), UNHANDLED.load(Ordering::Relaxed))
}


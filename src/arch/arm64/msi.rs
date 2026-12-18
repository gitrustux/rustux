// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Message-signalled interrupts on aarch64 (PORTING.md A6), behind the
//! slots the portable interrupt objects use (`kobj::interrupt`, MSI_FIRST
//! to MSI_FIRST + MSI_COUNT): a device writes a message, a slot's object
//! is signalled. Which controller turns the write into an interrupt comes
//! from ACPI's MADT:
//!
//! - **GICv2m** (a GICv2 with an MSI frame): each slot is one of the
//!   frame's SPIs, edge-triggered; the device writes the SPI's number to
//!   the frame's MSI_SETSPI_NS register.
//! - **GICv3 ITS**: each slot is an LPI (8192 + n). The ITS translates a
//!   write of an event number by a device to its GITS_TRANSLATER into
//!   that LPI: the device is mapped once (MAPD, with an interrupt
//!   translation table of its own), each slot's event then (MAPTI). The
//!   PCI requester ID is taken as the ITS device ID, as QEMU's IORT table
//!   maps it (a board whose IORT maps otherwise needs IORT read: later).
//!   The boot CPU's redistributor receives every LPI (collection 0).
//!
//! The ITS's tables live in ordinary RAM, cacheable and inner shareable
//! as the registers ask for; commands are written to a queue in RAM and
//! the ITS told where they end (CWRITER), then waited for (CREADR).

use super::{acpi, gic, mmu};
use crate::arch::types::RxStatus;
use crate::kobj::interrupt::{Interrupt, MSI_COUNT, MSI_FIRST};
use crate::sync::SpinMutex;
use core::sync::atomic::{AtomicU64, AtomicU8, Ordering};

const NONE: u8 = 0;
const V2M: u8 = 1;
const ITS: u8 = 2;
static KIND: AtomicU8 = AtomicU8::new(NONE);

// GICv2m: the frame (physical, for the message), its first SPI and count
static V2M_PHYS: AtomicU64 = AtomicU64::new(0);
static V2M_SPI_BASE: AtomicU64 = AtomicU64::new(0);
static V2M_SPI_COUNT: AtomicU64 = AtomicU64::new(0);
const MSI_SETSPI_NS: u64 = 0x040;
const MSI_TYPER: u64 = 0x008;

// GICv3 ITS registers (control frame; the translation frame follows it)
const GITS_CTLR: u64 = 0x0000;
const GITS_TYPER: u64 = 0x0008;
const GITS_CBASER: u64 = 0x0080;
const GITS_CWRITER: u64 = 0x0088;
const GITS_CREADR: u64 = 0x0090;
const GITS_BASER: u64 = 0x0100;
const GITS_TRANSLATER: u64 = 0x1_0040;
// redistributor (RD frame)
const GICR_CTLR: u64 = 0x0000;
const GICR_TYPER: u64 = 0x0008;
const GICR_PROPBASER: u64 = 0x0070;
const GICR_PENDBASER: u64 = 0x0078;

/// LPI ID bits: IDs up to 2^14, i.e. LPIs 8192..16383 (only the first
/// MSI_COUNT are used)
const LPI_ID_BITS: u32 = 14;
/// Events per device's table: 2^6 = MSI_COUNT
const EVENT_BITS: u32 = 6;
/// Inner shareable, write-back read/write-allocate (BASER, CBASER,
/// PROPBASER, PENDBASER all place these fields alike)
const INNER_WB: u64 = 0b111 << 7;
const INNER_SHAREABLE: u64 = 0b01 << 10;

struct Its {
    base: u64,
    phys: u64,
    /// the command queue (one page: 128 commands) and where the next goes
    cmdq: u64,
    cwriter: u64,
    /// the LPI configuration table (a byte per LPI)
    prop: u64,
    /// collection 0's target (MAPC's RDbase field)
    rdbase: u64,
    itt_entry: u64,
    /// devices mapped so far (requester IDs; u32::MAX: free)
    devices: [u32; 32],
}

static ITS_STATE: SpinMutex<Option<Its>> = SpinMutex::new(None);
/// Each slot's requester ID (ITS), so that release can discard its event
static SLOT_RID: [AtomicU64; MSI_COUNT as usize] = [const { AtomicU64::new(0) }; MSI_COUNT as usize];

fn page() -> Option<u64> {
    let p = crate::mm::pmm::pmm_alloc_kernel_page().ok()?;
    unsafe { core::ptr::write_bytes(mmu::phys_to_virt(p) as *mut u8, 0, 4096) };
    Some(p)
}

/// `count` zeroed contiguous pages aligned to 2^align_log2 pages
fn pages(count: usize, align_log2: u8) -> Result<u64, &'static str> {
    let p = crate::mm::pmm::pmm_alloc_contiguous(count, 0, align_log2).map_err(|_| "msi: no contiguous memory for the ITS")?;
    unsafe { core::ptr::write_bytes(mmu::phys_to_virt(p) as *mut u8, 0, count * 4096) };
    Ok(p)
}

unsafe fn r64(a: u64) -> u64 {
    core::ptr::read_volatile(a as *const u64)
}
unsafe fn w64(a: u64, v: u64) {
    core::ptr::write_volatile(a as *mut u64, v)
}
unsafe fn r32(a: u64) -> u32 {
    core::ptr::read_volatile(a as *const u32)
}
unsafe fn w32(a: u64, v: u32) {
    core::ptr::write_volatile(a as *mut u32, v)
}

/// Find the MSI controller and set it up; what was found, for the log
pub unsafe fn init(alloc: mmu::AllocFn) -> &'static str {
    let Some(m) = acpi::madt() else { return "no MADT" };
    if m.its != 0 && gic::version() >= 3 {
        match init_its(m.its, alloc) {
            Ok(()) => {
                KIND.store(ITS, Ordering::Release);
                gic::LPI_HANDLER.store(on_lpi as *const () as usize as u64, Ordering::Release);
                return "GICv3 ITS";
            }
            Err(e) => return e,
        }
    }
    if m.v2m != 0 {
        let Ok(frame) = mmu::map_mmio(m.v2m, 0x1000, alloc) else { return "msi: cannot map the GICv2m frame" };
        let (base, count) = m.v2m_spis.unwrap_or_else(|| {
            let t = r32(frame + MSI_TYPER);
            ((t >> 16) & 0x3ff, t & 0x3ff)
        });
        V2M_PHYS.store(m.v2m, Ordering::Relaxed);
        V2M_SPI_BASE.store(base as u64, Ordering::Relaxed);
        V2M_SPI_COUNT.store(count.min(MSI_COUNT) as u64, Ordering::Relaxed);
        KIND.store(V2M, Ordering::Release);
        return "GICv2m";
    }
    "none (devices poll)"
}

unsafe fn init_its(phys: u64, alloc: mmu::AllocFn) -> Result<(), &'static str> {
    let (rd, rd_phys) = gic::boot_redistributor().ok_or("msi: no redistributor")?;
    if r64(rd + GICR_TYPER) & 1 == 0 {
        return Err("msi: the redistributor has no LPIs");
    }
    let base = mmu::map_mmio(phys, 0x2_0000, alloc)?;
    // off, and quiescent, while it is set up
    w32(base + GITS_CTLR, 0);
    for _ in 0..1_000_000 {
        if r32(base + GITS_CTLR) & (1 << 31) != 0 {
            break;
        }
    }
    let typer = r64(base + GITS_TYPER);
    let itt_entry = ((typer >> 4) & 0xf) + 1;
    let dev_bits = (((typer >> 13) & 0x1f) + 1).min(16);
    let pta = typer & (1 << 19) != 0;

    // the tables the ITS asks for: devices (one entry per device ID up to
    // 2^dev_bits) and collections; flat, 4 KiB pages
    for n in 0..8u64 {
        let reg = base + GITS_BASER + n * 8;
        let v = r64(reg);
        let kind = (v >> 56) & 7;
        if kind == 0 {
            continue;
        }
        let esize = ((v >> 48) & 0x1f) + 1;
        let entries: u64 = if kind == 1 { 1 << dev_bits } else { 64 };
        let npages = ((entries * esize + 4095) / 4096).clamp(1, 256);
        let t = pages(npages as usize, 0)?;
        let want = (1 << 63) | (0b111 << 59) | (kind << 56) | ((esize - 1) << 48) | (t & 0x0000_ffff_ffff_f000) | INNER_SHAREABLE | (npages - 1);
        w64(reg, want);
        if (r64(reg) >> 8) & 3 != 0 {
            return Err("msi: the ITS wants table pages larger than 4 KiB");
        }
    }
    // the command queue: one page
    let cmdq = page().ok_or("msi: no page for the ITS")?;
    w64(base + GITS_CBASER, (1 << 63) | (0b111 << 59) | cmdq | INNER_SHAREABLE);
    w64(base + GITS_CWRITER, 0);

    // the redistributor's LPI tables: configuration (a byte per LPI) and
    // pending bits (64 KiB aligned), then LPIs on
    let prop_pages = ((1usize << LPI_ID_BITS) - gic::LPI_FIRST as usize + 4095) / 4096;
    let prop = pages(prop_pages, 0)?;
    let pend = pages(16, 4)?;
    w64(rd + GICR_PROPBASER, prop | INNER_WB | INNER_SHAREABLE | (LPI_ID_BITS as u64 - 1));
    w64(rd + GICR_PENDBASER, (1 << 62) | pend | INNER_WB | INNER_SHAREABLE);
    asm_dsb();
    w32(rd + GICR_CTLR, r32(rd + GICR_CTLR) | 1);

    w32(base + GITS_CTLR, 1);
    // collection 0: the boot CPU's redistributor
    let rdbase = if pta { rd_phys >> 16 } else { (r64(rd + GICR_TYPER) >> 8) & 0xffff };
    let mut its = Its { base, phys, cmdq, cwriter: 0, prop: mmu::phys_to_virt(prop), rdbase, itt_entry, devices: [u32::MAX; 32] };
    its.command([0x09, 0, (1 << 63) | (rdbase << 16), 0])?; // MAPC
    its.sync()?;
    *ITS_STATE.lock() = Some(its);
    Ok(())
}

fn asm_dsb() {
    unsafe { core::arch::asm!("dsb ish", options(nostack, preserves_flags)) };
}

impl Its {
    /// Queue a command and wait until the ITS has read it
    fn command(&mut self, c: [u64; 4]) -> Result<(), &'static str> {
        unsafe {
            let at = mmu::phys_to_virt(self.cmdq) + self.cwriter;
            for (i, v) in c.iter().enumerate() {
                w64(at + i as u64 * 8, *v);
            }
            asm_dsb();
            self.cwriter = (self.cwriter + 32) % 4096;
            w64(self.base + GITS_CWRITER, self.cwriter);
            for _ in 0..10_000_000 {
                let r = r64(self.base + GITS_CREADR);
                if r & 1 != 0 {
                    return Err("msi: the ITS stalled on a command");
                }
                if r & 0xfffe0 == self.cwriter {
                    return Ok(());
                }
            }
        }
        Err("msi: the ITS does not answer")
    }

    fn sync(&mut self) -> Result<(), &'static str> {
        self.command([0x05, 0, self.rdbase << 16, 0])
    }

    /// The device's translation table, mapped the first time it asks
    fn map_device(&mut self, rid: u32) -> Result<(), RxStatus> {
        if self.devices.contains(&rid) {
            return Ok(());
        }
        let slot = self.devices.iter().position(|&d| d == u32::MAX).ok_or(RxStatus::ERR_NO_RESOURCES)?;
        // (one page holds 2^EVENT_BITS entries of up to 64 bytes)
        let _ = self.itt_entry;
        let itt = page().ok_or(RxStatus::ERR_NO_MEMORY)?;
        self.command([0x08 | (rid as u64) << 32, (EVENT_BITS - 1) as u64, (1 << 63) | itt, 0]).map_err(|_| RxStatus::ERR_IO)?;
        self.devices[slot] = rid;
        Ok(())
    }
}

/// The message a device must write for `vector` (an MSI slot), the
/// translation set up first; `rid` is the device's PCI requester ID
pub fn prepare(vector: u32, rid: u32) -> Result<(u64, u32), RxStatus> {
    let n = vector.checked_sub(MSI_FIRST).filter(|&n| n < MSI_COUNT).ok_or(RxStatus::ERR_INVALID_ARGS)?;
    match KIND.load(Ordering::Acquire) {
        V2M => {
            if n as u64 >= V2M_SPI_COUNT.load(Ordering::Relaxed) {
                return Err(RxStatus::ERR_NO_RESOURCES);
            }
            let spi = V2M_SPI_BASE.load(Ordering::Relaxed) as u32 + n;
            unsafe {
                gic::set_edge(spi);
                gic::enable(spi, on_spi);
            }
            Ok((V2M_PHYS.load(Ordering::Relaxed) + MSI_SETSPI_NS, spi))
        }
        ITS => {
            let mut g = ITS_STATE.lock();
            let its = g.as_mut().ok_or(RxStatus::ERR_BAD_STATE)?;
            its.map_device(rid)?;
            let lpi = gic::LPI_FIRST + n;
            unsafe { core::ptr::write_volatile((its.prop + n as u64) as *mut u8, 0xa0 | 1) };
            asm_dsb();
            let ok = its.command([0x0a | (rid as u64) << 32, n as u64 | (lpi as u64) << 32, 0, 0]).is_ok() // MAPTI
                && its.command([0x0c | (rid as u64) << 32, n as u64, 0, 0]).is_ok() // INV
                && its.sync().is_ok();
            if !ok {
                return Err(RxStatus::ERR_IO);
            }
            SLOT_RID[n as usize].store(rid as u64, Ordering::Relaxed);
            Ok((its.phys + GITS_TRANSLATER, n))
        }
        _ => Err(RxStatus::ERR_NOT_SUPPORTED),
    }
}

/// A slot no longer used: its translation removed
pub fn release(vector: u32) {
    let Some(n) = vector.checked_sub(MSI_FIRST).filter(|&n| n < MSI_COUNT) else { return };
    if KIND.load(Ordering::Acquire) == ITS {
        let mut g = ITS_STATE.lock();
        if let Some(its) = g.as_mut() {
            let rid = SLOT_RID[n as usize].load(Ordering::Relaxed);
            unsafe { core::ptr::write_volatile((its.prop + n as u64) as *mut u8, 0xa0) };
            let _ = its.command([0x0f | rid << 32, n as u64, 0, 0]); // DISCARD
            let _ = its.sync();
        }
    }
    // (a GICv2m SPI stays enabled: unbound, its firing is ignored)
}

fn on_spi(intid: u32) {
    let n = intid - V2M_SPI_BASE.load(Ordering::Relaxed) as u32;
    Interrupt::dispatch_vector(MSI_FIRST + n);
}

fn on_lpi(intid: u32) {
    if let Some(n) = intid.checked_sub(gic::LPI_FIRST).filter(|&n| n < MSI_COUNT) {
        Interrupt::dispatch_vector(MSI_FIRST + n);
    }
}

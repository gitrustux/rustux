// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Intel VT-d, DMA remapping (AI7b, 2026-12-23; docs/LAB.md "AI7b"): the
//! same service as AMD-Vi (`super`), for Intel machines.
//!
//! VT-d has no "no entry, no translation": once translation is on, a
//! device without a context entry is blocked. So every device on PCI
//! segment 0 gets a **pass-through** context entry (translation type 10b:
//! its DMA as without an IOMMU), and a confined device gets one pointing
//! at its own second-level tables (each pinned page at its own address,
//! plus the firmware's RMRR ranges for it). A unit without pass-through
//! (ECAP.PT) is not turned on. Invalidation is through the registers
//! (context command, IOTLB), not the invalidation queue. Faults are read
//! from the fault recording registers about once a second (QEMU's
//! intel-iommu records them, so its tests see "blocked a DMA write").
//! Interrupt remapping stays off: MSIs go through untouched.
//!
//! Not handled: devices behind a PCIe-to-PCI bridge (their DMA arrives
//! with the bridge's requester ID, which stays passed through: such a
//! device is not really confined), RMRR scopes with a path through a
//! bridge, segments other than 0, the scalable mode.
//!
//! References: Intel Virtualization Technology for Directed I/O,
//! Architecture Specification (D51397), rev 4.x: the root and context
//! entries (9.1-9.3), second-level paging (9.8), the registers (10.4), the
//! fault recording registers (7.2.1), the DMAR table (8).

use super::{bdf, hex, log, virt, zeroed_pages, ACTIVE, FAULTS, FOUND, GEN, PAGE};
use crate::arch::mmu as kernel_map;
use crate::mm::pmm;
use crate::sync::IrqMutex;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, Ordering};

// registers
const R_CAP: u64 = 0x08;
const R_ECAP: u64 = 0x10;
const R_GCMD: u64 = 0x18;
const R_GSTS: u64 = 0x1C;
const R_RTADDR: u64 = 0x20;
const R_CCMD: u64 = 0x28;
const R_FSTS: u64 = 0x34;

const G_TE: u32 = 1 << 31;
const G_SRTP: u32 = 1 << 30;
const G_WBF: u32 = 1 << 27;
/// GSTS without its one-shot bits, to write back into GCMD
const G_KEEP: u32 = 0x96FF_FFFF;

// second-level entries
const SL_R: u64 = 1;
const SL_W: u64 = 2;
const ADDR: u64 = 0x000F_FFFF_FFFF_F000;

/// The domain of every passed-through device
const PT_DID: u16 = 1;

struct Unit {
    regs: u64,
    /// the IOTLB registers' offset (ECAP.IRO)
    iotlb: u64,
    /// the fault recording registers' offset and number (CAP.FRO, NFR)
    fro: u64,
    nfr: u64,
    rwbf: bool,
}

struct Domain {
    id: u16,
    gen: u64,
    root: u64,
    pages: BTreeMap<u64, u32>,
}

struct State {
    units: Vec<Unit>,
    /// 256 context tables, one a bus (65536 entries of 16 bytes)
    ctx: u64,
    /// 3 or 4 levels of second-level tables; the context entries' AW
    levels: u64,
    aw: u64,
    /// page walks not snooped (ECAP.C clear): the tables flushed from the cache
    flush: bool,
    /// caching mode (CAP.CM): new entries invalidated too
    cm: bool,
    domains: BTreeMap<u16, Domain>,
    next_id: u16,
    max_id: u16,
    /// RMRR: requester id, start, end (exclusive)
    rmrr: Vec<(u16, u64, u64)>,
}

static STATE: IrqMutex<Option<State>> = IrqMutex::new(None);
static ON: AtomicBool = AtomicBool::new(false);

/// Whether VT-d (and not AMD-Vi) is in use
pub fn on() -> bool {
    ON.load(Ordering::Acquire)
}

unsafe fn rd32(u: &Unit, r: u64) -> u32 {
    read_volatile((u.regs + r) as *const u32)
}
unsafe fn wr32(u: &Unit, r: u64, v: u32) {
    write_volatile((u.regs + r) as *mut u32, v)
}
unsafe fn rd64(u: &Unit, r: u64) -> u64 {
    read_volatile((u.regs + r) as *const u64)
}
unsafe fn wr64(u: &Unit, r: u64, v: u64) {
    write_volatile((u.regs + r) as *mut u64, v)
}

/// Spin until `done`; false (and said) when it never is
fn wait(what: &str, mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..50_000_000u64 {
        if done() {
            return true;
        }
        core::hint::spin_loop();
    }
    log("iommu: VT-d did not complete: ");
    log(what);
    log("\n");
    false
}

/// Write a table entry's bytes back to memory when the unit's page walks
/// do not look in the CPU's caches
fn clflush(on: bool, p: *const u64, bytes: usize) {
    if !on {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    unsafe {
        let mut a = (p as usize) & !63;
        while a < p as usize + bytes {
            core::arch::asm!("clflush [{}]", in(reg) a, options(nostack));
            a += 64;
        }
        core::arch::asm!("mfence", options(nostack));
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = (p, bytes);
}

/// A one-shot GCMD command, or TE: wait for its status
unsafe fn gcmd(u: &Unit, bit: u32, what: &str) -> bool {
    let keep = rd32(u, R_GSTS) & G_KEEP;
    wr32(u, R_GCMD, keep | bit);
    match bit {
        G_WBF => wait(what, || rd32(u, R_GSTS) & G_WBF == 0),
        _ => wait(what, || rd32(u, R_GSTS) & bit != 0),
    }
}

impl State {
    /// The context cache for `rid` (domain `did`): device-selective
    unsafe fn flush_ctx(&self, rid: u16, did: u16) {
        for u in &self.units {
            if u.rwbf {
                gcmd(u, G_WBF, "write buffer flush");
            }
            wr64(u, R_CCMD, 1 << 63 | 3 << 61 | (rid as u64) << 16 | did as u64);
            wait("context invalidation", || rd64(u, R_CCMD) >> 63 == 0);
        }
    }

    /// Every cached translation of domain `did` (writes drained, reads too)
    unsafe fn flush_domain(&self, did: u16) {
        for u in &self.units {
            if u.rwbf {
                gcmd(u, G_WBF, "write buffer flush");
            }
            wr64(u, u.iotlb + 8, 1 << 63 | 2 << 60 | 1 << 49 | 1 << 48 | (did as u64) << 32);
            wait("IOTLB invalidation", || rd64(u, u.iotlb + 8) >> 63 == 0);
        }
    }

    /// `rid`'s context entry: its domain's tables, or passed through. A
    /// present entry is taken away first (and invalidated) as the
    /// specification asks, so the device is blocked for a moment.
    unsafe fn write_ctx(&self, rid: u16, d: Option<&Domain>) {
        let e = virt(self.ctx + rid as u64 * 16);
        let old = ((read_volatile(e.add(1)) >> 8) & 0xFFFF) as u16;
        if read_volatile(e) & 1 != 0 {
            write_volatile(e, 0);
            clflush(self.flush, e, 16);
            self.flush_ctx(rid, old);
            self.flush_domain(old);
        }
        let (lo, did) = match d {
            Some(d) => ((d.root & ADDR) | 1, d.id),       // TT 00: through the tables, faults recorded
            None => (2 << 2 | 1, PT_DID),                  // TT 10: passed through
        };
        write_volatile(e.add(1), self.aw | (did as u64) << 8);
        core::sync::atomic::fence(Ordering::SeqCst);
        write_volatile(e, lo);
        clflush(self.flush, e, 16);
        self.flush_ctx(rid, did);
    }

    /// The last-level entry for `iova` in a domain, its tables made
    unsafe fn leaf(&self, root: u64, iova: u64, make: bool) -> Option<*mut u64> {
        if iova >> (12 + 9 * self.levels) != 0 {
            return None;
        }
        let mut t = root;
        for level in (2..=self.levels).rev() {
            let e = virt(t).add(((iova >> (12 + 9 * (level - 1))) & 0x1FF) as usize);
            let v = read_volatile(e);
            t = if v & (SL_R | SL_W) != 0 {
                v & ADDR
            } else {
                if !make {
                    return None;
                }
                let n = zeroed_pages(1)?;
                clflush(self.flush, virt(n), PAGE as usize);
                write_volatile(e, n | SL_R | SL_W);
                clflush(self.flush, e, 8);
                n
            };
        }
        Some(virt(t).add(((iova >> 12) & 0x1FF) as usize))
    }
}

struct Dmar {
    units: Vec<u64>,
    rmrr: Vec<(u16, u64, u64)>,
    deep: bool,
}

/// The DMAR table: the remapping units (DRHD) and reserved ranges (RMRR)
/// of segment 0
unsafe fn parse_dmar(t: u64) -> Option<Dmar> {
    let b = |o: u64| -> u8 { *(kernel_map::phys_to_virt(t + o) as *const u8) };
    let w = |o: u64| -> u16 { core::ptr::read_unaligned(kernel_map::phys_to_virt(t + o) as *const u16) };
    let q = |o: u64| -> u64 { core::ptr::read_unaligned(kernel_map::phys_to_virt(t + o) as *const u64) };
    let len = core::ptr::read_unaligned(kernel_map::phys_to_virt(t + 4) as *const u32) as u64;
    if !(48..=1 << 20).contains(&len) {
        return None;
    }
    let mut r = Dmar { units: Vec::new(), rmrr: Vec::new(), deep: false };
    let mut o = 48u64;
    while o + 4 <= len {
        let (ty, l) = (w(o), w(o + 2) as u64);
        if l < 8 || o + l > len {
            break;
        }
        match ty {
            0 if l >= 16 && w(o + 6) == 0 => {
                let base = q(o + 8);
                if base != 0 && !r.units.contains(&base) {
                    r.units.push(base);
                }
            }
            1 if l >= 24 && w(o + 6) == 0 => {
                let (start, limit) = (q(o + 8) & !(PAGE - 1), q(o + 16));
                let end = (limit.saturating_add(1) + PAGE - 1) & !(PAGE - 1);
                let mut s = o + 24;
                while s + 6 <= o + l {
                    let sl = b(s + 1) as u64;
                    if sl < 6 || s + sl > o + l {
                        break;
                    }
                    if sl == 8 {
                        let rid = (b(s + 5) as u16) << 8 | (b(s + 6) as u16 & 31) << 3 | (b(s + 7) as u16 & 7);
                        r.rmrr.push((rid, start, end));
                    } else {
                        r.deep = true;
                    }
                    s += sl;
                }
            }
            _ => {}
        }
        o += l;
    }
    Some(r)
}

/// At boot (from `super::init` when there is no IVRS): find the VT-d
/// units and, when `enable`, turn them on with every device passed
/// through. False when there is no DMAR table.
pub fn init(enable: bool) -> bool {
    let Some(t) = (unsafe { crate::arch::smp::find_table(b"DMAR") }) else { return false };
    let Some(d) = (unsafe { parse_dmar(t) }) else {
        log("iommu: the DMAR table could not be read\n");
        return true;
    };
    FOUND.store(d.units.len() as u64, Ordering::Release);
    let mut buf = [0u8; 18];
    if d.units.is_empty() {
        log("iommu: the DMAR table lists no unit for segment 0\n");
        return true;
    }
    if !enable {
        log("iommu: VT-d found, not turned on (the Lab session or iommu=on turns it on)\n");
        return true;
    }
    // the units' registers and what they can do (all must allow the same)
    let mut units = Vec::new();
    let (mut sagaw, mut coherent, mut cm, mut max_id) = (0x1Fu64, true, false, u16::MAX);
    for &base in &d.units {
        let Ok(regs) = (unsafe { kernel_map::map_mmio(base, 0x1000, || pmm::pmm_alloc_kernel_page().ok()) }) else { continue };
        let probe = Unit { regs, iotlb: 0, fro: 0, nfr: 0, rwbf: false };
        let (cap, ecap) = unsafe { (rd64(&probe, R_CAP), rd64(&probe, R_ECAP)) };
        if ecap & (1 << 6) == 0 {
            log("iommu: VT-d at ");
            log(hex(base, &mut buf));
            log(" cannot pass devices through (ECAP.PT): not turned on\n");
            return true;
        }
        sagaw &= (cap >> 8) & 0x1F;
        coherent &= ecap & 1 != 0;
        cm |= cap & (1 << 7) != 0;
        max_id = max_id.min((1u32 << (4 + 2 * (cap & 7))).min(65535) as u16 - 1);
        units.push(Unit {
            regs,
            iotlb: ((ecap >> 8) & 0x3FF) * 16,
            fro: ((cap >> 24) & 0x3FF) * 16,
            nfr: ((cap >> 40) & 0xFF) + 1,
            rwbf: cap & (1 << 4) != 0,
        });
    }
    // 4-level tables (48 bits) when every unit has them, else 3 (39 bits)
    let (levels, aw) = if sagaw & 4 != 0 {
        (4, 2)
    } else if sagaw & 2 != 0 {
        (3, 1)
    } else {
        log("iommu: VT-d units without a common 3- or 4-level table: not turned on\n");
        return true;
    };
    let (Some(root), Some(ctx)) = (zeroed_pages(1), zeroed_pages(256)) else {
        log("iommu: no memory for the VT-d tables\n");
        return true;
    };
    let flush = !coherent;
    unsafe {
        for bus in 0..256u64 {
            let r = virt(root).add(bus as usize * 2);
            write_volatile(r, (ctx + bus * PAGE) | 1);
            for devfn in 0..256u64 {
                let e = virt(ctx + bus * PAGE + devfn * 16);
                write_volatile(e.add(1), aw | (PT_DID as u64) << 8);
                write_volatile(e, 2 << 2 | 1);
            }
        }
        clflush(flush, virt(root), PAGE as usize);
        clflush(flush, virt(ctx), 256 * PAGE as usize);
    }
    let mut on = Vec::new();
    for u in units {
        let ok = unsafe {
            if rd32(&u, R_GSTS) & G_TE != 0 {
                // (the firmware left it on: off while the tables change)
                wr32(&u, R_GCMD, rd32(&u, R_GSTS) & G_KEEP & !G_TE);
                wait("translation off", || rd32(&u, R_GSTS) & G_TE == 0);
            }
            wr64(&u, R_RTADDR, root);
            let mut ok = gcmd(&u, G_SRTP, "root table pointer");
            wr64(&u, R_CCMD, 1 << 63 | 1 << 61);
            ok &= wait("global context invalidation", || rd64(&u, R_CCMD) >> 63 == 0);
            wr64(&u, u.iotlb + 8, 1 << 63 | 1 << 60);
            ok &= wait("global IOTLB invalidation", || rd64(&u, u.iotlb + 8) >> 63 == 0);
            wr32(&u, R_FSTS, rd32(&u, R_FSTS) & 0x7D); // what the firmware left
            ok && gcmd(&u, G_TE, "translation on")
        };
        if ok {
            on.push(u);
        }
    }
    if on.is_empty() {
        return true;
    }
    log("iommu: VT-d on (");
    log(if levels == 4 { "48-bit" } else { "39-bit" });
    log(" tables): every device passed through until one is confined\n");
    if d.deep {
        log("iommu: VT-d: RMRR entries behind a bridge are not used\n");
    }
    *STATE.lock() = Some(State {
        units: on,
        ctx,
        levels,
        aw,
        flush,
        cm,
        domains: BTreeMap::new(),
        next_id: PT_DID + 1,
        max_id,
        rmrr: d.rmrr,
    });
    ON.store(true, Ordering::Release);
    ACTIVE.store(true, Ordering::Release);
    true
}

pub fn confine(rid: u16) -> u64 {
    let mut g = STATE.lock();
    let Some(s) = g.as_mut() else { return 0 };
    let gen = GEN.fetch_add(1, Ordering::Relaxed);
    if !s.domains.contains_key(&rid) {
        let Some(root) = zeroed_pages(1) else { return 0 };
        let id = s.next_id;
        s.next_id = if s.next_id >= s.max_id { PT_DID + 1 } else { s.next_id + 1 };
        clflush(s.flush, virt(root), PAGE as usize);
        s.domains.insert(rid, Domain { id, gen, root, pages: BTreeMap::new() });
    }
    s.domains.get_mut(&rid).unwrap().gen = gen;
    let ranges: Vec<(u64, u64)> = s.rmrr.iter().filter(|r| r.0 == rid).map(|r| (r.1, r.2)).collect();
    unsafe {
        let root = s.domains[&rid].root;
        for (a, b) in ranges {
            let mut p = a;
            while p < b {
                if let Some(e) = s.leaf(root, p, true) {
                    write_volatile(e, p | SL_R | SL_W);
                    clflush(s.flush, e, 8);
                }
                p += PAGE;
            }
        }
        s.write_ctx(rid, s.domains.get(&rid));
        s.flush_domain(s.domains[&rid].id);
    }
    let mut b = [0u8; 8];
    log("iommu: ");
    log(bdf(rid, &mut b));
    log(": confined (its DMA reaches only what its driver pins)\n");
    gen
}

pub fn release(rid: u16) {
    let mut g = STATE.lock();
    let Some(s) = g.as_mut() else { return };
    if let Some(d) = s.domains.remove(&rid) {
        unsafe {
            s.write_ctx(rid, None);
            s.flush_domain(d.id);
        }
        let mut b = [0u8; 8];
        log("iommu: ");
        log(bdf(rid, &mut b));
        log(": no longer confined\n");
    }
}

pub fn block(rid: u16, gen: u64) {
    let mut g = STATE.lock();
    let Some(s) = g.as_mut() else { return };
    let Some(d) = s.domains.get_mut(&rid) else { return };
    if d.gen != gen {
        return;
    }
    let pages: Vec<u64> = d.pages.keys().copied().collect();
    let (root, id) = (d.root, d.id);
    d.pages.clear();
    unsafe {
        for p in pages {
            if let Some(e) = s.leaf(root, p, false) {
                write_volatile(e, 0);
                clflush(s.flush, e, 8);
            }
        }
        s.flush_domain(id);
    }
}

pub fn map(rid: u16, pages: &[u64], write: bool) -> bool {
    let mut g = STATE.lock();
    let Some(s) = g.as_mut() else { return false };
    let Some(d) = s.domains.get(&rid) else { return false };
    let (root, id) = (d.root, d.id);
    let mut fresh = Vec::new();
    for &p in pages {
        let c = s.domains.get_mut(&rid).unwrap().pages.entry(p).or_insert(0);
        *c += 1;
        if *c == 1 {
            fresh.push(p);
        }
    }
    for p in fresh {
        match unsafe { s.leaf(root, p, true) } {
            Some(e) => unsafe {
                write_volatile(e, (p & ADDR) | SL_R | if write { SL_W } else { 0 });
                clflush(s.flush, e, 8);
            },
            None => return false,
        }
    }
    if s.cm {
        unsafe { s.flush_domain(id) };
    }
    true
}

pub fn unmap(rid: u16, pages: &[u64]) {
    let mut g = STATE.lock();
    let Some(s) = g.as_mut() else { return };
    let Some(d) = s.domains.get(&rid) else { return };
    let (root, id) = (d.root, d.id);
    let mut gone = Vec::new();
    {
        let d = s.domains.get_mut(&rid).unwrap();
        for &p in pages {
            if let Some(c) = d.pages.get_mut(&p) {
                *c -= 1;
                if *c == 0 {
                    d.pages.remove(&p);
                    gone.push(p);
                }
            }
        }
    }
    let mut any = false;
    for p in gone {
        if let Some(e) = unsafe { s.leaf(root, p, false) } {
            unsafe {
                write_volatile(e, 0);
                clflush(s.flush, e, 8);
            }
            any = true;
        }
    }
    if any {
        unsafe { s.flush_domain(id) };
    }
}

/// About once a second: the fault recording registers, told in the log
pub fn tick() {
    let Some(g) = STATE.try_lock() else { return };
    let Some(s) = g.as_ref() else { return };
    for u in &s.units {
        unsafe {
            let fsts = rd32(u, R_FSTS);
            if fsts & 2 != 0 {
                let mut told = 0;
                for i in 0..u.nfr {
                    let r = u.fro + i * 16;
                    let hi = rd64(u, r + 8);
                    if hi >> 63 == 0 {
                        continue;
                    }
                    let lo = rd64(u, r);
                    FAULTS.fetch_add(1, Ordering::Relaxed);
                    if told < 8 {
                        told += 1;
                        let (mut b, mut h) = ([0u8; 8], [0u8; 18]);
                        let read = (hi >> 62) & 1 != 0;
                        log("iommu: ");
                        log(bdf(hi as u16, &mut b));
                        match (hi >> 32) & 0xFF {
                            5 | 6 => {
                                log(if read { ": blocked a DMA read of " } else { ": blocked a DMA write to " });
                                log(hex(lo & ADDR, &mut h));
                                log(" (not pinned by its driver)\n");
                            }
                            reason => {
                                log(": fault ");
                                log(hex(reason, &mut h));
                                log(" at ");
                                log(hex(lo & ADDR, &mut h));
                                log("\n");
                            }
                        }
                    }
                    wr32(u, r + 12, 1 << 31); // (F: write 1 to clear)
                }
            }
            if fsts & 1 != 0 {
                log("iommu: VT-d's fault records overflowed\n");
            }
            if fsts & 0x7D != 0 {
                wr32(u, R_FSTS, fsts & 0x7D);
            }
        }
    }
}

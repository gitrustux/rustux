// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The IOMMU: AMD-Vi (AI7b, LB13 2026-12-16; docs/LAB.md "AI7b").
//!
//! Without an IOMMU a device's DMA reaches all of memory: a driver under
//! test that programs a wrong address can overwrite the kernel or a disk's
//! cache. With it, a device can be **confined**: its DMA goes through
//! translation tables that hold only the pages its driver pinned
//! (`bti_pin`); anything else is refused by the IOMMU and logged
//! (`iommu: 10:00.0: blocked a DMA write to 0x...`), the machine untouched.
//!
//! Scope, on purpose small:
//! - Turned on only when asked: `lab` (the Lab session) or `iommu=on` on
//!   the command line; `iommu=off` wins. Every other device stays as
//!   before: its device-table entry is left empty (V=0), which the IOMMU
//!   treats as no translation at all, and interrupts are not remapped.
//! - Only a BTI created with `BTI_CONFINED` (devmgr does so for a driver
//!   bound by hand, a FoxLabs candidate) gets translation tables. They map
//!   each pinned page at its own physical address (identity), so drivers
//!   and `bti_pin` addresses are unchanged. When the confined driver goes,
//!   the device stays blocked until a driver gets an ordinary BTI for it.
//! - AMD-Vi (IVRS) here; Intel's VT-d (DMAR) in `vtd` (2026-12-23), the
//!   same service: every device passed through, a confined one through
//!   its own tables. PCI segment 0.
//! - Refused DMA is told from the event log (real IOMMUs log a page fault;
//!   QEMU's amd-iommu refuses without logging, so its tests look at the
//!   memory instead).
//!
//! References: AMD I/O Virtualization Technology (IOMMU) Specification,
//! 48882 rev 3.x: the device table entry (2.2.2), the I/O page tables
//! (2.2.3), the command buffer (2.4), the event log (2.5), the IVRS table
//! (5.2).

use crate::arch::mmu as kernel_map;
use crate::mm::pmm;
use crate::sync::IrqMutex;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

mod vtd;

const PAGE: u64 = 4096;
/// 65536 device-table entries of 32 bytes
const DEVTAB_PAGES: usize = 512;
const RING_BYTES: u32 = 4096; // command buffer and event log: 256 entries of 16 bytes

// registers
const R_DEVTAB: usize = 0x00;
const R_CMDBUF: usize = 0x08;
const R_EVTLOG: usize = 0x10;
const R_CONTROL: usize = 0x18;
const R_CMD_HEAD: usize = 0x2000;
const R_CMD_TAIL: usize = 0x2008;
const R_EVT_HEAD: usize = 0x2010;
const R_EVT_TAIL: usize = 0x2018;
const R_STATUS: usize = 0x2020;

// control bits
const C_IOMMU_EN: u64 = 1 << 0;
const C_HT_TUN: u64 = 1 << 1;
const C_EVTLOG_EN: u64 = 1 << 2;
const C_INV_TO_1S: u64 = 4 << 5;
const C_PASSPW: u64 = 1 << 8;
const C_RESPASSPW: u64 = 1 << 9;
const C_COHERENT: u64 = 1 << 10;
const C_ISOC: u64 = 1 << 11;
const C_CMDBUF_EN: u64 = 1 << 12;

// page-table entries
const PR: u64 = 1;
const IR: u64 = 1 << 61;
const IW: u64 = 1 << 62;
const ADDR: u64 = 0x000F_FFFF_FFFF_F000;

struct Unit {
    regs: u64,
    cmd: u64,
    evt: u64,
}

struct Domain {
    id: u16,
    /// which confine() made it current (a late drop of an older BTI must
    /// not block a newer driver)
    gen: u64,
    root: u64,
    /// pinned page -> how many pins hold it
    pages: BTreeMap<u64, u32>,
}

struct State {
    units: Vec<Unit>,
    devtab: u64,
    wait: u64,
    /// requester id -> its domain (confined devices, and blocked ones)
    domains: BTreeMap<u16, Domain>,
    next_id: u16,
    /// requester id -> the id its DMA arrives with (IVHD alias entries)
    alias: BTreeMap<u16, u16>,
    /// unity-mapped ranges the firmware asks for (IVMD): first..=last
    /// requester ids, start, end (exclusive)
    unity: Vec<(u16, u16, u64, u64)>,
}

static STATE: IrqMutex<Option<State>> = IrqMutex::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static FOUND: AtomicU64 = AtomicU64::new(0); // IOMMUs in the IVRS table
static FAULTS: AtomicU64 = AtomicU64::new(0);
static GEN: AtomicU64 = AtomicU64::new(1);

fn log(s: &str) {
    crate::klog::write(s.as_bytes());
}

fn hex(mut v: u64, out: &mut [u8; 18]) -> &str {
    out[0] = b'0';
    out[1] = b'x';
    let mut n = 0;
    let mut tmp = [0u8; 16];
    loop {
        tmp[n] = b"0123456789abcdef"[(v & 15) as usize];
        n += 1;
        v >>= 4;
        if v == 0 {
            break;
        }
    }
    for i in 0..n {
        out[2 + i] = tmp[n - 1 - i];
    }
    core::str::from_utf8(&out[..2 + n]).unwrap_or("?")
}

fn bdf(rid: u16, out: &mut [u8; 8]) -> &str {
    let d = b"0123456789abcdef";
    let (b, dv, f) = (rid >> 8, (rid >> 3) & 31, rid & 7);
    *out = [d[(b >> 4) as usize], d[(b & 15) as usize], b':', d[(dv >> 4) as usize], d[(dv & 15) as usize], b'.', d[f as usize], 0];
    core::str::from_utf8(&out[..7]).unwrap_or("?")
}

unsafe fn rd(u: &Unit, r: usize) -> u64 {
    read_volatile((u.regs + r as u64) as *const u64)
}

unsafe fn wr(u: &Unit, r: usize, v: u64) {
    write_volatile((u.regs + r as u64) as *mut u64, v)
}

fn virt(p: u64) -> *mut u64 {
    kernel_map::phys_to_virt(p) as *mut u64
}

fn zeroed_pages(n: usize) -> Option<u64> {
    let p = pmm::pmm_alloc_contiguous(n, pmm::PMM_ALLOC_FLAG_KERNEL, 12).ok().or_else(|| pmm::pmm_alloc_contiguous(n, pmm::PMM_ALLOC_FLAG_ANY, 12).ok())?;
    unsafe { core::ptr::write_bytes(virt(p) as *mut u8, 0, n * PAGE as usize) };
    Some(p)
}

/// Whether the IOMMU is on (confinement possible)
pub fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

// ---- IVRS ----

struct Ivrs {
    units: Vec<(u64, u8)>, // register base, IVHD flags
    alias: BTreeMap<u16, u16>,
    unity: Vec<(u16, u16, u64, u64)>,
}

unsafe fn parse_ivrs(t: u64) -> Option<Ivrs> {
    let b = |o: u64| -> u8 { *(kernel_map::phys_to_virt(t + o) as *const u8) };
    let w = |o: u64| -> u16 { core::ptr::read_unaligned(kernel_map::phys_to_virt(t + o) as *const u16) };
    let q = |o: u64| -> u64 { core::ptr::read_unaligned(kernel_map::phys_to_virt(t + o) as *const u64) };
    let len = core::ptr::read_unaligned(kernel_map::phys_to_virt(t + 4) as *const u32) as u64;
    if len < 48 || len > 1 << 20 {
        return None;
    }
    let mut r = Ivrs { units: Vec::new(), alias: BTreeMap::new(), unity: Vec::new() };
    let mut o = 48u64;
    while o + 4 <= len {
        let (ty, flags, l) = (b(o), b(o + 1), w(o + 2) as u64);
        if l < 4 || o + l > len {
            break;
        }
        match ty {
            0x10 | 0x11 | 0x40 => {
                let base = q(o + 8);
                let seg = w(o + 16);
                if seg == 0 && base != 0 && !r.units.iter().any(|u| u.0 == base) {
                    r.units.push((base, flags));
                }
                // device entries (only the aliases matter here)
                let mut e = o + if ty == 0x10 { 24 } else { 40 };
                let mut range: Option<(u16, Option<u16>)> = None;
                while e < o + l {
                    let et = b(e);
                    let el = match et {
                        0..=63 => 4,
                        64..=127 => 8,
                        0xF0 => 22 + b(e + 21) as u64,
                        0x80..=0xBF => 16,
                        _ => 32,
                    };
                    let id = w(e + 1);
                    match et {
                        3 => range = Some((id, None)),
                        0x43 => range = Some((id, Some(w(e + 5)))),
                        0x42 => {
                            r.alias.insert(id, w(e + 5));
                        }
                        4 => {
                            if let Some((s, Some(a))) = range {
                                for d in s..=id {
                                    r.alias.insert(d, a);
                                }
                            }
                            range = None;
                        }
                        _ => {}
                    }
                    e += el;
                }
            }
            0x20 | 0x21 | 0x22 => {
                // unity-mapped (bit 0) memory a device keeps using (USB
                // legacy, firmware buffers)
                if flags & 1 != 0 {
                    let (start, size) = (q(o + 16), q(o + 24));
                    let (first, last) = match ty {
                        0x20 => (0, 0xFFFF),
                        0x21 => (w(o + 4), w(o + 4)),
                        _ => (w(o + 4), w(o + 6)),
                    };
                    r.unity.push((first, last, start & !(PAGE - 1), (start + size + PAGE - 1) & !(PAGE - 1)));
                }
            }
            _ => {}
        }
        o += l;
    }
    Some(r)
}

// ---- commands ----

unsafe fn command(u: &Unit, c: [u32; 4]) {
    let tail = rd(u, R_CMD_TAIL) as u32 & (RING_BYTES - 1);
    let next = (tail + 16) % RING_BYTES;
    // full: wait for the IOMMU to take some
    let mut n = 0u64;
    while rd(u, R_CMD_HEAD) as u32 & (RING_BYTES - 1) == next && n < 10_000_000 {
        core::hint::spin_loop();
        n += 1;
    }
    let p = kernel_map::phys_to_virt(u.cmd + tail as u64) as *mut u32;
    for (i, w) in c.iter().enumerate() {
        write_volatile(p.add(i), *w);
    }
    core::sync::atomic::fence(Ordering::SeqCst);
    wr(u, R_CMD_TAIL, next as u64);
}

/// Wait until the IOMMU has done every command before this one
unsafe fn sync(u: &Unit, wait: u64) {
    let p = virt(wait);
    write_volatile(p, 0);
    core::sync::atomic::fence(Ordering::SeqCst);
    command(u, [(wait as u32 & !7) | 1, ((wait >> 32) as u32 & 0xF_FFFF) | (0x01 << 28), 1, 0]);
    let mut n = 0u64;
    while read_volatile(p) != 1 && n < 50_000_000 {
        core::hint::spin_loop();
        n += 1;
    }
    if n >= 50_000_000 {
        log("iommu: a command was not completed\n");
    }
}

impl State {
    /// The device-table entry of `rid` (and its alias) changed
    unsafe fn flush_dte(&self, rid: u16) {
        for u in &self.units {
            command(u, [rid as u32, 0x02 << 28, 0, 0]);
            if let Some(a) = self.alias.get(&rid) {
                command(u, [*a as u32, 0x02 << 28, 0, 0]);
            }
            sync(u, self.wait);
        }
    }

    /// Every cached translation of a domain
    unsafe fn flush_domain(&self, id: u16) {
        for u in &self.units {
            command(u, [0, id as u32 | (0x03 << 28), 0xFFFF_F000 | 3, 0x7FFF_FFFF]);
            sync(u, self.wait);
        }
    }

    unsafe fn write_dte(&self, rid: u16, d: Option<&Domain>, allow: bool) {
        for r in [Some(rid), self.alias.get(&rid).copied()].into_iter().flatten() {
            let e = virt(self.devtab + r as u64 * 32);
            match d {
                // 4-level tables, this domain; IR/IW off blocks it all
                Some(d) => {
                    write_volatile(e.add(1), d.id as u64);
                    write_volatile(e.add(2), 0);
                    write_volatile(e.add(3), 0);
                    core::sync::atomic::fence(Ordering::SeqCst);
                    write_volatile(e, (d.root & ADDR) | (4 << 9) | 0b11 | if allow { IR | IW } else { 0 });
                }
                // no entry: no translation (as without an IOMMU)
                None => {
                    write_volatile(e, 0);
                    core::sync::atomic::fence(Ordering::SeqCst);
                    write_volatile(e.add(1), 0);
                }
            }
        }
        self.flush_dte(rid);
    }

    /// The level-1 entry for `iova` in a domain, its tables made
    unsafe fn leaf(root: u64, iova: u64, make: bool) -> Option<*mut u64> {
        let mut t = root;
        for level in (2..=4u64).rev() {
            let i = (iova >> (12 + 9 * (level - 1))) & 0x1FF;
            let e = virt(t).add(i as usize);
            let v = read_volatile(e);
            t = if v & PR != 0 {
                v & ADDR
            } else {
                if !make {
                    return None;
                }
                let n = zeroed_pages(1)?;
                write_volatile(e, n | PR | ((level - 1) << 9) | IR | IW);
                n
            };
        }
        Some(virt(t).add(((iova >> 12) & 0x1FF) as usize))
    }
}

// ---- the kernel's side ----

/// At boot, after the ACPI tables and the memory manager: find the IOMMUs
/// (IVRS) and, when `enable`, turn them on with every device untranslated
pub fn init(enable: bool) {
    let Some(t) = (unsafe { crate::arch::smp::find_table(b"IVRS") }) else {
        if !vtd::init(enable) && enable {
            log("iommu: none found (no IVRS or DMAR table: the IOMMU is off in the firmware's setup, or there is none)\n");
        }
        return;
    };
    let Some(iv) = (unsafe { parse_ivrs(t) }) else {
        log("iommu: the IVRS table could not be read\n");
        return;
    };
    FOUND.store(iv.units.len() as u64, Ordering::Release);
    let mut buf = [0u8; 18];
    if !enable {
        log("iommu: AMD-Vi found, not turned on (the Lab session or iommu=on turns it on)\n");
        return;
    }
    let (Some(devtab), Some(wait)) = (zeroed_pages(DEVTAB_PAGES), zeroed_pages(1)) else {
        log("iommu: no memory for the device table\n");
        return;
    };
    let mut units = Vec::new();
    for &(base, flags) in &iv.units {
        let regs = match unsafe { kernel_map::map_mmio(base, 0x4000, || pmm::pmm_alloc_kernel_page().ok()) } {
            Ok(v) => v,
            Err(_) => continue,
        };
        let (Some(cmd), Some(evt)) = (zeroed_pages(1), zeroed_pages(1)) else { continue };
        let u = Unit { regs, cmd, evt };
        unsafe {
            wr(&u, R_CONTROL, 0);
            wr(&u, R_DEVTAB, devtab | (DEVTAB_PAGES as u64 - 1));
            wr(&u, R_CMDBUF, cmd | (8 << 56));
            wr(&u, R_EVTLOG, evt | (8 << 56));
            wr(&u, R_CMD_HEAD, 0);
            wr(&u, R_CMD_TAIL, 0);
            wr(&u, R_EVT_HEAD, 0);
            wr(&u, R_EVT_TAIL, 0);
            wr(&u, R_STATUS, rd(&u, R_STATUS)); // clear what the firmware left
            let mut c = C_EVTLOG_EN | C_CMDBUF_EN | C_INV_TO_1S | C_COHERENT;
            if flags & 1 != 0 {
                c |= C_HT_TUN;
            }
            if flags & 2 != 0 {
                c |= C_PASSPW;
            }
            if flags & 4 != 0 {
                c |= C_RESPASSPW;
            }
            if flags & 8 != 0 {
                c |= C_ISOC;
            }
            wr(&u, R_CONTROL, c);
            wr(&u, R_CONTROL, c | C_IOMMU_EN);
        }
        log("iommu: AMD-Vi at ");
        log(hex(base, &mut buf));
        log(" on: every device untranslated until one is confined\n");
        units.push(u);
    }
    if units.is_empty() {
        return;
    }
    *STATE.lock() = Some(State { units, devtab, wait, domains: BTreeMap::new(), next_id: 1, alias: iv.alias, unity: iv.unity });
    ACTIVE.store(true, Ordering::Release);
}

/// Confine `rid`'s DMA to what is pinned for it from now on: the
/// confinement's generation, 0 if there is no IOMMU in use
pub fn confine(rid: u16) -> u64 {
    if vtd::on() {
        return vtd::confine(rid);
    }
    let mut g = STATE.lock();
    let Some(s) = g.as_mut() else { return 0 };
    let gen = GEN.fetch_add(1, Ordering::Relaxed);
    if !s.domains.contains_key(&rid) {
        let Some(root) = zeroed_pages(1) else { return 0 };
        let id = s.next_id;
        s.next_id = s.next_id.wrapping_add(1).max(1);
        s.domains.insert(rid, Domain { id, gen, root, pages: BTreeMap::new() });
    }
    s.domains.get_mut(&rid).unwrap().gen = gen;
    // what the firmware says this device keeps using
    let ranges: Vec<(u64, u64)> = s.unity.iter().filter(|u| u.0 <= rid && rid <= u.1).map(|u| (u.2, u.3)).collect();
    unsafe {
        let d = s.domains.get(&rid).unwrap();
        for (a, b) in ranges {
            let mut p = a;
            while p < b {
                if let Some(e) = State::leaf(d.root, p, true) {
                    write_volatile(e, p | PR | IR | IW);
                }
                p += PAGE;
            }
        }
        s.write_dte(rid, s.domains.get(&rid), true);
        s.flush_domain(s.domains[&rid].id);
    }
    let mut b = [0u8; 8];
    log("iommu: ");
    log(bdf(rid, &mut b));
    log(": confined (its DMA reaches only what its driver pins)\n");
    gen
}

/// An ordinary BTI for `rid`: if it was confined, it is untranslated again
pub fn release(rid: u16) {
    if vtd::on() {
        return vtd::release(rid);
    }
    let mut g = STATE.lock();
    let Some(s) = g.as_mut() else { return };
    if let Some(d) = s.domains.remove(&rid) {
        unsafe {
            s.write_dte(rid, None, false);
            s.flush_domain(d.id);
        }
        // (the domain's tables are kept: a few pages, and nothing can use them)
        let mut b = [0u8; 8];
        log("iommu: ");
        log(bdf(rid, &mut b));
        log(": no longer confined\n");
    }
}

/// The confined driver of `rid` is gone: the device is blocked (its
/// pages unmapped) until `release` or `confine`
pub fn block(rid: u16, gen: u64) {
    if vtd::on() {
        return vtd::block(rid, gen);
    }
    let mut g = STATE.lock();
    let Some(s) = g.as_mut() else { return };
    let Some(d) = s.domains.get_mut(&rid) else { return };
    if d.gen != gen {
        return;
    }
    let pages: Vec<u64> = d.pages.keys().copied().collect();
    let root = d.root;
    d.pages.clear();
    unsafe {
        for p in pages {
            if let Some(e) = State::leaf(root, p, false) {
                write_volatile(e, 0);
            }
        }
        s.write_dte(rid, s.domains.get(&rid), false);
        s.flush_domain(s.domains[&rid].id);
    }
}

/// Pages pinned for a confined device: mapped at their own addresses
pub fn map(rid: u16, pages: &[u64], write: bool) -> bool {
    if vtd::on() {
        return vtd::map(rid, pages, write);
    }
    let mut g = STATE.lock();
    let Some(s) = g.as_mut() else { return false };
    let Some(d) = s.domains.get_mut(&rid) else { return false };
    for &p in pages {
        let c = d.pages.entry(p).or_insert(0);
        *c += 1;
        if *c == 1 {
            match unsafe { State::leaf(d.root, p, true) } {
                Some(e) => unsafe { write_volatile(e, (p & ADDR) | PR | IR | if write { IW } else { 0 }) },
                None => return false,
            }
        }
    }
    true
}

/// Pages unpinned: gone from the device's view once no pin holds them
pub fn unmap(rid: u16, pages: &[u64]) {
    if vtd::on() {
        return vtd::unmap(rid, pages);
    }
    let mut g = STATE.lock();
    let Some(s) = g.as_mut() else { return };
    let Some(d) = s.domains.get_mut(&rid) else { return };
    let mut any = false;
    for &p in pages {
        if let Some(c) = d.pages.get_mut(&p) {
            *c -= 1;
            if *c == 0 {
                d.pages.remove(&p);
                if let Some(e) = unsafe { State::leaf(d.root, p, false) } {
                    unsafe { write_volatile(e, 0) };
                    any = true;
                }
            }
        }
    }
    if any {
        let id = d.id;
        unsafe { s.flush_domain(id) };
    }
}

/// Called about once a second (CPU 0's timer): the event logs, faults
/// told in the kernel log
pub fn tick() {
    if !active() {
        return;
    }
    if vtd::on() {
        return vtd::tick();
    }
    let Some(g) = STATE.try_lock() else { return };
    let Some(s) = g.as_ref() else { return };
    for u in &s.units {
        unsafe {
            let mut head = rd(u, R_EVT_HEAD) as u32 & (RING_BYTES - 1);
            let tail = rd(u, R_EVT_TAIL) as u32 & (RING_BYTES - 1);
            let mut told = 0;
            while head != tail {
                let p = kernel_map::phys_to_virt(u.evt + head as u64) as *const u32;
                let (w0, w1, w2, w3) = (read_volatile(p), read_volatile(p.add(1)), read_volatile(p.add(2)), read_volatile(p.add(3)));
                let code = w1 >> 28;
                let addr = w2 as u64 | (w3 as u64) << 32;
                FAULTS.fetch_add(1, Ordering::Relaxed);
                if told < 8 {
                    told += 1;
                    let (mut b, mut h) = ([0u8; 8], [0u8; 18]);
                    log("iommu: ");
                    log(bdf(w0 as u16, &mut b));
                    match code {
                        2 => {
                            log(if w1 & (1 << 21) != 0 { ": blocked a DMA write to " } else { ": blocked a DMA read of " });
                            log(hex(addr, &mut h));
                            log(" (not pinned by its driver)\n");
                        }
                        1 => log(": an invalid device-table entry\n"),
                        _ => {
                            log(": event ");
                            log(hex(code as u64, &mut h));
                            log(" at ");
                            log(hex(addr, &mut h));
                            log("\n");
                        }
                    }
                }
                head = (head + 16) % RING_BYTES;
            }
            wr(u, R_EVT_HEAD, head as u64);
            let st = rd(u, R_STATUS);
            if st & 1 != 0 {
                // the log overflowed: told once, the log started again
                log("iommu: the event log overflowed\n");
                wr(u, R_STATUS, 1);
            }
        }
    }
}

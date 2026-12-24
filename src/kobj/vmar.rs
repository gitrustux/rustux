// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Address spaces and virtual memory address regions (VMARs).
//!
//! Each process has an [`Aspace`]: its page tables plus the list of VMO
//! mappings made through VMAR handles. A mapping holds a reference to its
//! VMO, so the memory stays alive while it is mapped even if every VMO
//! handle is closed.
//!
//! Mappings are lazy (demand paging, DESKTOP.md step F1): mapping puts
//! the VMO's pages that are already committed in the page tables; the
//! others are committed and mapped on first touch by the page fault
//! handler ([`Aspace::fault_in`]), so a large mapping costs only the pages
//! used. A mapping with no permissions (a guard page) is never filled in:
//! touching it kills the process.
//!
//! A process's root VMAR covers [`ROOT_BASE`, `ROOT_END`): all of user space
//! except the first 64 KiB, so null-pointer accesses fault. The program
//! image and stack set up by the kernel's loader are ordinary mappings in
//! it. Mappings without a fixed address go at or above [`ALLOC_HINT`] when
//! there is room, away from where programs are linked.

use super::{vmo::PAGE, SignalState, Vmo};
use crate::arch::types::RxStatus;
use crate::arch::mmu as kernel_map;
use crate::sync::SpinMutex;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub const ROOT_BASE: u64 = 0x0000_0000_0001_0000;
/// The end of user space less a page (the architecture's: Sv39's is lower)
pub const ROOT_END: u64 = kernel_map::USER_TOP - 0x1000;
/// Where mappings without a fixed address start (4 GiB)
pub const ALLOC_HINT: u64 = 0x0000_0001_0000_0000;

/// vmar_map / vmar_protect options (Zircon values)
pub mod opts {
    pub const PERM_READ: u32 = 1 << 0;
    pub const PERM_WRITE: u32 = 1 << 1;
    pub const PERM_EXECUTE: u32 = 1 << 2;
    pub const SPECIFIC: u32 = 1 << 4;
    /// With SPECIFIC: what is mapped there already is replaced, in one
    /// step (mmap's MAP_FIXED; W6: unmapping first left a gap another
    /// thread's mmap could take)
    pub const SPECIFIC_OVERWRITE: u32 = 1 << 5;
    /// Commit every page now (fails with ERR_NO_MEMORY instead of a later
    /// page fault): for memory that must be there (Zircon's MAP_RANGE)
    pub const MAP_RANGE: u32 = 1 << 10;
    /// Shared with the child after `process_fork` instead of copied
    /// (mmap's MAP_SHARED: shared memory between a server's processes)
    pub const FORK_SHARE: u32 = 1 << 20;
    pub const PERMS: u32 = PERM_READ | PERM_WRITE | PERM_EXECUTE;
}

pub struct Mapping {
    pub size: u64,
    pub vmo: Arc<Vmo>,
    pub vmo_offset: u64,
    pub perms: u32,
    /// Highest permissions allowed (from the handles used to map it)
    pub max_perms: u32,
    /// Shared with a forked child rather than copied (opts::FORK_SHARE)
    pub fork_share: bool,
}

struct Inner {
    /// Set when the process exits; no more mappings can be made
    dead: bool,
    /// Mappings by start address
    maps: BTreeMap<u64, Mapping>,
}

pub struct Aspace {
    pml4: u64,
    inner: SpinMutex<Inner>,
}

/// Page-table bits for a cache policy, with the kernel's PAT (mmu.rs):
/// PWT alone selects write-combining, PCD|PWT uncached
const PTE_PWT: u64 = 1 << 3;
const PTE_PCD: u64 = 1 << 4;

fn cache_bits(policy: u32) -> u64 {
    match policy {
        super::vmo::cache::CACHED => 0,
        super::vmo::cache::WRITE_COMBINING => PTE_PWT,
        _ => PTE_PCD | PTE_PWT,
    }
}

fn pte_flags(perms: u32, policy: u32) -> u64 {
    let mut f = kernel_map::PTE_USER | cache_bits(policy);
    if perms & opts::PERM_WRITE != 0 {
        f |= kernel_map::PTE_WRITABLE;
    }
    if perms & opts::PERM_EXECUTE == 0 {
        f |= kernel_map::nx_flag();
    }
    f
}

/// x86 cannot map a page that is writable or executable but not readable
pub fn perms_valid(perms: u32) -> bool {
    perms & !opts::PERMS == 0 && (perms == 0 || perms & opts::PERM_READ != 0)
}

fn alloc_table_page() -> Option<u64> {
    crate::mm::pmm::pmm_alloc_kernel_page().ok()
}

impl Aspace {
    pub fn new(pml4: u64) -> Arc<Self> {
        Arc::new(Self { pml4, inner: SpinMutex::new(Inner { dead: false, maps: BTreeMap::new() }) })
    }

    /// Map `len` bytes of `vmo` from `vmo_offset` inside [lo, hi), at
    /// `addr` if given, else at the lowest free address. Returns the address.
    pub fn map(&self, lo: u64, hi: u64, addr: Option<u64>, vmo: Arc<Vmo>, vmo_offset: u64, len: u64,
               perms: u32, max_perms: u32) -> Result<u64, RxStatus> {
        self.map_ex(lo, hi, addr, vmo, vmo_offset, len, perms, max_perms, false)
    }

    /// map_ex at a fixed address, replacing what is mapped there (the old
    /// mappings returned, for the caller to drop with no lock held)
    #[allow(clippy::too_many_arguments)]
    pub fn map_overwrite(&self, lo: u64, hi: u64, addr: u64, vmo: Arc<Vmo>, vmo_offset: u64, len: u64,
                         perms: u32, max_perms: u32, fork_share: bool) -> Result<(u64, Vec<Mapping>), RxStatus> {
        if len == 0 || addr % PAGE != 0 || addr < lo {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let l = len.checked_add(PAGE - 1).ok_or(RxStatus::ERR_OUT_OF_RANGE)? & !(PAGE - 1);
        let end = addr.checked_add(l).ok_or(RxStatus::ERR_INVALID_ARGS)?;
        if end > hi {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let mut removed = Vec::new();
        let r;
        {
            let mut inner = self.inner.lock();
            if inner.dead {
                return Err(RxStatus::ERR_BAD_STATE);
            }
            split_at(&mut inner.maps, addr);
            split_at(&mut inner.maps, end);
            let keys: Vec<u64> = inner.maps.range(addr..end).map(|(&k, _)| k).collect();
            for k in keys {
                let m = inner.maps.remove(&k).unwrap();
                for i in 0..m.size / PAGE {
                    unsafe { kernel_map::unmap_4k(self.pml4, k + i * PAGE) };
                }
                removed.push(m);
            }
            r = self.map_locked(&mut inner, lo, hi, Some(addr), vmo, vmo_offset, len, perms, max_perms, fork_share);
        }
        if !removed.is_empty() {
            crate::arch::smp::tlb_shootdown(self.pml4);
        }
        // (on a failure the range is left empty, as Linux's mmap leaves it)
        r.map(|a| (a, removed))
    }

    /// [`map`](Self::map), saying whether a forked child shares the
    /// mapping (`fork_share`) or gets a copy
    #[allow(clippy::too_many_arguments)]
    pub fn map_ex(&self, lo: u64, hi: u64, addr: Option<u64>, vmo: Arc<Vmo>, vmo_offset: u64, len: u64,
                  perms: u32, max_perms: u32, fork_share: bool) -> Result<u64, RxStatus> {
        if len == 0 || vmo_offset % PAGE != 0 || !perms_valid(perms) {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let len = len.checked_add(PAGE - 1).ok_or(RxStatus::ERR_OUT_OF_RANGE)? & !(PAGE - 1);
        match vmo_offset.checked_add(len) {
            Some(end) if end <= vmo.size() => {}
            _ => return Err(RxStatus::ERR_OUT_OF_RANGE),
        }
        let mut inner = self.inner.lock();
        if inner.dead {
            return Err(RxStatus::ERR_BAD_STATE);
        }
        self.map_locked(&mut inner, lo, hi, addr, vmo, vmo_offset, len, perms, max_perms, fork_share)
    }

    #[allow(clippy::too_many_arguments)]
    fn map_locked(&self, inner: &mut Inner, lo: u64, hi: u64, addr: Option<u64>, vmo: Arc<Vmo>, vmo_offset: u64, len: u64,
                  perms: u32, max_perms: u32, fork_share: bool) -> Result<u64, RxStatus> {
        if len == 0 || vmo_offset % PAGE != 0 || !perms_valid(perms) {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let len = len.checked_add(PAGE - 1).ok_or(RxStatus::ERR_OUT_OF_RANGE)? & !(PAGE - 1);
        match vmo_offset.checked_add(len) {
            Some(end) if end <= vmo.size() => {}
            _ => return Err(RxStatus::ERR_OUT_OF_RANGE),
        }
        let base = match addr {
            Some(a) => {
                if a % PAGE != 0 || a < lo || a.checked_add(len).map_or(true, |e| e > hi) {
                    return Err(RxStatus::ERR_INVALID_ARGS);
                }
                if overlaps(&inner.maps, a, a + len) {
                    return Err(RxStatus::ERR_ALREADY_EXISTS);
                }
                a
            }
            None => {
                let from_hint = if lo < ALLOC_HINT && ALLOC_HINT < hi { find_gap(&inner.maps, ALLOC_HINT, hi, len) } else { None };
                from_hint.or_else(|| find_gap(&inner.maps, lo, hi, len)).ok_or(RxStatus::ERR_NO_MEMORY)?
            }
        };
        // Only what is committed already; the rest on first touch
        let pages = vmo.present_pages(vmo_offset, len)?;
        if perms != 0 {
            let flags = pte_flags(perms, vmo.cache_policy());
            for (i, &e) in pages.iter().enumerate() {
                if e == 0 {
                    continue;
                }
                let (p, cow) = super::vmo::cow_split(e);
                let f = if cow { flags & !kernel_map::PTE_WRITABLE } else { flags };
                let va = base + i as u64 * PAGE;
                if unsafe { kernel_map::map_4k(self.pml4, va, p, f, alloc_table_page) }.is_err() {
                    for j in 0..i {
                        unsafe { kernel_map::unmap_4k(self.pml4, base + j as u64 * PAGE) };
                    }
                    return Err(RxStatus::ERR_NO_MEMORY);
                }
            }
        }
        inner.maps.insert(base, Mapping { size: len, vmo, vmo_offset, perms, max_perms, fork_share });
        Ok(base)
    }

    /// Remove mappings in [addr, addr+len); mappings that cross the edges
    /// are split. Returns the removed mappings so the caller drops them
    /// (and maybe their VMOs) outside the lock.
    pub fn unmap(&self, addr: u64, len: u64) -> Result<Vec<Mapping>, RxStatus> {
        let end = range_end(addr, len)?;
        let mut inner = self.inner.lock();
        if inner.dead {
            return Err(RxStatus::ERR_BAD_STATE);
        }
        split_at(&mut inner.maps, addr);
        split_at(&mut inner.maps, end);
        let keys: Vec<u64> = inner.maps.range(addr..end).map(|(&k, _)| k).collect();
        if keys.is_empty() {
            return Err(RxStatus::ERR_NOT_FOUND);
        }
        let mut removed = Vec::new();
        for k in keys {
            let m = inner.maps.remove(&k).unwrap();
            for i in 0..m.size / PAGE {
                unsafe { kernel_map::unmap_4k(self.pml4, k + i * PAGE) };
            }
            removed.push(m);
        }
        drop(inner);
        // Other CPUs running this address space must stop using the old
        // translations before the caller frees the pages
        crate::arch::smp::tlb_shootdown(self.pml4);
        Ok(removed)
    }

    /// Change the permissions of [addr, addr+len), which must be fully
    /// covered by mappings
    pub fn protect(&self, addr: u64, len: u64, perms: u32) -> Result<(), RxStatus> {
        if !perms_valid(perms) {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let end = range_end(addr, len)?;
        let mut inner = self.inner.lock();
        if inner.dead {
            return Err(RxStatus::ERR_BAD_STATE);
        }
        // Check coverage and permissions before changing anything
        let mut covered_to = addr;
        for (&k, m) in inner.maps.range(..end) {
            if k + m.size <= addr {
                continue;
            }
            if k > covered_to {
                break;
            }
            if perms & !m.max_perms != 0 {
                return Err(RxStatus::ERR_ACCESS_DENIED);
            }
            covered_to = k + m.size;
        }
        if covered_to < end {
            return Err(RxStatus::ERR_NOT_FOUND);
        }
        split_at(&mut inner.maps, addr);
        split_at(&mut inner.maps, end);
        let pml4 = self.pml4;
        let mut remap = Vec::new();
        for (&k, m) in inner.maps.range_mut(addr..end) {
            let was = m.perms;
            m.perms = perms;
            for i in 0..m.size / PAGE {
                let va = k + i * PAGE;
                if perms == 0 {
                    unsafe { kernel_map::unmap_4k(pml4, va) };
                } else if was == 0 {
                    remap.push((va, m.vmo.clone(), m.vmo_offset + i * PAGE));
                } else {
                    // (a page shared copy-on-write stays read-only)
                    let mut f = pte_flags(perms, m.vmo.cache_policy());
                    if f & kernel_map::PTE_WRITABLE != 0
                        && m.vmo.present_pages(m.vmo_offset + i * PAGE, PAGE).map_or(false, |v| super::vmo::cow_split(v[0]).1)
                    {
                        f &= !kernel_map::PTE_WRITABLE;
                    }
                    unsafe { kernel_map::protect_4k(pml4, va, f) };
                }
            }
        }
        // Pages of a mapping that had no access were never put in the page
        // tables: those already committed go in now, the rest on first
        // touch. Under the lock (the 0.3.0 race search): with it let go
        // first, another thread could unmap the range meanwhile and its
        // VMO go away, and these entries would then point at freed pages.
        // (Adding entries needs no shootdown, so the lock is not held for
        // one.)
        let mut r = Ok(());
        for (va, vmo, off) in remap {
            let (p, cow) = match vmo.present_pages(off, PAGE) {
                Ok(v) => super::vmo::cow_split(v[0]),
                Err(e) => {
                    r = Err(e);
                    break;
                }
            };
            if p != 0 {
                let mut f = pte_flags(perms, vmo.cache_policy());
                if cow {
                    f &= !kernel_map::PTE_WRITABLE;
                }
                if unsafe { kernel_map::map_4k(pml4, va, p, f, alloc_table_page) }.is_err() {
                    r = Err(RxStatus::ERR_NO_MEMORY);
                    break;
                }
            }
        }
        drop(inner);
        crate::arch::smp::tlb_shootdown(pml4);
        r
    }

    /// Demand paging: the page holding `va` was touched and is not in the
    /// page tables. If a mapping covers it with the access asked (`write`,
    /// `exec`), commit the VMO's page and map it. ERR_NOT_FOUND: no mapping
    /// (or a guard page); ERR_ACCESS_DENIED: not with that access;
    /// ERR_NO_MEMORY: no page left.
    pub fn fault_in(&self, va: u64, write: bool, exec: bool) -> Result<(), RxStatus> {
        let inner = self.inner.lock();
        if inner.dead {
            return Err(RxStatus::ERR_BAD_STATE);
        }
        let (&k, m) = inner.maps.range(..=va).next_back().ok_or(RxStatus::ERR_NOT_FOUND)?;
        if va >= k + m.size || m.perms == 0 {
            return Err(RxStatus::ERR_NOT_FOUND);
        }
        if (write && m.perms & opts::PERM_WRITE == 0) || (exec && m.perms & opts::PERM_EXECUTE == 0) {
            return Err(RxStatus::ERR_ACCESS_DENIED);
        }
        let page_va = va & !(PAGE - 1);
        let off = m.vmo_offset + (page_va - k);
        let mut flags = pte_flags(m.perms, m.vmo.cache_policy());
        if !write {
            // A read: a page shared copy-on-write is mapped read-only
            let (p, cow) = m.vmo.page_for_read(off)?;
            if cow {
                flags &= !kernel_map::PTE_WRITABLE;
            }
            // Another thread may have mapped it meanwhile: the same page again is fine
            return unsafe { kernel_map::map_4k(self.pml4, page_va, p, flags, alloc_table_page) }
                .map_err(|_| RxStatus::ERR_NO_MEMORY);
        }
        // A write: the page is this VMO's own from now on (copied if it
        // was shared copy-on-write, SV2b), the read-only one replaced
        let p = m.vmo.commit_page(off)?;
        let was = unsafe { kernel_map::translate(self.pml4, page_va) };
        let replaced = matches!(was, Some(q) if q & !(PAGE - 1) != p);
        if was.is_some() {
            // (the read-only translation out of this CPU's TLB too)
            unsafe { kernel_map::unmap_4k(self.pml4, page_va) };
        }
        let r = unsafe { kernel_map::map_4k(self.pml4, page_va, p, flags, alloc_table_page) }.map_err(|_| RxStatus::ERR_NO_MEMORY);
        if r.is_ok() && replaced {
            // (the old page's translation out of every CPU's, outside the lock)
            drop(inner);
            crate::arch::smp::tlb_shootdown(self.pml4);
        }
        r
    }

    /// `process_fork`: give `child` (a new, empty address space) the same
    /// mappings at the same addresses. Memory the process can write is
    /// copied on write (SV2b), once per VMO, so two mappings of one VMO stay two views of one copy; memory
    /// it cannot write (program text, the boot image's files), device
    /// memory and FORK_SHARE mappings are shared. Returns each copied VMO
    /// with its copy (the caller gives the child's VMO handles the copies).
    pub fn fork_into(&self, child: &Aspace) -> Result<Vec<(Arc<Vmo>, Arc<Vmo>)>, RxStatus> {
        use super::vmo::VmoKind;
        let inner = self.inner.lock();
        if inner.dead {
            return Err(RxStatus::ERR_BAD_STATE);
        }
        // The VMOs to copy: written through some private mapping. Copied
        // on write (SV2b, 2026-12-08): both share the pages, and the
        // parent's writable mappings of them become read-only until it
        // writes (a fault then copies the page, or keeps it once alone)
        let mut copies: Vec<(Arc<Vmo>, Arc<Vmo>)> = Vec::new();
        for m in inner.maps.values() {
            let private = !m.fork_share && matches!(m.vmo.kind, VmoKind::Paged);
            if private && m.perms & opts::PERM_WRITE != 0 && !copies.iter().any(|(o, _)| Arc::ptr_eq(o, &m.vmo)) {
                let c = m.vmo.snapshot_cow()?;
                copies.push((m.vmo.clone(), c));
            }
        }
        let mut changed = false;
        for (&addr, m) in inner.maps.iter() {
            if m.perms & opts::PERM_WRITE == 0 || !copies.iter().any(|(o, _)| Arc::ptr_eq(o, &m.vmo)) {
                continue;
            }
            let ro = pte_flags(m.perms & !opts::PERM_WRITE, m.vmo.cache_policy());
            for i in 0..m.size / PAGE {
                changed |= unsafe { kernel_map::protect_4k(self.pml4, addr + i * PAGE, ro) };
            }
        }

        for (&addr, m) in inner.maps.iter() {
            let vmo = copies.iter().find(|(o, _)| Arc::ptr_eq(o, &m.vmo)).map_or_else(|| m.vmo.clone(), |(_, c)| c.clone());
            child.map_ex(ROOT_BASE, ROOT_END, Some(addr), vmo, m.vmo_offset, m.size, m.perms, m.max_perms, m.fork_share)?;
        }
        drop(inner);
        // (outside the lock: a CPU taking a fault waits for it with
        // interrupts off, and could not answer the shootdown)
        if changed {
            crate::arch::smp::tlb_shootdown(self.pml4);
        }
        Ok(copies)
    }

    /// exec in place (SV2b): this address space takes `other`'s mappings
    /// and page tables (a new program loaded there), and `other` this one's
    /// (dropped with it). No thread may be running in either.
    pub fn swap_with(&self, other: &Aspace) -> Result<(), RxStatus> {
        let (first, second) = if (self as *const Aspace) < (other as *const Aspace) { (self, other) } else { (other, self) };
        let mut a = first.inner.lock();
        let mut b = second.inner.lock();
        if a.dead || b.dead {
            return Err(RxStatus::ERR_BAD_STATE);
        }
        core::mem::swap(&mut a.maps, &mut b.maps);
        unsafe { kernel_map::swap_user_halves(self.pml4, other.pml4) };
        Ok(())
    }

    /// The process is gone: drop every mapping (returned so the caller drops
    /// them outside locks) and refuse new ones. The page tables are not
    /// touched; they are never used again.
    pub fn destroy(&self) -> BTreeMap<u64, Mapping> {
        let mut inner = self.inner.lock();
        inner.dead = true;
        core::mem::take(&mut inner.maps)
    }

    /// (bytes mapped, private bytes, shared bytes): memory committed in
    /// the mapped ranges, private when only this address space holds the
    /// VMO (a VMO also held elsewhere, like the boot image programs are
    /// mapped from, counts as shared)
    pub fn stats(&self) -> (u64, u64, u64) {
        let inner = self.inner.lock();
        let mapped = inner.maps.values().map(|m| m.size).sum();
        // (each VMO's maps counted once, first: the list is walked twice,
        // not once for every map, so a large address space costs little
        // time under the lock)
        let mut held: BTreeMap<usize, usize> = BTreeMap::new();
        for m in inner.maps.values() {
            *held.entry(Arc::as_ptr(&m.vmo) as *const u8 as usize).or_insert(0) += 1;
        }
        let (mut private, mut shared) = (0u64, 0u64);
        for m in inner.maps.values() {
            let here = held.get(&(Arc::as_ptr(&m.vmo) as *const u8 as usize)).copied().unwrap_or(1);
            let bytes = m.vmo.committed_in(m.vmo_offset, m.size) as u64 * PAGE;
            if Arc::strong_count(&m.vmo) > here {
                shared += bytes;
            } else {
                private += bytes;
            }
        }
        (mapped, private, shared)
    }

}

fn range_end(addr: u64, len: u64) -> Result<u64, RxStatus> {
    if addr % PAGE != 0 || len == 0 {
        return Err(RxStatus::ERR_INVALID_ARGS);
    }
    let len = len.checked_add(PAGE - 1).ok_or(RxStatus::ERR_INVALID_ARGS)? & !(PAGE - 1);
    addr.checked_add(len).ok_or(RxStatus::ERR_INVALID_ARGS)
}

fn overlaps(maps: &BTreeMap<u64, Mapping>, start: u64, end: u64) -> bool {
    if let Some((&k, m)) = maps.range(..end).next_back() {
        return k + m.size > start;
    }
    false
}

fn find_gap(maps: &BTreeMap<u64, Mapping>, lo: u64, hi: u64, len: u64) -> Option<u64> {
    // Only the mapping that starts below lo can reach past it; begin there
    // rather than at the start of the tree (processes can hold thousands)
    let mut cand = lo;
    if let Some((&k, m)) = maps.range(..lo).next_back() {
        cand = cand.max(k + m.size);
    }
    for (&k, m) in maps.range(lo..hi) {
        if k + m.size <= cand {
            continue;
        }
        if k >= cand && k - cand >= len {
            break;
        }
        cand = k + m.size;
    }
    match cand.checked_add(len) {
        Some(e) if e <= hi => Some(cand),
        _ => None,
    }
}

/// Make sure no mapping crosses `addr` (split the one that does)
fn split_at(maps: &mut BTreeMap<u64, Mapping>, addr: u64) {
    let Some((&k, m)) = maps.range_mut(..addr).next_back() else { return };
    if k + m.size <= addr {
        return;
    }
    let front = addr - k;
    let tail = Mapping {
        size: m.size - front,
        vmo: m.vmo.clone(),
        vmo_offset: m.vmo_offset + front,
        perms: m.perms,
        max_perms: m.max_perms,
        fork_share: m.fork_share,
    };
    m.size = front;
    maps.insert(addr, tail);
}

/// A region of an address space that mappings can be made in
pub struct Vmar {
    pub signals: SignalState,
    pub aspace: Arc<Aspace>,
    pub base: u64,
    pub size: u64,
}

impl Vmar {
    pub fn root(aspace: Arc<Aspace>) -> Arc<Self> {
        Arc::new(Self { signals: SignalState::new(0), aspace, base: ROOT_BASE, size: ROOT_END - ROOT_BASE })
    }

    pub fn end(&self) -> u64 {
        self.base + self.size
    }

    /// Whether [addr, addr+len) lies inside this region
    pub fn contains(&self, addr: u64, len: u64) -> bool {
        addr >= self.base && addr.checked_add(len).map_or(false, |e| e <= self.end())
    }
}

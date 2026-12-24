// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Virtual memory objects: a resizable-later, page-granular piece of memory
//! that can be read, written and mapped into address spaces.
//!
//! Pages are committed (allocated and zeroed) on first write: through
//! `vmo_write`, or a mapping's first touch (the page fault handler,
//! `Aspace::fault_in`: demand paging, DESKTOP.md step F1); reading an
//! uncommitted page gives zeros. Pages are freed when the last handle and
//! the last mapping are gone.
//!
//! Two more kinds serve drivers (step 12):
//! - **physical**: a fixed range of device memory (registers, a frame
//!   buffer), made from the root resource; never RAM, never freed, and not
//!   readable through `vmo_read`/`vmo_write` (map it instead);
//! - **contiguous**: RAM allocated in one physically contiguous run, for
//!   DMA buffers a device walks without scatter lists.
//!
//! And one for the kernel itself: **wired**, RAM that already holds data
//! (the boot image inside the kernel) handed out without copying; its
//! pages are never freed.
//!
//! Each VMO has a cache policy used when it is mapped (uncached for
//! device registers).

use super::SignalState;
use crate::arch::types::RxStatus;
use crate::arch::mmu as kernel_map;
use crate::mm::pmm;
use crate::sync::SpinMutex;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};

pub const PAGE: u64 = 4096;

/// What a page not committed yet reads as
static ZEROS: [u8; PAGE as usize] = [0; PAGE as usize];
/// Largest VMO: 64 GiB (W6, 2026-12-08: a JIT reserves 2 GiB for its
/// code and WebAssembly 8 GiB a memory, guard included; the page list
/// costs 16 bytes per 2 MiB until used, 512 KiB at most)
pub const MAX_SIZE: u64 = 1 << 36;

/// Cache policies (Zircon's ZX_CACHE_POLICY_* values)
pub mod cache {
    pub const CACHED: u32 = 0;
    pub const UNCACHED: u32 = 1;
    pub const UNCACHED_DEVICE: u32 = 2;
    pub const WRITE_COMBINING: u32 = 3;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VmoKind {
    Paged,
    Physical,
    Contiguous,
    Wired,
}

/// A page list entry's low bit (SV2b, 2026-12-08): the page is shared
/// copy-on-write with another VMO (a forked process's): mapped read-only,
/// and copied before it is written unless its other owners are gone
/// (pmm::pmm_page_owners)
const COW: u64 = 1;

fn phys(e: u64) -> u64 {
    e & !(PAGE - 1)
}

/// Pages per chunk of a [`PageList`] (2 MiB of memory per 4 KiB chunk)
const CHUNK: usize = 512;

/// The physical address of each page of a VMO (0: not committed), in
/// chunks allocated when one of their pages is first committed: a 1 GiB
/// VMO costs 4 KiB of list until it is used (demand paging, step F1). A
/// chunk is only as long as the VMO needs, so a small VMO (most of a
/// program's heap) costs 8 bytes a page, not 4 KiB (DESKTOP.md step F6:
/// the kernel heap ran out under a few toolkit programs).
pub struct PageList {
    chunks: Vec<Option<alloc::boxed::Box<[u64]>>>,
    len: usize,
}

impl PageList {
    fn new(len: usize) -> Result<Self, RxStatus> {
        let mut chunks = Vec::new();
        let n = len.div_ceil(CHUNK);
        chunks.try_reserve_exact(n).map_err(|_| RxStatus::ERR_NO_MEMORY)?;
        chunks.resize_with(n, || None);
        Ok(Self { chunks, len })
    }

    /// All `len` pages at once (physical, wired, contiguous VMOs)
    fn filled(len: usize, page: impl Fn(usize) -> u64) -> Result<Self, RxStatus> {
        let mut l = Self::new(len)?;
        for i in 0..len {
            l.set(i, page(i))?;
        }
        Ok(l)
    }

    fn len(&self) -> usize {
        self.len
    }

    fn get(&self, i: usize) -> u64 {
        match &self.chunks[i / CHUNK] {
            Some(c) => c[i % CHUNK],
            None => 0,
        }
    }

    /// Record page i; ERR_NO_MEMORY if its chunk cannot be allocated
    fn set(&mut self, i: usize, p: u64) -> Result<(), RxStatus> {
        let ci = i / CHUNK;
        if self.chunks[ci].is_none() {
            let n = core::cmp::min(CHUNK, self.len - ci * CHUNK);
            let mut v: Vec<u64> = Vec::new();
            v.try_reserve_exact(n).map_err(|_| RxStatus::ERR_NO_MEMORY)?;
            v.resize(n, 0);
            self.chunks[ci] = Some(v.into_boxed_slice());
        }
        if let Some(c) = self.chunks[ci].as_mut() {
            c[i % CHUNK] = p;
        }
        Ok(())
    }

    /// Committed pages among [first, last)
    fn count(&self, first: usize, last: usize) -> usize {
        let last = last.min(self.len);
        let mut n = 0;
        let mut i = first;
        while i < last {
            let ci = i / CHUNK;
            let end = ((ci + 1) * CHUNK).min(last);
            // (a chunk never used: none of its pages, skipped at once)
            if let Some(c) = &self.chunks[ci] {
                n += (i..end).filter(|&j| c[j % CHUNK] != 0).count();
            }
            i = end;
        }
        n
    }

    fn for_each_committed(&self, mut f: impl FnMut(u64)) {
        for c in self.chunks.iter().flatten() {
            for &p in c.iter() {
                if p != 0 {
                    f(p);
                }
            }
        }
    }
}

pub struct Vmo {
    pub signals: SignalState,
    size: u64,
    /// Physical address of each page, 0 = not committed
    pages: SpinMutex<PageList>,
    pub kind: VmoKind,
    cache: AtomicU32,
    /// Pinned ranges (bti_pin) not let go yet: while any, a fork copies
    /// this VMO at once instead of sharing its pages copy-on-write, so a
    /// page a device writes to never moves to the child (0.3.0)
    pins: AtomicU32,
}

fn round_up(v: u64) -> Option<u64> {
    v.checked_add(PAGE - 1).map(|x| x & !(PAGE - 1))
}

impl Vmo {
    pub fn new(size: u64) -> Result<Arc<Self>, RxStatus> {
        let size = round_up(size).ok_or(RxStatus::ERR_OUT_OF_RANGE)?;
        if size > MAX_SIZE {
            return Err(RxStatus::ERR_OUT_OF_RANGE);
        }
        let pages = PageList::new((size / PAGE) as usize)?;
        Ok(Arc::new(Self::with(size, pages, VmoKind::Paged)))
    }

    fn with(size: u64, pages: PageList, kind: VmoKind) -> Self {
        Self { signals: SignalState::new(0), size, pages: SpinMutex::new(pages), kind, cache: AtomicU32::new(cache::CACHED), pins: AtomicU32::new(0) }
    }

    /// A VMO over device memory [base, base + size); the caller has checked
    /// that the range is not RAM. Uncached until set otherwise.
    pub fn new_physical(base: u64, size: u64) -> Result<Arc<Self>, RxStatus> {
        if base % PAGE != 0 || size == 0 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let size = round_up(size).ok_or(RxStatus::ERR_OUT_OF_RANGE)?;
        if size > MAX_SIZE || base.checked_add(size).is_none() {
            return Err(RxStatus::ERR_OUT_OF_RANGE);
        }
        let pages = PageList::filled((size / PAGE) as usize, |i| base + i as u64 * PAGE)?;
        let v = Self::with(size, pages, VmoKind::Physical);
        v.cache.store(cache::UNCACHED_DEVICE, Ordering::Relaxed);
        Ok(Arc::new(v))
    }

    /// RAM at [base, base + size) that already holds data and stays
    /// allocated for good (part of the kernel image), as a VMO without a
    /// copy. Safety: the range is page aligned, RAM, and never freed or
    /// reused; whoever gets the VMO can read all of it.
    pub unsafe fn new_wired(base: u64, size: u64) -> Result<Arc<Self>, RxStatus> {
        if base % PAGE != 0 || size % PAGE != 0 || size == 0 || size > MAX_SIZE {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let pages = PageList::filled((size / PAGE) as usize, |i| base + i as u64 * PAGE)?;
        Ok(Arc::new(Self::with(size, pages, VmoKind::Wired)))
    }

    /// Zeroed RAM in one contiguous run, aligned to 2^`align_log2` bytes
    /// (at least a page); `low` keeps it below 4 GiB for 32-bit DMA
    pub fn new_contiguous(size: u64, align_log2: u8, low: bool) -> Result<Arc<Self>, RxStatus> {
        let size = round_up(size).ok_or(RxStatus::ERR_OUT_OF_RANGE)?;
        if size == 0 || size > MAX_SIZE || align_log2 > 30 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let count = (size / PAGE) as usize;
        let mut pages = PageList::new(count)?;
        let mut flags = pmm::PMM_ALLOC_FLAG_USER;
        if low {
            flags |= pmm::PMM_ALLOC_FLAG_LOW_MEM;
        }
        let base = pmm::pmm_alloc_contiguous(count, flags, align_log2).map_err(|_| RxStatus::ERR_NO_MEMORY)?;
        if low && base + size > 1 << 32 {
            pmm::pmm_free_contiguous(base, count);
            return Err(RxStatus::ERR_NO_MEMORY);
        }
        for i in 0..count as u64 {
            let p = base + i * PAGE;
            unsafe { core::ptr::write_bytes(kernel_map::phys_to_virt(p) as *mut u8, 0, PAGE as usize) };
            if pages.set(i as usize, p).is_err() {
                pmm::pmm_free_contiguous(base, count);
                return Err(RxStatus::ERR_NO_MEMORY);
            }
        }
        Ok(Arc::new(Self::with(size, pages, VmoKind::Contiguous)))
    }

    pub fn cache_policy(&self) -> u32 {
        self.cache.load(Ordering::Acquire)
    }

    /// Set the cache policy for later mappings; write-combining (PAT entry
    /// 1, mmu.rs) only for physical VMOs (device memory such as a
    /// framebuffer: RAM mapped WC alongside the kernel's cached direct map
    /// would have two memory types)
    pub fn set_cache_policy(&self, policy: u32) -> Result<(), RxStatus> {
        match policy {
            cache::CACHED | cache::UNCACHED | cache::UNCACHED_DEVICE => {
                self.cache.store(policy, Ordering::Release);
                Ok(())
            }
            cache::WRITE_COMBINING if self.kind == VmoKind::Physical => {
                self.cache.store(policy, Ordering::Release);
                Ok(())
            }
            cache::WRITE_COMBINING => Err(RxStatus::ERR_NOT_SUPPORTED),
            _ => Err(RxStatus::ERR_INVALID_ARGS),
        }
    }

    /// Physical addresses of the pages in [offset, offset+len) (page
    /// aligned), committing them, and the VMO counted as pinned until
    /// [`unpin`](Self::unpin) (both under the pages' lock: a fork at the
    /// same time sees the pin, or finds the pages not taken yet)
    pub fn phys_pages(&self, offset: u64, len: u64) -> Result<Vec<u64>, RxStatus> {
        if offset % PAGE != 0 || len % PAGE != 0 || len == 0 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        self.check_range(offset, len)?;
        let mut pages = self.pages.lock();
        let count = (len / PAGE) as usize;
        let mut out = Vec::new();
        out.try_reserve_exact(count).map_err(|_| RxStatus::ERR_NO_MEMORY)?;
        for i in (offset / PAGE) as usize..(offset / PAGE) as usize + count {
            out.push(Self::commit(&mut pages, i)?);
        }
        self.pins.fetch_add(1, Ordering::AcqRel);
        Ok(out)
    }

    /// A range [`phys_pages`](Self::phys_pages) pinned is let go
    pub fn unpin(&self) {
        self.pins.fetch_sub(1, Ordering::AcqRel);
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    fn check_range(&self, offset: u64, len: u64) -> Result<(), RxStatus> {
        match offset.checked_add(len) {
            Some(end) if end <= self.size => Ok(()),
            _ => Err(RxStatus::ERR_OUT_OF_RANGE),
        }
    }

    /// The page at `index`, to be written: committed (zeroed) if it was
    /// not, its own copy if it was shared copy-on-write
    fn commit(pages: &mut PageList, index: usize) -> Result<u64, RxStatus> {
        let e = pages.get(index);
        if e == 0 {
            let p = pmm::pmm_alloc_user_page().map_err(|_| RxStatus::ERR_NO_MEMORY)?;
            unsafe { core::ptr::write_bytes(kernel_map::phys_to_virt(p) as *mut u8, 0, PAGE as usize) };
            if pages.set(index, p).is_err() {
                pmm::pmm_free_page(p);
                return Err(RxStatus::ERR_NO_MEMORY);
            }
            return Ok(p);
        }
        if e & COW != 0 {
            let old = phys(e);
            if pmm::pmm_page_owners(old) <= 1 {
                // (the others let go of it: ours alone now)
                let _ = pages.set(index, old);
                return Ok(old);
            }
            let p = pmm::pmm_alloc_user_page().map_err(|_| RxStatus::ERR_NO_MEMORY)?;
            unsafe {
                core::ptr::copy_nonoverlapping(
                    kernel_map::phys_to_virt(old) as *const u8,
                    kernel_map::phys_to_virt(p) as *mut u8,
                    PAGE as usize,
                )
            };
            let _ = pages.set(index, p);
            pmm::pmm_page_unshare(old);
            return Ok(p);
        }
        Ok(e)
    }

    /// Copy `len` bytes at `offset` to `dst` (user memory, checked: a fault
    /// in the copy fails the call, ERR_INVALID_ARGS; or kernel memory).
    ///
    /// # Safety
    /// `dst` must be valid for `len` bytes of writes.
    pub unsafe fn read_to(&self, offset: u64, dst: *mut u8, len: u64) -> Result<(), RxStatus> {
        if self.kind == VmoKind::Physical {
            return Err(RxStatus::ERR_NOT_SUPPORTED);
        }
        self.check_range(offset, len)?;
        let pages = self.pages.lock();
        let mut done = 0u64;
        while done < len {
            let pos = offset + done;
            let in_page = pos % PAGE;
            let n = (PAGE - in_page).min(len - done);
            let p = phys(pages.get((pos / PAGE) as usize));
            // (to user memory: crate::syscall::user::copy, which fails if
            // the program unmapped it meanwhile)
            let src = if p == 0 { ZEROS.as_ptr() } else { (kernel_map::phys_to_virt(p) + in_page) as *const u8 };
            crate::syscall::user::copy(dst.add(done as usize), src, n as usize)?;
            done += n;
        }
        Ok(())
    }

    /// Copy `len` bytes from `src` to `offset`, committing pages as needed
    /// (`src` as `dst` of [`Vmo::read_to`]; what came before a failed copy
    /// stays written).
    ///
    /// # Safety
    /// `src` must be valid for `len` bytes of reads.
    pub unsafe fn write_from(&self, offset: u64, src: *const u8, len: u64) -> Result<(), RxStatus> {
        if self.kind == VmoKind::Physical {
            return Err(RxStatus::ERR_NOT_SUPPORTED);
        }
        self.check_range(offset, len)?;
        let mut pages = self.pages.lock();
        let mut done = 0u64;
        while done < len {
            let pos = offset + done;
            let in_page = pos % PAGE;
            let n = (PAGE - in_page).min(len - done);
            let p = Self::commit(&mut pages, (pos / PAGE) as usize)?;
            let dst = (kernel_map::phys_to_virt(p) + in_page) as *mut u8;
            crate::syscall::user::copy(dst, src.add(done as usize), n as usize)?;
            done += n;
        }
        Ok(())
    }

    /// Commit the pages of a page-aligned range and return their physical
    /// addresses (for mapping)
    pub fn commit_range(&self, offset: u64, len: u64) -> Result<Vec<u64>, RxStatus> {
        self.check_range(offset, len)?;
        let mut pages = self.pages.lock();
        let first = (offset / PAGE) as usize;
        let count = (len / PAGE) as usize;
        let mut out = Vec::new();
        out.try_reserve_exact(count).map_err(|_| RxStatus::ERR_NO_MEMORY)?;
        for i in first..first + count {
            out.push(Self::commit(&mut pages, i)?);
        }
        Ok(out)
    }

    /// The pages of a page-aligned range as they are: physical addresses,
    /// 0 for pages not committed yet (nothing is committed); the low bit
    /// set for a page shared copy-on-write (map it read-only:
    /// [`cow_split`])
    pub fn present_pages(&self, offset: u64, len: u64) -> Result<Vec<u64>, RxStatus> {
        self.check_range(offset, len)?;
        let pages = self.pages.lock();
        let first = (offset / PAGE) as usize;
        let count = (len / PAGE) as usize;
        let mut out = Vec::new();
        out.try_reserve_exact(count).map_err(|_| RxStatus::ERR_NO_MEMORY)?;
        out.extend((first..first + count).map(|i| pages.get(i)));
        Ok(out)
    }

    /// The page at page-aligned `offset` for reading: committed if it was
    /// not, and whether it is shared copy-on-write (then map it read-only)
    pub fn page_for_read(&self, offset: u64) -> Result<(u64, bool), RxStatus> {
        self.check_range(offset, PAGE)?;
        let mut pages = self.pages.lock();
        let i = (offset / PAGE) as usize;
        let e = pages.get(i);
        if e & COW != 0 {
            return Ok((phys(e), true));
        }
        Ok((Self::commit(&mut pages, i)?, false))
    }

    /// Commit one page (page-aligned `offset`) and return it (its own copy
    /// if it was shared copy-on-write)
    pub fn commit_page(&self, offset: u64) -> Result<u64, RxStatus> {
        self.check_range(offset, PAGE)?;
        let mut pages = self.pages.lock();
        Self::commit(&mut pages, (offset / PAGE) as usize)
    }

    /// A new VMO holding a copy of `size` bytes from page-aligned `offset`
    /// (bytes past the end of this VMO read as zero). Later writes to
    /// either VMO are not seen by the other.
    pub fn snapshot(&self, offset: u64, size: u64) -> Result<Arc<Vmo>, RxStatus> {
        if offset % PAGE != 0 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        if self.kind == VmoKind::Physical {
            return Err(RxStatus::ERR_NOT_SUPPORTED);
        }
        let child = Vmo::new(size)?;
        let src = self.pages.lock();
        let mut dst = child.pages.lock();
        for i in 0..dst.len() {
            let j = (offset / PAGE) as usize + i;
            if j >= src.len() {
                break;
            }
            let p = phys(src.get(j));
            if p != 0 {
                let q = Self::commit(&mut dst, i)?;
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        kernel_map::phys_to_virt(p) as *const u8,
                        kernel_map::phys_to_virt(q) as *mut u8,
                        PAGE as usize,
                    )
                };
            }
        }
        drop(dst);
        Ok(child)
    }

    /// A copy of the whole VMO that shares its pages copy-on-write
    /// (process_fork, SV2b): both VMOs mark each committed page, which
    /// gets one more owner; the first to write it copies it (or keeps it,
    /// once alone). The caller must take write access away from this
    /// VMO's pages where they are mapped.
    pub fn snapshot_cow(&self) -> Result<Arc<Vmo>, RxStatus> {
        if self.kind != VmoKind::Paged {
            return self.snapshot(0, self.size());
        }
        let child = Vmo::new(self.size())?;
        let mut src = self.pages.lock();
        if self.pins.load(Ordering::Acquire) != 0 {
            // (pinned for a device: copied now, its pages stay this VMO's)
            drop(src);
            drop(child);
            return self.snapshot(0, self.size());
        }
        let mut dst = child.pages.lock();
        for i in 0..src.len() {
            let e = src.get(i);
            if e == 0 {
                continue;
            }
            dst.set(i, phys(e) | COW)?;
            pmm::pmm_page_share(phys(e));
            if e & COW == 0 {
                let _ = src.set(i, e | COW);
            }
        }
        drop(dst);
        Ok(child)
    }

    /// Committed pages in [offset, offset + len)
    pub fn committed_in(&self, offset: u64, len: u64) -> usize {
        if self.kind == VmoKind::Physical {
            return 0;
        }
        let first = (offset / PAGE) as usize;
        let last = offset.saturating_add(len).div_ceil(PAGE) as usize;
        self.pages.lock().count(first, last)
    }
}

impl Drop for Vmo {
    fn drop(&mut self) {
        if self.kind == VmoKind::Physical || self.kind == VmoKind::Wired {
            return;
        }
        // (a page shared copy-on-write is freed with its last owner)
        self.pages.lock().for_each_committed(|p| {
            pmm::pmm_page_unshare(phys(p));
        });
    }
}

/// A [`Vmo::present_pages`] entry: (physical address, shared
/// copy-on-write: map it without write access)
pub fn cow_split(e: u64) -> (u64, bool) {
    (phys(e), e & COW != 0)
}

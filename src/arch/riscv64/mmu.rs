// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Page tables on riscv64 (step R2): Sv39, the baseline (the likely first
//! board, the VisionFive 2, has nothing larger; docs/PORTING.md
//! "riscv64"). Three levels of 4 KiB tables, 39-bit virtual addresses: a
//! 256 GiB user half below `USER_TOP` and a 256 GiB kernel half from
//! 0xffff_ffc0_0000_0000. The layout is riscv64's own (x86-64's 48-bit
//! one does not fit):
//!
//! - the direct map of RAM at `HHDM_BASE` (128 GiB, root entries
//!   256-383): each range the firmware calls memory, never executable;
//! - device registers, mapped on request at `MMIO_BASE` (64 GiB, root
//!   entries 384-447);
//! - the kernel image at `KERNEL_VBASE` (the top 2 GiB, root entries
//!   510-511), moved there with its own PE base relocations as on x86-64
//!   and aarch64.
//!
//! One `satp` holds both halves (riscv64 has no TTBR1): every root,
//! the kernel's and each process's, carries the same kernel-half root
//! entries. `init` makes all of them (the direct map's, and a table for
//! each entry of the device window and the image), so they never change
//! afterwards and a process's root copies them once. Until the kernel
//! runs high its root also maps RAM at its physical addresses (the
//! firmware's identity map is gone once `satp` changes);
//! `drop_identity_map` clears that half.
//!
//! Leaves always have A and D set: harts without Svadu (the VisionFive
//! 2's U74) fault on a clear one instead of setting it. Svpbmt's memory
//! types are used only where the hart has it (`set_svpbmt`); without it
//! the platform's PMAs make device registers uncached.

use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const HHDM_BASE: u64 = 0xffff_ffc0_0000_0000;
const DIRECT_MAP_SIZE: u64 = 128 << 30;
pub const MMIO_BASE: u64 = HHDM_BASE + DIRECT_MAP_SIZE;
const MMIO_SIZE: u64 = 64 << 30;
pub const KERNEL_VBASE: u64 = 0xffff_ffff_8000_0000;
/// The end of user space (Sv39's lower half)
pub const USER_TOP: u64 = 0x0000_0040_0000_0000;

const PAGE: u64 = 4096;
const ENTRIES: usize = 512;
/// The root entries of the kernel's half
const KERNEL_HALF: core::ops::Range<usize> = 256..512;
/// satp's MODE for Sv39
const SATP_SV39: u64 = 8 << 60;

// PTE bits (the privileged spec, "Sv39")
const V: u64 = 1 << 0;
const R: u64 = 1 << 1;
const W: u64 = 1 << 2;
const X: u64 = 1 << 3;
const U: u64 = 1 << 4;
const G: u64 = 1 << 5;
const A: u64 = 1 << 6;
const D: u64 = 1 << 7;
/// Svpbmt: non-cacheable memory, and I/O (strongly ordered, uncached)
const PBMT_NC: u64 = 1 << 61;
const PBMT_IO: u64 = 2 << 61;

/// What a mapping is
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// RAM, not executable
    Data,
    /// RAM the kernel runs from
    KernelCode,
    /// Device registers
    Device,
}

static HHDM_READY: AtomicBool = AtomicBool::new(false);
static SVPBMT: AtomicBool = AtomicBool::new(false);
static KERNEL_ROOT: AtomicU64 = AtomicU64::new(0);
static KERNEL_DELTA: AtomicU64 = AtomicU64::new(0);
static KERNEL_IMAGE_BASE: AtomicU64 = AtomicU64::new(0);
static KERNEL_IMAGE_SIZE: AtomicU64 = AtomicU64::new(0);
static MMIO_NEXT: AtomicU64 = AtomicU64::new(MMIO_BASE);
/// Set once `init` has made every kernel-half root entry: none is added
/// after (a process's root has copies of them)
static SEALED: AtomicBool = AtomicBool::new(false);

pub type AllocFn = fn() -> Option<u64>;

pub fn hhdm_ready() -> bool {
    HHDM_READY.load(Ordering::Acquire)
}

/// Whether the harts have Svpbmt (from the ISA string: the device tree's
/// or ACPI RHCT's); set before `init`
pub fn set_svpbmt(on: bool) {
    SVPBMT.store(on, Ordering::Relaxed);
}

pub fn svpbmt() -> bool {
    SVPBMT.load(Ordering::Relaxed)
}

/// A physical address the kernel can use: through the direct map once it
/// is up, the firmware's identity map before
pub fn phys_to_virt(paddr: u64) -> u64 {
    if hhdm_ready() {
        HHDM_BASE + paddr
    } else {
        paddr
    }
}

/// The physical address of a direct-map or kernel-image address
pub fn virt_to_phys(vaddr: u64) -> u64 {
    let delta = KERNEL_DELTA.load(Ordering::Acquire);
    if vaddr >= KERNEL_VBASE && delta != 0 {
        vaddr.wrapping_sub(delta)
    } else if (HHDM_BASE..MMIO_BASE).contains(&vaddr) {
        vaddr - HHDM_BASE
    } else {
        vaddr
    }
}

pub fn set_kernel_image(base: u64, size: u64) {
    KERNEL_IMAGE_BASE.store(base, Ordering::Relaxed);
    KERNEL_IMAGE_SIZE.store(size, Ordering::Relaxed);
}

pub fn kernel_image() -> (u64, u64) {
    (KERNEL_IMAGE_BASE.load(Ordering::Relaxed), KERNEL_IMAGE_SIZE.load(Ordering::Relaxed))
}

pub fn kernel_root() -> u64 {
    KERNEL_ROOT.load(Ordering::Acquire)
}

pub fn kernel_delta() -> u64 {
    KERNEL_DELTA.load(Ordering::Acquire)
}

pub fn direct_map_end() -> u64 {
    DIRECT_MAP_SIZE
}

/// The root a hart loads when no process runs: the kernel's (its user
/// half is empty once the identity map is dropped)
pub fn kernel_pml4() -> u64 {
    kernel_root()
}

/// satp's value for a root (ASID 0: no ASIDs yet)
pub fn satp_for(root: u64) -> u64 {
    SATP_SV39 | (root >> 12)
}

fn pte(pa: u64, bits: u64) -> u64 {
    ((pa >> 12) << 10) | bits
}

fn pte_pa(e: u64) -> u64 {
    ((e >> 10) & ((1 << 44) - 1)) << 12
}

fn is_leaf(e: u64) -> bool {
    e & (R | W | X) != 0
}

fn attrs(kind: Kind) -> u64 {
    match kind {
        Kind::Data => V | R | W | G | A | D,
        Kind::KernelCode => V | R | W | X | G | A | D,
        Kind::Device => V | R | W | G | A | D | if svpbmt() { PBMT_IO } else { 0 },
    }
}

unsafe fn table(paddr: u64) -> *mut u64 {
    phys_to_virt(paddr) as *mut u64
}

unsafe fn zero_page(paddr: u64) {
    core::ptr::write_bytes(table(paddr) as *mut u8, 0, PAGE as usize);
}

/// The next level's table under entry `idx` of `t`, made if missing (not
/// in the kernel's root once it is sealed: those entries are copied into
/// every process's root)
unsafe fn next_table(t: *mut u64, idx: usize, alloc: AllocFn) -> Result<*mut u64, &'static str> {
    let e = *t.add(idx);
    if e & V != 0 {
        if is_leaf(e) {
            return Err("mmu: a large page is in the way");
        }
        return Ok(table(pte_pa(e)));
    }
    if SEALED.load(Ordering::Acquire) && t == table(kernel_root()) && KERNEL_HALF.contains(&idx) {
        return Err("mmu: the kernel's root entries are fixed after init");
    }
    let p = alloc().ok_or("mmu: out of pages")?;
    zero_page(p);
    *t.add(idx) = pte(p, V);
    Ok(table(p))
}

/// Map `size` bytes at `va` to `pa` under `root`, with 1 GiB or 2 MiB
/// pages where both addresses and the size allow, 4 KiB pages otherwise
pub unsafe fn map_range(root: u64, va: u64, pa: u64, size: u64, bits: u64, alloc: AllocFn) -> Result<(), &'static str> {
    let (mut va, mut pa, end) = (va, pa, va.wrapping_add(size));
    const G1: u64 = 1 << 30;
    const M2: u64 = 2 << 20;
    let l2 = table(root);
    while va != end {
        let i2 = ((va >> 30) & 511) as usize;
        let i1 = ((va >> 21) & 511) as usize;
        let i0 = ((va >> 12) & 511) as usize;
        let left = end.wrapping_sub(va);
        if va % G1 == 0 && pa % G1 == 0 && left >= G1 && *l2.add(i2) & V == 0 {
            *l2.add(i2) = pte(pa, bits);
            va = va.wrapping_add(G1);
            pa += G1;
            continue;
        }
        let l1 = next_table(l2, i2, alloc)?;
        if va % M2 == 0 && pa % M2 == 0 && left >= M2 && *l1.add(i1) & V == 0 {
            *l1.add(i1) = pte(pa, bits);
            va = va.wrapping_add(M2);
            pa += M2;
            continue;
        }
        let l0 = next_table(l1, i1, alloc)?;
        *l0.add(i0) = pte(pa, bits);
        va = va.wrapping_add(PAGE);
        pa += PAGE;
    }
    Ok(())
}

unsafe fn map_page(root: u64, va: u64, pa: u64, bits: u64, alloc: AllocFn) -> Result<(), &'static str> {
    let l1 = next_table(table(root), ((va >> 30) & 511) as usize, alloc)?;
    let l0 = next_table(l1, ((va >> 21) & 511) as usize, alloc)?;
    *l0.add(((va >> 12) & 511) as usize) = pte(pa, bits);
    Ok(())
}

/// Every TLB entry of this hart (the other harts: R4, through SBI RFENCE)
pub fn flush_all() {
    unsafe { asm!("sfence.vma zero, zero", options(nostack, preserves_flags)) };
}

fn flush_page(va: u64) {
    unsafe { asm!("sfence.vma {}, zero", in(reg) va, options(nostack, preserves_flags)) };
}

/// Build the kernel's root and turn Sv39 on: the direct map of `ram`
/// (physical ranges: start, length), the same RAM at its physical
/// addresses (the code still runs there), a table under each root entry
/// of the device window and the image. Fails if the hart has no Sv39.
pub unsafe fn init(ram: &[(u64, u64)], alloc: AllocFn) -> Result<(), &'static str> {
    let root = alloc().ok_or("mmu: out of pages (root)")?;
    zero_page(root);
    for &(base, len) in ram {
        let start = base & !(PAGE - 1);
        let end = ((base + len + PAGE - 1) & !(PAGE - 1)).min(DIRECT_MAP_SIZE);
        if start >= end {
            continue;
        }
        map_range(root, HHDM_BASE + start, start, end - start, attrs(Kind::Data), alloc)?;
        if end <= USER_TOP {
            // (not global: this half is dropped)
            map_range(root, start, start, end - start, attrs(Kind::KernelCode) & !G, alloc)?;
        }
    }
    let r = table(root);
    let window = ((MMIO_BASE >> 30) & 511) as usize..(((MMIO_BASE + MMIO_SIZE) >> 30) & 511) as usize;
    let image = ((KERNEL_VBASE >> 30) & 511) as usize..ENTRIES;
    for i in window.chain(image) {
        next_table(r, i, alloc)?;
    }
    KERNEL_ROOT.store(root, Ordering::Release);
    SEALED.store(true, Ordering::Release);

    // The kernel touches user memory directly (syscall arguments): SUM
    let want = satp_for(root);
    let got: u64;
    asm!(
        "csrs sstatus, {sum}",
        "sfence.vma zero, zero",
        "csrw satp, {satp}",
        "sfence.vma zero, zero",
        "csrr {got}, satp",
        sum = in(reg) 1u64 << 18,
        satp = in(reg) want,
        got = out(reg) got,
        options(nostack, preserves_flags),
    );
    if got != want {
        return Err("mmu: the hart does not take Sv39 (satp unchanged)");
    }
    HHDM_READY.store(true, Ordering::Release);
    Ok(())
}

/// A root for a hart that starts with paging off (R4): the kernel's half,
/// and RAM at its physical addresses for the instant `satp` changes
pub unsafe fn identity_root(ram: &[(u64, u64)], alloc: AllocFn) -> Result<u64, &'static str> {
    let root = new_user_pml4(alloc)?;
    for &(base, len) in ram {
        let start = base & !(PAGE - 1);
        let end = ((base + len + PAGE - 1) & !(PAGE - 1)).min(USER_TOP);
        if start < end {
            map_range(root, start, start, end - start, attrs(Kind::KernelCode) & !G, alloc)?;
        }
    }
    Ok(root)
}

/// The firmware's runtime services memory, mapped into the device window
/// as RAM: executable for code, writable (SetVirtualAddressMap relocates
/// the code in place). Their kernel address.
pub unsafe fn map_firmware(paddr: u64, size: u64, code: bool, alloc: AllocFn) -> Result<u64, &'static str> {
    map_window(paddr, size, attrs(if code { Kind::KernelCode } else { Kind::Data }), alloc)
}

/// Device registers mapped into the kernel's device window; their address
pub unsafe fn map_mmio(paddr: u64, size: u64, alloc: AllocFn) -> Result<u64, &'static str> {
    map_window(paddr, size, attrs(Kind::Device), alloc)
}

/// A framebuffer mapped into the device window: non-cacheable memory
/// (Svpbmt's NC, which allows any access size and alignment; without
/// Svpbmt the platform's memory attributes decide), never executable;
/// its address
pub unsafe fn map_wc(paddr: u64, size: u64, alloc: AllocFn) -> Result<u64, &'static str> {
    map_window(paddr, size, V | R | W | G | A | D | if svpbmt() { PBMT_NC } else { 0 }, alloc)
}

unsafe fn map_window(paddr: u64, size: u64, bits: u64, alloc: AllocFn) -> Result<u64, &'static str> {
    if !hhdm_ready() {
        return Err("mmu: no kernel page tables yet");
    }
    let off = paddr & (PAGE - 1);
    let pa = paddr - off;
    let len = (size + off + PAGE - 1) & !(PAGE - 1);
    let va = MMIO_NEXT.fetch_add(len, Ordering::AcqRel);
    if va + len > MMIO_BASE + MMIO_SIZE {
        return Err("mmu: device window full");
    }
    // pages only: these mappings are small and scattered
    let mut i = 0;
    while i < len {
        map_page(kernel_root(), va + i, pa + i, bits, alloc)?;
        i += PAGE;
    }
    flush_all();
    Ok(va + off)
}

/// Map the kernel image at `KERNEL_VBASE` and apply its PE base
/// relocations for the move (written through the direct map). The code
/// keeps running at the load address until the boot code jumps; the
/// delta to add to a load address comes back.
pub unsafe fn relocate_kernel(alloc: AllocFn) -> Result<u64, &'static str> {
    let base = KERNEL_IMAGE_BASE.load(Ordering::Relaxed);
    let size = KERNEL_IMAGE_SIZE.load(Ordering::Relaxed);
    if size == 0 || base & (PAGE - 1) != 0 {
        return Err("mmu: kernel image range unknown");
    }
    if kernel_delta() != 0 {
        return Err("mmu: already relocated");
    }
    let rd16 = |a: u64| core::ptr::read_unaligned(phys_to_virt(a) as *const u16);
    let rd32 = |a: u64| core::ptr::read_unaligned(phys_to_virt(a) as *const u32);
    if rd16(base) != 0x5A4D {
        return Err("mmu: no MZ header at the image base");
    }
    let pe = base + rd32(base + 0x3C) as u64;
    if rd32(pe) != 0x0000_4550 {
        return Err("mmu: no PE header");
    }
    let opt = pe + 24;
    if rd16(opt) != 0x20B || rd32(opt + 108) < 6 {
        return Err("mmu: not a PE32+ image with relocations");
    }
    let reloc_rva = rd32(opt + 112 + 5 * 8) as u64;
    let reloc_size = rd32(opt + 112 + 5 * 8 + 4) as u64;

    let len = (size + PAGE - 1) & !(PAGE - 1);
    if len > (ENTRIES as u64 - ((KERNEL_VBASE >> 30) & 511)) << 30 {
        return Err("mmu: the kernel image is larger than its 2 GiB");
    }
    map_range(kernel_root(), KERNEL_VBASE, base, len, attrs(Kind::KernelCode), alloc)?;
    let delta = KERNEL_VBASE.wrapping_sub(base);

    let mut block = base + reloc_rva;
    let end = block + reloc_size;
    while block + 8 <= end {
        let page_rva = rd32(block) as u64;
        let block_size = rd32(block + 4) as u64;
        if block_size < 8 {
            break;
        }
        let mut e = block + 8;
        while e + 2 <= block + block_size {
            let entry = rd16(e);
            match entry >> 12 {
                0 => {}
                10 => {
                    let p = phys_to_virt(base + page_rva + (entry & 0xFFF) as u64) as *mut u64;
                    core::ptr::write_unaligned(p, core::ptr::read_unaligned(p).wrapping_add(delta));
                }
                _ => return Err("mmu: unsupported relocation type"),
            }
            e += 2;
        }
        block += block_size;
    }
    // the image changed through another alias: instruction fetch and the
    // high mapping see it
    asm!("fence rw, rw", "fence.i", "sfence.vma zero, zero", options(nostack, preserves_flags));
    KERNEL_DELTA.store(delta, Ordering::Release);
    Ok(delta)
}

/// Clear the user half of the kernel's root (RAM at its physical
/// addresses) once nothing runs or points low: a stray low access faults
/// from now on. Processes load their own roots.
pub unsafe fn drop_identity_map() {
    let r = table(kernel_root());
    for i in 0..KERNEL_HALF.start {
        *r.add(i) = 0;
    }
    flush_all();
}

// ---------------------------------------------------------------------
// User address spaces: the calls and flag bits of x86-64's kernel_map, so
// the portable VMAR/VMO code is the same; the flags are translated here.

/// Flag bits as the portable code passes them (x86-64's PTE bits)
pub const PTE_PRESENT: u64 = 1 << 0;
pub const PTE_WRITABLE: u64 = 1 << 1;
pub const PTE_USER: u64 = 1 << 2;
pub const PTE_PWT: u64 = 1 << 3;
pub const PTE_PCD: u64 = 1 << 4;
pub const PTE_NO_EXECUTE: u64 = 1 << 63;

/// No-execute is always there on riscv64 (a page is executable only with X)
pub fn nx_flag() -> u64 {
    PTE_NO_EXECUTE
}

/// A user page's PTE from the portable flags: always readable (RISC-V has
/// no write-only pages), A and D set
fn user_leaf(pa: u64, flags: u64) -> u64 {
    let mut bits = V | R | A | D;
    if flags & PTE_USER != 0 {
        bits |= U;
    }
    if flags & PTE_WRITABLE != 0 {
        bits |= W;
    }
    if flags & PTE_NO_EXECUTE == 0 {
        bits |= X;
    }
    if svpbmt() {
        if flags & PTE_PCD != 0 {
            bits |= PBMT_IO;
        } else if flags & PTE_PWT != 0 {
            bits |= PBMT_NC;
        }
    }
    pte(pa, bits)
}

/// A new user address space: an empty user half, the kernel's half copied
/// (its root entries never change after `init`)
pub unsafe fn new_user_pml4(alloc: AllocFn) -> Result<u64, &'static str> {
    let root = alloc().ok_or("mmu: out of pages (user root)")?;
    zero_page(root);
    let (k, r) = (table(kernel_root()), table(root));
    for i in KERNEL_HALF {
        *r.add(i) = *k.add(i);
    }
    Ok(root)
}

/// Map one 4 KiB user page (flags as on x86-64)
pub unsafe fn map_4k(root: u64, vaddr: u64, paddr: u64, flags: u64, alloc: AllocFn) -> Result<(), &'static str> {
    if vaddr >= USER_TOP {
        return Err("mmu: map_4k only maps the user half");
    }
    if vaddr & (PAGE - 1) != 0 || paddr & (PAGE - 1) != 0 {
        return Err("mmu: unaligned address");
    }
    let l1 = next_table(table(root), ((vaddr >> 30) & 511) as usize, alloc)?;
    let l0 = next_table(l1, ((vaddr >> 21) & 511) as usize, alloc)?;
    let e = l0.add(((vaddr >> 12) & 511) as usize);
    if *e & V != 0 && pte_pa(*e) != paddr {
        return Err("mmu: address already mapped");
    }
    let replacing = *e & V != 0;
    if flags & PTE_NO_EXECUTE == 0 {
        // the kernel wrote the code through the direct map
        asm!("fence.i", options(nostack, preserves_flags));
    }
    *e = user_leaf(paddr, flags);
    if replacing {
        flush_page(vaddr);
    }
    Ok(())
}

unsafe fn user_pte(root: u64, vaddr: u64) -> Option<*mut u64> {
    if vaddr >= USER_TOP {
        return None;
    }
    let mut t = table(root);
    for shift in [30u64, 21] {
        let e = *t.add(((vaddr >> shift) & 511) as usize);
        if e & V == 0 || is_leaf(e) {
            return None;
        }
        t = table(pte_pa(e));
    }
    Some(t.add(((vaddr >> 12) & 511) as usize))
}

pub unsafe fn unmap_4k(root: u64, vaddr: u64) -> Option<u64> {
    let pte = user_pte(root, vaddr)?;
    let old = *pte;
    if old & V == 0 {
        return None;
    }
    *pte = 0;
    flush_page(vaddr);
    Some(pte_pa(old))
}

pub unsafe fn protect_4k(root: u64, vaddr: u64, flags: u64) -> bool {
    let Some(pte) = user_pte(root, vaddr) else { return false };
    let old = *pte;
    if old & V == 0 {
        return false;
    }
    if flags & PTE_NO_EXECUTE == 0 {
        asm!("fence.i", options(nostack, preserves_flags));
    }
    *pte = user_leaf(pte_pa(old), flags);
    flush_page(vaddr);
    true
}

/// Whether user code may access `vaddr` (write: and write it)
pub unsafe fn user_access_ok(root: u64, vaddr: u64, write: bool) -> bool {
    let Some(pte) = user_pte(root, vaddr) else { return false };
    let e = *pte;
    e & V != 0 && e & U != 0 && (!write || e & W != 0)
}

/// Exchange two address spaces' user halves (exec in place) and flush
pub unsafe fn swap_user_halves(a: u64, b: u64) {
    let (ta, tb) = (table(a), table(b));
    for i in 0..KERNEL_HALF.start {
        core::ptr::swap(ta.add(i), tb.add(i));
    }
    flush_all();
}

/// Free an address space's tables (not the pages they map); the kernel
/// half is shared and stays
pub unsafe fn free_user_tables(root: u64, free: fn(u64)) {
    let r = table(root);
    for i in 0..KERNEL_HALF.start {
        let e = *r.add(i);
        if e & V == 0 || is_leaf(e) {
            continue;
        }
        let l1 = pte_pa(e);
        for j in 0..ENTRIES {
            let e1 = *table(l1).add(j);
            if e1 & V != 0 && !is_leaf(e1) {
                free(pte_pa(e1));
            }
        }
        free(l1);
    }
    free(root);
}

/// The physical address of a user address (a debugging aid)
pub unsafe fn translate(root: u64, vaddr: u64) -> Option<u64> {
    let pte = user_pte(root, vaddr)?;
    if *pte & V == 0 {
        return None;
    }
    Some(pte_pa(*pte) | (vaddr & (PAGE - 1)))
}

/// The physical address `va` maps to under `root` (any page size)
pub unsafe fn translate_any(root: u64, va: u64) -> Option<u64> {
    let mut t = table(root);
    for level in 0..3u64 {
        let shift = 30 - 9 * level;
        let e = *t.add(((va >> shift) & 511) as usize);
        if e & V == 0 {
            return None;
        }
        if is_leaf(e) {
            let span = 1u64 << shift;
            return Some((pte_pa(e) & !(span - 1)) | (va & (span - 1)));
        }
        t = table(pte_pa(e));
    }
    None
}

/// The physical address `va` maps to in the kernel's root, if any
pub unsafe fn translate_kernel(va: u64) -> Option<u64> {
    translate_any(kernel_root(), va)
}

/// Whether a root's kernel half is the kernel's (a check)
pub unsafe fn shares_kernel_half(root: u64) -> bool {
    let (k, r) = (table(kernel_root()), table(root));
    KERNEL_HALF.into_iter().all(|i| *k.add(i) == *r.add(i))
}

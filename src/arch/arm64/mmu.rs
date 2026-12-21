// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The kernel's address space on aarch64 (step A2): 4 KiB granule, 48-bit
//! virtual addresses, four levels. The kernel's half (TTBR1_EL1) has the
//! same layout as on x86-64 (`src/arch/amd64/mm/kernel_map.rs`):
//!
//! - the direct map of RAM at `HHDM_BASE` (0xffff_8000_0000_0000): each
//!   range the firmware calls memory, Normal write-back, never executable;
//!   device memory is not in it (on aarch64 a cacheable mapping of device
//!   registers is wrong: the CPU may read it speculatively);
//! - device registers, mapped on request at `MMIO_BASE` (Device-nGnRE);
//! - the kernel image at `KERNEL_VBASE` (moved there with its own PE base
//!   relocations, as on x86-64).
//!
//! TTBR0_EL1 is the user half; until the kernel runs high it holds the
//! firmware's identity map.

use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const HHDM_BASE: u64 = 0xffff_8000_0000_0000;
pub const MMIO_BASE: u64 = 0xffff_8080_0000_0000;
const MMIO_SIZE: u64 = 1 << 39;
pub const KERNEL_VBASE: u64 = 0xffff_ffff_8000_0000;

const PAGE: u64 = 4096;
const ENTRIES: usize = 512;
const ADDR_MASK: u64 = 0x0000_ffff_ffff_f000;

// Descriptor bits (ARM ARM D8.3)
const VALID: u64 = 1 << 0;
const TABLE: u64 = 1 << 1; // a table (levels 0-2) or a page (level 3)
const AF: u64 = 1 << 10;
const SH_INNER: u64 = 3 << 8;
pub const AP_EL0: u64 = 1 << 6; // EL0 may access
pub const AP_RO: u64 = 1 << 7; // read-only
const NG: u64 = 1 << 11; // not global (per ASID)
pub const PXN: u64 = 1 << 53;
pub const UXN: u64 = 1 << 54;

/// What a mapping is: Normal memory or device registers
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// RAM, not executable
    Data,
    /// RAM the kernel runs from
    KernelCode,
    /// Device registers
    Device,
}

/// The MAIR indices the firmware already uses for Normal write-back and
/// Device memory: kept, so changing nothing under its identity map (which
/// the kernel runs from until it moves high)
static NORMAL_IDX: AtomicU64 = AtomicU64::new(0);
static DEVICE_IDX: AtomicU64 = AtomicU64::new(0);
static HHDM_READY: AtomicBool = AtomicBool::new(false);
static KERNEL_ROOT: AtomicU64 = AtomicU64::new(0);
static KERNEL_DELTA: AtomicU64 = AtomicU64::new(0);
static KERNEL_IMAGE_BASE: AtomicU64 = AtomicU64::new(0);
static KERNEL_IMAGE_SIZE: AtomicU64 = AtomicU64::new(0);
static MMIO_NEXT: AtomicU64 = AtomicU64::new(MMIO_BASE);

pub type AllocFn = fn() -> Option<u64>;

pub fn hhdm_ready() -> bool {
    HHDM_READY.load(Ordering::Acquire)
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
    } else if vaddr >= HHDM_BASE && vaddr < MMIO_BASE {
        vaddr - HHDM_BASE
    } else {
        vaddr
    }
}

pub fn set_kernel_image(base: u64, size: u64) {
    KERNEL_IMAGE_BASE.store(base, Ordering::Relaxed);
    KERNEL_IMAGE_SIZE.store(size, Ordering::Relaxed);
}

pub fn kernel_root() -> u64 {
    KERNEL_ROOT.load(Ordering::Acquire)
}

pub fn kernel_delta() -> u64 {
    KERNEL_DELTA.load(Ordering::Acquire)
}

fn attrs(kind: Kind) -> u64 {
    match kind {
        Kind::Data => (NORMAL_IDX.load(Ordering::Relaxed) << 2) | SH_INNER | AF | PXN | UXN,
        Kind::KernelCode => (NORMAL_IDX.load(Ordering::Relaxed) << 2) | SH_INNER | AF | UXN,
        Kind::Device => (DEVICE_IDX.load(Ordering::Relaxed) << 2) | AF | PXN | UXN,
    }
}

/// Attributes of kernel code (RAM, executable at EL1 only)
pub fn code_attrs() -> u64 {
    attrs(Kind::KernelCode)
}

unsafe fn table(paddr: u64) -> *mut u64 {
    phys_to_virt(paddr) as *mut u64
}

unsafe fn zero_page(paddr: u64) {
    core::ptr::write_bytes(table(paddr) as *mut u8, 0, PAGE as usize);
}

/// The next level's table under entry `idx` of `t`, made if missing
unsafe fn next_table(t: *mut u64, idx: usize, alloc: AllocFn) -> Result<*mut u64, &'static str> {
    let e = *t.add(idx);
    if e & VALID != 0 {
        if e & TABLE == 0 {
            return Err("mmu: a block is in the way");
        }
        return Ok(table(e & ADDR_MASK));
    }
    let p = alloc().ok_or("mmu: out of pages")?;
    zero_page(p);
    *t.add(idx) = p | VALID | TABLE;
    Ok(table(p))
}

/// Map `size` bytes at `va` to `pa` under `root`, with blocks of 1 GiB or
/// 2 MiB where both addresses and the size allow, 4 KiB pages otherwise
pub unsafe fn map_range(root: u64, va: u64, pa: u64, size: u64, flags: u64, alloc: AllocFn) -> Result<(), &'static str> {
    let (mut va, mut pa, end) = (va, pa, va + size);
    const G: u64 = 1 << 30;
    const M2: u64 = 2 << 20;
    let l0 = table(root);
    while va < end {
        let i0 = ((va >> 39) & 511) as usize;
        let i1 = ((va >> 30) & 511) as usize;
        let i2 = ((va >> 21) & 511) as usize;
        let i3 = ((va >> 12) & 511) as usize;
        let l1 = next_table(l0, i0, alloc)?;
        if va % G == 0 && pa % G == 0 && end - va >= G && *l1.add(i1) & VALID == 0 {
            *l1.add(i1) = pa | flags | VALID;
            va += G;
            pa += G;
            continue;
        }
        let l2 = next_table(l1, i1, alloc)?;
        if va % M2 == 0 && pa % M2 == 0 && end - va >= M2 && *l2.add(i2) & VALID == 0 {
            *l2.add(i2) = pa | flags | VALID;
            va += M2;
            pa += M2;
            continue;
        }
        let l3 = next_table(l2, i2, alloc)?;
        *l3.add(i3) = pa | flags | VALID | TABLE;
        va += PAGE;
        pa += PAGE;
    }
    Ok(())
}

fn mair_index(mair: u64, want: &[u8]) -> Option<u64> {
    (0..8).find(|i| want.contains(&(((mair >> (i * 8)) & 0xff) as u8)))
}

/// Build the kernel's half: the direct map of `ram` (physical ranges:
/// start, length), an empty device window; TTBR1 on, its walks enabled
pub unsafe fn init(ram: &[(u64, u64)], alloc: AllocFn) -> Result<(), &'static str> {
    // MAIR: the firmware's Normal write-back and Device indices
    let mut mair: u64;
    asm!("mrs {}, mair_el1", out(reg) mair, options(nomem, nostack, preserves_flags));
    let normal = match mair_index(mair, &[0xff]) {
        Some(i) => i,
        None => {
            // no write-back index: take a free one (attribute 0 is device)
            let i = mair_index(mair, &[0x00]).filter(|&i| i != 0).ok_or("mmu: no MAIR index free")?;
            mair |= 0xff << (i * 8);
            asm!("msr mair_el1, {}", "isb", in(reg) mair, options(nostack, preserves_flags));
            i
        }
    };
    let device = mair_index(mair, &[0x00, 0x04]).ok_or("mmu: no device MAIR index")?;
    // Normal non-cacheable (framebuffers): the firmware's; without one, a
    // free index once its identity map is gone (claim_nc_index)
    if let Some(nc) = mair_index(mair, &[0x44]) {
        NC_IDX.store(nc, Ordering::Relaxed);
    }
    NORMAL_IDX.store(normal, Ordering::Relaxed);
    DEVICE_IDX.store(device, Ordering::Relaxed);

    let root = alloc().ok_or("mmu: out of pages (root)")?;
    zero_page(root);
    for &(base, len) in ram {
        let start = base & !(PAGE - 1);
        let end = (base + len + PAGE - 1) & !(PAGE - 1);
        map_range(root, HHDM_BASE + start, start, end - start, attrs(Kind::Data), alloc)?;
    }

    // TCR_EL1: the TTBR1 half as TTBR0's (4 KiB granule, 48 bits, inner
    // shareable write-back walks); TTBR0's fields as the firmware set them
    let mut tcr: u64;
    asm!("mrs {}, tcr_el1", out(reg) tcr, options(nomem, nostack, preserves_flags));
    let mmfr0: u64;
    asm!("mrs {}, id_aa64mmfr0_el1", out(reg) mmfr0, options(nomem, nostack, preserves_flags));
    let pa_range = (mmfr0 & 0xf).min(5);
    let t1 = (16u64 << 16) // T1SZ: 48 bits
        | (1 << 24) | (1 << 26) // IRGN1, ORGN1: write-back
        | (3 << 28) // SH1: inner shareable
        | (2 << 30); // TG1: 4 KiB
    let t1_mask = (0x3f << 16) | (1 << 22) | (1 << 23) | (3 << 24) | (3 << 26) | (3 << 28) | (3 << 30);
    tcr = (tcr & !t1_mask) | t1; // A1 = 0 (ASID from TTBR0), EPD1 = 0
    let ips = (tcr >> 32) & 7;
    if ips < pa_range {
        tcr = (tcr & !(7 << 32)) | (pa_range << 32);
    }
    asm!(
        "dsb ishst",
        "msr ttbr1_el1, {root}",
        "msr tcr_el1, {tcr}",
        "isb",
        "tlbi vmalle1",
        "dsb ish",
        "isb",
        root = in(reg) root,
        tcr = in(reg) tcr,
        options(nostack, preserves_flags),
    );
    KERNEL_ROOT.store(root, Ordering::Release);
    HHDM_READY.store(true, Ordering::Release);
    Ok(())
}

/// The firmware's runtime services memory (efi.rs), mapped into the
/// device window as normal memory: executable for code (the direct map is
/// not), and writable, since SetVirtualAddressMap relocates the code in
/// place. Their kernel address.
pub unsafe fn map_firmware(paddr: u64, size: u64, code: bool, alloc: AllocFn) -> Result<u64, &'static str> {
    let off = paddr & (PAGE - 1);
    let pa = paddr - off;
    let len = (size + off + PAGE - 1) & !(PAGE - 1);
    let va = MMIO_NEXT.fetch_add(len, Ordering::AcqRel);
    if va + len > MMIO_BASE + MMIO_SIZE {
        return Err("mmu: device window full");
    }
    let flags = attrs(if code { Kind::KernelCode } else { Kind::Data });
    let mut i = 0;
    while i < len {
        map_page(kernel_root(), va + i, pa + i, flags, alloc)?;
        i += PAGE;
    }
    asm!("dsb ishst", "isb", options(nostack, preserves_flags));
    Ok(va + off)
}

/// Device registers mapped into the kernel's device window; their address
pub unsafe fn map_mmio(paddr: u64, size: u64, alloc: AllocFn) -> Result<u64, &'static str> {
    map_window(paddr, size, attrs(Kind::Device), alloc)
}

/// A framebuffer mapped into the device window: Normal non-cacheable
/// (any access size and alignment, as the console's copies need; Device
/// memory faults on unaligned ones), never executable; its address
pub unsafe fn map_wc(paddr: u64, size: u64, alloc: AllocFn) -> Result<u64, &'static str> {
    let nc = NC_IDX.load(Ordering::Relaxed);
    if nc == u64::MAX {
        return Err("mmu: no non-cacheable MAIR index");
    }
    map_window(paddr, size, (nc << 2) | AF | PXN | UXN, alloc)
}

unsafe fn map_window(paddr: u64, size: u64, flags: u64, alloc: AllocFn) -> Result<u64, &'static str> {
    let off = paddr & (PAGE - 1);
    let pa = paddr - off;
    let len = (size + off + PAGE - 1) & !(PAGE - 1);
    let va = MMIO_NEXT.fetch_add(len, Ordering::AcqRel);
    if va + len > MMIO_BASE + MMIO_SIZE {
        return Err("mmu: device window full");
    }
    // pages only: device mappings are small and scattered
    let mut i = 0;
    while i < len {
        map_page(kernel_root(), va + i, pa + i, flags, alloc)?;
        i += PAGE;
    }
    asm!("dsb ishst", "isb", options(nostack, preserves_flags));
    Ok(va + off)
}

unsafe fn map_page(root: u64, va: u64, pa: u64, flags: u64, alloc: AllocFn) -> Result<(), &'static str> {
    let l1 = next_table(table(root), ((va >> 39) & 511) as usize, alloc)?;
    let l2 = next_table(l1, ((va >> 30) & 511) as usize, alloc)?;
    let l3 = next_table(l2, ((va >> 21) & 511) as usize, alloc)?;
    *l3.add(((va >> 12) & 511) as usize) = pa | flags | VALID | TABLE;
    Ok(())
}

/// Map the kernel image at `KERNEL_VBASE` and apply its PE base
/// relocations for the move (written through the direct map: the
/// firmware may have mapped the image's read-only sections read-only).
/// The code keeps running at the load address until the boot code jumps;
/// the delta to add to a load address comes back.
pub unsafe fn relocate_kernel(alloc: AllocFn) -> Result<u64, &'static str> {
    let base = KERNEL_IMAGE_BASE.load(Ordering::Relaxed);
    let size = KERNEL_IMAGE_SIZE.load(Ordering::Relaxed);
    if size == 0 || base & (PAGE - 1) != 0 {
        return Err("mmu: kernel image range unknown");
    }
    if kernel_delta() != 0 {
        return Err("mmu: already relocated");
    }
    let rd16 = |a: u64| core::ptr::read_unaligned(a as *const u16);
    let rd32 = |a: u64| core::ptr::read_unaligned(a as *const u32);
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
                    let at = HHDM_BASE + base + page_rva + (entry & 0xFFF) as u64;
                    let p = at as *mut u64;
                    core::ptr::write_unaligned(p, core::ptr::read_unaligned(p).wrapping_add(delta));
                }
                _ => return Err("mmu: unsupported relocation type"),
            }
            e += 2;
        }
        block += block_size;
    }
    // the image's data changed through another alias: make it visible to
    // instruction fetch and to the high mapping
    asm!("dsb ish", "ic iallu", "dsb ish", "isb", options(nostack, preserves_flags));
    KERNEL_DELTA.store(delta, Ordering::Release);
    Ok(delta)
}

/// The user half with nothing in it: TTBR0 of a CPU running only kernel
/// code (x86-64's "kernel PML4" for the same purpose)
static EMPTY_ROOT: AtomicU64 = AtomicU64::new(0);

/// The root to load when no process runs (an empty user half)
pub fn kernel_pml4() -> u64 {
    EMPTY_ROOT.load(Ordering::Acquire)
}

/// Replace the firmware's identity map in TTBR0 with the empty user half
/// once nothing runs or points low: a stray low access faults from now on.
/// Processes load their own tables there.
pub unsafe fn drop_identity_map() {
    let mut root = EMPTY_ROOT.load(Ordering::Acquire);
    if root == 0 {
        // made once by the boot CPU (alloc is the page allocator)
        root = match crate::mm::pmm::pmm_alloc_kernel_page() {
            Ok(p) => p,
            Err(_) => return,
        };
        zero_page(root);
        EMPTY_ROOT.store(root, Ordering::Release);
    }
    let mut tcr: u64;
    asm!("mrs {}, tcr_el1", out(reg) tcr, options(nomem, nostack, preserves_flags));
    // The user half as the kernel's: 48 bits (the firmware's T0SZ may be
    // smaller: a user stack near 0x7fff_ffff_f000 faulted at level 0), 4
    // KiB granule, inner shareable write-back walks; EPD0 off
    let t0_mask = 0x3f | (1 << 7) | (3 << 8) | (3 << 10) | (3 << 12) | (3 << 14);
    tcr = (tcr & !t0_mask) | 16 | (1 << 8) | (1 << 10) | (3 << 12);
    asm!(
        "msr ttbr0_el1, {root}",
        "msr tcr_el1, {tcr}",
        "isb",
        "tlbi vmalle1",
        "dsb ish",
        "isb",
        root = in(reg) root,
        tcr = in(reg) tcr,
        options(nostack, preserves_flags),
    );
    claim_nc_index();
}

/// Normal non-cacheable for framebuffers (`map_wc`, user write-combining)
/// when the firmware's MAIR has none: an index whose attribute is 0 and
/// that is not the kernel's Normal or Device one. Only now, with the
/// firmware's identity map gone (it may map devices through such an
/// index); every CPU, the others with the value the boot CPU chose.
unsafe fn claim_nc_index() {
    let mut mair: u64;
    asm!("mrs {}, mair_el1", out(reg) mair, options(nomem, nostack, preserves_flags));
    let mut nc = NC_IDX.load(Ordering::Acquire);
    if nc == u64::MAX {
        let (normal, device) = (NORMAL_IDX.load(Ordering::Relaxed), DEVICE_IDX.load(Ordering::Relaxed));
        let Some(i) = (1..8).find(|&i| i != normal && i != device && (mair >> (i * 8)) & 0xff == 0) else {
            return;
        };
        NC_IDX.store(i, Ordering::Release);
        nc = i;
    }
    if (mair >> (nc * 8)) & 0xff != 0x44 {
        mair = (mair & !(0xff << (nc * 8))) | (0x44 << (nc * 8));
        asm!("msr mair_el1, {}", "isb", in(reg) mair, options(nostack, preserves_flags));
    }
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

/// No-execute is always there on aarch64
pub fn nx_flag() -> u64 {
    PTE_NO_EXECUTE
}

pub fn kernel_image() -> (u64, u64) {
    (KERNEL_IMAGE_BASE.load(Ordering::Relaxed), KERNEL_IMAGE_SIZE.load(Ordering::Relaxed))
}

pub fn direct_map_end() -> u64 {
    MMIO_BASE - HHDM_BASE
}

/// Normal non-cacheable (MAIR 0x44), for the portable "write-through only"
/// cache bit; the firmware's index if it has one
static NC_IDX: AtomicU64 = AtomicU64::new(u64::MAX);

/// A user page's descriptor from the portable flags
fn user_leaf(pa: u64, flags: u64) -> u64 {
    let mut d = pa | VALID | TABLE | AF | PXN;
    let attr = match flags & (PTE_PCD | PTE_PWT) {
        x if x & PTE_PCD != 0 => DEVICE_IDX.load(Ordering::Relaxed),
        x if x & PTE_PWT != 0 => {
            let nc = NC_IDX.load(Ordering::Relaxed);
            if nc != u64::MAX { nc } else { DEVICE_IDX.load(Ordering::Relaxed) }
        }
        _ => NORMAL_IDX.load(Ordering::Relaxed),
    };
    d |= attr << 2;
    if attr == NORMAL_IDX.load(Ordering::Relaxed) {
        d |= SH_INNER;
    }
    if flags & PTE_USER != 0 {
        d |= AP_EL0 | NG;
    } else {
        d |= UXN;
    }
    if flags & PTE_WRITABLE == 0 {
        d |= AP_RO;
    }
    if flags & PTE_NO_EXECUTE != 0 {
        d |= UXN;
    }
    d
}

/// A new user address space: an empty root (the kernel's half is TTBR1)
pub unsafe fn new_user_pml4(alloc: AllocFn) -> Result<u64, &'static str> {
    let root = alloc().ok_or("mmu: out of pages (user root)")?;
    zero_page(root);
    Ok(root)
}

/// The end of user space (TTBR0's 48 bits)
pub const USER_TOP: u64 = 0x0000_8000_0000_0000;

/// Map one 4 KiB user page (flags as on x86-64)
pub unsafe fn map_4k(root: u64, vaddr: u64, paddr: u64, flags: u64, alloc: AllocFn) -> Result<(), &'static str> {
    if vaddr >= USER_TOP {
        return Err("mmu: map_4k only maps the user half");
    }
    if vaddr & (PAGE - 1) != 0 || paddr & (PAGE - 1) != 0 {
        return Err("mmu: unaligned address");
    }
    let l1 = next_table(table(root), ((vaddr >> 39) & 511) as usize, alloc)?;
    let l2 = next_table(l1, ((vaddr >> 30) & 511) as usize, alloc)?;
    let l3 = next_table(l2, ((vaddr >> 21) & 511) as usize, alloc)?;
    let e = l3.add(((vaddr >> 12) & 511) as usize);
    if *e & VALID != 0 && *e & ADDR_MASK != paddr {
        return Err("mmu: address already mapped");
    }
    if is_user_code(flags) {
        sync_icache(paddr);
    }
    *e = user_leaf(paddr, flags);
    asm!("dsb ishst", options(nostack, preserves_flags));
    Ok(())
}

fn is_user_code(flags: u64) -> bool {
    flags & PTE_USER != 0 && flags & PTE_NO_EXECUTE == 0
}

/// A page about to be executable: the code the kernel wrote into it
/// (through the direct map) cleaned to the point of unification and the
/// instruction caches emptied (x86-64 keeps them coherent itself)
unsafe fn sync_icache(paddr: u64) {
    let va = phys_to_virt(paddr);
    let mut a = va;
    while a < va + PAGE {
        asm!("dc cvau, {}", in(reg) a, options(nostack, preserves_flags));
        a += 64;
    }
    asm!("dsb ish", "ic ialluis", "dsb ish", "isb", options(nostack, preserves_flags));
}

unsafe fn user_pte(root: u64, vaddr: u64) -> Option<*mut u64> {
    if vaddr >= USER_TOP {
        return None;
    }
    let mut t = table(root);
    for shift in [39u64, 30, 21] {
        let e = *t.add(((vaddr >> shift) & 511) as usize);
        if e & VALID == 0 || e & TABLE == 0 {
            return None;
        }
        t = table(e & ADDR_MASK);
    }
    Some(t.add(((vaddr >> 12) & 511) as usize))
}

unsafe fn flush_page(vaddr: u64) {
    // every CPU's TLB (inner shareable broadcast), no ASIDs yet
    asm!(
        "dsb ishst",
        "tlbi vaae1is, {}",
        "dsb ish",
        "isb",
        in(reg) (vaddr >> 12) & 0xfff_ffff_ffff,
        options(nostack, preserves_flags),
    );
}

pub unsafe fn unmap_4k(root: u64, vaddr: u64) -> Option<u64> {
    let pte = user_pte(root, vaddr)?;
    let old = *pte;
    if old & VALID == 0 {
        return None;
    }
    *pte = 0;
    flush_page(vaddr);
    Some(old & ADDR_MASK)
}

pub unsafe fn protect_4k(root: u64, vaddr: u64, flags: u64) -> bool {
    let Some(pte) = user_pte(root, vaddr) else { return false };
    let old = *pte;
    if old & VALID == 0 {
        return false;
    }
    if is_user_code(flags) {
        sync_icache(old & ADDR_MASK);
    }
    *pte = user_leaf(old & ADDR_MASK, flags);
    flush_page(vaddr);
    true
}

/// Whether user code may access `vaddr` (write: and write it)
pub unsafe fn user_access_ok(root: u64, vaddr: u64, write: bool) -> bool {
    let Some(pte) = user_pte(root, vaddr) else { return false };
    let e = *pte;
    e & VALID != 0 && e & AP_EL0 != 0 && (!write || e & AP_RO == 0)
}

/// Exchange two address spaces' contents (exec in place) and flush
pub unsafe fn swap_user_halves(a: u64, b: u64) {
    let (ta, tb) = (table(a), table(b));
    for i in 0..ENTRIES {
        let x = *ta.add(i);
        *ta.add(i) = *tb.add(i);
        *tb.add(i) = x;
    }
    asm!("dsb ishst", "tlbi vmalle1is", "dsb ish", "isb", options(nostack, preserves_flags));
}

/// Free an address space's tables (not the pages they map)
pub unsafe fn free_user_tables(root: u64, free: fn(u64)) {
    unsafe fn free_tree(t: u64, level: u32, free: fn(u64)) {
        if level > 1 {
            for i in 0..ENTRIES {
                let e = *table(t).add(i);
                if e & VALID != 0 && e & TABLE != 0 {
                    free_tree(e & ADDR_MASK, level - 1, free);
                }
            }
        }
        free(t);
    }
    for i in 0..ENTRIES {
        let e = *table(root).add(i);
        if e & VALID != 0 && e & TABLE != 0 {
            free_tree(e & ADDR_MASK, 3, free);
        }
    }
    free(root);
}

/// The physical address of a user address (a debugging aid)
pub unsafe fn translate(root: u64, vaddr: u64) -> Option<u64> {
    let pte = user_pte(root, vaddr)?;
    if *pte & VALID == 0 {
        return None;
    }
    Some((*pte & ADDR_MASK) | (vaddr & (PAGE - 1)))
}

/// The physical address `va` maps to in the kernel's half, if any
pub unsafe fn translate_kernel(va: u64) -> Option<u64> {
    let mut t = table(kernel_root());
    for level in 0..4u32 {
        let shift = 39 - 9 * level as u64;
        let e = *t.add(((va >> shift) & 511) as usize);
        if e & VALID == 0 {
            return None;
        }
        if level == 3 || e & TABLE == 0 {
            let span = 1u64 << shift;
            return Some((e & ADDR_MASK & !(span - 1)) | (va & (span - 1)));
        }
        t = table(e & ADDR_MASK);
    }
    None
}


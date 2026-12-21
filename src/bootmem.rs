// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The firmware's boot services memory (docs/BOOT.md "Boot services
//! memory", 2026-12-21). After ExitBootServices the firmware no longer
//! owns `EfiBootServicesCode` and `EfiBootServicesData`, but at that point
//! the kernel still runs on the firmware's stack and (aarch64, riscv64,
//! and x86-64 until its own tables are loaded) through the firmware's page
//! tables, both of them in that memory. So [`note`] has the page allocator
//! give those pages records but keep them Reserved; [`reclaim`], late in
//! the boot (the kernel on its own stack and page tables, the runtime
//! services moved, just before init starts), releases them, less any page
//! that holds something the kernel still reads: an ACPI table (the RSDP,
//! the XSDT or RSDT, every table they list, the FADT's FACS and DSDT), the
//! UEFI system table, the boot framebuffer. Firmware that follows the
//! specification keeps none of those there; the check is for the firmware
//! that does. A descriptor with the runtime attribute is never held.
//!
//! `bootmem=keep` on the kernel command line keeps it all held (nothing
//! released), for firmware that misbehaves anyway.

use crate::mm::pmm;
use uefi::mem::memory_map::{MemoryAttribute, MemoryDescriptor, MemoryType};

/// Note one descriptor of the memory map (after ExitBootServices, before
/// the page allocator is built)
pub fn note(d: &MemoryDescriptor) {
    if (d.ty == MemoryType::BOOT_SERVICES_CODE || d.ty == MemoryType::BOOT_SERVICES_DATA) && !d.att.contains(MemoryAttribute::RUNTIME) {
        pmm::note_held_memory(d.phys_start, d.page_count);
    }
}

const MAX_KEEP: usize = 96;

struct Keep {
    ranges: [(u64, u64, &'static str); MAX_KEEP],
    n: usize,
    /// A table could not be read: nothing is released
    unsure: bool,
}

impl Keep {
    fn add(&mut self, base: u64, len: u64, what: &'static str) {
        if len == 0 {
            return;
        }
        if self.n == MAX_KEEP {
            self.unsure = true;
            return;
        }
        self.ranges[self.n] = (base & !0xFFF, (base + len + 0xFFF) & !0xFFF, what);
        self.n += 1;
    }
}

/// Can the kernel read [pa, pa+len) through its direct map?
fn readable(pa: u64, len: u64) -> bool {
    if pa == 0 || len == 0 || len > 16 << 20 {
        return false;
    }
    if pmm::within_ram(pa, pa + len) {
        return true;
    }
    // x86-64's direct map covers every address below its end, not only RAM
    cfg!(target_arch = "x86_64") && pa + len <= crate::arch::mmu::direct_map_end()
}

unsafe fn rd8(pa: u64) -> u8 {
    core::ptr::read_unaligned(crate::arch::mmu::phys_to_virt(pa) as *const u8)
}
unsafe fn rd32(pa: u64) -> u32 {
    core::ptr::read_unaligned(crate::arch::mmu::phys_to_virt(pa) as *const u32)
}
unsafe fn rd64(pa: u64) -> u64 {
    core::ptr::read_unaligned(crate::arch::mmu::phys_to_virt(pa) as *const u64)
}

/// One ACPI table (its header's length), kept; its length, 0 if unreadable
unsafe fn table(k: &mut Keep, pa: u64, what: &'static str) -> u64 {
    if pa == 0 {
        return 0;
    }
    if !readable(pa, 8) {
        k.unsure = true;
        return 0;
    }
    let len = rd32(pa + 4) as u64;
    if len < 8 || !readable(pa, len) {
        k.unsure = true;
        return 0;
    }
    k.add(pa, len, what);
    len
}

/// Everything ACPI the kernel or devmgr may read later
unsafe fn acpi(k: &mut Keep) {
    let rsdp = crate::arch::smp::acpi_rsdp();
    if rsdp == 0 {
        return;
    }
    if !readable(rsdp, 36) {
        k.unsure = true;
        return;
    }
    let rev = rd8(rsdp + 15);
    let rlen = if rev >= 2 { (rd32(rsdp + 20) as u64).clamp(20, 4096) } else { 20 };
    k.add(rsdp, rlen, "ACPI RSDP");
    let (root, entry) = if rev >= 2 && rd64(rsdp + 24) != 0 { (rd64(rsdp + 24), 8) } else { (rd32(rsdp + 16) as u64, 4) };
    let len = table(k, root, "ACPI XSDT/RSDT");
    let mut off = 36;
    while off + entry <= len {
        let t = if entry == 8 { rd64(root + off) } else { rd32(root + off) as u64 };
        let tl = table(k, t, "ACPI table");
        if tl >= 44 && readable(t, 4) && core::ptr::read_unaligned(crate::arch::mmu::phys_to_virt(t) as *const [u8; 4]) == *b"FACP" {
            // The FACS and the DSDT (32- and 64-bit fields)
            table(k, rd32(t + 36) as u64, "ACPI FACS");
            table(k, rd32(t + 40) as u64, "ACPI DSDT");
            if tl >= 140 {
                table(k, rd64(t + 132), "ACPI FACS");
            }
            if tl >= 148 {
                table(k, rd64(t + 140), "ACPI DSDT");
            }
        }
        off += entry;
    }
}

fn say(s: &str) {
    for &b in s.as_bytes() {
        crate::klog::put(b);
    }
}

fn say_dec(mut v: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    for &b in &buf[i..] {
        crate::klog::put(b);
    }
}

fn say_hex(v: u64) {
    let h = b"0123456789abcdef";
    say("0x");
    let mut started = false;
    for i in (0..16).rev() {
        let d = ((v >> (i * 4)) & 0xF) as usize;
        if d != 0 || started || i == 0 {
            crate::klog::put(h[d]);
            started = true;
        }
    }
}

/// Release the held boot services memory, less what is still read (see
/// the module's comment). Call once, late in the boot: on the kernel's
/// stack and page tables, the firmware's identity map dropped, the
/// runtime services moved (SetVirtualAddressMap), before init starts.
pub fn reclaim(keep_all: bool) {
    let held = pmm::pmm_held_pages();
    if held == 0 {
        say("[MM] boot services memory: none held\n");
        return;
    }
    if keep_all {
        say("[MM] boot services memory: ");
        say_dec(held * 4096 >> 10);
        say(" KiB kept (bootmem=keep)\n");
        return;
    }
    let mut k = Keep { ranges: [(0, 0, ""); MAX_KEEP], n: 0, unsure: false };
    unsafe { acpi(&mut k) };
    let st = crate::efi::system_table_phys();
    k.add(st, 4096, "the UEFI system table");
    if let Some(f) = crate::bootfb::info() {
        k.add(f.addr, f.size, "the boot framebuffer");
    }
    if k.unsure {
        say("[MM] boot services memory: ");
        say_dec(held * 4096 >> 10);
        say(" KiB kept (an ACPI table could not be read, so what is still used is not known)\n");
        return;
    }
    let mut ranges = [(0u64, 0u64); 256];
    let n = pmm::pmm_held_ranges(&mut ranges);
    let mut freed = 0u64;
    let mut kept = 0u64;
    for &(base, end) in &ranges[..n] {
        // [base, end) less every kept range in it, piece by piece
        let mut p = base;
        while p < end {
            let hit = k.ranges[..k.n].iter().filter(|r| r.0 < end && r.1 > p).min_by_key(|r| r.0.max(p));
            match hit {
                Some(&(kb, ke, what)) if kb <= p => {
                    let stop = ke.min(end);
                    kept += (stop - p) / 4096;
                    say("[MM] boot services memory: kept ");
                    say_hex(p);
                    say("-");
                    say_hex(stop);
                    say(" (");
                    say(what);
                    say(")\n");
                    p = stop;
                }
                Some(&(kb, _, _)) => {
                    freed += pmm::pmm_release_held(p, kb);
                    p = kb;
                }
                None => {
                    freed += pmm::pmm_release_held(p, end);
                    p = end;
                }
            }
        }
    }
    say("[MM] boot services memory: ");
    say_dec(freed * 4096 >> 10);
    say(" KiB given to the page allocator (");
    say_dec(n as u64);
    say(" ranges), ");
    say_dec(kept * 4096 >> 10);
    say(" KiB kept\n");
}

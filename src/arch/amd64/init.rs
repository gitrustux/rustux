// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! x86-64's boot steps, which kmain.rs calls in this order:
//!
//! 1. [`pmm_init`]: the page allocator from the UEFI memory map (its
//!    bitmaps from a 2 MB boot buffer in the kernel image);
//! 2. [`after_relocation`]: the boot buffer's pointers again, once the
//!    kernel image runs at its upper-half address;
//! 3. [`init_kernel_stack`]: off the firmware's small stack;
//! 4. [`kernel_init_rest`]: the MMU's settings and the kernel heap (a
//!    sixteenth of RAM, 16 to 256 MB, contiguous).
//!
//! (aarch64 does the same in its own kmain.rs.)

use crate::mm::pmm;

fn say(s: &[u8]) {
    crate::klog::write(s);
}

fn say_hex(n: u64) {
    let mut buf = [0u8; 16];
    let mut i = buf.len();
    let mut v = n;
    loop {
        i -= 1;
        buf[i] = b"0123456789ABCDEF"[(v & 15) as usize];
        v >>= 4;
        if v == 0 {
            break;
        }
    }
    say(&buf[i..]);
}

/// Step 1: the page allocator from the memory map main.rs recorded
pub fn pmm_init() {
    if !unsafe { pmm::pmm_init_from_memory_map() } {
        say(b"[INIT] FATAL: no UEFI memory map recorded\n");
        crate::arch::cpu::halt_forever();
    }
    say(b"[INIT] PMM init complete, free pages: ");
    say_hex(pmm::pmm_count_free_pages());
    say(b"\n");
}

// ---- the kernel stack ----

/// 256 KB: the firmware's stack is 4-8 KB, too small for ELF loading and
/// the other deep call chains
const KERNEL_STACK_PAGES: usize = 64;

/// Step 2: a kernel stack from the page allocator; jumps to
/// `continuation` on it and never returns
///
/// # Safety
///
/// Once, early, with nothing on the old stack still needed.
pub unsafe fn init_kernel_stack(continuation: usize) -> ! {
    let paddr = match pmm::pmm_alloc_contiguous(KERNEL_STACK_PAGES, pmm::PMM_ALLOC_FLAG_KERNEL, 0) {
        Ok(p) => p,
        Err(_) => panic!("Failed to allocate the kernel stack"),
    };
    let base = pmm::paddr_to_vaddr(paddr) as usize;
    let top = base + KERNEL_STACK_PAGES * 4096;
    say(b"[STACK] Switching to kernel stack: vaddr=0x");
    say_hex(base as u64);
    say(b"\n");
    // A null return address first: a function is entered with rsp 8 past
    // a 16-byte boundary (as after a call). Jumping in with rsp on the
    // boundary misaligned every frame of the boot thread by 8, and the
    // first aligned save on it (fxsave, writing the crash log's firmware
    // variable from a panic) faulted, so panic=N never restarted
    // (install test A4, 2026-12-23)
    core::arch::asm!(
        "cli",
        "mov rsp, {0}",
        "push 0",
        "xor rbp, rbp",
        "jmp {1}",
        in(reg) top,
        in(reg) continuation,
        options(noreturn, nostack)
    );
}

// ---- the rest ----

/// Step 3: the MMU's settings and the kernel heap (kmain then loads the
/// GDT and IDT with its handlers)
pub fn kernel_init_rest() {
    super::mmu::x86_mmu_init();
    heap_init();
}

/// The kernel heap: contiguous memory from the page allocator, used
/// through the direct map; a sixteenth of RAM, between 16 and 256 MB
/// (DESKTOP.md step F6: 16 MB ran out under the desktop)
fn heap_init() {
    let size = ((pmm::pmm_count_total_pages() as usize * 4096 / 16) & !0xFFFFF).clamp(16 << 20, 256 << 20);
    let paddr = match pmm::pmm_alloc_contiguous(size / 4096, pmm::PMM_ALLOC_FLAG_KERNEL, 0) {
        Ok(p) => p,
        Err(_) => {
            say(b"[INIT] FATAL: no contiguous block for the kernel heap\n");
            crate::arch::cpu::halt_forever();
        }
    };
    say(b"[INIT] Heap at physical 0x");
    say_hex(paddr);
    say(b", MB: 0x");
    say_hex((size >> 20) as u64);
    say(b"\n");
    unsafe { crate::mm::heap_init_aligned(pmm::paddr_to_vaddr(paddr) as usize, size) };
    crate::mm::dma::dma_self_test();
}

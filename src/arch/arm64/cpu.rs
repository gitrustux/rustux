// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The CPU as the portable kernel sees it (`crate::arch::cpu`), on aarch64
//! (EL1): the same names as `src/arch/amd64/cpu.rs` (docs/PORTING.md).

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

/// Interrupts off; whether they were on (DAIF.I clear)
#[inline(always)]
pub fn irq_save() -> bool {
    let daif: u64;
    unsafe {
        asm!("mrs {}, daif", out(reg) daif, options(nomem, nostack, preserves_flags));
        asm!("msr daifset, #2", options(nomem, nostack, preserves_flags));
    }
    daif & (1 << 7) == 0
}

/// Interrupts back as `irq_save` found them
#[inline(always)]
pub fn irq_restore(enabled: bool) {
    if enabled {
        unsafe { asm!("msr daifclr, #2", options(nomem, nostack, preserves_flags)) };
    }
}

#[inline(always)]
pub fn irq_disable() {
    unsafe { asm!("msr daifset, #2", options(nomem, nostack, preserves_flags)) };
}

#[inline(always)]
pub fn irq_enable() {
    unsafe { asm!("msr daifclr, #2", options(nomem, nostack, preserves_flags)) };
}

/// Wait for an interrupt and let it be handled, then mask interrupts
/// again (`wfi` wakes on a pending interrupt even while masked, so the
/// order does not lose one; the interrupt is taken right after `wfi`).
/// Masked afterwards because the code after an idle wait goes on to an
/// exception return, whose ELR/SPSR then `eret` must not be interrupted.
#[inline(always)]
pub fn wait_for_interrupt() {
    unsafe { asm!("msr daifclr, #2", "wfi", "msr daifset, #2", options(nomem, nostack, preserves_flags)) };
}

/// Wait for an interrupt as they are
#[inline(always)]
pub fn halt() {
    unsafe { asm!("wfi", options(nomem, nostack, preserves_flags)) };
}

pub fn halt_forever() -> ! {
    irq_disable();
    loop {
        halt();
    }
}

/// The address of the last data or instruction abort (FAR_EL1)
pub fn fault_address() -> u64 {
    let v: u64;
    unsafe { asm!("mrs {}, far_el1", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

/// The user page table's root (TTBR0_EL1; the kernel's half is TTBR1)
pub fn page_table_root() -> u64 {
    let v: u64;
    unsafe { asm!("mrs {}, ttbr0_el1", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v & 0x0000_ffff_ffff_fffe
}

/// The FP/SIMD registers of a thread: v0-v31 (16 bytes each), then FPCR
/// and FPSR
#[repr(C, align(16))]
pub struct FpuArea(pub [u8; 528]);

impl FpuArea {
    pub const fn new() -> FpuArea {
        FpuArea([0; 528])
    }

    pub fn save(&mut self) {
        let p = self.0.as_mut_ptr();
        unsafe {
            asm!(
                "stp q0, q1, [{p}, #0]",
                "stp q2, q3, [{p}, #32]",
                "stp q4, q5, [{p}, #64]",
                "stp q6, q7, [{p}, #96]",
                "stp q8, q9, [{p}, #128]",
                "stp q10, q11, [{p}, #160]",
                "stp q12, q13, [{p}, #192]",
                "stp q14, q15, [{p}, #224]",
                "stp q16, q17, [{p}, #256]",
                "stp q18, q19, [{p}, #288]",
                "stp q20, q21, [{p}, #320]",
                "stp q22, q23, [{p}, #352]",
                "stp q24, q25, [{p}, #384]",
                "stp q26, q27, [{p}, #416]",
                "stp q28, q29, [{p}, #448]",
                "stp q30, q31, [{p}, #480]",
                "mrs {t}, fpcr",
                "str {t}, [{p}, #512]",
                "mrs {t}, fpsr",
                "str {t}, [{p}, #520]",
                p = in(reg) p,
                t = out(reg) _,
                options(nostack, preserves_flags),
            )
        };
    }

    pub fn restore(&self) {
        let p = self.0.as_ptr();
        unsafe {
            asm!(
                "ldp q0, q1, [{p}, #0]",
                "ldp q2, q3, [{p}, #32]",
                "ldp q4, q5, [{p}, #64]",
                "ldp q6, q7, [{p}, #96]",
                "ldp q8, q9, [{p}, #128]",
                "ldp q10, q11, [{p}, #160]",
                "ldp q12, q13, [{p}, #192]",
                "ldp q14, q15, [{p}, #224]",
                "ldp q16, q17, [{p}, #256]",
                "ldp q18, q19, [{p}, #288]",
                "ldp q20, q21, [{p}, #320]",
                "ldp q22, q23, [{p}, #352]",
                "ldp q24, q25, [{p}, #384]",
                "ldp q26, q27, [{p}, #416]",
                "ldp q28, q29, [{p}, #448]",
                "ldp q30, q31, [{p}, #480]",
                "ldr {t}, [{p}, #512]",
                "msr fpcr, {t}",
                "ldr {t}, [{p}, #520]",
                "msr fpsr, {t}",
                p = in(reg) p,
                t = out(reg) _,
                options(nostack, preserves_flags),
            )
        };
    }
}

/// The user thread pointer (TPIDR_EL0: libc's `struct __pthread`)
pub fn set_user_thread_pointer(v: u64) {
    unsafe { asm!("msr tpidr_el0, {}", in(reg) v, options(nomem, nostack, preserves_flags)) };
}

/// Where the debug console's PL011 UART is (its data register), as the
/// kernel can reach it now; 0 until the boot code finds it (ACPI's SPCR,
/// or QEMU virt's 0x0900_0000 until then)
pub static DEBUG_UART: AtomicU64 = AtomicU64::new(0);

/// One byte to the debug console (the PL011's data register; its flag
/// register, at 0x18, says whether the transmit FIFO is full)
pub fn debug_out(b: u8) {
    let base = DEBUG_UART.load(Ordering::Relaxed);
    if base == 0 {
        return;
    }
    unsafe {
        let fr = (base + 0x18) as *const u32;
        let mut spins = 0u32;
        while core::ptr::read_volatile(fr) & (1 << 5) != 0 && spins < 100_000 {
            spins += 1;
        }
        core::ptr::write_volatile(base as *mut u32, b as u32);
    }
}

/// The monotonic clock in nanoseconds (the generic timer's counter)
pub fn now_ns() -> u64 {
    super::timer::now_ns()
}

/// x86-64's I/O port bitmap size (aarch64 has no I/O ports: the map is
/// kept but never loaded)
pub const IO_MAP_BYTES: usize = 8192;

/// A process's I/O port permissions: nothing to do on aarch64
pub unsafe fn load_io_map(_owner: u64, _map: Option<&[u8; IO_MAP_BYTES]>, _force: bool) {}

/// The kernel stack for traps from EL0: SP_EL1 is already the thread's
/// (it returns to EL0 with SP_EL1 at its kernel stack's top)
pub unsafe fn set_kernel_stack(_top: u64) {}

/// No I/O ports on aarch64: reads find no device
pub unsafe fn inb(_port: u16) -> u8 {
    0xff
}
pub unsafe fn inl(_port: u16) -> u32 {
    0xffff_ffff
}
pub unsafe fn outb(_port: u16, _v: u8) {}
pub unsafe fn outl(_port: u16, _v: u32) {}

/// Wait `ms` milliseconds (busy)
pub fn delay_ms(ms: u64) {
    let end = now_ns() + ms * 1_000_000;
    while now_ns() < end {
        core::hint::spin_loop();
    }
}

/// A point in time for timeouts
#[derive(Clone, Copy)]
pub struct Deadline(u64);

impl Deadline {
    pub fn after_ms(ms: u64) -> Self {
        Deadline(now_ns() + ms * 1_000_000)
    }
    pub fn expired(&self) -> bool {
        now_ns() >= self.0
    }
}

/// Write the cache line holding `p` back to memory (the crash log: a reset
/// may drop what is only in the cache)
#[inline(always)]
pub fn clean_cache_line(p: *const u8) {
    unsafe { core::arch::asm!("dc cvac, {}", in(reg) p, options(nostack, preserves_flags)) };
}

/// Order the cache-line writes before what follows
#[inline(always)]
pub fn store_fence() {
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
}

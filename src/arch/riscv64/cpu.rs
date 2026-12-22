// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The CPU as the portable kernel sees it (`crate::arch::cpu`), on riscv64
//! (S-mode): the same names as `src/arch/amd64/cpu.rs` and
//! `src/arch/arm64/cpu.rs` (docs/PORTING.md).

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

/// sstatus.SIE: interrupts on in S-mode
const SSTATUS_SIE: u64 = 1 << 1;
/// sstatus.FS (bits 13-14): the FP registers' state; 0 is off (their
/// instructions trap)
const SSTATUS_FS: u64 = 3 << 13;
const SSTATUS_FS_INITIAL: u64 = 1 << 13;

/// Interrupts off; whether they were on
#[inline(always)]
pub fn irq_save() -> bool {
    let s: u64;
    unsafe { asm!("csrrci {}, sstatus, 2", out(reg) s, options(nomem, nostack, preserves_flags)) };
    s & SSTATUS_SIE != 0
}

/// Interrupts back as `irq_save` found them
#[inline(always)]
pub fn irq_restore(enabled: bool) {
    if enabled {
        unsafe { asm!("csrsi sstatus, 2", options(nomem, nostack, preserves_flags)) };
    }
}

#[inline(always)]
pub fn irq_disable() {
    unsafe { asm!("csrci sstatus, 2", options(nomem, nostack, preserves_flags)) };
}

#[inline(always)]
pub fn irq_enable() {
    unsafe { asm!("csrsi sstatus, 2", options(nomem, nostack, preserves_flags)) };
}

/// Wait for an interrupt and let it be handled, then mask interrupts
/// again. `wfi` wakes on a pending interrupt the `sie` CSR enables even
/// with sstatus.SIE clear, so it waits with interrupts masked (none is
/// taken between the check and the wait) and they are taken in the short
/// window after; masked again for the code after an idle wait, as on
/// aarch64.
#[inline(always)]
pub fn wait_for_interrupt() {
    unsafe { asm!("wfi", "csrsi sstatus, 2", "csrci sstatus, 2", options(nomem, nostack, preserves_flags)) };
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

/// The address of the last page fault (stval)
pub fn fault_address() -> u64 {
    let v: u64;
    unsafe { asm!("csrr {}, stval", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

/// The page table root in use (satp's PPN as an address)
pub fn page_table_root() -> u64 {
    let v: u64;
    unsafe { asm!("csrr {}, satp", out(reg) v, options(nomem, nostack, preserves_flags)) };
    (v & ((1 << 44) - 1)) << 12
}

/// The FP registers usable in S-mode (sstatus.FS): the kernel is built
/// with the D extension, so the compiler may use them anywhere
pub fn enable_fpu() {
    unsafe {
        asm!("csrc sstatus, {fs}", "csrs sstatus, {init}",
            fs = in(reg) SSTATUS_FS, init = in(reg) SSTATUS_FS_INITIAL,
            options(nomem, nostack, preserves_flags));
    }
}

/// The FP registers of a thread: f0-f31 (8 bytes each), then fcsr
#[repr(C, align(16))]
pub struct FpuArea(pub [u8; 272]);

impl FpuArea {
    pub const fn new() -> FpuArea {
        FpuArea([0; 272])
    }

    pub fn save(&mut self) {
        let p = self.0.as_mut_ptr();
        unsafe {
            asm!(
                "fsd f0, 0({p})", "fsd f1, 8({p})", "fsd f2, 16({p})", "fsd f3, 24({p})",
                "fsd f4, 32({p})", "fsd f5, 40({p})", "fsd f6, 48({p})", "fsd f7, 56({p})",
                "fsd f8, 64({p})", "fsd f9, 72({p})", "fsd f10, 80({p})", "fsd f11, 88({p})",
                "fsd f12, 96({p})", "fsd f13, 104({p})", "fsd f14, 112({p})", "fsd f15, 120({p})",
                "fsd f16, 128({p})", "fsd f17, 136({p})", "fsd f18, 144({p})", "fsd f19, 152({p})",
                "fsd f20, 160({p})", "fsd f21, 168({p})", "fsd f22, 176({p})", "fsd f23, 184({p})",
                "fsd f24, 192({p})", "fsd f25, 200({p})", "fsd f26, 208({p})", "fsd f27, 216({p})",
                "fsd f28, 224({p})", "fsd f29, 232({p})", "fsd f30, 240({p})", "fsd f31, 248({p})",
                "frcsr {t}",
                "sd {t}, 256({p})",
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
                "fld f0, 0({p})", "fld f1, 8({p})", "fld f2, 16({p})", "fld f3, 24({p})",
                "fld f4, 32({p})", "fld f5, 40({p})", "fld f6, 48({p})", "fld f7, 56({p})",
                "fld f8, 64({p})", "fld f9, 72({p})", "fld f10, 80({p})", "fld f11, 88({p})",
                "fld f12, 96({p})", "fld f13, 104({p})", "fld f14, 112({p})", "fld f15, 120({p})",
                "fld f16, 128({p})", "fld f17, 136({p})", "fld f18, 144({p})", "fld f19, 152({p})",
                "fld f20, 160({p})", "fld f21, 168({p})", "fld f22, 176({p})", "fld f23, 184({p})",
                "fld f24, 192({p})", "fld f25, 200({p})", "fld f26, 208({p})", "fld f27, 216({p})",
                "fld f28, 224({p})", "fld f29, 232({p})", "fld f30, 240({p})", "fld f31, 248({p})",
                "ld {t}, 256({p})",
                "fscsr {t}",
                p = in(reg) p,
                t = out(reg) _,
                // (every FP register changes: the compiler keeps nothing in them)
                out("f0") _, out("f1") _, out("f2") _, out("f3") _, out("f4") _, out("f5") _, out("f6") _, out("f7") _,
                out("f8") _, out("f9") _, out("f10") _, out("f11") _, out("f12") _, out("f13") _, out("f14") _, out("f15") _,
                out("f16") _, out("f17") _, out("f18") _, out("f19") _, out("f20") _, out("f21") _, out("f22") _, out("f23") _,
                out("f24") _, out("f25") _, out("f26") _, out("f27") _, out("f28") _, out("f29") _, out("f30") _, out("f31") _,
                options(nostack, preserves_flags),
            )
        };
    }
}

/// The user thread pointer (libc's `struct __pthread`): on riscv64 it is
/// a general register (tp), which the kernel's own entry and exit save and
/// load; this CPU's copy is what the next return to U-mode loads (R5)
pub fn set_user_thread_pointer(v: u64) {
    super::percpu::this().user_tp.store(v, Ordering::Relaxed);
}

/// Whether the debug console goes anywhere yet (the boot code sets it once
/// the SBI console is probed)
pub static DEBUG_ON: AtomicU64 = AtomicU64::new(0);

/// One byte to the debug console (the firmware's, through SBI)
pub fn debug_out(b: u8) {
    if DEBUG_ON.load(Ordering::Relaxed) != 0 {
        super::sbi::console_byte(b);
    }
}

/// The monotonic clock in nanoseconds (the `time` CSR)
pub fn now_ns() -> u64 {
    super::timer::now_ns()
}

/// x86-64's I/O port bitmap size (riscv64 has no I/O ports: the map is
/// kept but never loaded)
pub const IO_MAP_BYTES: usize = 8192;

/// A process's I/O port permissions: nothing to do on riscv64
pub unsafe fn load_io_map(_owner: u64, _map: Option<&[u8; IO_MAP_BYTES]>, _force: bool) {}

/// The kernel stack for traps from U-mode: this CPU's copy, which the
/// trap entry takes (R5)
pub unsafe fn set_kernel_stack(top: u64) {
    super::percpu::this().kernel_sp.store(top, Ordering::Relaxed);
}

/// No I/O ports on riscv64: reads find no device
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

/// Write the cache line holding `p` back to memory: no standard
/// instruction (Zicbom's cbo.clean where the hart has it; not used yet:
/// QEMU keeps memory either way)
#[inline(always)]
pub fn clean_cache_line(p: *const u8) {
    let _ = p;
}

/// Order the cache-line writes before what follows
#[inline(always)]
pub fn store_fence() {
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
}

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Traps on riscv64 (step R3): one entry (`stvec`, direct mode) for
//! exceptions and interrupts from S-mode and U-mode. It saves every
//! register in a [`Frame`] on the kernel stack (x1-x31, sepc, sstatus,
//! the FP registers: the kernel's own code uses them too) and calls
//! [`riscv64_trap`]; returning restores the frame (which the handler may
//! change) and `sret`s.
//!
//! The hart does not switch stacks itself. While a program runs,
//! `sscratch` holds its CPU's `percpu::Cpu` (in the kernel, 0): the entry
//! swaps it with `tp`, so from U-mode it finds the kernel stack
//! (`Cpu::kernel_sp`) and the CPU's number, and keeps the program's `sp`
//! and `tp` in the frame; from S-mode `tp` is already the CPU's number.
//! The return to U-mode puts the CPU's `Cpu` back in `sscratch` and the
//! frame's top in `kernel_sp` (each thread's frame is at the top of its
//! own kernel stack).
//!
//! From U-mode (R5): `ecall` is a system call (number in a7, arguments
//! a0-a5, result in a0: docs/SYSCALL.md), faults go to the process's
//! address space (`USER_FAULT`), an interrupt may preempt (`PREEMPT`).
//! Interrupts: the timer (`timer`), external ones (the PLIC: `plic`),
//! software ones (IPIs, R4).

use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicU64, Ordering};

/// The registers a trap saved, in the order the entry stores them (528
/// bytes, 16-aligned; `context::SYSCALL_FRAME`)
#[repr(C)]
pub struct Frame {
    /// x1-x31 (`x[0]` is ra, `x[1]` sp, `x[3]` tp, `x[9]` a0, `x[16]` a7)
    pub x: [u64; 31],
    pub sepc: u64,
    pub sstatus: u64,
    pub f: [u64; 32],
    pub fcsr: u64,
}

const _: () = assert!(core::mem::size_of::<Frame>() == 528);

impl Frame {
    /// Register `xN` (x0 is 0)
    pub fn reg(&self, n: usize) -> u64 {
        if n == 0 { 0 } else { self.x[n - 1] }
    }

    pub fn set_reg(&mut self, n: usize, v: u64) {
        if n != 0 {
            self.x[n - 1] = v;
        }
    }

    /// Whether the trap came from U-mode (sstatus.SPP clear)
    pub fn from_user(&self) -> bool {
        self.sstatus & SSTATUS_SPP == 0
    }
}

const SSTATUS_SPP: u64 = 1 << 8;
/// scause's interrupt bit
const INTERRUPT: u64 = 1 << 63;

/// Interrupt causes
pub const IRQ_SOFTWARE: u64 = 1;
pub const IRQ_TIMER: u64 = 5;
pub const IRQ_EXTERNAL: u64 = 9;
/// Exception causes
pub const EXC_BREAKPOINT: u64 = 3;
pub const EXC_ECALL_U: u64 = 8;
pub const EXC_INST_PAGE_FAULT: u64 = 12;
pub const EXC_LOAD_PAGE_FAULT: u64 = 13;
pub const EXC_STORE_PAGE_FAULT: u64 = 15;

/// The system call handler (the boot code sets it: the portable dispatch)
pub static SVC_HANDLER: AtomicU64 = AtomicU64::new(0);
/// A program's exception the kernel did not handle (a fault the address
/// space may satisfy, or another one): gets the frame, scause and stval
pub static USER_FAULT: AtomicU64 = AtomicU64::new(0);
/// After an interrupt from U-mode: the scheduler's preemption
pub static PREEMPT: AtomicU64 = AtomicU64::new(0);
/// Software interrupts (IPIs; R4)
pub static SOFTWARE_HANDLER: AtomicU64 = AtomicU64::new(0);
/// Breakpoints the boot self-test asked for
pub static BREAKPOINTS: AtomicU64 = AtomicU64::new(0);

global_asm!(
    r#"
.section .text.rx_trap, "ax"
.option push
.option arch, +m, +d
.balign 4
.global rx_trap_entry
rx_trap_entry:
    csrrw tp, sscratch, tp
    bnez tp, 1f
    // from S-mode: sscratch was 0; tp back (the CPU's number)
    csrrw tp, sscratch, zero
    addi sp, sp, -528
    sd t0, 32(sp)
    addi t0, sp, 528
    sd t0, 8(sp)
    sd tp, 24(sp)
    j 2f
1:
    // from U-mode: tp is this CPU's Cpu, sscratch the program's tp
    sd sp, {scratch}(tp)
    ld sp, {ksp}(tp)
    addi sp, sp, -528
    sd t0, 32(sp)
    ld t0, {scratch}(tp)
    sd t0, 8(sp)
    csrrw t0, sscratch, zero
    sd t0, 24(sp)
    ld tp, {index}(tp)
2:
    sd ra, 0(sp)
    sd gp, 16(sp)
    sd t1, 40(sp)
    sd t2, 48(sp)
    sd s0, 56(sp)
    sd s1, 64(sp)
    sd a0, 72(sp)
    sd a1, 80(sp)
    sd a2, 88(sp)
    sd a3, 96(sp)
    sd a4, 104(sp)
    sd a5, 112(sp)
    sd a6, 120(sp)
    sd a7, 128(sp)
    sd s2, 136(sp)
    sd s3, 144(sp)
    sd s4, 152(sp)
    sd s5, 160(sp)
    sd s6, 168(sp)
    sd s7, 176(sp)
    sd s8, 184(sp)
    sd s9, 192(sp)
    sd s10, 200(sp)
    sd s11, 208(sp)
    sd t3, 216(sp)
    sd t4, 224(sp)
    sd t5, 232(sp)
    sd t6, 240(sp)
    csrr t0, sepc
    sd t0, 248(sp)
    csrr t0, sstatus
    sd t0, 256(sp)
    fsd f0, 264(sp)
    fsd f1, 272(sp)
    fsd f2, 280(sp)
    fsd f3, 288(sp)
    fsd f4, 296(sp)
    fsd f5, 304(sp)
    fsd f6, 312(sp)
    fsd f7, 320(sp)
    fsd f8, 328(sp)
    fsd f9, 336(sp)
    fsd f10, 344(sp)
    fsd f11, 352(sp)
    fsd f12, 360(sp)
    fsd f13, 368(sp)
    fsd f14, 376(sp)
    fsd f15, 384(sp)
    fsd f16, 392(sp)
    fsd f17, 400(sp)
    fsd f18, 408(sp)
    fsd f19, 416(sp)
    fsd f20, 424(sp)
    fsd f21, 432(sp)
    fsd f22, 440(sp)
    fsd f23, 448(sp)
    fsd f24, 456(sp)
    fsd f25, 464(sp)
    fsd f26, 472(sp)
    fsd f27, 480(sp)
    fsd f28, 488(sp)
    fsd f29, 496(sp)
    fsd f30, 504(sp)
    fsd f31, 512(sp)
    frcsr t0
    sd t0, 520(sp)
    mv a0, sp
    call {handler}
.global rx_trap_return
rx_trap_return:
    // interrupts off: one taken between the sepc/sstatus writes and sret
    // would overwrite them
    csrci sstatus, 2
    ld t0, 520(sp)
    fscsr t0
    fld f0, 264(sp)
    fld f1, 272(sp)
    fld f2, 280(sp)
    fld f3, 288(sp)
    fld f4, 296(sp)
    fld f5, 304(sp)
    fld f6, 312(sp)
    fld f7, 320(sp)
    fld f8, 328(sp)
    fld f9, 336(sp)
    fld f10, 344(sp)
    fld f11, 352(sp)
    fld f12, 360(sp)
    fld f13, 368(sp)
    fld f14, 376(sp)
    fld f15, 384(sp)
    fld f16, 392(sp)
    fld f17, 400(sp)
    fld f18, 408(sp)
    fld f19, 416(sp)
    fld f20, 424(sp)
    fld f21, 432(sp)
    fld f22, 440(sp)
    fld f23, 448(sp)
    fld f24, 456(sp)
    fld f25, 464(sp)
    fld f26, 472(sp)
    fld f27, 480(sp)
    fld f28, 488(sp)
    fld f29, 496(sp)
    fld f30, 504(sp)
    fld f31, 512(sp)
    ld t0, 248(sp)
    csrw sepc, t0
    ld t0, 256(sp)
    csrw sstatus, t0
    andi t0, t0, 0x100
    bnez t0, 3f
    // to U-mode: sscratch is this CPU's Cpu, whose kernel stack is this
    // frame's top (the thread's)
    lla t1, {cpus}
    li t2, {size}
    mul t2, t2, tp
    add t1, t1, t2
    addi t2, sp, 528
    sd t2, {ksp}(t1)
    csrw sscratch, t1
3:
    ld ra, 0(sp)
    ld gp, 16(sp)
    ld tp, 24(sp)
    ld t0, 32(sp)
    ld t1, 40(sp)
    ld t2, 48(sp)
    ld s0, 56(sp)
    ld s1, 64(sp)
    ld a0, 72(sp)
    ld a1, 80(sp)
    ld a2, 88(sp)
    ld a3, 96(sp)
    ld a4, 104(sp)
    ld a5, 112(sp)
    ld a6, 120(sp)
    ld a7, 128(sp)
    ld s2, 136(sp)
    ld s3, 144(sp)
    ld s4, 152(sp)
    ld s5, 160(sp)
    ld s6, 168(sp)
    ld s7, 176(sp)
    ld s8, 184(sp)
    ld s9, 192(sp)
    ld s10, 200(sp)
    ld s11, 208(sp)
    ld t3, 216(sp)
    ld t4, 224(sp)
    ld t5, 232(sp)
    ld t6, 240(sp)
    ld sp, 8(sp)
    sret
.option pop
"#,
    scratch = const core::mem::offset_of!(super::percpu::Cpu, scratch_sp),
    ksp = const core::mem::offset_of!(super::percpu::Cpu, kernel_sp),
    index = const core::mem::offset_of!(super::percpu::Cpu, index),
    size = const core::mem::size_of::<super::percpu::Cpu>(),
    cpus = sym super::percpu::CPUS,
    handler = sym riscv64_trap,
);

/// stvec to the entry (wherever the image runs now; direct mode)
pub unsafe fn install() {
    asm!(
        "lla {t}, rx_trap_entry",
        "csrw stvec, {t}",
        "csrw sscratch, zero",
        t = out(reg) _,
        options(nostack, preserves_flags),
    );
}

fn call(slot: &AtomicU64, frame: &mut Frame) -> bool {
    let h = slot.load(Ordering::Acquire);
    if h == 0 {
        return false;
    }
    let f: fn(&mut Frame) = unsafe { core::mem::transmute(h as usize) };
    f(frame);
    true
}

pub fn cause_name(cause: u64) -> &'static str {
    if cause & INTERRUPT != 0 {
        return match cause & !INTERRUPT {
            IRQ_SOFTWARE => "software interrupt",
            IRQ_TIMER => "timer interrupt",
            IRQ_EXTERNAL => "external interrupt",
            _ => "interrupt",
        };
    }
    match cause {
        0 => "instruction address misaligned",
        1 => "instruction access fault",
        2 => "illegal instruction",
        3 => "breakpoint",
        4 => "load address misaligned",
        5 => "load access fault",
        6 => "store address misaligned",
        7 => "store access fault",
        8 => "ecall from U-mode",
        9 => "ecall from S-mode",
        12 => "instruction page fault",
        13 => "load page fault",
        15 => "store page fault",
        18 => "software check",
        19 => "hardware error",
        _ => "other",
    }
}

fn hex(v: u64) {
    let mut buf = [0u8; 18];
    buf[0] = b'0';
    buf[1] = b'x';
    for i in 0..16 {
        let n = ((v >> ((15 - i) * 4)) & 0xf) as u8;
        buf[2 + i] = if n < 10 { b'0' + n } else { b'a' + n - 10 };
    }
    crate::klog::write(&buf);
}

/// Called by the entry with the saved frame. Back to U-mode, the frame's
/// tp is the running thread's thread pointer (the scheduler keeps it in
/// `Cpu::user_tp`; another thread may run by now)
#[no_mangle]
extern "C" fn riscv64_trap(frame: &mut Frame) {
    handle(frame);
    if frame.from_user() {
        frame.x[3] = super::percpu::this().user_tp.load(Ordering::Relaxed);
    }
}

fn handle(frame: &mut Frame) {
    let (cause, tval): (u64, u64);
    unsafe {
        asm!("csrr {}, scause", out(reg) cause, options(nomem, nostack, preserves_flags));
        asm!("csrr {}, stval", out(reg) tval, options(nomem, nostack, preserves_flags));
    }
    if cause & INTERRUPT != 0 {
        match cause & !INTERRUPT {
            IRQ_TIMER => super::timer::on_interrupt(),
            IRQ_EXTERNAL => super::plic::on_interrupt(),
            IRQ_SOFTWARE => {
                unsafe { asm!("csrc sip, {}", in(reg) 1u64 << IRQ_SOFTWARE, options(nomem, nostack, preserves_flags)) };
                call(&SOFTWARE_HANDLER, frame);
            }
            _ => {}
        }
        // from U-mode the scheduler may switch threads (never in the
        // kernel: it may hold spin locks)
        if frame.from_user() {
            call(&PREEMPT, frame);
        }
        return;
    }
    if frame.from_user() {
        if cause == EXC_ECALL_U && call(&SVC_HANDLER, frame) {
            return;
        }
        let h = USER_FAULT.load(Ordering::Acquire);
        if h != 0 {
            let f: fn(&mut Frame, u64, u64) = unsafe { core::mem::transmute(h as usize) };
            f(frame, cause, tval);
            return;
        }
    }
    // A fault in the kernel's copy to or from user memory (the buffer
    // unmapped by another thread after the check): the call fails
    if !frame.from_user() && matches!(cause, 5 | 7 | EXC_LOAD_PAGE_FAULT | EXC_STORE_PAGE_FAULT) {
        if let Some(to) = crate::arch::usercopy::fixup(frame.sepc) {
            frame.sepc = to;
            return;
        }
    }
    // the boot self-test's `ebreak` (4 bytes): stepped over
    if cause == EXC_BREAKPOINT && !frame.from_user() && unsafe { core::ptr::read_unaligned(frame.sepc as *const u32) } == 0x0010_0073 {
        BREAKPOINTS.fetch_add(1, Ordering::AcqRel);
        frame.sepc += 4;
        return;
    }
    let w = crate::klog::write;
    w(b"\nKERNEL EXCEPTION: ");
    w(cause_name(cause).as_bytes());
    w(if frame.from_user() { b" (U-mode)" } else { b" (S-mode)" });
    w(b"\n  scause ");
    hex(cause);
    w(b"  sepc ");
    hex(frame.sepc);
    w(b"  stval ");
    hex(tval);
    w(b"\n  sstatus ");
    hex(frame.sstatus);
    w(b"  ra ");
    hex(frame.x[0]);
    w(b"  sp ");
    hex(frame.x[1]);
    w(b"\n");
    crate::arch::cpu::halt_forever();
}

/// A breakpoint the handler steps over: the self-test of the entry and
/// return (every register comes back)
pub fn self_test_breakpoint() -> bool {
    let before = BREAKPOINTS.load(Ordering::Acquire);
    let (a, b): (u64, u64);
    unsafe {
        asm!(
            "li {a}, 0x5254",
            "li {b}, 0x5558",
            ".4byte 0x00100073",
            a = out(reg) a,
            b = out(reg) b,
            options(nostack),
        );
    }
    BREAKPOINTS.load(Ordering::Acquire) == before + 1 && a == 0x5254 && b == 0x5558
}

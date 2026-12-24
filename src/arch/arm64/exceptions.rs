// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Exceptions on aarch64: the vector table (VBAR_EL1), whose 16 entries
//! save every register in a [`Frame`] on the EL1 stack (the general
//! registers, SP_EL0, ELR, SPSR and the FP/SIMD registers: the kernel's
//! own code uses those too) and call [`arm64_exception`]; returning
//! restores the frame (which the handler may change) and `eret`s.
//!
//! From EL0 (A5): `svc #0` is a system call (number in x8, arguments
//! x0-x5, result in x0: docs/SYSCALL.md); a translation or permission
//! fault goes to the process's address space (demand paging, copy on
//! write) and kills the process if it cannot be satisfied; the timer
//! preempts. Interrupts go to the GIC's handler (A3).

use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicU64, Ordering};

/// The registers an exception saved, in the order the entry stubs store
/// them (800 bytes, 16-aligned; `context::SYSCALL_FRAME`)
#[repr(C)]
pub struct Frame {
    pub x: [u64; 31],
    pub sp_el0: u64,
    pub elr: u64,
    pub spsr: u64,
    pub v: [u128; 32],
    pub fpcr: u64,
    pub fpsr: u64,
}

/// What the 16 vector entries are: (which stack/level) x (kind)
pub const KINDS: [&str; 16] = [
    "sync (EL1, SP0)", "irq (EL1, SP0)", "fiq (EL1, SP0)", "serror (EL1, SP0)",
    "sync (EL1)", "irq (EL1)", "fiq (EL1)", "serror (EL1)",
    "sync (EL0)", "irq (EL0)", "fiq (EL0)", "serror (EL0)",
    "sync (EL0, AArch32)", "irq (EL0, AArch32)", "fiq (EL0, AArch32)", "serror (EL0, AArch32)",
];

/// Handler for interrupts (set by the GIC code): gets the frame
pub static IRQ_HANDLER: AtomicU64 = AtomicU64::new(0);
/// The system call handler (set by the boot code: the portable dispatch)
pub static SVC_HANDLER: AtomicU64 = AtomicU64::new(0);
/// A user fault the address space could not satisfy (set by the boot
/// code: report and kill the process); gets the frame, ESR and FAR
pub static USER_FAULT: AtomicU64 = AtomicU64::new(0);
/// After an interrupt from EL0: the scheduler's preemption (set by the
/// boot code)
pub static PREEMPT: AtomicU64 = AtomicU64::new(0);

global_asm!(
    r#"
.macro RX_VECTOR n
    .balign 0x80
    sub sp, sp, #800
    stp x0, x1, [sp, #0]
    stp x2, x3, [sp, #16]
    mov x0, #\n
    b rx_exception_common
.endm

.section .text.rx_vectors, "ax"
.balign 2048
.global rx_vectors
rx_vectors:
    RX_VECTOR 0
    RX_VECTOR 1
    RX_VECTOR 2
    RX_VECTOR 3
    RX_VECTOR 4
    RX_VECTOR 5
    RX_VECTOR 6
    RX_VECTOR 7
    RX_VECTOR 8
    RX_VECTOR 9
    RX_VECTOR 10
    RX_VECTOR 11
    RX_VECTOR 12
    RX_VECTOR 13
    RX_VECTOR 14
    RX_VECTOR 15

rx_exception_common:
    stp x4, x5, [sp, #32]
    stp x6, x7, [sp, #48]
    stp x8, x9, [sp, #64]
    stp x10, x11, [sp, #80]
    stp x12, x13, [sp, #96]
    stp x14, x15, [sp, #112]
    stp x16, x17, [sp, #128]
    stp x18, x19, [sp, #144]
    stp x20, x21, [sp, #160]
    stp x22, x23, [sp, #176]
    stp x24, x25, [sp, #192]
    stp x26, x27, [sp, #208]
    stp x28, x29, [sp, #224]
    mrs x1, sp_el0
    stp x30, x1, [sp, #240]
    mrs x1, elr_el1
    mrs x2, spsr_el1
    stp x1, x2, [sp, #256]
    stp q0, q1, [sp, #272]
    stp q2, q3, [sp, #304]
    stp q4, q5, [sp, #336]
    stp q6, q7, [sp, #368]
    stp q8, q9, [sp, #400]
    stp q10, q11, [sp, #432]
    stp q12, q13, [sp, #464]
    stp q14, q15, [sp, #496]
    stp q16, q17, [sp, #528]
    stp q18, q19, [sp, #560]
    stp q20, q21, [sp, #592]
    stp q22, q23, [sp, #624]
    stp q24, q25, [sp, #656]
    stp q26, q27, [sp, #688]
    stp q28, q29, [sp, #720]
    stp q30, q31, [sp, #752]
    mrs x1, fpcr
    mrs x2, fpsr
    add x3, sp, #784
    stp x1, x2, [x3]
    mov x1, x0
    mov x0, sp
    bl arm64_exception
.global rx_exception_return
rx_exception_return:
    // interrupts masked: one taken between the ELR/SPSR writes and eret
    // would overwrite them (an idle wait may have left them unmasked)
    msr daifset, #2
    add x3, sp, #784
    ldp x1, x2, [x3]
    msr fpcr, x1
    msr fpsr, x2
    ldp q0, q1, [sp, #272]
    ldp q2, q3, [sp, #304]
    ldp q4, q5, [sp, #336]
    ldp q6, q7, [sp, #368]
    ldp q8, q9, [sp, #400]
    ldp q10, q11, [sp, #432]
    ldp q12, q13, [sp, #464]
    ldp q14, q15, [sp, #496]
    ldp q16, q17, [sp, #528]
    ldp q18, q19, [sp, #560]
    ldp q20, q21, [sp, #592]
    ldp q22, q23, [sp, #624]
    ldp q24, q25, [sp, #656]
    ldp q26, q27, [sp, #688]
    ldp q28, q29, [sp, #720]
    ldp q30, q31, [sp, #752]
    ldp x1, x2, [sp, #256]
    msr elr_el1, x1
    msr spsr_el1, x2
    ldp x30, x1, [sp, #240]
    msr sp_el0, x1
    ldp x0, x1, [sp, #0]
    ldp x2, x3, [sp, #16]
    ldp x4, x5, [sp, #32]
    ldp x6, x7, [sp, #48]
    ldp x8, x9, [sp, #64]
    ldp x10, x11, [sp, #80]
    ldp x12, x13, [sp, #96]
    ldp x14, x15, [sp, #112]
    ldp x16, x17, [sp, #128]
    ldp x18, x19, [sp, #144]
    ldp x20, x21, [sp, #160]
    ldp x22, x23, [sp, #176]
    ldp x24, x25, [sp, #192]
    ldp x26, x27, [sp, #208]
    ldp x28, x29, [sp, #224]
    add sp, sp, #800
    eret
"#
);

extern "C" {
    static rx_vectors: u8;
}

/// Point VBAR_EL1 at the vector table (wherever the image runs now)
pub unsafe fn install() {
    let v = core::ptr::addr_of!(rx_vectors) as u64;
    asm!("msr vbar_el1, {}", "isb", in(reg) v, options(nostack, preserves_flags));
}

pub fn esr_class(esr: u64) -> &'static str {
    match (esr >> 26) & 0x3f {
        0x00 => "unknown instruction",
        0x01 => "wfi/wfe",
        0x07 => "FP/SIMD access",
        0x0e => "illegal execution state",
        0x15 => "svc (AArch64)",
        0x18 => "system register access",
        0x20 => "instruction abort (lower EL)",
        0x21 => "instruction abort (same EL)",
        0x22 => "PC alignment",
        0x24 => "data abort (lower EL)",
        0x25 => "data abort (same EL)",
        0x26 => "SP alignment",
        0x2c => "floating point",
        0x2f => "SError",
        0x3c => "brk",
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

fn call(slot: &AtomicU64, frame: &mut Frame) -> bool {
    let h = slot.load(Ordering::Acquire);
    if h == 0 {
        return false;
    }
    let f: fn(&mut Frame) = unsafe { core::mem::transmute(h as usize) };
    f(frame);
    true
}

/// Called by every vector entry with the saved frame and the entry's number
#[no_mangle]
extern "C" fn arm64_exception(frame: &mut Frame, kind: u64) {
    // interrupts: the GIC's handler; from EL0 the scheduler may then
    // switch threads (never in the kernel: it may hold spin locks)
    if kind == 1 || kind == 5 || kind == 9 {
        call(&IRQ_HANDLER, frame);
        if kind == 9 {
            call(&PREEMPT, frame);
        }
        return;
    }
    let esr: u64;
    let far: u64;
    unsafe {
        asm!("mrs {}, esr_el1", out(reg) esr, options(nomem, nostack, preserves_flags));
        asm!("mrs {}, far_el1", out(reg) far, options(nomem, nostack, preserves_flags));
    }
    let class = (esr >> 26) & 0x3f;
    if kind == 8 {
        if class == 0x15 && call(&SVC_HANDLER, frame) {
            return;
        }
        // a fault the program's address space may satisfy, or any other
        // exception of the program: the boot code's handler decides
        let h = USER_FAULT.load(Ordering::Acquire);
        if h != 0 {
            let f: fn(&mut Frame, u64, u64) = unsafe { core::mem::transmute(h as usize) };
            f(frame, esr, far);
            return;
        }
    }
    // A data abort in the kernel's copy to or from user memory (the
    // buffer unmapped by another thread after the check): the call fails
    if (kind == 0 || kind == 4) && class == 0x25 {
        if let Some(to) = crate::arch::usercopy::fixup(frame.elr) {
            frame.elr = to;
            return;
        }
    }
    // brk #0x5254 ("RT"): the boot self-test's breakpoint; step over it
    if class == 0x3c && esr & 0xffff == 0x5254 {
        crate::klog::write(b"exceptions: the self-test breakpoint came back with its ESR\n");
        frame.elr += 4;
        return;
    }
    let w = crate::klog::write;
    w(b"\nKERNEL EXCEPTION: ");
    w(KINDS[(kind & 15) as usize].as_bytes());
    w(b": ");
    w(esr_class(esr).as_bytes());
    w(b"\n  ESR ");
    hex(esr);
    w(b"  ELR ");
    hex(frame.elr);
    w(b"  FAR ");
    hex(far);
    w(b"\n  SPSR ");
    hex(frame.spsr);
    w(b"  LR ");
    hex(frame.x[30]);
    w(b"\n");
    crate::arch::cpu::halt_forever();
}

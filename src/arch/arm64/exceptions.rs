// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Exceptions on aarch64 (step A2): the vector table (VBAR_EL1), whose 16
//! entries save every register in a [`Frame`] on the EL1 stack and call
//! [`arm64_exception`] with the entry's number; returning restores the
//! frame (which the handler may change) and `eret`s. So far a kernel fault
//! prints ESR/ELR/FAR and stops; interrupts (A3) and system calls (A5)
//! come later.

use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicU64, Ordering};

/// The registers an exception saved, in the order the entry stubs store
/// them (272 bytes, 16-aligned)
#[repr(C)]
pub struct Frame {
    pub x: [u64; 31],
    pub sp_el0: u64,
    pub elr: u64,
    pub spsr: u64,
}

/// What the 16 vector entries are: (which stack/level) x (kind)
pub const KINDS: [&str; 16] = [
    "sync (EL1, SP0)", "irq (EL1, SP0)", "fiq (EL1, SP0)", "serror (EL1, SP0)",
    "sync (EL1)", "irq (EL1)", "fiq (EL1)", "serror (EL1)",
    "sync (EL0)", "irq (EL0)", "fiq (EL0)", "serror (EL0)",
    "sync (EL0, AArch32)", "irq (EL0, AArch32)", "fiq (EL0, AArch32)", "serror (EL0, AArch32)",
];

/// Handler for interrupts (set by the GIC code, A3): gets the frame
pub static IRQ_HANDLER: AtomicU64 = AtomicU64::new(0);

global_asm!(
    r#"
.macro RX_VECTOR n
    .balign 0x80
    sub sp, sp, #272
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
    // x0 holds the entry's number; the frame's x0-x3 are saved already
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
    mov x1, x0
    mov x0, sp
    bl arm64_exception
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
    add sp, sp, #272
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

fn esr_class(esr: u64) -> &'static str {
    match (esr >> 26) & 0x3f {
        0x00 => "unknown",
        0x01 => "wfi/wfe",
        0x07 => "FP/SIMD access",
        0x15 => "svc (AArch64)",
        0x18 => "system register access",
        0x20 => "instruction abort (lower EL)",
        0x21 => "instruction abort (same EL)",
        0x22 => "PC alignment",
        0x24 => "data abort (lower EL)",
        0x25 => "data abort (same EL)",
        0x26 => "SP alignment",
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

/// Called by every vector entry with the saved frame and the entry's number
#[no_mangle]
extern "C" fn arm64_exception(frame: &mut Frame, kind: u64) {
    // interrupts: the GIC's handler (A3)
    if kind == 1 || kind == 5 || kind == 9 {
        let h = IRQ_HANDLER.load(Ordering::Acquire);
        if h != 0 {
            let f: fn(&mut Frame) = unsafe { core::mem::transmute(h as usize) };
            f(frame);
            return;
        }
    }
    let esr: u64;
    let far: u64;
    unsafe {
        asm!("mrs {}, esr_el1", out(reg) esr, options(nomem, nostack, preserves_flags));
        asm!("mrs {}, far_el1", out(reg) far, options(nomem, nostack, preserves_flags));
    }
    // brk #0x5254 ("RT"): the boot self-test's breakpoint; step over it
    if (esr >> 26) & 0x3f == 0x3c && esr & 0xffff == 0x5254 {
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

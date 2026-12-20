// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! A program's own faults (docs/SYSCALL.md "Exceptions", riscv64; step
//! R6): a fault demand paging does not resolve goes to the entry the
//! process set with exception_entry (0x34), if any, with its registers in
//! a frame below the thread's stack; exception_return (0x35) takes the
//! (perhaps changed) registers back. As aarch64's (arm64/uexc.rs).
//!
//! The frame, 16-byte aligned, uint64_t each: pc, x1-x31 (Linux's
//! user_regs_struct order: index n is xn), scause, stval, whether the
//! address was mapped (a page fault on a mapping that does not allow the
//! access: SEGV_ACCERR, else SEGV_MAPERR), a spare one, f0-f31, fcsr, a
//! spare one: 70 words, 560 bytes. The FP registers are in it (the trap
//! frame holds them), so the handler may use them freely.

use super::trap::Frame;
use crate::syscall::user;

const WORDS: usize = 70;
const SIZE: usize = WORDS * 8;
const F_CAUSE: usize = 32;
const F_TVAL: usize = 33;
const F_MAPPED: usize = 34;
const F_FREGS: usize = 36;
const F_FCSR: usize = 68;

/// The fault given to the program's handler; false if it has none or the
/// frame cannot be written (the stack itself is bad): the caller ends it.
/// `mapped`: a page fault on a mapping without the access asked for
pub fn deliver(f: &mut Frame, cause: u64, tval: u64, mapped: bool) -> bool {
    use core::sync::atomic::Ordering;
    let Some((_, t)) = crate::process::run::current_thread() else { return false };
    let entry = t.process.exc_entry.load(Ordering::Relaxed);
    if entry == 0 {
        return false;
    }
    // (below the stack; 128 bytes left alone, as x86-64's red zone)
    let Some(at) = (f.reg(2) as usize).checked_sub(128 + SIZE) else { return false };
    let at = at & !15;
    let mut w = [0u64; WORDS];
    w[0] = f.sepc;
    w[1..32].copy_from_slice(&f.x);
    w[F_CAUSE] = cause;
    w[F_TVAL] = tval;
    w[F_MAPPED] = mapped as u64;
    w[F_FREGS..F_FREGS + 32].copy_from_slice(&f.f);
    w[F_FCSR] = f.fcsr;
    let mut b = [0u8; SIZE];
    for (i, v) in w.iter().enumerate() {
        b[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
    }
    if user::write_bytes(at, &b).is_err() {
        return false;
    }
    f.sepc = entry;
    f.set_reg(2, at as u64);
    f.set_reg(10, at as u64);
    // (no return address: the handler ends with exception_return)
    f.set_reg(1, 0);
    true
}

/// exception_return (0x35): the frame at a0 becomes the thread's
/// registers; an error in a0 if it cannot be read or names a pc or sp
/// outside user memory. (tp is the kernel's to keep: every return to
/// U-mode puts the thread's own back)
pub fn exception_return(f: &mut Frame) {
    let bad = |f: &mut Frame| f.set_reg(10, crate::syscall::err_to_ret(crate::arch::types::RxStatus::ERR_INVALID_ARGS) as u64);
    let Ok(b) = user::read_bytes(f.reg(10) as usize, SIZE) else { return bad(f) };
    let get = |i: usize| u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
    let (pc, sp) = (get(0), get(2));
    if pc >= super::mmu::USER_TOP || sp >= super::mmu::USER_TOP {
        return bad(f);
    }
    f.sepc = pc;
    for n in 1..32 {
        f.x[n - 1] = get(n);
    }
    for i in 0..32 {
        f.f[i] = get(F_FREGS + i);
    }
    // (the flags and the rounding mode only)
    f.fcsr = get(F_FCSR) & 0xff;
}

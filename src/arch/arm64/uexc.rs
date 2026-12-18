// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! A program's own faults (docs/SYSCALL.md "Exceptions", aarch64; PORTING.md
//! A6b): a fault demand paging does not resolve goes to the entry the
//! process set with exception_entry (0x34), if any, with its registers in
//! a frame below the thread's stack; exception_return (0x35) takes the
//! (perhaps changed) registers back.
//!
//! The frame, 16-byte aligned (uint64_t each unless said): x0-x30, sp,
//! pc, pstate, ESR, FAR, 4 spare (320 bytes), then v0-v31 (16 bytes each)
//! and fpsr, fpcr: 848 bytes. Unlike x86-64's, the SIMD registers are in
//! it (the exception frame already holds them), so the handler may use
//! them freely.

use super::exceptions::Frame;
use crate::syscall::user;

const FIXED: usize = 40 * 8;
const SIZE: usize = FIXED + 32 * 16 + 16;
/// The highest user address + 1 (TTBR0's half)
const USER_END: u64 = 0x0000_8000_0000_0000;

/// The fault given to the program's handler; false if it has none or the
/// frame cannot be written (the stack itself is bad): the caller ends it
pub fn deliver(f: &mut Frame, esr: u64, far: u64) -> bool {
    use core::sync::atomic::Ordering;
    let Some((_, t)) = crate::process::run::current_thread() else { return false };
    let entry = t.process.exc_entry.load(Ordering::Relaxed);
    if entry == 0 {
        return false;
    }
    // (below the stack; 128 bytes left alone, as x86-64's red zone)
    let Some(at) = (f.sp_el0 as usize).checked_sub(128 + SIZE) else { return false };
    let at = at & !15;
    let mut b = [0u8; SIZE];
    let mut put = |i: usize, v: u64| b[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
    for (i, x) in f.x.iter().enumerate() {
        put(i, *x);
    }
    put(31, f.sp_el0);
    put(32, f.elr);
    put(33, f.spsr);
    put(34, esr);
    put(35, far);
    for (i, v) in f.v.iter().enumerate() {
        b[FIXED + i * 16..FIXED + i * 16 + 16].copy_from_slice(&v.to_le_bytes());
    }
    b[SIZE - 16..SIZE - 8].copy_from_slice(&f.fpsr.to_le_bytes());
    b[SIZE - 8..].copy_from_slice(&f.fpcr.to_le_bytes());
    if user::write_bytes(at, &b).is_err() {
        return false;
    }
    f.elr = entry;
    f.sp_el0 = at as u64;
    f.x[0] = at as u64;
    // (no return address: the handler ends with exception_return)
    f.x[30] = 0;
    f.spsr = 0;
    true
}

/// exception_return (0x35): the frame at x0 becomes the thread's
/// registers; an error in x0 if it cannot be read or names a pc or sp
/// outside user memory
pub fn exception_return(f: &mut Frame) {
    let Ok(b) = user::read_bytes(f.x[0] as usize, SIZE) else {
        f.x[0] = crate::syscall::err_to_ret(crate::arch::types::RxStatus::ERR_INVALID_ARGS) as u64;
        return;
    };
    let get = |i: usize| u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
    let (sp, pc, pstate) = (get(31), get(32), get(33));
    if pc >= USER_END || sp >= USER_END {
        f.x[0] = crate::syscall::err_to_ret(crate::arch::types::RxStatus::ERR_INVALID_ARGS) as u64;
        return;
    }
    for i in 0..31 {
        f.x[i] = get(i);
    }
    f.sp_el0 = sp;
    f.elr = pc;
    // (the condition flags only: EL0, interrupts as they were)
    f.spsr = pstate & 0xf000_0000;
    for i in 0..32 {
        f.v[i] = u128::from_le_bytes(b[FIXED + i * 16..FIXED + i * 16 + 16].try_into().unwrap());
    }
    f.fpsr = u64::from_le_bytes(b[SIZE - 16..SIZE - 8].try_into().unwrap());
    f.fpcr = u64::from_le_bytes(b[SIZE - 8..].try_into().unwrap());
}

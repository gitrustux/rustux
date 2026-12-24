// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The kernel's copy to and from user memory (syscall::user uses it):
//! a fault in it, the buffer unmapped or protected by another thread of the
//! program after the check, fails the call instead of stopping the machine.
//! The exception handlers of each architecture ask [`fixup`].

use crate::arch::types::RxStatus;

// rx_user_copy(dst, src, len) -> 0, or 1 when it faulted: a plain copy
// whose every load and store lies between rx_user_copy and
// rx_user_copy_end. A fault there resumes at rx_user_copy_fault (the
// handlers ask `fixup`), which returns 1 to the caller: the routine is a
// leaf (no stack of its own), so the return address is where it was.
#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(
    ".global rx_user_copy, rx_user_copy_end, rx_user_copy_fault",
    "rx_user_copy:",
    "mov rcx, rdx",
    "rep movsb",
    "xor eax, eax",
    "ret",
    "rx_user_copy_end:",
    "rx_user_copy_fault:",
    "mov eax, 1",
    "ret",
);
#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(
    ".global rx_user_copy, rx_user_copy_end, rx_user_copy_fault",
    "rx_user_copy:",
    "1: cmp x2, #8",
    "b.lo 2f",
    "ldr x3, [x1], #8",
    "str x3, [x0], #8",
    "sub x2, x2, #8",
    "b 1b",
    "2: cbz x2, 3f",
    "ldrb w3, [x1], #1",
    "strb w3, [x0], #1",
    "sub x2, x2, #1",
    "b 2b",
    "3: mov x0, #0",
    "ret",
    "rx_user_copy_end:",
    "rx_user_copy_fault:",
    "mov x0, #1",
    "ret",
);
// (words only when both are aligned: a misaligned access may trap to the
// firmware, which emulates it slowly)
#[cfg(target_arch = "riscv64")]
core::arch::global_asm!(
    ".global rx_user_copy, rx_user_copy_end, rx_user_copy_fault",
    "rx_user_copy:",
    "or t1, a0, a1",
    "andi t1, t1, 7",
    "bnez t1, 2f",
    "1: li t1, 8",
    "bltu a2, t1, 2f",
    "ld t0, 0(a1)",
    "sd t0, 0(a0)",
    "addi a1, a1, 8",
    "addi a0, a0, 8",
    "addi a2, a2, -8",
    "j 1b",
    "2: beqz a2, 3f",
    "lbu t0, 0(a1)",
    "sb t0, 0(a0)",
    "addi a1, a1, 1",
    "addi a0, a0, 1",
    "addi a2, a2, -1",
    "j 2b",
    "3: li a0, 0",
    "ret",
    "rx_user_copy_end:",
    "rx_user_copy_fault:",
    "li a0, 1",
    "ret",
);

// (System V on x86_64: the UEFI target's "C" is the Microsoft one)
#[cfg(target_arch = "x86_64")]
extern "sysv64" {
    fn rx_user_copy(dst: *mut u8, src: *const u8, len: usize) -> usize;
}
#[cfg(not(target_arch = "x86_64"))]
extern "C" {
    fn rx_user_copy(dst: *mut u8, src: *const u8, len: usize) -> usize;
}
extern "C" {
    static rx_user_copy_end: u8;
    static rx_user_copy_fault: u8;
}

/// A kernel-mode fault at `pc`: where to resume if it was in [`copy`]
/// (which then fails), else None (a fault of the kernel's own)
pub fn fixup(pc: u64) -> Option<u64> {
    let start = rx_user_copy as *const () as u64;
    let end = unsafe { &rx_user_copy_end as *const u8 as u64 };
    if (start..end).contains(&pc) {
        Some(unsafe { &rx_user_copy_fault as *const u8 as u64 })
    } else {
        None
    }
}

/// Copy `len` bytes between user and kernel memory (either way), after
/// [`check`]: ERR_INVALID_ARGS if the user side was unmapped or protected
/// meanwhile (by another thread of the program)
///
/// # Safety
/// The kernel side must be valid for `len` bytes; the user side checked
pub unsafe fn copy(dst: *mut u8, src: *const u8, len: usize) -> Result<(), RxStatus> {
    if len == 0 || rx_user_copy(dst, src, len) == 0 {
        Ok(())
    } else {
        Err(RxStatus::ERR_INVALID_ARGS)
    }
}

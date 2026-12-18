// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Switching threads on aarch64 (the portable scheduler's
//! `crate::arch::context`, as `src/arch/amd64/context.rs`):
//!
//! - `rustux_switch_stacks(save, sp, root)` keeps x19-x30 on the current
//!   kernel stack, stores the stack pointer, loads the next thread's user
//!   page table (TTBR0, with a local TLB flush: no ASIDs yet) and stack,
//!   and returns where that thread left off;
//! - a thread that has not run has a switch frame whose x30 is
//!   `rustux_enter_user` (x19 the entry, x20 the user stack, x21/x22 its
//!   two arguments), which `eret`s to EL0 with fresh registers;
//! - a forked thread gets a copy of its parent's exception frame (the top
//!   [`SYSCALL_FRAME`] bytes of its kernel stack) and returns through the
//!   exception exit with x0 = the value given.
//!
//! While a thread runs at EL0, SP_EL1 is the top of its kernel stack (it
//! left from there), so an exception from EL0 lands on it: nothing like
//! x86-64's TSS is needed.

use core::arch::global_asm;

/// Bytes of the exception frame at the top of a thread's kernel stack
/// while it is in a system call (src/arch/arm64/exceptions.rs: 31
/// registers, SP_EL0, ELR, SPSR, then the FP/SIMD registers, FPCR, FPSR)
pub const SYSCALL_FRAME: u64 = 800;

global_asm!(
    r#"
.section .text.rx_context, "ax"
.global rustux_switch_stacks
rustux_switch_stacks:
    // x0: where to save this stack pointer; x1: the next stack; x2: the
    // next user page table
    sub sp, sp, #96
    stp x19, x20, [sp, #0]
    stp x21, x22, [sp, #16]
    stp x23, x24, [sp, #32]
    stp x25, x26, [sp, #48]
    stp x27, x28, [sp, #64]
    stp x29, x30, [sp, #80]
    mov x3, sp
    str x3, [x0]
    mrs x3, ttbr0_el1
    and x3, x3, #0x0000fffffffffffe
    cmp x3, x2
    b.eq 1f
    dsb ishst
    msr ttbr0_el1, x2
    isb
    tlbi vmalle1
    dsb nsh
    isb
1:
    mov sp, x1
    ldp x19, x20, [sp, #0]
    ldp x21, x22, [sp, #16]
    ldp x23, x24, [sp, #32]
    ldp x25, x26, [sp, #48]
    ldp x27, x28, [sp, #64]
    ldp x29, x30, [sp, #80]
    add sp, sp, #96
    ret

.global rustux_enter_user
rustux_enter_user:
    // first run of a thread: sp is the top of its kernel stack
    bl rustux_finish_switch
    msr daifset, #2 // (as in rx_exception_return: nothing between ELR and eret)
    msr elr_el1, x19
    msr sp_el0, x20
    msr spsr_el1, xzr
    movi v0.2d, #0
    movi v1.2d, #0
    movi v2.2d, #0
    movi v3.2d, #0
    movi v4.2d, #0
    movi v5.2d, #0
    movi v6.2d, #0
    movi v7.2d, #0
    movi v8.2d, #0
    movi v9.2d, #0
    movi v10.2d, #0
    movi v11.2d, #0
    movi v12.2d, #0
    movi v13.2d, #0
    movi v14.2d, #0
    movi v15.2d, #0
    movi v16.2d, #0
    movi v17.2d, #0
    movi v18.2d, #0
    movi v19.2d, #0
    movi v20.2d, #0
    movi v21.2d, #0
    movi v22.2d, #0
    movi v23.2d, #0
    movi v24.2d, #0
    movi v25.2d, #0
    movi v26.2d, #0
    movi v27.2d, #0
    movi v28.2d, #0
    movi v29.2d, #0
    movi v30.2d, #0
    movi v31.2d, #0
    msr fpcr, xzr
    msr fpsr, xzr
    mov x0, x21
    mov x1, x22
    mov x2, xzr
    mov x3, xzr
    mov x4, xzr
    mov x5, xzr
    mov x6, xzr
    mov x7, xzr
    mov x8, xzr
    mov x9, xzr
    mov x10, xzr
    mov x11, xzr
    mov x12, xzr
    mov x13, xzr
    mov x14, xzr
    mov x15, xzr
    mov x16, xzr
    mov x17, xzr
    mov x18, xzr
    mov x19, xzr
    mov x20, xzr
    mov x21, xzr
    mov x22, xzr
    mov x23, xzr
    mov x24, xzr
    mov x25, xzr
    mov x26, xzr
    mov x27, xzr
    mov x28, xzr
    mov x29, xzr
    mov x30, xzr
    eret

.global rustux_fork_return
rustux_fork_return:
    // a forked thread: its exception frame is right above
    bl rustux_finish_switch
    b rx_exception_return
"#
);

extern "C" {
    pub fn rustux_switch_stacks(save_rsp: *mut u64, new_rsp: u64, new_cr3: u64);
    fn rustux_enter_user();
    fn rustux_fork_return();
}

/// The kernel stack of a thread that has not run: a switch frame whose
/// return is [`rustux_enter_user`]; its saved stack pointer comes back
///
/// # Safety
/// `kernel_stack_top` is the 16-aligned top of a mapped kernel stack.
pub unsafe fn prepare_kernel_stack(kernel_stack_top: u64, entry: u64, user_stack_top: u64) -> u64 {
    let sp = kernel_stack_top - 96;
    let p = sp as *mut u64;
    for i in 0..12 {
        p.add(i).write(0);
    }
    p.add(0).write(entry); // x19
    p.add(1).write(user_stack_top); // x20
    p.add(11).write(rustux_enter_user as *const () as usize as u64); // x30
    sp
}

/// The two values a new thread finds in x0 and x1
///
/// # Safety
/// `kernel_rsp` is from [`prepare_kernel_stack`]; the thread has not run.
pub unsafe fn set_start_args(kernel_rsp: u64, arg1: u64, arg2: u64) {
    let p = kernel_rsp as *mut u64;
    p.add(2).write(arg1); // x21
    p.add(3).write(arg2); // x22
}

/// A forked thread's kernel stack: the parent's exception frame copied,
/// x0 = `rax` (the child's result), and below it a switch frame into
/// [`rustux_fork_return`]
///
/// # Safety
/// As on x86-64 (`src/arch/amd64/context.rs`).
pub unsafe fn prepare_fork_stack(child_top: u64, parent_top: u64, rax: u64) -> u64 {
    core::ptr::copy_nonoverlapping((parent_top - SYSCALL_FRAME) as *const u8, (child_top - SYSCALL_FRAME) as *mut u8, SYSCALL_FRAME as usize);
    ((child_top - SYSCALL_FRAME) as *mut u64).write(rax);
    let sp = child_top - SYSCALL_FRAME - 96;
    let p = sp as *mut u64;
    for i in 0..12 {
        p.add(i).write(0);
    }
    p.add(11).write(rustux_fork_return as *const () as usize as u64);
    sp
}

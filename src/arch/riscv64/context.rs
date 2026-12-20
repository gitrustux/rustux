// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Switching threads on riscv64 (step R5; the portable scheduler's
//! `crate::arch::context`, as `src/arch/amd64/context.rs`):
//!
//! - `rustux_switch_stacks(save, sp, root)` keeps ra, s0-s11 and fs0-fs11
//!   (the callee-saved registers: the kernel's code uses FP too) on the
//!   current kernel stack, stores the stack pointer, loads the next
//!   thread's root (satp, with a local flush: no ASIDs yet) and stack,
//!   and returns where that thread left off;
//! - a thread that has not run has a switch frame whose ra is
//!   `rustux_enter_user` (s1 the entry, s2 the user stack, s3/s4 its two
//!   arguments), which `sret`s to U-mode with fresh registers;
//! - a forked thread gets a copy of its parent's trap frame (the top
//!   [`SYSCALL_FRAME`] bytes of its kernel stack) and returns through the
//!   trap exit with a0 = the value given.
//!
//! The program's `tp` is the thread pointer the kernel keeps for it
//! (`set_user_thread_pointer`: the C library sets it with the REGISTER_FS
//! property): the first entry loads it, and every return to U-mode
//! (`trap.rs`) puts it in the frame.

use core::arch::global_asm;

/// Bytes of the trap frame at the top of a thread's kernel stack while
/// it is in a system call (`trap::Frame`: x1-x31, sepc, sstatus, f0-f31,
/// fcsr)
pub const SYSCALL_FRAME: u64 = 528;

/// The switch frame: ra, s0-s11, fs0-fs11 (25 registers, 208 bytes)
const SWITCH: u64 = 208;

global_asm!(
    r#"
.section .text.rx_context, "ax"
.option push
.option arch, +m, +d
.balign 4
.global rustux_switch_stacks
rustux_switch_stacks:
    // a0: where to save this stack pointer; a1: the next stack; a2: the
    // next root
    addi sp, sp, -208
    sd ra, 0(sp)
    sd s0, 8(sp)
    sd s1, 16(sp)
    sd s2, 24(sp)
    sd s3, 32(sp)
    sd s4, 40(sp)
    sd s5, 48(sp)
    sd s6, 56(sp)
    sd s7, 64(sp)
    sd s8, 72(sp)
    sd s9, 80(sp)
    sd s10, 88(sp)
    sd s11, 96(sp)
    fsd fs0, 104(sp)
    fsd fs1, 112(sp)
    fsd fs2, 120(sp)
    fsd fs3, 128(sp)
    fsd fs4, 136(sp)
    fsd fs5, 144(sp)
    fsd fs6, 152(sp)
    fsd fs7, 160(sp)
    fsd fs8, 168(sp)
    fsd fs9, 176(sp)
    fsd fs10, 184(sp)
    fsd fs11, 192(sp)
    sd sp, 0(a0)
    // satp for the next root: Sv39 (mode 8), its PPN
    srli t0, a2, 12
    li t1, 8
    slli t1, t1, 60
    or t0, t0, t1
    csrr t1, satp
    beq t0, t1, 1f
    csrw satp, t0
    sfence.vma zero, zero
1:
    mv sp, a1
    ld ra, 0(sp)
    ld s0, 8(sp)
    ld s1, 16(sp)
    ld s2, 24(sp)
    ld s3, 32(sp)
    ld s4, 40(sp)
    ld s5, 48(sp)
    ld s6, 56(sp)
    ld s7, 64(sp)
    ld s8, 72(sp)
    ld s9, 80(sp)
    ld s10, 88(sp)
    ld s11, 96(sp)
    fld fs0, 104(sp)
    fld fs1, 112(sp)
    fld fs2, 120(sp)
    fld fs3, 128(sp)
    fld fs4, 136(sp)
    fld fs5, 144(sp)
    fld fs6, 152(sp)
    fld fs7, 160(sp)
    fld fs8, 168(sp)
    fld fs9, 176(sp)
    fld fs10, 184(sp)
    fld fs11, 192(sp)
    addi sp, sp, 208
    ret

.global rustux_enter_user
rustux_enter_user:
    // first run of a thread: sp is the top of its kernel stack
    call rustux_finish_switch
    // (interrupts off: nothing may take a trap between sepc and sret)
    csrci sstatus, 2
    csrw sepc, s1
    // to U-mode (SPP 0), interrupts on there (SPIE)
    li t0, 0x100
    csrc sstatus, t0
    li t0, 0x20
    csrs sstatus, t0
    // sscratch: this CPU's Cpu, whose kernel stack is this stack's top
    lla t1, {cpus}
    li t2, {size}
    mul t2, t2, tp
    add t1, t1, t2
    sd sp, {ksp}(t1)
    csrw sscratch, t1
    ld tp, {utp}(t1)
    mv sp, s2
    mv a0, s3
    mv a1, s4
    fscsr zero
    fmv.d.x f0, zero
    fmv.d.x f1, zero
    fmv.d.x f2, zero
    fmv.d.x f3, zero
    fmv.d.x f4, zero
    fmv.d.x f5, zero
    fmv.d.x f6, zero
    fmv.d.x f7, zero
    fmv.d.x f8, zero
    fmv.d.x f9, zero
    fmv.d.x f10, zero
    fmv.d.x f11, zero
    fmv.d.x f12, zero
    fmv.d.x f13, zero
    fmv.d.x f14, zero
    fmv.d.x f15, zero
    fmv.d.x f16, zero
    fmv.d.x f17, zero
    fmv.d.x f18, zero
    fmv.d.x f19, zero
    fmv.d.x f20, zero
    fmv.d.x f21, zero
    fmv.d.x f22, zero
    fmv.d.x f23, zero
    fmv.d.x f24, zero
    fmv.d.x f25, zero
    fmv.d.x f26, zero
    fmv.d.x f27, zero
    fmv.d.x f28, zero
    fmv.d.x f29, zero
    fmv.d.x f30, zero
    fmv.d.x f31, zero
    li ra, 0
    li gp, 0
    li t0, 0
    li t1, 0
    li t2, 0
    li s0, 0
    li s1, 0
    li a2, 0
    li a3, 0
    li a4, 0
    li a5, 0
    li a6, 0
    li a7, 0
    li s2, 0
    li s3, 0
    li s4, 0
    li s5, 0
    li s6, 0
    li s7, 0
    li s8, 0
    li s9, 0
    li s10, 0
    li s11, 0
    li t3, 0
    li t4, 0
    li t5, 0
    li t6, 0
    sret

.global rustux_fork_return
rustux_fork_return:
    // a forked thread: its trap frame is right above
    call rustux_finish_switch
    j rx_trap_return
.option pop
"#,
    cpus = sym super::percpu::CPUS,
    size = const core::mem::size_of::<super::percpu::Cpu>(),
    ksp = const core::mem::offset_of!(super::percpu::Cpu, kernel_sp),
    utp = const core::mem::offset_of!(super::percpu::Cpu, user_tp),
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
    let sp = kernel_stack_top - SWITCH;
    let p = sp as *mut u64;
    for i in 0..(SWITCH / 8) as usize {
        p.add(i).write(0);
    }
    p.add(0).write(rustux_enter_user as *const () as usize as u64); // ra
    p.add(2).write(entry); // s1
    p.add(3).write(user_stack_top); // s2
    sp
}

/// The two values a new thread finds in a0 and a1
///
/// # Safety
/// `kernel_rsp` is from [`prepare_kernel_stack`]; the thread has not run.
pub unsafe fn set_start_args(kernel_rsp: u64, arg1: u64, arg2: u64) {
    let p = kernel_rsp as *mut u64;
    p.add(4).write(arg1); // s3
    p.add(5).write(arg2); // s4
}

/// A forked thread's kernel stack: the parent's trap frame copied, a0 =
/// `rax` (the child's result), and below it a switch frame into
/// [`rustux_fork_return`]
///
/// # Safety
/// As on x86-64 (`src/arch/amd64/context.rs`).
pub unsafe fn prepare_fork_stack(child_top: u64, parent_top: u64, rax: u64) -> u64 {
    let frame = child_top - SYSCALL_FRAME;
    core::ptr::copy_nonoverlapping((parent_top - SYSCALL_FRAME) as *const u8, frame as *mut u8, SYSCALL_FRAME as usize);
    // a0 is x10: the frame's x[9]
    (frame as *mut u64).add(9).write(rax);
    let sp = frame - SWITCH;
    let p = sp as *mut u64;
    for i in 0..(SWITCH / 8) as usize {
        p.add(i).write(0);
    }
    p.add(0).write(rustux_fork_return as *const () as usize as u64); // ra
    sp
}

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Threads' kernel stacks on riscv64: the calls of
//! `src/arch/amd64/context.rs`. R1 has no threads: the stack switch, the
//! first entry to U-mode and fork's stack come with R5, and until then
//! reaching one stops the kernel saying so.

/// The trap frame a system call leaves at the top of a kernel stack:
/// x1-x31, sepc, sstatus, f0-f31, fcsr (528 bytes; R5 sets the layout)
pub const SYSCALL_FRAME: u64 = 528;

const NOT_YET: &str = "riscv64: threads come with step R5 (docs/PORTING.md)";

/// Save this context's stack pointer in `*save_rsp`, take `new_rsp` and
/// the page table `new_cr3`
///
/// # Safety
/// As on x86-64.
pub unsafe extern "C" fn rustux_switch_stacks(_save_rsp: *mut u64, _new_rsp: u64, _new_cr3: u64) {
    panic!("{}", NOT_YET);
}

/// # Safety
/// As on x86-64.
pub unsafe fn prepare_kernel_stack(_kernel_stack_top: u64, _entry: u64, _user_stack_top: u64) -> u64 {
    panic!("{}", NOT_YET);
}

/// # Safety
/// As on x86-64.
pub unsafe fn set_start_args(_kernel_rsp: u64, _arg1: u64, _arg2: u64) {
    panic!("{}", NOT_YET);
}

/// # Safety
/// As on x86-64.
pub unsafe fn prepare_fork_stack(_child_top: u64, _parent_top: u64, _rax: u64) -> u64 {
    panic!("{}", NOT_YET);
}

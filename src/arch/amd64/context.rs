// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The x86-64 context switch and the first entries of new and forked
//! threads (moved from src/process/run.rs, 2026-12-17, for the aarch64
//! port: the scheduler there is portable).

core::arch::global_asm!(
    // rustux_switch_stacks(save_rsp: *mut u64, new_rsp: u64, new_cr3: u64)  [sysv64]
    ".global rustux_switch_stacks",
    "rustux_switch_stacks:",
    "push rbp",
    "push rbx",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov [rdi], rsp",
    "mov cr3, rdx",
    "mov rsp, rsi",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rbx",
    "pop rbp",
    "ret",
    // First entry of a new process: the IRETQ frame is on the stack.
    ".global rustux_enter_user",
    // RBX and R12 (restored from the prepared frame) hold the two start
    // arguments; every other register is cleared so no kernel value leaks.
    "rustux_enter_user:",
    // Clear the on-CPU flag of the thread this CPU left (RBX and R12 are
    // callee-saved, so the arguments survive the call)
    "sub rsp, 8",
    "call rustux_finish_switch",
    "add rsp, 8",
    // Fresh FPU/SSE state: no values from other threads
    "fninit",
    "push 0x1F80",
    "ldmxcsr [rsp]",
    "add rsp, 8",
    "xorps xmm0, xmm0",
    "xorps xmm1, xmm1",
    "xorps xmm2, xmm2",
    "xorps xmm3, xmm3",
    "xorps xmm4, xmm4",
    "xorps xmm5, xmm5",
    "xorps xmm6, xmm6",
    "xorps xmm7, xmm7",
    "xorps xmm8, xmm8",
    "xorps xmm9, xmm9",
    "xorps xmm10, xmm10",
    "xorps xmm11, xmm11",
    "xorps xmm12, xmm12",
    "xorps xmm13, xmm13",
    "xorps xmm14, xmm14",
    "xorps xmm15, xmm15",
    "mov ax, 0x23",
    "mov ds, ax",
    "mov es, ax",
    "mov rdi, rbx",
    "mov rsi, r12",
    "xor eax, eax",
    "xor ebx, ebx",
    "xor ecx, ecx",
    "xor edx, edx",
    "xor ebp, ebp",
    "xor r8d, r8d",
    "xor r9d, r9d",
    "xor r10d, r10d",
    "xor r11d, r11d",
    "xor r12d, r12d",
    "xor r13d, r13d",
    "xor r14d, r14d",
    "xor r15d, r15d",
    "iretq",
);

// rustux_fork_return: the first entry of a forked process (src/arch/amd64/fork.rs)
extern "sysv64" {
    pub fn rustux_switch_stacks(save_rsp: *mut u64, new_rsp: u64, new_cr3: u64);
    fn rustux_enter_user();
    fn rustux_fork_return();
}

/// Bytes of a thread's `int 0x80` frame at the top of its kernel stack:
/// the IRETQ frame (5 qwords), the 15 registers `rustux_int80_entry`
/// pushes, its 512-byte FXSAVE area (main.rs)
pub const SYSCALL_FRAME: u64 = 5 * 8 + 15 * 8 + 512;
/// The saved RAX in that frame, counted from the stack's top
const FRAME_RAX: u64 = 5 * 8 + 8;

/// Lay out a forked thread's kernel stack (`process_fork`): a copy of the
/// parent's system call frame (from the top of the calling thread's
/// kernel stack, `parent_top`) with RAX = `rax`, and below it a switch
/// frame that enters `rustux_fork_return`. Returns the saved kernel RSP.
///
/// # Safety
/// Both are tops of kernel stacks of KERNEL_STACK_PAGES; the parent is the
/// thread making the system call (its frame is complete), the child's
/// thread has not run.
pub unsafe fn prepare_fork_stack(child_top: u64, parent_top: u64, rax: u64) -> u64 {
    core::ptr::copy_nonoverlapping((parent_top - SYSCALL_FRAME) as *const u8, (child_top - SYSCALL_FRAME) as *mut u8, SYSCALL_FRAME as usize);
    ((child_top - FRAME_RAX) as *mut u64).write(rax);
    // r15 r14 r13 r12 rbx rbp | ret, as rustux_switch_stacks pops them
    let rsp = child_top - SYSCALL_FRAME - 7 * 8;
    let p = rsp as *mut u64;
    for i in 0..6 {
        p.add(i).write(0);
    }
    p.add(6).write(rustux_fork_return as *const () as usize as u64);
    rsp
}

/// User code selector (GDT entry 3, RPL 3)
const USER_CS: u64 = 0x1B;
/// User data/stack selector (GDT entry 4, RPL 3)
const USER_DS: u64 = 0x23;
/// RFLAGS for new user processes: IF set, reserved bit 1 set
const USER_RFLAGS: u64 = 0x202;

/// Lay out a new process's kernel stack so that the first switch to it
/// "returns" into [`rustux_enter_user`], which IRETQs to `entry`.
/// Returns the value to store as the process's saved kernel RSP.
///
/// # Safety
/// `kernel_stack_top` must be the 16-byte aligned top of a mapped, writable
/// kernel stack of at least 128 bytes.
pub unsafe fn prepare_kernel_stack(kernel_stack_top: u64, entry: u64, user_stack_top: u64) -> u64 {
    // Lowest address first: r15 r14 r13 r12 rbx rbp | ret | rip cs rflags rsp ss
    let frame: [u64; 12] = [
        0, 0, 0, 0, 0, 0,
        rustux_enter_user as *const () as usize as u64,
        entry,
        USER_CS,
        USER_RFLAGS,
        user_stack_top,
        USER_DS,
    ];
    // Keep the IRETQ frame 16-byte aligned like a CPU-pushed one
    let rsp = (kernel_stack_top - 8 * 12 - 8) & !0xF;
    let p = rsp as *mut u64;
    for (i, v) in frame.iter().enumerate() {
        p.add(i).write(*v);
    }
    rsp
}

/// Set the two values a new process finds in RDI and RSI when it first
/// enters user mode (`kernel_rsp` as returned by [`prepare_kernel_stack`]).
///
/// # Safety
/// The process must not have run yet.
pub unsafe fn set_start_args(kernel_rsp: u64, arg1: u64, arg2: u64) {
    let p = kernel_rsp as *mut u64;
    p.add(4).write(arg1); // restored into RBX
    p.add(3).write(arg2); // restored into R12
}


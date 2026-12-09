// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Entry stubs for the CPU exceptions a program may handle itself
//! (2026-12-08, W6; docs/SYSCALL.md "Exceptions"): every general register
//! saved, so the kernel can hand the fault and the registers at it to the
//! program's handler (the C library turns them into a signal: SIGSEGV,
//! SIGILL, SIGFPE, SIGBUS, SIGTRAP), and the handler's changes come back.
//!
//! The stack, from the lowest address: the FPU/SSE area (512 bytes),
//! r15 ... rax, the vector, the error code (0 for vectors without one),
//! then the CPU's RIP, CS, RFLAGS, RSP, SS. `rustux_exception_dispatch`
//! (in the kernel's main) gets a pointer to r15 ([`ExcRegs`]).

/// What the stubs saved (lowest address first)
#[repr(C)]
pub struct ExcRegs {
    pub r15: u64, pub r14: u64, pub r13: u64, pub r12: u64, pub r11: u64, pub r10: u64,
    pub r9: u64, pub r8: u64, pub rbp: u64, pub rdi: u64, pub rsi: u64, pub rdx: u64,
    pub rcx: u64, pub rbx: u64, pub rax: u64,
    pub vector: u64,
    pub error: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

macro_rules! stub {
    ($name:literal, $vec:literal, noerr) => {
        concat!(".global ", $name, "\n", $name, ":\n", "push 0\n", "push ", $vec, "\n", "jmp rustux_exc_common\n")
    };
    ($name:literal, $vec:literal, err) => {
        concat!(".global ", $name, "\n", $name, ":\n", "push ", $vec, "\n", "jmp rustux_exc_common\n")
    };
}

core::arch::global_asm!(
    stub!("rustux_exc_0", "0", noerr),
    stub!("rustux_exc_3", "3", noerr),
    stub!("rustux_exc_4", "4", noerr),
    stub!("rustux_exc_5", "5", noerr),
    stub!("rustux_exc_6", "6", noerr),
    stub!("rustux_exc_13", "13", err),
    stub!("rustux_exc_14", "14", err),
    stub!("rustux_exc_16", "16", noerr),
    stub!("rustux_exc_17", "17", err),
    stub!("rustux_exc_19", "19", noerr),
    "rustux_exc_common:",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "cld",
    // 5 CPU-pushed + 2 + 15 qwords: RSP is 16-byte aligned
    "mov rdi, rsp",
    "sub rsp, 512",
    "fxsave64 [rsp]",
    "call rustux_exception_dispatch",
    "fxrstor64 [rsp]",
    "add rsp, 512",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop r11",
    "pop r10",
    "pop r9",
    "pop r8",
    "pop rbp",
    "pop rdi",
    "pop rsi",
    "pop rdx",
    "pop rcx",
    "pop rbx",
    "pop rax",
    "add rsp, 16",
    "iretq",
);

extern "C" {
    fn rustux_exc_0();
    fn rustux_exc_3();
    fn rustux_exc_4();
    fn rustux_exc_5();
    fn rustux_exc_6();
    fn rustux_exc_13();
    fn rustux_exc_14();
    fn rustux_exc_16();
    fn rustux_exc_17();
    fn rustux_exc_19();
}

/// The vectors these stubs take, with their entry points
pub fn stubs() -> [(u8, u64); 10] {
    [
        (0, rustux_exc_0 as *const () as u64),
        (3, rustux_exc_3 as *const () as u64),
        (4, rustux_exc_4 as *const () as u64),
        (5, rustux_exc_5 as *const () as u64),
        (6, rustux_exc_6 as *const () as u64),
        (13, rustux_exc_13 as *const () as u64),
        (14, rustux_exc_14 as *const () as u64),
        (16, rustux_exc_16 as *const () as u64),
        (17, rustux_exc_17 as *const () as u64),
        (19, rustux_exc_19 as *const () as u64),
    ]
}

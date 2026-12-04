// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The first entry of a forked thread (process::run::prepare_fork_stack).

// First entry of a forked process (`process_fork`): below the switch
// frame lies a copy of the parent's `int 0x80` frame (its FPU/SSE area,
// its 15 registers, the IRETQ frame), so the child leaves the system call
// exactly where the parent does, with RAX set by prepare_fork_stack.
core::arch::global_asm!(
    ".global rustux_fork_return",
    "rustux_fork_return:",
    // RSP is 16-byte aligned here (the FPU area's address)
    "call rustux_finish_switch",
    "mov ax, 0x23",
    "mov ds, ax",
    "mov es, ax",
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
    "iretq",
);

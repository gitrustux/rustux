// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The CPUs on riscv64: a CPU's number (in `tp` while in the kernel), the
//! tables the portable kernel asks for (ACPI, when the firmware gives
//! them), TLB flushes and wake-ups. R1 runs on the boot hart only; the
//! others start through SBI's HSM extension in R4.

use core::arch::asm;

pub const MAX_CPUS: usize = super::percpu::MAX_CPUS;

/// This CPU's number (0 the boot CPU)
#[inline(always)]
pub fn cpu_number() -> usize {
    let n: usize;
    unsafe { asm!("mv {}, tp", out(reg) n, options(nomem, nostack, preserves_flags)) };
    n
}

/// This CPU's number, once, at its start (the kernel's `tp`)
pub fn set_cpu_number(n: usize) {
    unsafe { asm!("mv tp, {}", in(reg) n, options(nomem, nostack, preserves_flags)) };
}

/// ACPI tables (physical addresses), as x86-64's smp module gives them
pub unsafe fn find_table(sig: &[u8; 4]) -> Option<u64> {
    super::acpi::table(sig)
}

/// The `n`th table with this signature
pub unsafe fn find_table_nth(sig: &[u8; 4], n: usize) -> Option<u64> {
    super::acpi::table_nth(sig, n)
}

/// The TLB entries for user address spaces flushed: this CPU's (one CPU
/// until R4, which adds SBI's remote fence for the others)
pub fn tlb_shootdown(_root: u64) {
    unsafe { asm!("sfence.vma", options(nostack, preserves_flags)) };
}

/// Wake idle CPUs (one bit per CPU number): none but this one until R4
pub fn wake_cpus(_mask: u32) {}

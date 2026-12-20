// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! What the rest of the kernel asks of the processor (docs/PORTING.md):
//! interrupts on and off, waiting, the fault address, the page tables in
//! use, the floating-point registers, the user thread pointer, the debug
//! console. Code outside src/arch/ uses these, not assembly of its own
//! (build.rs checks it).

#[cfg(target_arch = "x86_64")]
pub use super::amd64::cpu::*;
/// A process's I/O port permissions (x86-64's TSS bitmap; other
/// architectures have no I/O ports) and the kernel stack for traps from
/// user mode (x86-64's TSS.RSP0; on aarch64 SP_EL1 is it already)
#[cfg(target_arch = "x86_64")]
pub use super::amd64::descriptor::{load_io_map, set_tss_rsp0 as set_kernel_stack, IO_MAP_BYTES};

/// I/O ports (x86-64 only: elsewhere reads give all ones, "no device",
/// and writes go nowhere) and short delays
#[cfg(target_arch = "x86_64")]
pub use super::amd64::ioport::{inb, inl, outb, outl};
#[cfg(target_arch = "x86_64")]
pub use super::amd64::tsc::{delay_ms, Deadline};

/// The monotonic clock in nanoseconds
#[cfg(target_arch = "x86_64")]
pub fn now_ns() -> u64 {
    use super::amd64::tsc;
    tsc::tsc_to_ns(unsafe { tsc::rdtsc() })
}
#[cfg(target_arch = "aarch64")]
pub use super::arm64::cpu::*;
#[cfg(target_arch = "riscv64")]
pub use super::riscv64::cpu::*;

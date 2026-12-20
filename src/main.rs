//! Rustux Kernel - the UEFI entry point. Each architecture's boot flow is
//! its own file (docs/PORTING.md): src/arch/amd64/kmain.rs (x86-64),
//! src/arch/arm64/kmain.rs (aarch64), src/arch/riscv64/kmain.rs (riscv64).

#![no_std]
#![no_main]
#![cfg_attr(target_arch = "x86_64", feature(abi_x86_interrupt))]
#![deny(static_mut_refs)]

extern crate alloc;
extern crate rustux;

#[cfg(target_arch = "x86_64")]
#[path = "arch/amd64/kmain.rs"]
mod kmain;

#[cfg(target_arch = "aarch64")]
#[path = "arch/arm64/kmain.rs"]
mod kmain;

#[cfg(target_arch = "riscv64")]
#[path = "arch/riscv64/kmain.rs"]
mod kmain;

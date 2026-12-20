// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Switching threads (docs/PORTING.md): `rustux_switch_stacks(save, sp,
//! root)`, the kernel stack of a thread that has not run
//! (`prepare_kernel_stack`, `set_start_args`) and of a forked one
//! (`prepare_fork_stack`, `SYSCALL_FRAME`).

#[cfg(target_arch = "x86_64")]
pub use super::amd64::context::*;
#[cfg(target_arch = "aarch64")]
pub use super::arm64::context::*;
#[cfg(target_arch = "riscv64")]
pub use super::riscv64::context::*;

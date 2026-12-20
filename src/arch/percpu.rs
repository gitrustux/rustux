// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Each CPU's own state (the scheduler's current and previous thread, idle
//! time, the page tables loaded), the same on every architecture
//! (docs/PORTING.md).

#[cfg(target_arch = "x86_64")]
pub use super::amd64::percpu::*;
#[cfg(target_arch = "aarch64")]
pub use super::arm64::percpu::*;
#[cfg(target_arch = "riscv64")]
pub use super::riscv64::percpu::*;

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The machine (docs/PORTING.md): the wall clock, the hardware clock where
//! it can be written, power off and restart.

#[cfg(target_arch = "x86_64")]
pub use super::amd64::platform::{boot_ns, power_off, reboot, rtc_writable, rtc_write, set_utc, utc_now};
#[cfg(target_arch = "aarch64")]
pub use super::arm64::platform::{boot_ns, power_off, reboot, rtc_writable, rtc_write, set_utc, utc_now};
#[cfg(target_arch = "riscv64")]
pub use super::riscv64::platform::{boot_ns, power_off, reboot, rtc_writable, rtc_write, set_utc, utc_now};

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Message-signalled interrupts, per architecture: what a device must
//! write for an MSI slot of `kobj::interrupt` (x86-64: a message to the
//! local APIC; aarch64: to the GICv2m frame or the GICv3 ITS; riscv64:
//! none until the IMSIC, PCI devices use their wired interrupt there:
//! arch::intx), and the slot's release.
//!
//! - `prepare(vector, rid) -> Result<(address, data), RxStatus>`: `rid` is
//!   the device's PCI requester ID (bus << 8 | device << 3 | function), which
//!   the ITS translates by
//! - `release(vector)`

#[cfg(target_arch = "x86_64")]
pub use super::amd64::msi::{prepare, release};
#[cfg(target_arch = "aarch64")]
pub use super::arm64::msi::{prepare, release};
#[cfg(target_arch = "riscv64")]
pub use super::riscv64::msi::{prepare, release};

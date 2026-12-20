// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! PCI wired interrupts (INTx), per architecture, for `kobj::interrupt`:
//! a device's pin as one of its slots, for machines without an MSI
//! controller (riscv64 with the PLIC alone: QEMU's `virt` without the
//! AIA). Level-triggered: the line is held back from when it fires until
//! the object is acked (its driver having quieted the device).
//!
//! - `bind(rid, pin, vector) -> Result<(), RxStatus>`: `rid` the device's
//!   requester ID (bus << 8 | device << 3 | function), `pin` 1-4 (INTA-INTD,
//!   configuration register 0x3D), `vector` the slot it fires
//! - `ack(vector)`: the driver is done; the line may fire again
//! - `release(vector)`: the object is gone
//!
//! x86-64 and aarch64 have MSI everywhere they run: INTx is not
//! supported there.

#[cfg(target_arch = "riscv64")]
pub use super::riscv64::pci::intx::{ack, bind, release};

#[cfg(not(target_arch = "riscv64"))]
mod none {
    use crate::arch::types::RxStatus;

    pub fn bind(_rid: u32, _pin: u32, _vector: u32) -> Result<(), RxStatus> {
        Err(RxStatus::ERR_NOT_SUPPORTED)
    }

    pub fn ack(_vector: u32) {}

    pub fn release(_vector: u32) {}
}
#[cfg(not(target_arch = "riscv64"))]
pub use none::{ack, bind, release};

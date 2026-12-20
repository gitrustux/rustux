// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Message-signalled interrupts on riscv64: the AIA's IMSIC (each slot
//! one of a hart's interrupt identities) is still to come (QEMU's
//! `aia=aplic-imsic`; the JH7110 has none). Until then a driver that
//! asks for MSI is told it is not supported, and takes the device's
//! wired interrupt through the PLIC (arch::intx: riscv64/pci.rs) or polls.

use crate::arch::types::RxStatus;

/// The address and data a device writes for slot `vector`
pub fn prepare(_vector: u32, _rid: u32) -> Result<(u64, u32), RxStatus> {
    Err(RxStatus::ERR_NOT_SUPPORTED)
}

pub fn release(_vector: u32) {}

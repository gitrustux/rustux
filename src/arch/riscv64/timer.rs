// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The clock on riscv64: the `time` CSR, counting at the timebase
//! frequency the device tree gives (/cpus timebase-frequency; QEMU's
//! `virt` machine: 10 MHz). The tick (SBI TIME, stimecmp) comes in R3.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

/// Ticks a second, as on aarch64
pub const HZ: u64 = 100;

/// The timebase frequency (Hz)
static FREQUENCY: AtomicU64 = AtomicU64::new(10_000_000);

pub fn set_frequency(hz: u64) {
    if hz > 0 {
        FREQUENCY.store(hz, Ordering::Relaxed);
    }
}

pub fn frequency() -> u64 {
    FREQUENCY.load(Ordering::Relaxed)
}

/// The counter (the `time` CSR)
#[inline(always)]
pub fn counter() -> u64 {
    let v: u64;
    unsafe { asm!("csrr {}, time", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

/// The counter in nanoseconds
pub fn now_ns() -> u64 {
    (counter() as u128 * 1_000_000_000 / frequency() as u128) as u64
}

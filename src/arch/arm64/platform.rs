// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The machine on aarch64: the wall clock (the time UEFI gave at boot plus
//! the counter since; `set_utc` moves it), power off and restart through
//! PSCI.

use core::sync::atomic::{AtomicI64, Ordering};

/// UTC (ns since 1970) minus the monotonic clock
static UTC_OFFSET: AtomicI64 = AtomicI64::new(0);

/// The monotonic clock's value at boot (the counter starts near 0)
pub fn boot_ns() -> u64 {
    0
}

/// The boot code's reading of the firmware's clock (UTC, ns since 1970)
pub fn set_boot_utc(utc_ns: i64) {
    UTC_OFFSET.store(utc_ns - super::timer::now_ns() as i64, Ordering::Relaxed);
}

pub fn utc_now() -> i64 {
    UTC_OFFSET.load(Ordering::Relaxed) + super::timer::now_ns() as i64
}

pub fn set_utc(utc_ns: i64) {
    set_boot_utc(utc_ns);
}

/// The hardware clock is not written here: only UEFI's runtime services
/// could (SetTime), and the kernel does not keep them after boot
pub fn rtc_writable() -> bool {
    false
}

pub fn rtc_write(_secs: i64) -> bool {
    false
}

const SYSTEM_OFF: u64 = 0x8400_0008;
const SYSTEM_RESET: u64 = 0x8400_0009;

pub fn power_off() {
    unsafe { super::smp::psci_call(SYSTEM_OFF) };
}

pub fn reboot() -> ! {
    unsafe { super::smp::psci_call(SYSTEM_RESET) };
    crate::arch::cpu::halt_forever()
}

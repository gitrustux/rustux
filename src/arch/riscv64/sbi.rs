// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The Supervisor Binary Interface: what the kernel (S-mode) asks of the
//! machine-mode firmware (OpenSBI in QEMU and on most boards) with
//! `ecall`: the extension in a7, the function in a6, arguments a0-a5; the
//! error comes back in a0, the value in a1 (SBI spec 2.0).
//!
//! Used: Base (versions, probing), DBCN (the debug console, SBI 2.0) or
//! the legacy console byte, TIME (the timer), SRST (power off, restart),
//! HSM and IPI (the other CPUs, R4).

use core::arch::asm;
use core::sync::atomic::{AtomicU8, Ordering};

pub const EXT_BASE: u64 = 0x10;
pub const EXT_TIME: u64 = 0x5449_4D45;
pub const EXT_IPI: u64 = 0x0073_5049;
pub const EXT_RFENCE: u64 = 0x5246_4E43;
pub const EXT_HSM: u64 = 0x0048_534D;
pub const EXT_SRST: u64 = 0x5352_5354;
pub const EXT_DBCN: u64 = 0x4442_434E;
/// The legacy extensions (SBI 0.1): one byte to the console
const EXT_LEGACY_PUTCHAR: u64 = 0x01;

/// An SBI call: (error, value)
///
/// # Safety
/// The call's arguments are what the extension's function expects (the
/// firmware may read or write memory at addresses passed).
#[inline(always)]
pub unsafe fn call(ext: u64, func: u64, a0: u64, a1: u64, a2: u64) -> (i64, u64) {
    let (err, val): (i64, u64);
    asm!("ecall",
        inlateout("a0") a0 => err, inlateout("a1") a1 => val,
        in("a2") a2, in("a6") func, in("a7") ext,
        options(nostack));
    (err, val)
}

/// An SBI call with four arguments: (error, value)
///
/// # Safety
/// As `call`.
#[inline(always)]
pub unsafe fn call4(ext: u64, func: u64, a0: u64, a1: u64, a2: u64, a3: u64) -> (i64, u64) {
    let (err, val): (i64, u64);
    asm!("ecall",
        inlateout("a0") a0 => err, inlateout("a1") a1 => val,
        in("a2") a2, in("a3") a3, in("a6") func, in("a7") ext,
        options(nostack));
    (err, val)
}

/// HSM: start hart `hart` in S-mode at physical address `start` (satp
/// 0, a0 its hart ID, a1 `opaque`); SBI's error code
pub fn hart_start(hart: u64, start: u64, opaque: u64) -> i64 {
    unsafe { call(EXT_HSM, 0, hart, start, opaque).0 }
}

/// HSM: a hart's state (0 started, 1 stopped, 2 start pending, ...)
pub fn hart_status(hart: u64) -> i64 {
    let (e, v) = unsafe { call(EXT_HSM, 2, hart, 0, 0) };
    if e != 0 { e } else { v as i64 }
}

/// IPI: a software interrupt to the harts in `mask` (bit i: hart
/// `base` + i)
pub fn send_ipi(mask: u64, base: u64) -> i64 {
    unsafe { call(EXT_IPI, 0, mask, base, 0).0 }
}

/// RFENCE: every TLB entry flushed on the harts in `mask` (bit i: hart
/// `base` + i); returns once they are done
pub fn remote_sfence_vma(mask: u64, base: u64) -> i64 {
    // start 0, size -1: the whole address space
    unsafe { call4(EXT_RFENCE, 1, mask, base, 0, u64::MAX).0 }
}

/// The SBI specification's version (major, minor); (0, 1) for firmware
/// with only the legacy calls
pub fn spec_version() -> (u32, u32) {
    let (e, v) = unsafe { call(EXT_BASE, 0, 0, 0, 0) };
    if e != 0 {
        return (0, 1);
    }
    (((v >> 24) & 0x7f) as u32, (v & 0xff_ffff) as u32)
}

/// The firmware's implementation ID (1: OpenSBI) and its version
pub fn implementation() -> (u64, u64) {
    let (_, id) = unsafe { call(EXT_BASE, 1, 0, 0, 0) };
    let (_, ver) = unsafe { call(EXT_BASE, 2, 0, 0, 0) };
    (id, ver)
}

/// Whether the firmware has this extension
pub fn probe(ext: u64) -> bool {
    let (e, v) = unsafe { call(EXT_BASE, 3, ext, 0, 0) };
    e == 0 && v != 0
}

/// 0 not probed yet, 1 DBCN, 2 the legacy byte, 3 neither
static CONSOLE: AtomicU8 = AtomicU8::new(0);

/// One byte to the firmware's console (the debug console)
pub fn console_byte(b: u8) {
    let mut how = CONSOLE.load(Ordering::Relaxed);
    if how == 0 {
        how = if probe(EXT_DBCN) {
            1
        } else if probe(EXT_LEGACY_PUTCHAR) {
            2
        } else {
            3
        };
        CONSOLE.store(how, Ordering::Relaxed);
    }
    unsafe {
        match how {
            // DBCN write_byte: no buffer address, so it works with paging on
            1 => {
                call(EXT_DBCN, 2, b as u64, 0, 0);
            }
            2 => {
                call(EXT_LEGACY_PUTCHAR, 0, b as u64, 0, 0);
            }
            _ => {}
        }
    }
}

/// Which console `console_byte` uses: "DBCN", "legacy" or "none"
pub fn console_kind() -> &'static str {
    match CONSOLE.load(Ordering::Relaxed) {
        1 => "DBCN",
        2 => "legacy",
        3 => "none",
        _ => "not probed",
    }
}

/// The next timer interrupt at `stime` (the time CSR's value)
pub fn set_timer(stime: u64) {
    unsafe { call(EXT_TIME, 0, stime, 0, 0) };
}

/// System reset (SRST): type 0 shutdown, 1 cold reboot; returns only on
/// failure
pub fn system_reset(kind: u32) {
    unsafe { call(EXT_SRST, 0, kind as u64, 0, 0) };
}

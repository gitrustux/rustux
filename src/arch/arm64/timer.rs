// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The ARM generic timer (step A3): the virtual timer of EL1 (CNTV), its
//! interrupt a PPI (27 on QEMU and most machines; ACPI's GTDT says), a
//! tick every 10 ms as on x86-64 (100 Hz). The counter (CNTVCT_EL0) runs at
//! CNTFRQ_EL0 whether or not the timer fires: the clock.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

pub const HZ: u64 = 100;
static FREQ: AtomicU64 = AtomicU64::new(0);
static TICKS: AtomicU64 = AtomicU64::new(0);
/// Called on each tick (the scheduler's, later)
pub static TICK_HOOK: AtomicU64 = AtomicU64::new(0);

pub fn frequency() -> u64 {
    FREQ.load(Ordering::Relaxed)
}

/// The counter's value
pub fn counter() -> u64 {
    let v: u64;
    unsafe { asm!("isb", "mrs {}, cntvct_el0", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

/// Nanoseconds since the counter started (boot)
pub fn now_ns() -> u64 {
    let f = frequency().max(1);
    let c = counter() as u128;
    (c * 1_000_000_000 / f as u128) as u64
}

pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

fn arm(interval: u64) {
    unsafe {
        asm!("msr cntv_tval_el0, {}", in(reg) interval, options(nomem, nostack, preserves_flags));
        asm!("msr cntv_ctl_el0, {}", "isb", in(reg) 1u64, options(nomem, nostack, preserves_flags));
    }
}

fn on_tick(_intid: u32) {
    arm(frequency() / HZ);
    TICKS.fetch_add(1, Ordering::Relaxed);
    let me = super::smp::cpu_number();
    if me < super::smp::MAX_CPUS {
        super::smp::CPU_TICKS[me].fetch_add(1, Ordering::Relaxed);
    }
    let h = TICK_HOOK.load(Ordering::Acquire);
    if h != 0 {
        let f: fn() = unsafe { core::mem::transmute(h as usize) };
        f();
    }
}

/// Programs may read the virtual counter (CNTVCT_EL0: the C library's
/// clock and entropy, as RDTSC on x86-64); the physical counter and the
/// timers stay the kernel's (CNTKCTL_EL1.EL0VCTEN only)
unsafe fn allow_user_counter() {
    asm!("msr cntkctl_el1, {}", "isb", in(reg) 1u64 << 1, options(nomem, nostack, preserves_flags));
}

/// The frequency, the interrupt on, the first tick armed; this CPU's
/// interrupt ID comes back
pub unsafe fn init() -> u32 {
    let f: u64;
    asm!("mrs {}, cntfrq_el0", out(reg) f, options(nomem, nostack, preserves_flags));
    FREQ.store(f, Ordering::Relaxed);
    allow_user_counter();
    let intid = super::acpi::virtual_timer_intid();
    super::gic::enable(intid, on_tick);
    arm(f / HZ);
    intid
}

/// Another CPU's timer (A4): same interrupt, its own PPI
pub unsafe fn init_cpu(intid: u32) {
    allow_user_counter();
    super::gic::enable(intid, on_tick);
    arm(frequency() / HZ);
}

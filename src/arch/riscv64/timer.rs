// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The clock on riscv64: the `time` CSR, counting at the timebase
//! frequency the device tree gives (/cpus timebase-frequency; QEMU's
//! `virt` machine: 10 MHz; ACPI: RHCT). The tick (R3): every 10 ms as on
//! the other ports, armed with Sstc's `stimecmp` where the harts have it
//! (QEMU's `virt`), else through SBI's TIME extension (the VisionFive 2's
//! U74 has no Sstc). Programs may read `time` (`scounteren.TM`: the C
//! library's clock), not the cycle counters.

use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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

static TICKS: AtomicU64 = AtomicU64::new(0);
/// Each CPU's ticks (every CPU's own timer interrupt counted)
pub static CPU_TICKS: [AtomicU64; super::percpu::MAX_CPUS] = [const { AtomicU64::new(0) }; super::percpu::MAX_CPUS];
/// Called on each tick (the scheduler's, later)
pub static TICK_HOOK: AtomicU64 = AtomicU64::new(0);
/// The harts have Sstc (`stimecmp`): set before `init`
static SSTC: AtomicBool = AtomicBool::new(false);

pub fn set_sstc(on: bool) {
    SSTC.store(on, Ordering::Relaxed);
}

pub fn sstc() -> bool {
    SSTC.load(Ordering::Relaxed)
}

pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

/// The next timer interrupt at counter value `at` (also clears the one
/// pending)
fn arm_at(at: u64) {
    if sstc() {
        // stimecmp (0x14d)
        unsafe { asm!("csrw 0x14d, {}", in(reg) at, options(nomem, nostack, preserves_flags)) };
    } else {
        super::sbi::set_timer(at);
    }
}

fn arm() {
    arm_at(counter() + frequency() / HZ);
}

/// The timer interrupt (from the trap handler)
pub fn on_interrupt() {
    arm();
    TICKS.fetch_add(1, Ordering::Relaxed);
    let me = super::smp::cpu_number();
    if me < CPU_TICKS.len() {
        CPU_TICKS[me].fetch_add(1, Ordering::Relaxed);
    }
    let h = TICK_HOOK.load(Ordering::Acquire);
    if h != 0 {
        let f: fn() = unsafe { core::mem::transmute(h as usize) };
        f();
    }
}

/// This hart's tick: programs may read `time`, the timer interrupt on,
/// the first tick armed
pub fn init_cpu() {
    unsafe {
        // scounteren.TM; sie.STIE
        asm!("csrw scounteren, {}", in(reg) 1u64 << 1, options(nomem, nostack, preserves_flags));
        asm!("csrs sie, {}", in(reg) 1u64 << 5, options(nomem, nostack, preserves_flags));
    }
    arm();
}

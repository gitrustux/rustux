// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Each CPU's own state on riscv64: the same fields and calls as
//! `src/arch/amd64/percpu.rs` (the portable scheduler uses them), and
//! what the trap entry needs (the user thread pointer, the kernel stack).
//! In the kernel a CPU's number is in `tp` (`smp::set_cpu_number`); a
//! program's own `tp` is saved and loaded on entry and exit. While a
//! program runs, `sscratch` holds its CPU's `Cpu` (the trap entry finds
//! the kernel stack there; `trap.rs`), so the layout is fixed (`repr(C)`:
//! the entry uses `index`, `kernel_sp` and `scratch_sp` by offset).

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

pub const MAX_CPUS: usize = 16;

#[repr(C)]
pub struct Cpu {
    pub index: usize,
    /// The kernel stack a trap from U-mode switches to (the top of the
    /// running thread's; set on each return to U-mode)
    pub kernel_sp: AtomicU64,
    /// The program's stack pointer, kept here by the trap entry for a moment
    pub scratch_sp: AtomicU64,
    hartid: AtomicU64,
    online: AtomicBool,
    boot_rsp: UnsafeCell<u64>,
    current: AtomicU32,
    /// Thread this CPU just switched away from (see the x86-64 file)
    pub prev: AtomicU32,
    /// The user page table loaded here (satp)
    pub cr3: AtomicU64,
    pub flush_req: AtomicU64,
    pub flush_ack: AtomicU64,
    pub run_start: AtomicU64,
    pub idle_ns: AtomicU64,
    /// The thread pointer the next return to U-mode loads
    pub user_tp: AtomicU64,
}

unsafe impl Sync for Cpu {}

impl Cpu {
    const fn new(index: usize) -> Self {
        Self {
            index,
            kernel_sp: AtomicU64::new(0),
            scratch_sp: AtomicU64::new(0),
            hartid: AtomicU64::new(u64::MAX),
            online: AtomicBool::new(false),
            boot_rsp: UnsafeCell::new(0),
            current: AtomicU32::new(0),
            prev: AtomicU32::new(0),
            cr3: AtomicU64::new(0),
            flush_req: AtomicU64::new(0),
            flush_ack: AtomicU64::new(0),
            run_start: AtomicU64::new(0),
            idle_ns: AtomicU64::new(0),
            user_tp: AtomicU64::new(0),
        }
    }

    /// Where the scheduler saves this CPU's idle-context stack pointer
    pub fn boot_rsp(&self) -> *mut u64 {
        self.boot_rsp.get()
    }

    pub fn current(&self) -> Option<u32> {
        match self.current.load(Ordering::Acquire) {
            0 => None,
            t => Some(t),
        }
    }

    pub fn set_current(&self, tid: Option<u32>) {
        self.current.store(tid.unwrap_or(0), Ordering::Release);
    }

    /// The CPU's interrupt-routing ID (x86-64: the APIC ID; here the hart
    /// ID, which the interrupt controllers and SBI address)
    pub fn apic_id(&self) -> u32 {
        self.hartid.load(Ordering::Acquire) as u32
    }

    pub fn is_online(&self) -> bool {
        self.online.load(Ordering::Acquire)
    }
}

pub(crate) static CPUS: [Cpu; MAX_CPUS] = {
    let mut i = 0;
    let mut a: [core::mem::MaybeUninit<Cpu>; MAX_CPUS] = unsafe { core::mem::MaybeUninit::uninit().assume_init() };
    while i < MAX_CPUS {
        a[i] = core::mem::MaybeUninit::new(Cpu::new(i));
        i += 1;
    }
    unsafe { core::mem::transmute::<_, [Cpu; MAX_CPUS]>(a) }
};

static ONLINE: AtomicUsize = AtomicUsize::new(1);

/// This CPU (its number is in tp)
pub fn this() -> &'static Cpu {
    let i = super::smp::cpu_number();
    CPUS.get(i).unwrap_or(&CPUS[0])
}

pub fn get(index: usize) -> Option<&'static Cpu> {
    CPUS.get(index)
}

/// The boot CPU, hart `hartid` (S-mode cannot read its own hart ID: the
/// firmware gives it, in the device tree's /chosen)
pub fn register_boot_cpu(hartid: u64) {
    CPUS[0].hartid.store(hartid, Ordering::Release);
    CPUS[0].online.store(true, Ordering::Release);
}

/// A started CPU takes slot `index`
pub fn mark_online_index(index: usize, hartid: u64) {
    if let Some(c) = CPUS.get(index) {
        c.hartid.store(hartid, Ordering::Release);
        c.online.store(true, Ordering::Release);
        ONLINE.fetch_add(1, Ordering::AcqRel);
    }
}

pub fn all() -> &'static [Cpu] {
    &CPUS
}

pub fn online_count() -> usize {
    ONLINE.load(Ordering::Acquire)
}

/// (x86-64's name: the interrupt-routing ID of this CPU)
pub fn lapic_id() -> u32 {
    this().apic_id()
}

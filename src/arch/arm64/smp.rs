// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The other CPUs on aarch64 (step A4): started with PSCI's CPU_ON (the
//! FADT says whether through SMC or HVC), one per enabled GICC entry of the
//! MADT. A CPU starts at EL1 with its MMU and caches off, at the physical
//! address of `rx_secondary_entry` (the kernel image is still at its load
//! address in RAM); that code loads the boot CPU's MAIR, TCR, SCTLR and
//! tables from a [`BootArgs`] block, with an identity map of RAM in TTBR0
//! for the instant the MMU comes on, and jumps to the kernel's high copy
//! on its own stack. There it drops the identity map, installs the vectors,
//! its GIC interface and timer, and counts itself online.
//!
//! Each CPU keeps its number in TPIDR_EL1 (0 on the boot CPU).

use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::{acpi, mmu};

pub const MAX_CPUS: usize = super::percpu::MAX_CPUS;

static ONLINE: AtomicU32 = AtomicU32::new(1);
/// PSCI's conduit: 0 none found yet, 1 SMC, 2 HVC
static CONDUIT: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
/// The software interrupt that wakes an idle CPU
pub const WAKE_SGI: u32 = 1;
static TIMER_INTID: AtomicU32 = AtomicU32::new(27);
/// Ticks seen by each CPU's own timer
pub static CPU_TICKS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// Each CPU's MPIDR, by number
static MPIDRS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(u64::MAX) }; MAX_CPUS];

/// What a starting CPU reads with its MMU off (physical, cleaned to the
/// point of coherency first)
#[repr(C)]
struct BootArgs {
    mair: u64,     // 0
    tcr: u64,      // 8
    ttbr0: u64,    // 16: the identity map
    ttbr1: u64,    // 24: the kernel's half
    sctlr: u64,    // 32
    sp: u64,       // 40: its stack (high)
    entry: u64,    // 48: secondary_main (high)
    cpu: u64,      // 56: its number
}

global_asm!(
    r#"
.section .text.rx_secondary, "ax"
.balign 4096
.global rx_secondary_entry
rx_secondary_entry:
    // x0: the BootArgs block (physical); MMU and caches off
    msr daifset, #0xf
    // FP/SIMD on (CPACR_EL1.FPEN): a CPU comes out of reset with it off,
    // and the kernel's code and exception entry use those registers
    mov x1, #(3 << 20)
    msr cpacr_el1, x1
    isb
    ldr x1, [x0, #0]
    msr mair_el1, x1
    ldr x1, [x0, #8]
    msr tcr_el1, x1
    ldr x1, [x0, #16]
    msr ttbr0_el1, x1
    ldr x1, [x0, #24]
    msr ttbr1_el1, x1
    isb
    tlbi vmalle1
    dsb nsh
    isb
    ic iallu
    dsb nsh
    isb
    ldr x1, [x0, #32]
    msr sctlr_el1, x1
    isb
    // the MMU is on; this code and x0 still work through the identity map
    msr spsel, #1
    ldr x1, [x0, #40]
    mov sp, x1
    ldr x2, [x0, #48]
    ldr x0, [x0, #56]
    mov x29, xzr
    mov x30, xzr
    br x2
"#
);

extern "C" {
    static rx_secondary_entry: u8;
}

pub fn cpu_number() -> usize {
    let v: u64;
    unsafe { asm!("mrs {}, tpidr_el1", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v as usize
}

pub fn online() -> u32 {
    ONLINE.load(Ordering::Acquire)
}

fn mpidr() -> u64 {
    let v: u64;
    unsafe { asm!("mrs {}, mpidr_el1", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v & 0xff_00ff_ffff
}

/// A PSCI call (SMC Calling Convention: function in x0, arguments x1-x3,
/// result in x0)
unsafe fn psci(hvc: bool, func: u64, a: u64, b: u64, c: u64) -> i64 {
    let r: i64;
    if hvc {
        asm!("hvc #0", inout("x0") func as i64 => r, in("x1") a, in("x2") b, in("x3") c, options(nostack));
    } else {
        asm!("smc #0", inout("x0") func as i64 => r, in("x1") a, in("x2") b, in("x3") c, options(nostack));
    }
    r
}

const PSCI_VERSION: u64 = 0x8400_0000;
const PSCI_CPU_ON: u64 = 0xC400_0003;

/// Clean a range to the point of coherency (for a CPU whose caches are off)
unsafe fn clean_to_poc(va: u64, len: u64) {
    let mut a = va & !63;
    while a < va + len {
        asm!("dc cvac, {}", in(reg) a, options(nostack, preserves_flags));
        a += 64;
    }
    asm!("dsb sy", options(nostack, preserves_flags));
}

/// The per-CPU part of the boot (also the boot CPU's number set here)
pub fn set_cpu_number(n: usize) {
    unsafe { asm!("msr tpidr_el1, {}", in(reg) n as u64, options(nomem, nostack, preserves_flags)) };
    MPIDRS[n].store(mpidr(), Ordering::Relaxed);
}

/// A PSCI call with no arguments beyond the function (SYSTEM_OFF, ...)
pub unsafe fn psci_call(func: u64) -> i64 {
    match CONDUIT.load(Ordering::Relaxed) {
        1 => psci(false, func, 0, 0, 0),
        2 => psci(true, func, 0, 0, 0),
        _ => match acpi::psci() {
            Some(hvc) => psci(hvc, func, 0, 0, 0),
            None => -1,
        },
    }
}

/// The RSDP's address (0: none)
pub fn acpi_rsdp() -> u64 {
    acpi::rsdp()
}

/// ACPI tables (physical addresses), as x86-64's smp module gives them
pub unsafe fn find_table(sig: &[u8; 4]) -> Option<u64> {
    acpi::table(sig)
}

/// The `n`th table with this signature
pub unsafe fn find_table_nth(sig: &[u8; 4], n: usize) -> Option<u64> {
    if n == 0 {
        acpi::table(sig)
    } else {
        None
    }
}

/// Every CPU's TLB entries for user address spaces flushed (one broadcast
/// instruction reaches them all: no IPIs, unlike x86-64)
pub fn tlb_shootdown(_root: u64) {
    unsafe { asm!("dsb ishst", "tlbi vmalle1is", "dsb ish", "isb", options(nostack, preserves_flags)) };
}

/// Wake idle CPUs (one bit per CPU number) with a software interrupt
pub fn wake_cpus(mask: u32) {
    let me = cpu_number();
    for i in 0..MAX_CPUS.min(32) {
        if mask & (1 << i) != 0 && i != me {
            let m = MPIDRS[i].load(Ordering::Relaxed);
            if m != u64::MAX {
                unsafe { super::gic::send_sgi(WAKE_SGI, i, m) };
            }
        }
    }
}

fn on_wake(_intid: u32) {}

/// The PSCI version, if there is PSCI
pub unsafe fn psci_version() -> Option<(u32, u32)> {
    let hvc = acpi::psci()?;
    CONDUIT.store(if hvc { 2 } else { 1 }, Ordering::Relaxed);
    let v = psci(hvc, PSCI_VERSION, 0, 0, 0) as u64;
    Some(((v >> 16) as u32, (v & 0xffff) as u32))
}

/// Start every other enabled CPU; how many are online when done
pub unsafe fn start_others(ram: &[(u64, u64)], timer_intid: u32, alloc: mmu::AllocFn) -> Result<u32, &'static str> {
    let hvc = acpi::psci().ok_or("smp: no PSCI (the FADT says)")?;
    let m = acpi::madt().ok_or("smp: no MADT")?;
    TIMER_INTID.store(timer_intid, Ordering::Relaxed);
    set_cpu_number(0);
    super::percpu::register_boot_cpu();
    super::gic::enable(WAKE_SGI, on_wake);

    // the identity map of RAM, executable, for the instant the MMU comes on
    let ident = alloc().ok_or("smp: out of pages")?;
    core::ptr::write_bytes(mmu::phys_to_virt(ident) as *mut u8, 0, 4096);
    for &(base, len) in ram {
        let s = base & !4095;
        let e = (base + len + 4095) & !4095;
        mmu::map_range(ident, s, s, e - s, mmu::code_attrs(), alloc)?;
    }

    let (mut mair, mut tcr, mut sctlr): (u64, u64, u64);
    asm!("mrs {}, mair_el1", out(reg) mair, options(nomem, nostack));
    asm!("mrs {}, tcr_el1", out(reg) tcr, options(nomem, nostack));
    asm!("mrs {}, sctlr_el1", out(reg) sctlr, options(nomem, nostack));
    tcr &= !(1 << 7); // TTBR0 walks on (the identity map)
    let _ = &mut mair;
    let _ = &mut sctlr;

    let entry_phys = mmu::virt_to_phys(core::ptr::addr_of!(rx_secondary_entry) as u64);
    let me = mpidr();
    let mut n = 1usize;
    for c in m.cpus[..m.ncpus].iter() {
        if !c.enabled || c.mpidr & 0xff_00ff_ffff == me || n >= MAX_CPUS {
            continue;
        }
        let stack = crate::mm::pmm::pmm_alloc_contiguous(8, crate::mm::pmm::PMM_ALLOC_FLAG_KERNEL, 0)
            .map_err(|_| "smp: no pages for a stack")?;
        let args_page = alloc().ok_or("smp: out of pages")?;
        let args = mmu::phys_to_virt(args_page) as *mut BootArgs;
        args.write(BootArgs {
            mair,
            tcr,
            ttbr0: ident,
            ttbr1: mmu::kernel_root(),
            sctlr,
            sp: mmu::phys_to_virt(stack) + 8 * 4096,
            entry: secondary_main as *const () as usize as u64,
            cpu: n as u64,
        });
        clean_to_poc(args as u64, core::mem::size_of::<BootArgs>() as u64);
        let before = online();
        let r = psci(hvc, PSCI_CPU_ON, c.mpidr, entry_phys, args_page);
        if r != 0 {
            crate::klog::write(b"smp: CPU_ON refused\n");
            continue;
        }
        // up to a second for it to say it is there
        let t0 = super::timer::counter();
        while online() == before && super::timer::counter() - t0 < super::timer::frequency() {
            core::hint::spin_loop();
        }
        n += 1;
    }
    Ok(online())
}

/// A started CPU, on its own stack, from the kernel's high copy
extern "C" fn secondary_main(cpu: u64) -> ! {
    set_cpu_number(cpu as usize);
    unsafe {
        mmu::drop_identity_map();
        super::exceptions::install();
        if super::gic::init_cpu().is_err() {
            crate::klog::write(b"smp: a CPU without its GIC interface\n");
        }
        super::timer::init_cpu(TIMER_INTID.load(Ordering::Relaxed));
        super::gic::enable(WAKE_SGI, on_wake);
    }
    super::percpu::mark_online_index(cpu as usize);
    ONLINE.fetch_add(1, Ordering::AcqRel);
    crate::arch::cpu::irq_enable();
    // ticking, until the boot CPU says the scheduler may run here
    while !SCHEDULING.load(Ordering::Acquire) {
        crate::arch::cpu::wait_for_interrupt();
    }
    crate::process::run::idle_loop()
}

static SCHEDULING: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Let every CPU run threads (A5b); the boot CPU then enters its idle loop
pub fn run_scheduler() {
    SCHEDULING.store(true, Ordering::Release);
    let mut all = 0u32;
    for i in 0..(online() as usize).min(32) {
        all |= 1 << i;
    }
    wake_cpus(all);
}

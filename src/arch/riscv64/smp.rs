// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The CPUs on riscv64 (step R4): a CPU's number (in `tp` while in the
//! kernel), the tables the portable kernel asks for (ACPI, when the
//! firmware gives them), TLB flushes and wake-ups.
//!
//! The other harts start through SBI's HSM extension, one for each hart
//! the device tree or the MADT lists. A hart starts in S-mode with paging
//! off, at the physical address of `rx_secondary_entry` (the image is
//! still at its load address in RAM), its hart ID in a0 and a
//! [`BootArgs`] block in a1: it loads a root holding the kernel's half
//! and RAM at its physical addresses (`mmu::identity_root`), turns the
//! FP registers and SUM on, and jumps to the kernel's high copy on its
//! own stack. There it loads the kernel's root, installs the trap entry,
//! its PLIC context and its timer, and counts itself online.
//!
//! Wake-ups are SBI IPIs (a supervisor software interrupt); TLB flushes
//! for other harts are SBI RFENCE calls, which return once they are done.

use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::{mmu, percpu, sbi};

pub const MAX_CPUS: usize = super::percpu::MAX_CPUS;

/// Software interrupts each CPU took (the IPI self-test)
pub static CPU_IPIS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

/// This CPU's number (0 the boot CPU)
#[inline(always)]
pub fn cpu_number() -> usize {
    let n: usize;
    unsafe { asm!("mv {}, tp", out(reg) n, options(nomem, nostack, preserves_flags)) };
    n
}

/// This CPU's number, once, at its start (the kernel's `tp`)
pub fn set_cpu_number(n: usize) {
    unsafe { asm!("mv tp, {}", in(reg) n, options(nomem, nostack, preserves_flags)) };
}

/// The RSDP's address (0: none)
pub fn acpi_rsdp() -> u64 {
    super::acpi::rsdp()
}

/// ACPI tables (physical addresses), as x86-64's smp module gives them
/// (with a device tree, the MCFG made from its PCI host: super::pci)
pub unsafe fn find_table(sig: &[u8; 4]) -> Option<u64> {
    find_table_nth(sig, 0)
}

/// The `n`th table with this signature
pub unsafe fn find_table_nth(sig: &[u8; 4], n: usize) -> Option<u64> {
    super::acpi::table_nth(sig, n).or_else(|| if sig == b"MCFG" && n == 0 { super::pci::made_mcfg() } else { None })
}

/// The harts of the online CPUs other than this one, as an SBI hart mask
/// (base 0; hart IDs below 64)
fn other_harts() -> u64 {
    let me = cpu_number();
    let mut mask = 0u64;
    for c in percpu::all() {
        if c.index != me && c.is_online() {
            let h = c.apic_id() as u64;
            if h < 64 {
                mask |= 1 << h;
            }
        }
    }
    mask
}

/// The TLB entries for user address spaces flushed: this CPU's, and the
/// other online CPUs' through SBI RFENCE (every entry: no ASIDs yet)
pub fn tlb_shootdown(_root: u64) {
    unsafe { asm!("sfence.vma", options(nostack, preserves_flags)) };
    if percpu::online_count() > 1 {
        let mask = other_harts();
        if mask != 0 {
            sbi::remote_sfence_vma(mask, 0);
        }
    }
}

/// Wake idle CPUs (one bit per CPU number) with an SBI IPI
pub fn wake_cpus(mask: u32) {
    let me = cpu_number();
    let mut harts = 0u64;
    for i in 0..MAX_CPUS.min(32) {
        if mask & (1 << i) != 0 && i != me {
            if let Some(c) = percpu::get(i).filter(|c| c.is_online()) {
                let h = c.apic_id() as u64;
                if h < 64 {
                    harts |= 1 << h;
                }
            }
        }
    }
    if harts != 0 {
        sbi::send_ipi(harts, 0);
    }
}

/// The software interrupt's handler (a wake-up: nothing to do but count)
fn on_ipi(_frame: &mut super::trap::Frame) {
    if let Some(c) = CPU_IPIS.get(cpu_number()) {
        c.fetch_add(1, Ordering::Relaxed);
    }
}

/// This CPU takes software interrupts (sie.SSIE)
fn enable_ipi() {
    super::trap::SOFTWARE_HANDLER.store(on_ipi as *const () as usize as u64, Ordering::Release);
    unsafe { asm!("csrs sie, {}", in(reg) 1u64 << 1, options(nomem, nostack, preserves_flags)) };
}

/// What a starting hart reads with paging off (physical)
#[repr(C)]
struct BootArgs {
    satp_identity: u64, // 0
    satp_kernel: u64,   // 8
    sp: u64,            // 16: its stack (high)
    entry: u64,         // 24: secondary_main (high)
    cpu: u64,           // 32: its number
}

global_asm!(
    r#"
.section .text.rx_secondary, "ax"
.balign 4
.global rx_secondary_entry
rx_secondary_entry:
    // a0: the hart ID, a1: the BootArgs block (physical); paging off,
    // interrupts off
    csrw sie, zero
    ld t0, 0(a1)
    sfence.vma
    csrw satp, t0
    sfence.vma
    // paging on: this code and a1 still work through the identity map.
    // FP on (sstatus.FS Initial: the kernel's code uses it), SUM on
    li t0, (1 << 13) | (1 << 18)
    csrs sstatus, t0
    ld sp, 16(a1)
    ld t1, 24(a1)
    ld a2, 8(a1)
    ld a1, 32(a1)
    mv tp, a1
    li ra, 0
    li s0, 0
    jr t1
"#
);

/// Let every CPU run threads (R5); until then the started CPUs wait
static SCHEDULING: AtomicBool = AtomicBool::new(false);

/// Start every other hart in `harts`; how many CPUs are online when done
pub unsafe fn start_others(harts: &[u64], ram: &[(u64, u64)], alloc: mmu::AllocFn) -> Result<usize, &'static str> {
    if !sbi::probe(sbi::EXT_HSM) {
        return Err("smp: the firmware has no SBI HSM: one CPU");
    }
    enable_ipi();
    let ident = mmu::identity_root(ram, alloc)?;
    let entry_high: u64;
    asm!("lla {}, rx_secondary_entry", out(reg) entry_high, options(nomem, nostack, preserves_flags));
    let entry_phys = mmu::virt_to_phys(entry_high);
    let me = percpu::this().apic_id() as u64;
    let mut n = 1usize;
    for &hart in harts {
        if hart == me || n >= MAX_CPUS {
            continue;
        }
        let stack = crate::mm::pmm::pmm_alloc_contiguous(8, crate::mm::pmm::PMM_ALLOC_FLAG_KERNEL, 0)
            .map_err(|_| "smp: no pages for a stack")?;
        let args_page = alloc().ok_or("smp: out of pages")?;
        let args = mmu::phys_to_virt(args_page) as *mut BootArgs;
        args.write(BootArgs {
            satp_identity: mmu::satp_for(ident),
            satp_kernel: mmu::satp_for(mmu::kernel_root()),
            sp: mmu::phys_to_virt(stack) + 8 * 4096,
            entry: secondary_main as *const () as usize as u64,
            cpu: n as u64,
        });
        let before = percpu::online_count();
        let r = sbi::hart_start(hart, entry_phys, args_page);
        if r != 0 {
            crate::klog::write(b"smp: SBI hart_start refused\n");
            continue;
        }
        // up to a second for it to say it is there
        let t0 = super::timer::counter();
        while percpu::online_count() == before && super::timer::counter() - t0 < super::timer::frequency() {
            core::hint::spin_loop();
        }
        if percpu::online_count() == before {
            crate::klog::write(b"smp: a hart did not come online\n");
            continue;
        }
        n += 1;
    }
    // (the identity root is kept: a page or so of tables, and nothing
    // runs on it any more)
    Ok(percpu::online_count())
}

/// A started hart, on its own stack, from the kernel's high copy
extern "C" fn secondary_main(hart: u64, cpu: u64, satp_kernel: u64) -> ! {
    unsafe {
        asm!("csrw satp, {}", "sfence.vma zero, zero", in(reg) satp_kernel, options(nostack, preserves_flags));
        super::trap::install();
    }
    if unsafe { super::plic::init_cpu(cpu as usize, hart, || crate::mm::pmm::pmm_alloc_kernel_page().ok()) }.is_err() {
        // (no PLIC, or no S-mode context for this hart: no device
        // interrupts here; they all go to the boot CPU anyway)
    }
    super::timer::init_cpu();
    enable_ipi();
    percpu::mark_online_index(cpu as usize, hart);
    crate::arch::cpu::irq_enable();
    // ticking, until the boot CPU says the scheduler may run here
    while !SCHEDULING.load(Ordering::Acquire) {
        crate::arch::cpu::wait_for_interrupt();
    }
    crate::process::run::idle_loop()
}

/// Let every CPU run threads (R5); the boot CPU then enters its idle loop
pub fn run_scheduler() {
    SCHEDULING.store(true, Ordering::Release);
    let mut all = 0u32;
    for i in 0..percpu::online_count().min(32) {
        all |= 1 << i;
    }
    wake_cpus(all);
}

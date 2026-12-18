// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! x86-64 MMU settings per CPU: the page attribute table. (The page tables
//! themselves are `mm::kernel_map`'s.)

const IA32_PAT_MSR: u32 = 0x277;

/// The PAT this kernel uses (DESKTOP.md step F2): the power-on layout but
/// with entries 1 and 5 write-combining (01) instead of write-through, so a
/// page with PWT alone is write-combining:
///   0 WB (no bits)  1 WC (PWT)  2 UC- (PCD)  3 UC (PCD|PWT), repeated
pub const PAT_DEFAULT_VALUE: u64 = 0x0007010600070106;

/// The boot CPU's MMU settings (init.rs)
pub fn x86_mmu_init() {
    x86_mmu_percpu_init();
}

/// This CPU's PAT (each AP loads the same in smp.rs's ap_entry). Nothing
/// maps a page with PWT alone before this, but the SDM's sequence is
/// followed anyway: write back the caches, load, flush the TLB.
pub fn x86_mmu_percpu_init() {
    unsafe {
        core::arch::asm!("wbinvd", options(nostack, preserves_flags));
        let (low, high) = (PAT_DEFAULT_VALUE as u32, (PAT_DEFAULT_VALUE >> 32) as u32);
        core::arch::asm!("wrmsr", in("ecx") IA32_PAT_MSR, in("eax") low, in("edx") high, options(nostack, nomem, preserves_flags));
        core::arch::asm!("mov {t}, cr3", "mov cr3, {t}", t = out(reg) _, options(nostack, preserves_flags));
    }
}

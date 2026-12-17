//! The aarch64 kernel's boot flow (docs/PORTING.md; step A1, 2026-12-17):
//! a UEFI application on QEMU's `virt` machine (EDK2) or any aarch64
//! computer with UEFI. So far: what the CPU and firmware are, the debug
//! console found (ACPI's SPCR, QEMU's PL011 otherwise), the firmware left
//! (ExitBootServices), and the kernel stopped there. The portable kernel
//! comes in step by step (A2: exceptions and page tables; A3: the GIC and
//! the timer; A4: the other CPUs; A5: system calls and user programs).

use core::arch::asm;
use core::sync::atomic::Ordering;
use uefi::prelude::*;
use uefi::table::cfg::ConfigTableEntry;

use rustux::arch::arm64::cpu::DEBUG_UART;

/// Where QEMU's `virt` machine puts its PL011 (when ACPI has no SPCR)
const QEMU_VIRT_UART: u64 = 0x0900_0000;

// Until the kernel's own allocator comes in (A2): a small bump allocator
// over a static arena; nothing is freed
mod bump {
    use core::alloc::{GlobalAlloc, Layout};
    use core::sync::atomic::{AtomicUsize, Ordering};

    const SIZE: usize = 4 << 20;
    #[repr(C, align(4096))]
    struct Arena(core::cell::UnsafeCell<[u8; SIZE]>);
    unsafe impl Sync for Arena {}
    static ARENA: Arena = Arena(core::cell::UnsafeCell::new([0; SIZE]));
    static NEXT: AtomicUsize = AtomicUsize::new(0);

    pub struct Bump;
    unsafe impl GlobalAlloc for Bump {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let base = ARENA.0.get() as *mut u8 as usize;
            let mut cur = NEXT.load(Ordering::Relaxed);
            loop {
                let start = (base + cur + l.align() - 1) & !(l.align() - 1);
                let end = start - base + l.size();
                if end > SIZE {
                    return core::ptr::null_mut();
                }
                match NEXT.compare_exchange(cur, end, Ordering::AcqRel, Ordering::Relaxed) {
                    Ok(_) => return start as *mut u8,
                    Err(c) => cur = c,
                }
            }
        }
        unsafe fn dealloc(&self, _p: *mut u8, _l: Layout) {}
    }

    #[global_allocator]
    static A: Bump = Bump;
}

fn say(s: &str) {
    rustux::klog::write(s.as_bytes());
}

fn say_hex(v: u64) {
    let mut buf = [0u8; 18];
    buf[0] = b'0';
    buf[1] = b'x';
    for i in 0..16 {
        let n = ((v >> ((15 - i) * 4)) & 0xf) as u8;
        buf[2 + i] = if n < 10 { b'0' + n } else { b'a' + n - 10 };
    }
    rustux::klog::write(&buf);
}

fn sysreg_current_el() -> u64 {
    let v: u64;
    unsafe { asm!("mrs {}, CurrentEL", out(reg) v, options(nomem, nostack, preserves_flags)) };
    (v >> 2) & 3
}

fn sysreg_midr() -> u64 {
    let v: u64;
    unsafe { asm!("mrs {}, midr_el1", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

/// The ACPI 2.0 RSDP from UEFI's configuration table
fn find_rsdp() -> Option<u64> {
    let mut found = None;
    uefi::system::with_config_table(|slice| {
        for entry in slice {
            if entry.guid == ConfigTableEntry::ACPI2_GUID && !entry.address.is_null() {
                found = Some(entry.address as u64);
            }
        }
    });
    found
}

/// An ACPI table by signature, through the XSDT (the firmware's identity
/// map still covers it: UEFI on aarch64 runs with the MMU on, 1:1)
unsafe fn acpi_table(rsdp: u64, sig: &[u8; 4]) -> Option<u64> {
    let xsdt = core::ptr::read_unaligned((rsdp + 24) as *const u64);
    if xsdt == 0 {
        return None;
    }
    let len = core::ptr::read_unaligned((xsdt + 4) as *const u32) as u64;
    let n = (len.saturating_sub(36)) / 8;
    for i in 0..n {
        let t = core::ptr::read_unaligned((xsdt + 36 + i * 8) as *const u64);
        if t != 0 && core::ptr::read_unaligned(t as *const [u8; 4]) == *sig {
            return Some(t);
        }
    }
    None
}

/// The debug console's UART from ACPI's SPCR (Serial Port Console
/// Redirection): its base address, if it is a PL011 in memory space
unsafe fn spcr_uart(rsdp: u64) -> Option<u64> {
    let t = acpi_table(rsdp, b"SPCR")?;
    let kind = core::ptr::read_unaligned((t + 36) as *const u8);
    // the Generic Address Structure at 40: space 0 = memory
    let space = core::ptr::read_unaligned((t + 40) as *const u8);
    let addr = core::ptr::read_unaligned((t + 44) as *const u64);
    // interface types 0x03 (ARM PL011) and 0x0e (ARM SBSA generic UART)
    if space == 0 && addr != 0 && (kind == 0x03 || kind == 0x0e) {
        Some(addr)
    } else {
        None
    }
}

#[entry]
fn main() -> Status {
    uefi::system::with_stdout(|out| {
        let _ = out.output_string(uefi::cstr16!("Rustux (aarch64): starting\r\n"));
    });
    let rsdp = find_rsdp();
    let uart = rsdp.and_then(|r| unsafe { spcr_uart(r) }).unwrap_or(QEMU_VIRT_UART);
    DEBUG_UART.store(uart, Ordering::Relaxed);
    say("rustux: aarch64, EL");
    rustux::klog::write(&[b'0' + sysreg_current_el() as u8]);
    say(", MIDR ");
    say_hex(sysreg_midr());
    say("\nrustux: ACPI RSDP ");
    say_hex(rsdp.unwrap_or(0));
    say(", debug console (PL011) at ");
    say_hex(uart);
    say("\n");

    let map = unsafe { uefi::boot::exit_boot_services(None) };
    use uefi::mem::memory_map::MemoryMap;
    let mut usable = 0u64;
    for d in map.entries() {
        if d.ty == uefi::boot::MemoryType::CONVENTIONAL {
            usable += d.page_count * 4096;
        }
    }
    say("rustux: left the firmware (ExitBootServices); usable memory ");
    say_hex(usable);
    say("\nrustux: A1 done: the kernel stops here for now\n");
    rustux::arch::cpu::halt_forever()
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    say("\nrustux: PANIC: ");
    if let Some(l) = info.location() {
        say(l.file());
        say(":");
        say_hex(l.line() as u64);
    }
    say("\n");
    rustux::arch::cpu::halt_forever()
}

//! The riscv64 kernel's boot flow (docs/PORTING.md, the R steps), a UEFI
//! application (PE32+ made from a static-PIE ELF by scripts/elf2efi.py)
//! on QEMU's `virt` machine (EDK2) or any riscv64 computer with UEFI:
//!
//! - R1 (2026-12-20): the firmware's tables (the device tree, ACPI when
//!   there), SBI (its version, the debug console through DBCN), the boot
//!   hart and the timebase, ExitBootServices; the physical page allocator
//!   (the portable `mm::pmm`) from the UEFI memory map and the kernel heap,
//!   both still through the firmware's identity map, with self-tests; then
//!   power off through SBI's system reset.
//!
//! Next: R2 the kernel's own page tables (Sv48, the x86-64 layout), R3
//! traps, the timer and the interrupt controller (PLIC, or the AIA's
//! APLIC and IMSIC), R4 the other harts (SBI HSM), R5 U-mode programs.

extern crate alloc;
use core::sync::atomic::{AtomicU64, Ordering};
use uefi::prelude::*;
use uefi::table::cfg::ConfigTableEntry;

use rustux::arch::riscv64::{acpi, cpu, fdt, mmu, percpu, platform, sbi, smp, timer};
use rustux::mm::pmm;

/// The device tree's GUID in UEFI's configuration table
const DTB_GUID: uefi::Guid = uefi::guid!("b1b621d5-f19c-41a5-830b-d9152c69aae0");
/// The kernel heap
const HEAP_BYTES: usize = 32 << 20;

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

fn say_dec(mut v: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    rustux::klog::write(&buf[i..]);
}

fn fatal(what: &str) -> ! {
    say("rustux: FATAL: ");
    say(what);
    say("\n");
    cpu::halt_forever()
}

/// A configuration table's address by GUID
fn config_table(guid: uefi::Guid) -> Option<u64> {
    let mut found = None;
    uefi::system::with_config_table(|slice| {
        for entry in slice {
            if entry.guid == guid && !entry.address.is_null() {
                found = Some(entry.address as u64);
            }
        }
    });
    found
}

/// RISCV_EFI_BOOT_PROTOCOL: the boot hart's ID (S-mode cannot read it;
/// the firmware tells it here, and in the device tree's /chosen)
#[repr(C)]
#[uefi::proto::unsafe_protocol("ccd15fec-6f73-4eec-8395-3e69e4b940bf")]
struct RiscvBoot {
    revision: u64,
    get_boot_hartid: unsafe extern "efiapi" fn(*mut RiscvBoot, *mut usize) -> Status,
}

fn efi_boot_hartid() -> Option<u64> {
    use uefi::boot::{OpenProtocolAttributes, OpenProtocolParams};
    let h = uefi::boot::get_handle_for_protocol::<RiscvBoot>().ok()?;
    let params = OpenProtocolParams { handle: h, agent: uefi::boot::image_handle(), controller: None };
    let mut p = unsafe { uefi::boot::open_protocol::<RiscvBoot>(params, OpenProtocolAttributes::GetProtocol) }.ok()?;
    let mut id = 0usize;
    let this: *mut RiscvBoot = &mut *p;
    let st = unsafe { ((*this).get_boot_hartid)(this, &mut id) };
    (st == Status::SUCCESS).then_some(id as u64)
}

/// UEFI's clock at boot (seconds since 1970, UTC; 0 if it gave none)
static BOOT_UTC_S: AtomicU64 = AtomicU64::new(0);

/// The kernel command line (printable ASCII; kept here: the firmware's
/// memory is gone after ExitBootServices)
static CMDLINE: rustux::sync::BootCell<([u8; 512], usize)> = rustux::sync::BootCell::new(([0; 512], 0));

fn cmdline() -> &'static str {
    let (buf, len) = CMDLINE.get();
    core::str::from_utf8(&buf[..*len]).unwrap_or("")
}

/// The value of NAME=VALUE on the command line
fn cmdline_value(name: &str) -> Option<&'static str> {
    cmdline().split(' ').find_map(|w| w.strip_prefix(name).and_then(|r| r.strip_prefix('=')))
}

/// Where the firmware loaded this image, and the command line (the load
/// options), as on aarch64
fn record_kernel_image() {
    use uefi::proto::loaded_image::LoadedImage;
    if let Ok(li) = uefi::boot::open_protocol_exclusive::<LoadedImage>(uefi::boot::image_handle()) {
        let (base, size) = li.info();
        mmu::set_kernel_image(base as u64, size);
        if let Ok(opts) = li.load_options_as_cstr16() {
            let mut text = [0u8; 512];
            let mut n = 0;
            for c in opts.iter() {
                let u = u16::from(*c);
                if n == text.len() - 1 || !(0x20..0x7f).contains(&u) {
                    break;
                }
                text[n] = u as u8;
                n += 1;
            }
            // (a shell may pass the program's own name first)
            let mut words = text[..n].split(|&b| b == b' ').filter(|w| !w.is_empty()).peekable();
            if words.peek().is_some_and(|w| w.len() >= 4 && w[w.len() - 4..].eq_ignore_ascii_case(b".efi")) {
                words.next();
            }
            let cl = unsafe { CMDLINE.boot_mut() };
            for w in words {
                if cl.1 + w.len() + 1 > cl.0.len() {
                    break;
                }
                if cl.1 > 0 {
                    cl.0[cl.1] = b' ';
                    cl.1 += 1;
                }
                cl.0[cl.1..cl.1 + w.len()].copy_from_slice(w);
                cl.1 += w.len();
            }
        }
    }
}

#[entry]
fn main() -> Status {
    uefi::system::with_stdout(|out| {
        let _ = out.output_string(uefi::cstr16!("Rustux (riscv64): starting\r\n"));
    });
    // The kernel is built with the D extension: the FP registers on
    cpu::enable_fpu();
    smp::set_cpu_number(0);
    cpu::DEBUG_ON.store(1, Ordering::Relaxed);
    let (maj, min) = sbi::spec_version();
    let (imp, imp_ver) = sbi::implementation();
    say("rustux: riscv64, SBI ");
    say_dec(maj as u64);
    say(".");
    say_dec(min as u64);
    say(if imp == 1 { " (OpenSBI " } else { " (implementation " });
    if imp == 1 {
        say_dec(imp_ver >> 16);
        say(".");
        say_dec(imp_ver & 0xffff);
    } else {
        say_dec(imp);
    }
    say("), debug console: ");
    say(sbi::console_kind());
    say("\n");

    // The device tree (copied: the firmware's memory may be reused) and ACPI
    let dtb = config_table(DTB_GUID);
    let kept = dtb.is_some_and(|p| unsafe { fdt::keep(p) });
    let rsdp = config_table(ConfigTableEntry::ACPI2_GUID);
    acpi::set_rsdp(rsdp.unwrap_or(0));
    say("rustux: device tree ");
    match dtb {
        Some(p) if kept => {
            say_hex(p);
            say(" (");
            say_dec(fdt::bytes().len() as u64);
            say(" bytes, kept)");
        }
        Some(p) => {
            say_hex(p);
            say(" (not a device tree, or too large)");
        }
        None => say("none"),
    }
    say(", ACPI RSDP ");
    say_hex(rsdp.unwrap_or(0));
    say("\n");
    // The boot hart, the timebase and the harts: from the device tree, or
    // ACPI (EDK2 on QEMU's virt gives ACPI and no tree unless acpi=off)
    let (hart, hart_from) = match efi_boot_hartid() {
        Some(h) => (Some(h), "EFI boot protocol"),
        None => (fdt::prop(&["chosen"], "boot-hartid").and_then(fdt::number), "device tree"),
    };
    percpu::register_boot_cpu(hart.unwrap_or(0));
    let tb_from = if let Some(hz) = fdt::prop(&["cpus"], "timebase-frequency").and_then(fdt::number) {
        timer::set_frequency(hz);
        "device tree"
    } else if let Some(hz) = unsafe { acpi::rhct_timebase() } {
        timer::set_frequency(hz);
        "ACPI RHCT"
    } else {
        "assumed"
    };
    let (harts, harts_from) = match fdt::harts() {
        (0, _) => (unsafe { acpi::harts() }.0, "ACPI MADT"),
        (n, _) => (n, "device tree"),
    };
    say("rustux: boot hart ");
    match hart {
        Some(h) => {
            say_dec(h);
            say(" (");
            say(hart_from);
            say(")");
        }
        None => say("unknown (taken as 0)"),
    }
    say(", ");
    say_dec(harts as u64);
    say(" harts (");
    say(harts_from);
    say("), timebase ");
    say_dec(timer::frequency());
    say(" Hz (");
    say(tb_from);
    say(")\n");

    record_kernel_image();
    let (base, size) = mmu::kernel_image();
    say("rustux: loaded at ");
    say_hex(base);
    say(" (");
    say_dec(size / 1024);
    say(" KiB)\n");
    if !cmdline().is_empty() {
        say("[BOOT] Command line: ");
        say(cmdline());
        say("\n");
    }

    // The firmware's clock, for the wall clock
    if let Ok(t) = uefi::runtime::get_time() {
        let tz = t.time_zone().map(|m| m as i64 * 60).unwrap_or(0);
        let s = rustux::time::unix_seconds(t.year() as i64, t.month() as i64, t.day() as i64, t.hour() as i64, t.minute() as i64, t.second() as i64);
        BOOT_UTC_S.store((s - tz).max(0) as u64, Ordering::Relaxed);
    }

    let map = unsafe { uefi::boot::exit_boot_services(None) };
    {
        use uefi::boot::MemoryType;
        use uefi::mem::memory_map::MemoryMap;
        for d in map.entries() {
            if d.ty == MemoryType::CONVENTIONAL {
                pmm::note_usable_memory(d.phys_start, d.page_count);
            }
            if d.ty != MemoryType::MMIO && d.ty != MemoryType::MMIO_PORT_SPACE && d.ty != MemoryType::RESERVED {
                pmm::note_ram(d.phys_start, d.page_count);
            }
        }
    }
    say("rustux: left the firmware (ExitBootServices)\n");
    kernel_main()
}

fn kernel_main() -> ! {
    // The page allocator, from the memory map (the portable mm::pmm)
    unsafe {
        if !pmm::pmm_init_from_memory_map() {
            fatal("no usable memory in the UEFI memory map");
        }
    }
    say("[MM] page allocator: ");
    say_dec(pmm::pmm_count_free_pages() * 4 / 1024);
    say(" MiB free in ");
    say_dec(pmm::pmm_arena_count() as u64);
    say(" arenas\n");

    // The kernel heap (the portable mm::allocator), through the
    // firmware's identity map until R2
    let pages = HEAP_BYTES / 4096;
    let heap = match pmm::pmm_alloc_contiguous(pages, pmm::PMM_ALLOC_FLAG_KERNEL, 0) {
        Ok(p) => p,
        Err(_) => fatal("no contiguous block for the kernel heap"),
    };
    unsafe { rustux::mm::heap_init_aligned(mmu::phys_to_virt(heap) as usize, HEAP_BYTES) };
    say("[MM] heap: ");
    say_dec((HEAP_BYTES >> 20) as u64);
    say(" MiB\n");

    let utc = BOOT_UTC_S.load(Ordering::Relaxed);
    if utc > 0 {
        platform::set_boot_utc(utc as i64 * 1_000_000_000);
    }

    self_test();

    say("[R1] done: powering off (SBI system reset)\n");
    platform::power_off();
    fatal("the firmware did not power off (no SBI SRST)")
}

/// The pieces of R1 checked: the heap (a Vec and a Box), page allocation
/// and freeing, the clock, FP registers kept by FpuArea
fn self_test() {
    use alloc::{boxed::Box, vec::Vec};
    let mut v: Vec<u64> = Vec::new();
    for i in 0..10_000u64 {
        v.push(i * 3);
    }
    let sum: u64 = v.iter().sum();
    let b = Box::new([7u8; 5000]);
    let heap_ok = sum == 3 * 9_999 * 10_000 / 2 && b[4999] == 7;
    drop(v);
    drop(b);

    let free0 = pmm::pmm_count_free_pages();
    let p = pmm::pmm_alloc_kernel_page().ok();
    let pages_ok = p.is_some() && pmm::pmm_count_free_pages() == free0 - 1;
    if let Some(p) = p {
        unsafe { (mmu::phys_to_virt(p) as *mut u64).write_volatile(0x5254_5558) };
        let _ = pmm::pmm_free_page(p);
    }
    let pages_ok = pages_ok && pmm::pmm_count_free_pages() == free0;

    // the clock: 50 ms of the counter is about 50 ms by it, and it moves
    let t0 = timer::now_ns();
    cpu::delay_ms(50);
    let ms = (timer::now_ns() - t0) / 1_000_000;
    let clock_ok = (50..60).contains(&ms) && timer::counter() > 0;

    // the FP registers: saved, changed, restored
    let mut area = cpu::FpuArea::new();
    let mut back = cpu::FpuArea::new();
    let x: f64 = core::hint::black_box(1.5);
    area.save();
    let y = core::hint::black_box(x * 3.0);
    area.restore();
    back.save();
    let fpu_ok = y == 4.5 && area.0[..264] == back.0[..264];

    for (ok, what) in [
        (heap_ok, "heap: a 10 000-entry Vec and a 5000-byte Box"),
        (pages_ok, "pages: allocated and freed"),
        (clock_ok, "clock: 50 ms by the time CSR"),
        (fpu_ok, "FP registers: saved and restored"),
    ] {
        say(if ok { "  ok   " } else { "  FAIL " });
        say(what);
        say("\n");
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    // Where and why, then stop, or restart after panic=N (as on aarch64)
    cpu::irq_disable();
    struct Out;
    impl core::fmt::Write for Out {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            say(s);
            Ok(())
        }
    }
    use core::fmt::Write;
    let _ = write!(Out, "\n[PANIC] {}\n", info);
    if let Some(secs) = cmdline_value("panic").and_then(|v| v.parse::<u64>().ok()).filter(|&n| n > 0) {
        let _ = write!(Out, "Restarting in {} s (panic={})\n", secs, secs);
        let end = timer::counter() + secs.min(3600) * timer::frequency();
        while timer::counter() < end {
            core::hint::spin_loop();
        }
        platform::reboot();
    }
    cpu::halt_forever()
}

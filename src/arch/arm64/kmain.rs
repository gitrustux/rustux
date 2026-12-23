//! The aarch64 kernel's boot flow (docs/PORTING.md), a UEFI application on
//! QEMU's `virt` machine (EDK2) or any aarch64 computer with UEFI:
//!
//! - A1 (2026-12-17): the CPU and firmware, the debug console (ACPI's
//!   SPCR, QEMU's PL011 otherwise), ExitBootServices;
//! - A2: the physical page allocator (the portable `mm::pmm`) from the UEFI
//!   memory map, the kernel's own page tables (`mmu`: the direct map, the
//!   device window), the kernel moved to `KERNEL_VBASE` on its own stack,
//!   the firmware's identity map dropped, the exception vectors, the kernel
//!   heap (`mm::allocator`), with self-tests of each.
//!
//! Next: A3 the GIC and the timer, A4 the other CPUs, A5 system calls and
//! user programs.

extern crate alloc;
use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};
use uefi::prelude::*;
use uefi::table::cfg::ConfigTableEntry;

use rustux::arch::arm64::cpu::DEBUG_UART;
use rustux::arch::arm64::{acpi, exceptions, gic, mmu, smp, timer};
use rustux::mm::pmm;

/// Where QEMU's `virt` machine puts its PL011 (when ACPI has no SPCR)
const QEMU_VIRT_UART: u64 = 0x0900_0000;
/// The kernel's stack (in the direct map)
const STACK_PAGES: usize = 32;
/// The kernel heap
const HEAP_BYTES: usize = 32 << 20;

/// RAM as the firmware described it (start, length), for the direct map
const MAX_RAM: usize = 128;
struct Ram {
    ranges: [(u64, u64); MAX_RAM],
    n: usize,
}
static RAM: rustux::sync::BootCell<Ram> = rustux::sync::BootCell::new(Ram { ranges: [(0, 0); MAX_RAM], n: 0 });
static UART_PHYS: AtomicU64 = AtomicU64::new(0);

fn page() -> Option<u64> {
    pmm::pmm_alloc_kernel_page().ok()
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
    rustux::arch::cpu::halt_forever()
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

/// UEFI's clock at boot (seconds since 1970, UTC; 0 if it gave none)
static BOOT_UTC_S: AtomicU64 = AtomicU64::new(0);

/// Where the firmware loaded this image (for the move to KERNEL_VBASE)
fn record_kernel_image() {
    use uefi::proto::loaded_image::LoadedImage;
    if let Ok(li) = uefi::boot::open_protocol_exclusive::<LoadedImage>(uefi::boot::image_handle()) {
        let (base, size) = li.info();
        mmu::set_kernel_image(base as u64, size);
        // the command line: the load options (QEMU's -append with -kernel,
        // a boot manager's entry), as x86-64 takes them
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

#[entry]
fn main() -> Status {
    uefi::system::with_stdout(|out| {
        let _ = out.output_string(uefi::cstr16!("Rustux (aarch64): starting\r\n"));
    });
    let rsdp = find_rsdp();
    acpi::set_rsdp(rsdp.unwrap_or(0));
    let uart = unsafe { acpi::spcr_uart() }.unwrap_or(QEMU_VIRT_UART);
    UART_PHYS.store(uart, Ordering::Relaxed);
    DEBUG_UART.store(uart, Ordering::Relaxed);
    say("rustux: aarch64, EL");
    say_dec(sysreg_current_el());
    say(", MIDR ");
    say_hex(sysreg_midr());
    say("\nrustux: ACPI RSDP ");
    say_hex(rsdp.unwrap_or(0));
    say(", debug console (PL011) at ");
    say_hex(uart);
    say("\n");
    record_kernel_image();
    // bootfs=PATH: the system image from a file on the volume this kernel
    // was loaded from (rustux::bootfs; docs/BOOT.md "The boot partition")
    // (else, a kernel without its image: the one named after this kernel's
    // file, beside it)
    let found = match cmdline_value("bootfs") {
        Some(path) => rustux::bootfs::load_file(path),
        None if cfg!(feature = "split_image") => rustux::bootfs::load_beside_kernel(),
        None => None,
    };
    if let Some(found) = found {
        unsafe { *BOOTFS_FILE.boot_mut() = found };
    }
    // The firmware's clock, for the wall clock once the timer runs
    if let Ok(t) = uefi::runtime::get_time() {
        // (a time zone given: local time = UTC + that many minutes, as
        // UEFI 2.8 defines it; QEMU and most firmware give none)
        let tz = t.time_zone().map(|m| m as i64 * 60).unwrap_or(0);
        let s = rustux::time::unix_seconds(t.year() as i64, t.month() as i64, t.day() as i64, t.hour() as i64, t.minute() as i64, t.second() as i64);
        BOOT_UTC_S.store((s - tz).max(0) as u64, Ordering::Relaxed);
    }

    // The firmware's runtime services (variables: boot entries) are moved
    // to kernel addresses later (rustux::efi::init)
    if let Some(st) = uefi::table::system_table_raw() {
        rustux::efi::note_system_table(st.as_ptr() as u64);
    }
    // The firmware's framebuffer, while its graphics output can be asked
    // (video= chooses the mode, as on x86-64)
    rustux::bootfb::capture(cmdline_value("video"));
    // The crash log's memory (AI2b R3), while the firmware can give it
    rustux::pstore::reserve(!cmdline().split(' ').any(|w| w == "nopstore"));
    // Loaded over the network? (AI2b R6)
    rustux::efi::capture_boot_uri();
    // The firmware's names, SMBIOS (FoxLabs AI1)
    rustux::smbios::capture();
    let map = unsafe { uefi::boot::exit_boot_services(None) };
    {
        use uefi::boot::MemoryType;
        use uefi::mem::memory_map::MemoryMap;
        let ram = unsafe { RAM.boot_mut() };
        for d in map.entries() {
            rustux::efi::note_descriptor(d);
            rustux::bootmem::note(d);
            if d.ty == MemoryType::CONVENTIONAL {
                pmm::note_usable_memory(d.phys_start, d.page_count);
            }
            // everything but device memory is RAM (the direct map's)
            if d.ty != MemoryType::MMIO && d.ty != MemoryType::MMIO_PORT_SPACE && d.ty != MemoryType::RESERVED {
                pmm::note_ram(d.phys_start, d.page_count);
                let (s, l) = (d.phys_start, d.page_count * 4096);
                if ram.n > 0 && ram.ranges[ram.n - 1].0 + ram.ranges[ram.n - 1].1 == s {
                    ram.ranges[ram.n - 1].1 += l;
                } else if ram.n < MAX_RAM {
                    ram.ranges[ram.n] = (s, l);
                    ram.n += 1;
                }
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

    // The kernel's half: the direct map of RAM
    let ram = RAM.get();
    if let Err(e) = unsafe { mmu::init(&ram.ranges[..ram.n], page) } {
        fatal(e);
    }
    say("[MM] kernel page tables on (TTBR1): RAM mapped at ");
    say_hex(mmu::HHDM_BASE);
    say(" (");
    say_dec(ram.n as u64);
    say(" ranges)\n");
    // the debug console through the device window, from now on
    match unsafe { mmu::map_mmio(UART_PHYS.load(Ordering::Relaxed), 4096, page) } {
        Ok(va) => DEBUG_UART.store(va, Ordering::Relaxed),
        Err(e) => fatal(e),
    }
    say("[MM] debug console moved to the device window at ");
    say_hex(DEBUG_UART.load(Ordering::Relaxed));
    say("\n");

    // The kernel image moves to KERNEL_VBASE
    let delta = match unsafe { mmu::relocate_kernel(page) } {
        Ok(d) => d,
        Err(e) => fatal(e),
    };
    say("[MM] kernel image relocated to ");
    say_hex(mmu::KERNEL_VBASE);
    say("\n");

    // Its own stack, in the direct map, and the jump to the high copy
    let stack = match pmm::pmm_alloc_contiguous(STACK_PAGES, pmm::PMM_ALLOC_FLAG_KERNEL, 0) {
        Ok(p) => p,
        Err(_) => fatal("no pages for the kernel stack"),
    };
    let top = mmu::phys_to_virt(stack) + (STACK_PAGES as u64) * 4096;
    let next = (kernel_main_high as *const () as usize as u64).wrapping_add(delta);
    unsafe {
        asm!(
            "msr spsel, #1",
            "mov sp, {top}",
            "mov x29, xzr",
            "mov x30, xzr",
            "br {next}",
            top = in(reg) top,
            next = in(reg) next,
            options(noreturn),
        );
    }
}

/// The rest of the boot, on the kernel's stack, from KERNEL_VBASE
extern "C" fn kernel_main_high() -> ! {
    let pc: u64;
    unsafe { asm!("adr {}, .", out(reg) pc, options(nomem, nostack, preserves_flags)) };
    say("[MM] running at ");
    say_hex(pc);
    say(" on the kernel stack\n");

    // The exception vectors (at their high address); a breakpoint as the
    // self-test: the handler sees it and steps over it
    unsafe { exceptions::install() };
    unsafe { asm!("brk #0x5254", options(nomem, nostack)) };
    say("[EXC] vectors installed (VBAR_EL1)\n");

    // The firmware's runtime services move to kernel addresses while its
    // identity map is still there (it runs at physical addresses during
    // SetVirtualAddressMap); `noefi` skips them (PORTING.md A8)
    if cmdline().split(' ').any(|w| w == "noefi") {
        say("[EFI] noefi: no runtime services\n");
    } else {
        say("[EFI] ");
        say(unsafe { rustux::efi::init() });
        say("\n");
    }
    // The previous boot's crash log kept, this boot's started (AI2b R3)
    rustux::pstore::init();
    rustux::efi::report_boot_uri();

    // Nothing low is used any more
    unsafe { mmu::drop_identity_map() };
    say("[MM] firmware identity map dropped (TTBR0 off)\n");

    // The kernel heap (the portable mm::allocator), from contiguous pages
    let pages = HEAP_BYTES / 4096;
    let heap = match pmm::pmm_alloc_contiguous(pages, pmm::PMM_ALLOC_FLAG_KERNEL, 0) {
        Ok(p) => p,
        Err(_) => fatal("no contiguous block for the kernel heap"),
    };
    unsafe { rustux::mm::heap_init_aligned(mmu::phys_to_virt(heap) as usize, HEAP_BYTES) };
    say("[MM] heap: ");
    say_dec((HEAP_BYTES >> 20) as u64);
    say(" MiB\n");

    // The text console on the firmware's framebuffer (rustux::bootfb),
    // mapped non-cacheable into the device window
    let quiet = cmdline().split(' ').any(|w| w == "quiet");
    rustux::bootfb::start_console(|a, n| unsafe { mmu::map_wc(a, n, page) }, quiet);
    self_test();

    // A3: the interrupt controller and the timer
    match unsafe { gic::init(page) } {
        Ok(v) => {
            say("[IRQ] GICv");
            say_dec(v as u64);
            say(", ");
            say_dec(gic::lines() as u64);
            say(" interrupt lines\n");
        }
        Err(e) => fatal(e),
    }
    // A6: devices' message-signalled interrupts
    say("[IRQ] MSI: ");
    say(unsafe { rustux::arch::arm64::msi::init(page) });
    say("\n");
    let intid = unsafe { timer::init() };
    let utc = BOOT_UTC_S.load(Ordering::Relaxed);
    if utc > 0 {
        rustux::arch::arm64::platform::set_boot_utc(utc as i64 * 1_000_000_000);
    }
    say("[TIMER] generic timer at ");
    say_dec(timer::frequency());
    say(" Hz, interrupt ");
    say_dec(intid as u64);
    say(", ");
    say_dec(timer::HZ);
    say(" ticks a second\n");
    rustux::arch::cpu::irq_enable();
    let t0 = timer::now_ns();
    let k0 = timer::ticks();
    while timer::ticks() < k0 + timer::HZ {
        rustux::arch::cpu::wait_for_interrupt();
    }
    let ms = (timer::now_ns() - t0) / 1_000_000;
    let (spurious, unhandled) = gic::counts();
    say(if ms >= 900 && ms <= 1300 { "  ok   " } else { "  FAIL " });
    say("timer: 100 ticks in ");
    say_dec(ms);
    say(" ms by the counter\n");
    say(if unhandled == 0 { "  ok   " } else { "  FAIL " });
    say("interrupts: none without a handler (");
    say_dec(spurious);
    say(" spurious)\n");

    // A4: the other CPUs
    match unsafe { smp::psci_version() } {
        Some((maj, min)) => {
            say("[SMP] PSCI ");
            say_dec(maj as u64);
            say(".");
            say_dec(min as u64);
            say(if unsafe { acpi::psci() } == Some(true) { " (HVC)\n" } else { " (SMC)\n" });
        }
        None => say("[SMP] no PSCI: one CPU\n"),
    }
    let want = unsafe { acpi::madt() }.map_or(1, |m| m.cpus[..m.ncpus].iter().filter(|c| c.enabled).count());
    let ram = RAM.get();
    let n = match unsafe { smp::start_others(&ram.ranges[..ram.n], intid, page) } {
        Ok(n) => n,
        Err(e) => {
            say("[SMP] ");
            say(e);
            say("\n");
            1
        }
    };
    say("[SMP] CPUs online: ");
    say_dec(n as u64);
    say(" of ");
    say_dec(want as u64);
    say("\n");
    // every CPU's own timer ticks
    let before: alloc::vec::Vec<u64> = (0..n as usize).map(|i| smp::CPU_TICKS[i].load(Ordering::Relaxed)).collect();
    let k0 = timer::ticks();
    while timer::ticks() < k0 + timer::HZ * n as u64 / 2 {
        rustux::arch::cpu::wait_for_interrupt();
    }
    let all_tick = (0..n as usize).all(|i| smp::CPU_TICKS[i].load(Ordering::Relaxed) > before[i] + 10);
    say(if n as usize == want { "  ok   " } else { "  FAIL " });
    say("every CPU the MADT lists is online\n");
    say(if all_tick { "  ok   " } else { "  FAIL " });
    say("every CPU's own timer ticks (");
    for i in 0..n as usize {
        if i > 0 {
            say(" ");
        }
        say_dec(smp::CPU_TICKS[i].load(Ordering::Relaxed) - before[i]);
    }
    say(")\n");

    // A5b: user programs. The exception hooks, then four copies of the
    // first test program; every CPU then runs the scheduler.
    exceptions::SVC_HANDLER.store(on_svc as *const () as usize as u64, Ordering::Release);
    exceptions::USER_FAULT.store(on_user_fault as *const () as usize as u64, Ordering::Release);
    exceptions::PREEMPT.store(on_preempt as *const () as usize as u64, Ordering::Release);
    static ELTEST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/eltest.elf"));
    if ELTEST.is_empty() {
        fatal("no test program (clang did not build src/arch/eltest.c)");
    }
    // six copies: more than four CPUs, so threads queue and move between CPUs
    for i in 0..ELTEST_COPIES {
        let name = ["/eltest-0", "/eltest-1", "/eltest-2", "/eltest-3", "/eltest-4", "/eltest-5"][i];
        match rustux::process::launch::spawn_init(name, ELTEST, &rustux::kobj::task::Job::root(), alloc::vec::Vec::new(), rustux::process::launch::ProcArgs::default()) {
            Ok((_, tid)) => {
                say("[USER] started ");
                say(name);
                say(" (thread ");
                say_dec(tid as u64);
                say(")\n");
            }
            Err(_) => fatal("could not start the test program"),
        }
    }
    smp::run_scheduler();
    rustux::process::run::idle_loop()
}

/// The pieces of A2 checked: the heap (a Vec and a Box), page allocation
/// and freeing, the direct map translating back, ACPI through the direct map
fn self_test() {
    extern crate alloc;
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
    let direct_ok = p.map_or(false, |p| unsafe { mmu::translate_kernel(mmu::phys_to_virt(p)) } == Some(p));
    if let Some(p) = p {
        unsafe {
            let va = mmu::phys_to_virt(p) as *mut u64;
            va.write_volatile(0x5254_5558);
        }
        let _ = pmm::pmm_free_page(p);
    }
    let pages_ok = pages_ok && pmm::pmm_count_free_pages() == free0;

    let acpi_ok = unsafe { acpi::table(b"APIC").is_some() };

    for (ok, what) in [
        (heap_ok, "heap: a 10 000-entry Vec and a 5000-byte Box"),
        (pages_ok, "pages: allocated and freed"),
        (direct_ok, "direct map: a page's address translates back"),
        (acpi_ok, "ACPI through the direct map: the MADT found"),
    ] {
        say(if ok { "  ok   " } else { "  FAIL " });
        say(what);
        say("\n");
    }
}

/// `svc #0` from EL0: the portable system call dispatch (number in x8,
/// arguments x0-x5, result in x0), as x86-64's `int 0x80` entry does
/// The boot image (build.rs: the programs of `ARCH=aarch64
/// userspace/build.sh`, files/), page aligned so its pages become a VMO
/// without a copy, as on x86-64
#[repr(C, align(4096))]
struct PageAligned<B: ?Sized>(B);
static BOOT_PAGES: &PageAligned<[u8]> = &PageAligned(*include_bytes!(concat!(env!("OUT_DIR"), "/bootfs-embed.img")));

/// The system image read from a file (bootfs=): physical address and
/// length, whole pages; (0, 0) when none
static BOOTFS_FILE: rustux::sync::BootCell<(u64, usize)> = rustux::sync::BootCell::new((0, 0));

/// Start /bin/init from the boot image with the handles x86-64 gives it
/// (A5c): the root resource, the kernel's input channel, the boot image
fn start_init() {
    // The firmware's boot services memory, now that nothing uses it
    // (rustux::bootmem: the kernel's stack and tables, the identity map
    // gone, the runtime services moved)
    rustux::bootmem::reclaim(cmdline().split(' ').any(|w| w == "bootmem=keep"));
    use rustux::kobj::{KObject, Rights};
    use rustux::process::launch::{self, pa};
    // bootfs= (loaded before ExitBootServices), else the image built in
    let (loaded, loaded_len) = *BOOTFS_FILE.get();
    let image: &[u8] = if loaded != 0 {
        say("[INIT] boot image from bootfs=\n");
        unsafe { core::slice::from_raw_parts(mmu::phys_to_virt(loaded) as *const u8, loaded_len) }
    } else {
        &BOOT_PAGES.0
    };
    if image.is_empty() {
        panic!("no system image: this kernel carries none and bootfs= was not given or not readable");
    }
    // USB keyboards (xHCI over PCI ECAM), polled on CPU 0's tick as on x86-64
    rustux::drivers::usb::init();
    timer::TICK_HOOK.store(on_tick_work as *const () as usize as u64, Ordering::Release);
    let Some(elf) = launch::boot_image_find(image, "bin/init") else {
        say("[INIT] no bin/init in the boot image (ARCH=aarch64 userspace/build.sh)\n");
        return;
    };
    let base = if loaded != 0 { loaded } else { mmu::virt_to_phys(image.as_ptr() as u64) };
    // SAFETY: the image is whole pages (build.rs pads it; a loaded one is
    // whole LOADER_DATA pages the page allocator never hands out), never
    // freed, and only read through the VMO's mappings
    let bootfs = match unsafe { rustux::kobj::Vmo::new_wired(base, image.len() as u64) } {
        Ok(v) => v,
        Err(_) => {
            say("[INIT] no VMO for the boot image\n");
            return;
        }
    };
    let read_only = Rights::BASIC | Rights::READ | Rights::MAP | Rights::GET_PROPERTY;
    let extra = alloc::vec![
        (pa::ROOT_RESOURCE, KObject::Resource(rustux::kobj::interrupt::Resource::root()), Rights(Rights::RESOURCE)),
        (pa::KERNEL_INPUT, KObject::Channel(rustux::drivers::keyboard::take_input_channel()), Rights(Rights::CHANNEL)),
        (pa::VMO_BOOTFS, KObject::Vmo(bootfs), Rights(read_only)),
    ];
    // The command line's words become init's arguments (as on x86-64)
    let mut args = launch::ProcArgs::default();
    args.args.extend_from_slice(b"/bin/init\0");
    args.argc = 1;
    let line = cmdline();
    if !line.is_empty() {
        say("[BOOT] Command line: ");
        say(line);
        say("\n");
    }
    // A test of boot counting (package step E4): an image that fails to
    // start, as a broken one would (with panic=N it restarts), as on x86-64
    if cmdline_value("crash") == Some("boot") {
        panic!("crash=boot on the command line: failing to start, as asked (a test)");
    }
    for word in line.split(' ').filter(|w| !w.is_empty()) {
        args.args.extend_from_slice(word.as_bytes());
        args.args.push(0);
        args.argc += 1;
    }
    match launch::spawn_init("/bin/init", elf, &rustux::kobj::task::Job::root(), extra, args) {
        Ok(_) => {
            say("[INIT] init started\n");
            rustux::drivers::keyboard::start_polling();
        }
        Err(_) => say("[INIT] could not start /bin/init\n"),
    }
}

/// Work on CPU 0's timer tick (in the interrupt, which comes only in user
/// mode or while a CPU idles: no kernel lock is held): the USB keyboards
fn on_tick_work() {
    if smp::cpu_number() == 0 {
        rustux::drivers::keyboard::tick();
    }
}

/// Copies of the EL0 test program started (A5b)
const ELTEST_COPIES: usize = 6;
static ELTEST_EXITS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

fn on_svc(f: &mut exceptions::Frame) {
    use rustux::syscall::{syscall_dispatch, SyscallArgs};
    let num = f.x[8] as u32;
    // process_exec: a new program in this process, started here
    if num == 0x3A {
        match rustux::syscall::task::exec_into(f.x[0] as u32, f.x[1] as u32) {
            Ok(boot) => {
                let (entry, sp) = (f.x[2], f.x[3]);
                f.x = [0; 31];
                f.x[0] = boot as u64;
                f.v = [0; 32];
                f.fpcr = 0;
                f.fpsr = 0;
                f.elr = entry;
                f.sp_el0 = sp;
                f.spsr = 0;
            }
            Err(e) => f.x[0] = rustux::syscall::err_to_ret(e) as u64,
        }
        rustux::process::run::exit_if_killed();
        return;
    }
    // exception_return: the registers of a fault handler's frame
    if num == 0x35 {
        rustux::arch::arm64::uexc::exception_return(f);
        rustux::process::run::exit_if_killed();
        return;
    }
    // the test programs' exits are counted: after the last, /bin/init
    // (only they run until then, so the sixth exit is theirs)
    if num == 0x06 && ELTEST_EXITS.fetch_add(1, Ordering::AcqRel) + 1 == ELTEST_COPIES as u64 {
        say("[USER] all ");
        say_dec(ELTEST_COPIES as u64);
        say(" test programs exited\n");
        start_init();
    }
    let args = SyscallArgs::new(num, [f.x[0] as usize, f.x[1] as usize, f.x[2] as usize, f.x[3] as usize, f.x[4] as usize, f.x[5] as usize]);
    rustux::process::run::syscall_enter(args.number);
    f.x[0] = syscall_dispatch(args) as u64;
    rustux::process::run::syscall_exit();
    rustux::process::run::exit_if_killed();
}

/// Any other exception of a program: a page fault its address space can
/// satisfy (demand paging, copy on write), else the program is ended
fn on_user_fault(f: &mut exceptions::Frame, esr: u64, far: u64) {
    let class = (esr >> 26) & 0x3f;
    let fsc = esr & 0x3f;
    // translation (0b0001xx), access flag (0b0010xx), permission (0b0011xx)
    let paging = (class == 0x24 || class == 0x20) && (4..=15).contains(&fsc);
    let mut oom = false;
    if paging {
        let write = class == 0x24 && esr & (1 << 6) != 0;
        let exec = class == 0x20;
        if let Some((_, t)) = rustux::process::run::current_thread() {
            match t.process.aspace.fault_in(far, write, exec) {
                Ok(()) => return,
                Err(e) => oom = e == rustux::arch::types::RxStatus::ERR_NO_MEMORY,
            }
        }
    }
    // the program's own handler, if it set one (not when memory ran out)
    if !oom && rustux::arch::arm64::uexc::deliver(f, esr, far) {
        return;
    }
    say("[FAULT] user program ");
    if let Some((_, t)) = rustux::process::run::current_thread() {
        say(&t.process.name());
    }
    say(": ");
    say(exceptions::esr_class(esr));
    say(" at ");
    say_hex(f.elr);
    say(", address ");
    say_hex(far);
    // the caller (a jump to 0 is a null function pointer: lr says whose)
    say(", lr ");
    say_hex(f.x[30]);
    say(", sp ");
    say_hex(f.sp_el0);
    say(if oom { " (out of memory)\n" } else { "\n" });
    rustux::process::run::exit_current(rustux::kobj::task::RETCODE_EXCEPTION);
}

/// After an interrupt that came from EL0: the scheduler may switch threads
fn on_preempt(_f: &mut exceptions::Frame) {
    rustux::process::run::yield_now();
    rustux::process::run::exit_if_killed();
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    // Where and why (as on x86-64), then stop, or restart after panic=N
    rustux::arch::cpu::irq_disable();
    struct Out;
    impl core::fmt::Write for Out {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            say(s);
            // Never wait for the console lock here: this CPU may hold it
            rustux::drivers::display::try_write_str(s);
            Ok(())
        }
    }
    use core::fmt::Write;
    rustux::drivers::display::force_show();
    let _ = write!(Out, "\n[PANIC] {}\n", info);
    // The crash log: the message kept for the next boot (AI2b R3)
    rustux::pstore::panic_info(info);
    // panic=N (as Linux's): restart after N seconds, so that the boot
    // manager can try again or fall back to the previous image (package
    // step E4). Without it the CPU stops, the message stays on the screen.
    if let Some(secs) = cmdline_value("panic").and_then(|v| v.parse::<u64>().ok()).filter(|&n| n > 0) {
        let _ = write!(Out, "Restarting in {} s (panic={})\n", secs, secs);
        let end = timer::counter() + secs.min(3600) * timer::frequency();
        while timer::counter() < end {
            core::hint::spin_loop();
        }
        rustux::arch::arm64::platform::reboot();
    }
    rustux::arch::cpu::halt_forever()
}

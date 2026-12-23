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
//! - R2 (2026-12-20): the kernel's own page tables, Sv39 (`mmu`: the
//!   direct map, the device window, the image moved to `KERNEL_VBASE` on
//!   its own stack, the firmware's identity map dropped), user address
//!   spaces sharing the kernel's half; an early trap handler (until the
//!   kernel runs high) that reports a fault and powers off.
//! - R3 (2026-12-20): the trap entry (`trap`: every register saved, the
//!   kernel stack from `sscratch` for traps from U-mode), the tick (Sstc
//!   or SBI TIME), the PLIC (`plic`), checked with a breakpoint, 100
//!   ticks and the UART's interrupt.
//! - R4 (2026-12-20): the other harts (`smp`: SBI HSM), each with its own
//!   tick and PLIC context; IPIs and remote TLB flushes through SBI.
//! - R5 (2026-12-20): U-mode programs: `ecall` to the portable system
//!   call dispatch, page faults to the address space, preemption, the
//!   context switch (`context`); six copies of the first test program
//!   (src/arch/eltest.c) on every hart.
//!
//! Next: /bin/init from the boot image (`ARCH=riscv64
//! userspace/build.sh`), R6 devices (and the AIA's APLIC and IMSIC).

extern crate alloc;
use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicU64, Ordering};
use uefi::prelude::*;
use uefi::table::cfg::ConfigTableEntry;

use rustux::arch::riscv64::{acpi, cpu, fdt, mmu, percpu, platform, plic, sbi, smp, timer, trap, uart};
use rustux::mm::pmm;

/// The device tree's GUID in UEFI's configuration table
const DTB_GUID: uefi::Guid = uefi::guid!("b1b621d5-f19c-41a5-830b-d9152c69aae0");
/// The kernel heap
const HEAP_BYTES: usize = 32 << 20;
/// The boot hart's kernel stack (128 KiB, in the direct map)
const STACK_PAGES: usize = 32;

/// RAM as the firmware's memory map gives it (the direct map's ranges;
/// adjacent ones merged)
const MAX_RAM: usize = 128;
struct Ram {
    ranges: [(u64, u64); MAX_RAM],
    n: usize,
}
static RAM: rustux::sync::BootCell<Ram> = rustux::sync::BootCell::new(Ram { ranges: [(0, 0); MAX_RAM], n: 0 });

fn page() -> Option<u64> {
    pmm::pmm_alloc_kernel_page().ok()
}

// Until R3's trap entry: a trap reports scause, stval and sepc and powers
// off (on whatever stack there is: a report, not a recovery)
global_asm!(
    ".section .text.rx_early_trap, \"ax\"",
    ".balign 4",
    "rx_early_trap:",
    "csrr a0, scause",
    "csrr a1, stval",
    "csrr a2, sepc",
    "call {report}",
    "1: j 1b",
    report = sym early_trap_report,
);

extern "C" fn early_trap_report(cause: u64, tval: u64, epc: u64) -> ! {
    say("\n[TRAP] early trap: scause ");
    say_hex(cause);
    say(", stval ");
    say_hex(tval);
    say(", sepc ");
    say_hex(epc);
    say("\nrustux: FATAL: a trap before the trap handler (R3)\n");
    platform::power_off();
    cpu::halt_forever()
}

/// stvec to the early handler, at the address the code runs at now
fn set_early_trap() {
    unsafe {
        asm!(
            "lla {t}, rx_early_trap",
            "csrw stvec, {t}",
            t = out(reg) _,
            options(nostack, preserves_flags),
        );
    }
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
    // Svpbmt (page memory types): from the ISA string
    mmu::set_svpbmt(fdt::isa_has("svpbmt") || unsafe { acpi::rhct_isa_has("svpbmt") });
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
    // bootfs=PATH: the system image from a file on the volume this kernel
    // was loaded from (rustux::bootfs; docs/BOOT.md "The boot partition");
    // else, a kernel without its image: the one named after this kernel's
    // file, beside it (as on x86-64 and aarch64)
    let found = match cmdline_value("bootfs") {
        Some(path) => rustux::bootfs::load_file(path),
        None if cfg!(feature = "split_image") => rustux::bootfs::load_beside_kernel(),
        None => None,
    };
    if let Some(found) = found {
        unsafe { *BOOTFS_FILE.boot_mut() = found };
    }

    // The firmware's clock, for the wall clock
    if let Ok(t) = uefi::runtime::get_time() {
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

    set_early_trap();

    // The kernel's page tables: Sv39, the direct map of RAM
    let ram = RAM.get();
    if let Err(e) = unsafe { mmu::init(&ram.ranges[..ram.n], page) } {
        fatal(e);
    }
    say("[MM] kernel page tables on (satp: Sv39): RAM mapped at ");
    say_hex(mmu::HHDM_BASE);
    say(" (");
    say_dec(ram.n as u64);
    say(" ranges), devices at ");
    say_hex(mmu::MMIO_BASE);
    say(", Svpbmt ");
    say(if mmu::svpbmt() { "yes" } else { "no" });
    say("\n");

    // The kernel image moves to KERNEL_VBASE
    let delta = match unsafe { mmu::relocate_kernel(page) } {
        Ok(d) => d,
        Err(e) => fatal(e),
    };
    say("[MM] kernel image relocated to ");
    say_hex(mmu::KERNEL_VBASE);
    say("\n");

    // Its own stack, in the direct map, and the jump to the high copy (the
    // address taken PC-relative: the low one, moved by delta)
    let stack = match pmm::pmm_alloc_contiguous(STACK_PAGES, pmm::PMM_ALLOC_FLAG_KERNEL, 0) {
        Ok(p) => p,
        Err(_) => fatal("no pages for the kernel stack"),
    };
    let top = mmu::phys_to_virt(stack) + (STACK_PAGES as u64) * 4096;
    let low: u64;
    unsafe { asm!("lla {}, {f}", out(reg) low, f = sym kernel_main_high, options(nomem, nostack, preserves_flags)) };
    let next = low.wrapping_add(delta);
    unsafe {
        asm!(
            "mv sp, {top}",
            "li ra, 0",
            "li s0, 0",
            "jr {next}",
            top = in(reg) top,
            next = in(reg) next,
            options(noreturn),
        );
    }
}

/// The rest of the boot, on the kernel's stack, from KERNEL_VBASE
extern "C" fn kernel_main_high() -> ! {
    // R3: the trap entry (at its high address)
    unsafe { trap::install() };
    let pc: u64;
    unsafe { asm!("auipc {}, 0", out(reg) pc, options(nomem, nostack, preserves_flags)) };
    say("[MM] running at ");
    say_hex(pc);
    say(" on the kernel stack\n");

    // R8: the firmware's runtime services move to kernel addresses while
    // its identity map is still there (it runs at physical addresses
    // during SetVirtualAddressMap); `noefi` skips them (as on aarch64)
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
    say("[MM] firmware identity map dropped (the user half of satp's root is empty)\n");

    // The kernel heap (the portable mm::allocator), in the direct map
    let pages = HEAP_BYTES / 4096;
    let heap = match pmm::pmm_alloc_contiguous(pages, pmm::PMM_ALLOC_FLAG_KERNEL, 0) {
        Ok(p) => p,
        Err(_) => fatal("no contiguous block for the kernel heap"),
    };
    unsafe { rustux::mm::heap_init_aligned(mmu::phys_to_virt(heap) as usize, HEAP_BYTES) };
    say("[MM] heap: ");
    say_dec((HEAP_BYTES >> 20) as u64);
    say(" MiB at ");
    say_hex(mmu::phys_to_virt(heap));
    say("\n");

    let utc = BOOT_UTC_S.load(Ordering::Relaxed);
    if utc > 0 {
        platform::set_boot_utc(utc as i64 * 1_000_000_000);
    }

    // The text console on the firmware's framebuffer (rustux::bootfb),
    // mapped non-cacheable into the device window
    let quiet = cmdline().split(' ').any(|w| w == "quiet");
    rustux::bootfb::start_console(|a, n| unsafe { mmu::map_wc(a, n, page) }, quiet);
    self_test();
    mmu_self_test(pc);
    traps_and_interrupts();
    other_harts();
    pci_host();

    // R5: user programs. The trap hooks, then six copies of the first
    // test program; every CPU then runs the scheduler.
    trap::SVC_HANDLER.store(on_svc as *const () as usize as u64, Ordering::Release);
    trap::USER_FAULT.store(on_user_fault as *const () as usize as u64, Ordering::Release);
    trap::PREEMPT.store(on_preempt as *const () as usize as u64, Ordering::Release);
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

/// Copies of the U-mode test program started (R5)
const ELTEST_COPIES: usize = 6;
static ELTEST_EXITS: AtomicU64 = AtomicU64::new(0);

/// `ecall` from U-mode: the portable system call dispatch (number in a7,
/// arguments a0-a5, result in a0), as x86-64's `int 0x80` entry does. The
/// return is past the `ecall` (sepc moved first: a fork copies the frame)
fn on_svc(f: &mut trap::Frame) {
    use rustux::syscall::{syscall_dispatch, SyscallArgs};
    f.sepc += 4;
    let num = f.reg(17) as u32;
    // process_exec: a new program in this process, started here
    if num == 0x3A {
        match rustux::syscall::task::exec_into(f.reg(10) as u32, f.reg(11) as u32) {
            Ok(boot) => {
                let (entry, sp) = (f.reg(12), f.reg(13));
                f.x = [0; 31];
                f.f = [0; 32];
                f.fcsr = 0;
                f.set_reg(10, boot as u64);
                f.set_reg(2, sp);
                f.sepc = entry;
            }
            Err(e) => f.set_reg(10, rustux::syscall::err_to_ret(e) as u64),
        }
        rustux::process::run::exit_if_killed();
        return;
    }
    // exception_return: the registers of a fault handler's frame
    if num == 0x35 {
        rustux::arch::riscv64::uexc::exception_return(f);
        rustux::process::run::exit_if_killed();
        return;
    }
    // the test programs' exits are counted: after the last, R5 is done
    // (only they run until then, so the sixth exit is theirs)
    if num == 0x06 && ELTEST_EXITS.fetch_add(1, Ordering::AcqRel) + 1 == ELTEST_COPIES as u64 {
        say("[USER] all ");
        say_dec(ELTEST_COPIES as u64);
        say(" test programs exited\n");
        start_init();
    }
    let args = SyscallArgs::new(num, [f.reg(10) as usize, f.reg(11) as usize, f.reg(12) as usize, f.reg(13) as usize, f.reg(14) as usize, f.reg(15) as usize]);
    rustux::process::run::syscall_enter(args.number);
    let r = syscall_dispatch(args) as u64;
    f.set_reg(10, r);
    rustux::process::run::syscall_exit();
    rustux::process::run::exit_if_killed();
}

/// The boot image built in (build.rs's bootfs-embed.img: whole pages)
#[repr(C, align(4096))]
struct PageAligned<B: ?Sized>(B);
static BOOT_PAGES: &PageAligned<[u8]> = &PageAligned(*include_bytes!(concat!(env!("OUT_DIR"), "/bootfs-embed.img")));

/// The system image read from a file (bootfs=, or beside a split kernel):
/// physical address and length, whole pages; (0, 0) when none
static BOOTFS_FILE: rustux::sync::BootCell<(u64, usize)> = rustux::sync::BootCell::new((0, 0));

/// R6: the PCI host's configuration space (ECAM): ACPI's MCFG, or the
/// device tree's host, for which an MCFG is made (rustux::arch::riscv64::pci)
fn pci_host() {
    use rustux::arch::riscv64::pci;
    let (base, first, last, from) = if let Some((b, f, l)) = pci::init(page) {
        (b, f, l, "device tree")
    } else if let Some(t) = unsafe { acpi::table(b"MCFG") } {
        let rd = |off: u64, n: usize| -> u64 {
            let p = mmu::phys_to_virt(t + off) as *const u8;
            (0..n).rev().fold(0u64, |v, i| (v << 8) | unsafe { core::ptr::read(p.add(i)) } as u64)
        };
        (rd(44, 8), rd(54, 1) as u8, rd(55, 1) as u8, "ACPI MCFG")
    } else {
        say("[PCI] no PCI host (no ECAM in the device tree or ACPI)\n");
        return;
    };
    say("[PCI] ECAM at ");
    say_hex(base + ((first as u64) << 20));
    say(", buses ");
    say_dec(first as u64);
    say("-");
    say_dec(last as u64);
    say(" (");
    say(from);
    say(if from == "device tree" { "; wired interrupts through the PLIC by its interrupt-map)\n" } else { "; no wired interrupts: ACPI's _PRT is not read)\n" });
}

/// R5: /bin/init from the boot image, with the handles x86-64 and arm64
/// give it (the root resource, the kernel input channel, the boot image's
/// VMO) and the command line's words as its arguments. The input channel
/// carries what is typed on the serial terminal (R6; no USB keyboard yet)
fn start_init() {
    // The firmware's boot services memory, now that nothing uses it
    // (rustux::bootmem: the kernel's stack and tables, the identity map
    // gone, the runtime services moved)
    rustux::bootmem::reclaim(cmdline().split(' ').any(|w| w == "bootmem=keep"));
    use rustux::kobj::{KObject, Rights};
    use rustux::process::launch::{self, pa};
    // bootfs= or the image beside the kernel (loaded before
    // ExitBootServices), else the image built in
    let (loaded, loaded_len) = *BOOTFS_FILE.get();
    let image: &[u8] = if loaded != 0 {
        say("[INIT] boot image from bootfs=\n");
        unsafe { core::slice::from_raw_parts(mmu::phys_to_virt(loaded) as *const u8, loaded_len) }
    } else {
        &BOOT_PAGES.0
    };
    if image.is_empty() {
        if cfg!(feature = "split_image") {
            panic!("no system image: this kernel carries none and bootfs= was not given or not readable");
        }
        // (built before ARCH=riscv64 userspace/build.sh: build.rs allows it)
        say("[INIT] this kernel carries no boot image\n");
        return;
    }
    let Some(elf) = launch::boot_image_find(image, "bin/init") else {
        say("[INIT] no bin/init in the boot image (ARCH=riscv64 userspace/build.sh)\n");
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
    // R6: what is typed on the serial terminal, by the UART's interrupt
    match uart::start_input(page) {
        Ok((base, irq)) => {
            say("[INPUT] serial console: UART at ");
            say_hex(base);
            say(", PLIC source ");
            say_dec(irq as u64);
            say(" (its receive interrupt)\n");
        }
        Err(e) => {
            say("[INPUT] no serial console input: ");
            say(e);
            say("\n");
        }
    }
    // USB keyboards (xHCI on PCI), polled on CPU 0's tick as on x86-64
    // and aarch64
    rustux::drivers::usb::init();
    timer::TICK_HOOK.store(on_tick_work as *const () as usize as u64, Ordering::Release);
    let read_only = Rights::BASIC | Rights::READ | Rights::MAP | Rights::GET_PROPERTY;
    let extra = alloc::vec![
        (pa::ROOT_RESOURCE, KObject::Resource(rustux::kobj::interrupt::Resource::root()), Rights(Rights::RESOURCE)),
        (pa::KERNEL_INPUT, KObject::Channel(rustux::drivers::keyboard::take_input_channel()), Rights(Rights::CHANNEL)),
        (pa::VMO_BOOTFS, KObject::Vmo(bootfs), Rights(read_only)),
    ];
    let mut args = launch::ProcArgs::default();
    args.args.extend_from_slice(b"/bin/init\0");
    args.argc = 1;
    // A test of boot counting (package step E4): an image that fails to
    // start, as a broken one would (with panic=N it restarts)
    if cmdline_value("crash") == Some("boot") {
        panic!("crash=boot on the command line: failing to start, as asked (a test)");
    }
    for word in cmdline().split(' ').filter(|w| !w.is_empty()) {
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

/// Work on CPU 0's timer tick (in the interrupt, which comes only in U-mode
/// or while a hart idles: no kernel lock is held): the USB keyboards
fn on_tick_work() {
    if smp::cpu_number() == 0 {
        rustux::drivers::keyboard::tick();
    }
}

/// A program's exception: a page fault its address space may satisfy
/// (demand paging, copy on write), else the program ends
fn on_user_fault(f: &mut trap::Frame, cause: u64, tval: u64) {
    let paging = matches!(cause, trap::EXC_INST_PAGE_FAULT | trap::EXC_LOAD_PAGE_FAULT | trap::EXC_STORE_PAGE_FAULT);
    let (mut oom, mut mapped) = (false, false);
    if paging {
        let write = cause == trap::EXC_STORE_PAGE_FAULT;
        let exec = cause == trap::EXC_INST_PAGE_FAULT;
        if let Some((_, t)) = rustux::process::run::current_thread() {
            match t.process.aspace.fault_in(tval, write, exec) {
                Ok(()) => return,
                Err(e) => {
                    oom = e == rustux::arch::types::RxStatus::ERR_NO_MEMORY;
                    mapped = e == rustux::arch::types::RxStatus::ERR_ACCESS_DENIED;
                }
            }
        }
    }
    // the program's own handler, if it set one (not when memory ran out)
    if !oom && rustux::arch::riscv64::uexc::deliver(f, cause, tval, mapped) {
        return;
    }
    say("[FAULT] user program ");
    if let Some((_, t)) = rustux::process::run::current_thread() {
        say(&t.process.name());
    }
    say(": ");
    say(trap::cause_name(cause));
    say(" at ");
    say_hex(f.sepc);
    say(", address ");
    say_hex(tval);
    // the caller (a jump to 0 is a null function pointer: ra says whose)
    say(", ra ");
    say_hex(f.reg(1));
    say(", sp ");
    say_hex(f.reg(2));
    say(if oom { " (out of memory)\n" } else { "\n" });
    rustux::process::run::exit_current(rustux::kobj::task::RETCODE_EXCEPTION);
}

/// After an interrupt that came from U-mode: the scheduler may switch threads
fn on_preempt(_f: &mut trap::Frame) {
    rustux::process::run::yield_now();
    rustux::process::run::exit_if_killed();
}

/// R3: the trap entry (a breakpoint stepped over, the registers kept),
/// the PLIC and this hart's context, the tick (100 in a second by the
/// counter), a device's interrupt through the PLIC (the UART's)
fn traps_and_interrupts() {
    say("[TRAP] trap entry installed (stvec)\n");
    let bp_ok = trap::self_test_breakpoint();

    // The PLIC: without one (QEMU 8.2's ACPI tables describe none) no
    // device interrupts; drivers poll
    let have_plic = match unsafe { plic::init(page) } {
        Ok(info) => {
            let hart = percpu::get(0).map_or(0, |c| c.apic_id() as u64);
            let context = match unsafe { plic::init_cpu(0, hart, page) } {
                Ok(c) => c,
                Err(e) => fatal(e),
            };
            say("[IRQ] PLIC at ");
            say_hex(info.base);
            say(" (");
            say(info.from);
            say("), ");
            say_dec(info.sources as u64);
            say(" sources; hart ");
            say_dec(hart);
            say(": context ");
            say_dec(context as u64);
            say("\n");
            true
        }
        Err(e) => {
            say("[IRQ] ");
            say(e);
            say(": no device interrupts (drivers poll)\n");
            false
        }
    };

    timer::set_sstc(fdt::isa_has("sstc") || unsafe { acpi::rhct_isa_has("sstc") });
    timer::init_cpu();
    say("[TIMER] ");
    say_dec(timer::HZ);
    say(" ticks a second, armed by ");
    say(if timer::sstc() { "stimecmp (Sstc)" } else { "SBI TIME" });
    say("\n");
    cpu::irq_enable();
    let t0 = timer::now_ns();
    let k0 = timer::ticks();
    while timer::ticks() < k0 + timer::HZ {
        cpu::wait_for_interrupt();
    }
    let ms = (timer::now_ns() - t0) / 1_000_000;

    let uart = if have_plic { uart_interrupt_test() } else { None };
    let (spurious, unhandled) = plic::counts();

    let tick_ok = (900..=1300).contains(&ms);
    say(if bp_ok { "  ok   " } else { "  FAIL " });
    say("a breakpoint: trapped, stepped over, the registers kept\n");
    say(if tick_ok { "  ok   " } else { "  FAIL " });
    say("timer: 100 ticks in ");
    say_dec(ms);
    say(" ms by the counter\n");
    match uart {
        Some((irq, true)) => {
            say("  ok   the UART's interrupt (source ");
            say_dec(irq as u64);
            say(") through the PLIC: claimed and completed\n");
        }
        Some((irq, false)) => {
            say("  FAIL the UART's interrupt (source ");
            say_dec(irq as u64);
            say(") did not come\n");
        }
        None if !have_plic => say("  --   no PLIC: no device interrupt to test\n"),
        None => say("  FAIL no UART found (ns16550a, or ACPI SPCR) for the interrupt test\n"),
    }
    say(if unhandled == 0 { "  ok   " } else { "  FAIL " });
    say("interrupts: none without a handler (");
    say_dec(spurious);
    say(" spurious)\n");
}

/// R4: every hart the firmware lists started; each one's own tick, a
/// software interrupt to each, a remote TLB flush
fn other_harts() {
    let (n, ids) = match fdt::harts() {
        (0, _) => unsafe { acpi::harts() },
        x => x,
    };
    let want = n.min(percpu::MAX_CPUS);
    let ram = RAM.get();
    let online = match unsafe { smp::start_others(&ids[..want], &ram.ranges[..ram.n], page) } {
        Ok(k) => k,
        Err(e) => {
            say("[SMP] ");
            say(e);
            say("\n");
            1
        }
    };
    say("[SMP] CPUs online: ");
    say_dec(online as u64);
    say(" of ");
    say_dec(want as u64);
    say(" (SBI HSM)\n");

    // every CPU's own timer ticks
    let before: alloc::vec::Vec<u64> = (0..online).map(|i| timer::CPU_TICKS[i].load(Ordering::Relaxed)).collect();
    let k0 = timer::ticks();
    while timer::ticks() < k0 + timer::HZ * online as u64 / 2 {
        cpu::wait_for_interrupt();
    }
    let all_tick = (0..online).all(|i| timer::CPU_TICKS[i].load(Ordering::Relaxed) > before[i] + 10);

    // a software interrupt to every other CPU
    let ipi0: alloc::vec::Vec<u64> = (0..online).map(|i| smp::CPU_IPIS[i].load(Ordering::Relaxed)).collect();
    let mut others = 0u32;
    for i in 1..online.min(32) {
        others |= 1 << i;
    }
    smp::wake_cpus(others);
    let end = timer::counter() + timer::frequency() / 10;
    while (1..online).any(|i| smp::CPU_IPIS[i].load(Ordering::Relaxed) == ipi0[i]) && timer::counter() < end {
        core::hint::spin_loop();
    }
    let ipi_ok = (1..online).all(|i| smp::CPU_IPIS[i].load(Ordering::Relaxed) > ipi0[i]);

    // a remote TLB flush, answered
    let fence_ok = sbi::remote_sfence_vma(u64::MAX, u64::MAX) == 0;

    say(if online == want { "  ok   " } else { "  FAIL " });
    say("every hart the firmware lists is online\n");
    say(if all_tick { "  ok   " } else { "  FAIL " });
    say("every CPU's own timer ticks (");
    for i in 0..online {
        if i > 0 {
            say(" ");
        }
        say_dec(timer::CPU_TICKS[i].load(Ordering::Relaxed) - before[i]);
    }
    say(")\n");
    say(if ipi_ok { "  ok   " } else { "  FAIL " });
    say("an IPI to every other CPU (SBI IPI)\n");
    say(if fence_ok { "  ok   " } else { "  FAIL " });
    say("a TLB flush on every hart (SBI RFENCE)\n");
}

static UART_IRQS: AtomicU64 = AtomicU64::new(0);

fn on_uart(_irq: u32) {
    // IIR read (the interrupt's reason), then IER 0: no more
    let _ = uart::read(2);
    uart::write(1, 0);
    UART_IRQS.fetch_add(1, Ordering::AcqRel);
}

/// The 16550 UART's "transmitter empty" interrupt, which comes as soon
/// as it is enabled: (its PLIC source, whether it came within 100 ms)
fn uart_interrupt_test() -> Option<(u32, bool)> {
    let (base, irq, shift, width) = uart::find()?;
    uart::map(base, shift, width, page)?;
    plic::enable(irq, on_uart).ok()?;
    uart::write(1, 0x02);
    let end = timer::counter() + timer::frequency() / 10;
    while UART_IRQS.load(Ordering::Acquire) == 0 && timer::counter() < end {
        cpu::wait_for_interrupt();
    }
    plic::disable(irq);
    Some((irq, UART_IRQS.load(Ordering::Acquire) > 0))
}

/// R2's pieces checked: where the kernel runs, the direct map and the
/// device window (two names for one page), a user address space (its
/// kernel half shared, a page mapped, protected, unmapped, its tables
/// freed), the identity map gone
fn mmu_self_test(pc: u64) {
    let high_ok = pc >= mmu::KERNEL_VBASE;
    let (base, _) = mmu::kernel_image();
    let gone_ok = unsafe { mmu::translate_kernel(base) }.is_none()
        && unsafe { mmu::translate_kernel(mmu::KERNEL_VBASE) } == Some(base);

    // one page, written through the direct map, read through the window
    let mut alias_ok = false;
    if let Some(p) = page() {
        unsafe {
            (mmu::phys_to_virt(p) as *mut u64).write_volatile(0x5232_5f53_7633_39);
            if let Ok(va) = mmu::map_mmio(p, 4096, page) {
                alias_ok = va >= mmu::MMIO_BASE && (va as *const u64).read_volatile() == 0x5232_5f53_7633_39;
            }
        }
    }

    // a user address space
    let free0 = pmm::pmm_count_free_pages();
    let mut user_ok = false;
    unsafe {
        if let (Ok(root), Some(p)) = (mmu::new_user_pml4(page), page()) {
            let va = 0x40_0000u64;
            let rw = mmu::PTE_PRESENT | mmu::PTE_USER | mmu::PTE_WRITABLE | mmu::PTE_NO_EXECUTE;
            let ro = mmu::PTE_PRESENT | mmu::PTE_USER;
            user_ok = mmu::shares_kernel_half(root)
                && mmu::map_4k(root, va, p, rw, page).is_ok()
                && mmu::translate(root, va + 0x123) == Some(p + 0x123)
                && mmu::user_access_ok(root, va, true)
                && mmu::protect_4k(root, va, ro)
                && mmu::user_access_ok(root, va, false)
                && !mmu::user_access_ok(root, va, true)
                && !mmu::user_access_ok(root, va + 4096, false)
                && mmu::map_4k(root, mmu::USER_TOP, p, rw, page).is_err()
                && mmu::unmap_4k(root, va) == Some(p)
                && mmu::translate(root, va).is_none();
            let _ = pmm::pmm_free_page(p);
            mmu::free_user_tables(root, |t| {
                let _ = pmm::pmm_free_page(t);
            });
        }
    }
    let freed_ok = pmm::pmm_count_free_pages() == free0;

    for (ok, what) in [
        (high_ok, "the kernel runs at KERNEL_VBASE"),
        (gone_ok, "the image is mapped high, its load address no more"),
        (alias_ok, "a page through the direct map and the device window"),
        (user_ok, "a user address space: map, protect, unmap (the kernel half shared)"),
        (freed_ok, "a user address space's tables freed"),
    ] {
        say(if ok { "  ok   " } else { "  FAIL " });
        say(what);
        say("\n");
    }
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
    // The crash log: the message kept for the next boot (AI2b R3)
    rustux::pstore::panic_info(info);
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

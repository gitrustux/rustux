//! The x86-64 kernel's boot flow (UEFI entry, GDT/IDT/APIC, the stack
//! switch, interrupt and exception handlers, the framebuffer capture):
//! moved from src/main.rs (2026-12-17, the aarch64 port), which now picks
//! this file or src/arch/arm64/kmain.rs by target.

use uefi::prelude::*;
use core::arch::asm;
use core::ptr::{read_volatile, write_volatile};

use rustux::arch::amd64::{descriptor, idt, apic};
use rustux::drivers::keyboard;

// Note: Global allocator is now in src/mm/allocator.rs (LinkedListAllocator)
// The UEFI allocator is no longer used as the global allocator after exit_boot_services()


/// Initialize the 8042 Keyboard Controller
///
/// This is now a wrapper around the new keyboard::init() function.
/// The keyboard controller must be initialized to generate IRQ1 interrupts.
fn keyboard_controller_init() {
    unsafe {
        debug_print("[KBD] Initializing PS/2 keyboard driver...\n");

        // Use the new keyboard driver module
        keyboard::init();

        debug_print("[KBD] Keyboard driver initialized\n");
    }
}

#[entry]
fn main() -> Status {
    use uefi::system;
    use uefi::cstr16;

    // Simple single message - NO special characters, NO reset
    system::with_stdout(|stdout| {
        let msg = cstr16!("EFI OK");
        let _ = stdout.output_string(msg);
    });

    // The command line first: video= chooses the screen's mode (LB3)
    capture_cmdline();
    // Record the GOP framebuffer while boot services are still available;
    // everything after ExitBootServices draws from the saved values.
    capture_framebuffer();

    // PROGRESS MARKER: Entry point reached (RED framebuffer)
    fb_red();

    if let Some(rsdp) = find_acpi_rsdp() {
        rustux::arch::amd64::smp::set_rsdp(rsdp);
    }
    record_kernel_image();
    capture_bootfs();
    if let Some(st) = uefi::table::system_table_raw() {
        rustux::efi::note_system_table(st.as_ptr() as u64);
    }
    let memory_map = unsafe { uefi::boot::exit_boot_services(None) };
    record_phys_limit(&memory_map);

    // PROGRESS MARKER: ExitBootServices succeeded.
    // UEFI console output is no longer available (uefi::system::with_stdout
    // panics after ExitBootServices), so report on the debug port instead.
    for &b in b"EBS OK\n" {
        qemu_debugcon_write_byte(b);
    }

    // PROGRESS MARKER: ExitBootServices succeeded (GREEN framebuffer)
    fb_green();

    // SILENT BOOT PHASE ENDS: Now safe to enable debug output
    DEBUG_ENABLED.store(true, core::sync::atomic::Ordering::Relaxed);

    kernel_main();
}

fn kernel_main() -> ! {
    // ================================================================
    // PRIMITIVE DEBUG PROOF - Kernel entry executes
    // ================================================================
    // This is the FIRST thing that runs in kernel mode.
    // Uses port 0xE9 which works without framebuffer, stack, or Rust runtime.
    // If you see 'K' in QEMU debug console, kernel entry was reached.
    // ================================================================
    // 'K' then '1' on the debug console
    rustux::arch::cpu::debug_out(b'K');
    rustux::arch::cpu::debug_out(b'1');

    debug_print("╔══════════════════════════════════════════════════════════╗\n");
    debug_print("║  KERNEL MODE - Testing Interrupts                       ║\n");
    debug_print("╚══════════════════════════════════════════════════════════╝\n\n");

    // CRITICAL: Initialize PMM first (needed for stack allocation)
    rustux::init::pmm_init();
    boot_mark(0);

    // No-execute pages, before any page table entry uses bit 63
    if unsafe { rustux::arch::amd64::mm::kernel_map::enable_nx() } {
        debug_print("[VM] No-execute pages enabled\n");
    } else {
        debug_print("[VM] CPU has no NX bit; execute permission not enforced\n");
    }

    // Build the kernel's own page tables (higher-half direct map of physical
    // memory) before anything allocates the kernel stack or heap, so those
    // live at addresses that are valid in every address space.
    unsafe {
        use rustux::arch::amd64::mm::kernel_map;
        match kernel_map::init(|| rustux::mm::pmm::pmm_alloc_kernel_page().ok()) {
            Ok(()) => {
                boot_mark(1);
                debug_print("[VM] Kernel page tables active, physical memory mapped at 0x");
                print_hex(kernel_map::HHDM_BASE);
                debug_print("\n");
                // The firmware's runtime services move to kernel addresses
                // while the boot identity map is still there (step 19)
                if cmdline_has("noefi") {
                    debug_print("[EFI] noefi: no runtime services\n");
                } else {
                    debug_print("[EFI] ");
                    debug_print(rustux::efi::init());
                    debug_print("\n");
                }
                boot_mark(2);
            }
            Err(e) => {
                debug_print("[VM] FATAL: ");
                debug_print(e);
                debug_print("\n");
                loop { rustux::arch::cpu::halt(); }
            }
        }
    }

    // Move the kernel image to the top 2 GiB (KERNEL_VBASE). Code keeps
    // running at the load address until the jump below; from then on
    // nothing returns into the old frames.
    let delta = unsafe {
        use rustux::arch::amd64::mm::kernel_map;
        match kernel_map::relocate_kernel(|| rustux::mm::pmm::pmm_alloc_kernel_page().ok()) {
            Ok(d) => {
                boot_mark(3);
                debug_print("[VM] Kernel image relocated to 0x");
                print_hex(kernel_map::KERNEL_VBASE);
                debug_print("\n");
                d
            }
            Err(e) => {
                debug_print("[VM] FATAL: ");
                debug_print(e);
                debug_print("\n");
                loop { rustux::arch::cpu::halt(); }
            }
        }
    };

    // The continuation's address at the new location. Taken RIP-relative
    // (the code is still at the load address) and moved by the delta.
    let continuation: u64;
    unsafe {
        asm!("lea {}, [rip + {f}]", out(reg) continuation, f = sym kernel_main_on_new_stack, options(nomem, nostack));
    }
    let continuation = continuation.wrapping_add(delta);

    // CRITICAL: Switch to proper kernel stack BEFORE any deep operations
    // The firmware stack is too small and causes corruption during ELF loading.
    // This function does NOT return - it jumps to kernel_main_on_new_stack()
    // in the relocated image.
    unsafe {
        rustux::arch::amd64::init::init_kernel_stack(continuation as usize);
    }
}

/// Continuation of kernel_main() - runs on the new kernel stack
/// This function is jumped to directly by init_kernel_stack(), it is never called normally.
extern "C" fn kernel_main_on_new_stack() -> ! {
    debug_print("[STACK] Now running on new kernel stack!\n");
    {
        let rip: u64;
        unsafe { asm!("lea {}, [rip]", out(reg) rip, options(nomem, nostack)) };
        debug_print("[VM] Running at 0x");
        print_hex(rip);
        debug_print("\n");
    }
    // Pointers the boot code stored at runtime before the move
    rustux::init::after_relocation();
    boot_mark(4);

    // Complete the rest of kernel initialization on the new stack
    debug_print("[INIT] Calling kernel_init_rest()...\n");
    rustux::init::kernel_init_rest();
    debug_print("[INIT] kernel_init_rest() returned!\n");
    boot_mark(5);

    // Setup GDT
    debug_print("[1/5] Setting up GDT...\n");
    unsafe { descriptor::gdt_setup(); }
    debug_print("      ✓ GDT configured\n");

    // Setup IDT
    debug_print("[2/5] Setting up IDT...\n");
    unsafe { descriptor::idt_setup_readonly(); }
    unsafe { install_exception_handlers(); }

    // The kernel's own GDT and IDT are loaded (the firmware's were in low
    // memory); nothing needs the boot identity map any more. Dropping it
    // makes any stray low-address access fault instead of silently working.
    unsafe { rustux::arch::amd64::mm::kernel_map::drop_identity_map(); }
    debug_print("[VM] Boot identity map removed\n");
    debug_print("      ✓ IDT configured\n");
    boot_mark(6);

    // The text console, early: from here on each boot step and any kernel
    // fault are on the screen (unless `quiet`, faults always)
    debug_print("╔══════════════════════════════════════════════════════════╗\n");
    debug_print("║  PHASE 6B: Initializing Display Console                   ║\n");
    debug_print("╚══════════════════════════════════════════════════════════╝\n\n");
    rustux::drivers::display::set_quiet(cmdline_has("quiet"));
    unsafe {
        init_display_console();
    }
    debug_print("      ✓ Display console initialized\n\n");
    boot_step("[boot] Kernel memory, GDT and IDT ready\n");
    log_gops();

    // Install timer handler
    debug_print("[3/5] Installing timer handler...\n");
    unsafe { idt::idt_set_gate(32, timer_handler as u64, 0x08, 0x8E); }
    debug_print("      ✓ Timer handler at vector 32\n");

    // Install keyboard handler
    debug_print("[3.5/5] Installing keyboard handler...\n");
    unsafe { idt::idt_set_gate(33, keyboard_handler as u64, 0x08, 0x8E); }
    debug_print("      ✓ Keyboard handler at vector 33\n");
    // PS/2 mouse (IRQ 12, desktop step F3): for the userspace driver too
    unsafe { idt::idt_set_gate(44, mouse_handler as u64, 0x08, 0x8E); }

    // Install syscall handler (int 0x80). Type 0xEE = present, DPL 3,
    // 64-bit interrupt gate: DPL 3 lets ring-3 code execute `int 0x80`.
    debug_print("[3.6/5] Installing syscall handler...\n");
    unsafe { idt::idt_set_gate(0x80, rustux_int80_entry as u64, 0x08, 0xEE); }
    unsafe { idt::idt_set_gate(rustux::arch::amd64::smp::WAKE_VECTOR, wake_ipi_handler as u64, 0x08, 0x8E); }
    unsafe { idt::idt_set_gate(rustux::arch::amd64::smp::FLUSH_VECTOR, flush_ipi_handler as u64, 0x08, 0x8E); }
    // MSI vectors for userspace drivers (0x40-0x7F)
    rustux::arch::amd64::msi::install();
    debug_print("      ✓ Syscall handler at vector 0x80\n");

    // Initialize APIC
    boot_step("[boot] Local APIC\n");
    unsafe { apic::apic_local_init(); }
    debug_print("      ✓ APIC initialized\n");

    // Configure keyboard IRQ
    boot_step("[boot] I/O APIC\n");
    unsafe { apic::apic_io_init(1, 33); }
    debug_print("      ✓ IRQ1 → Vector 33\n");
    apic::apic_io_init(12, 44);

    // Initialize keyboard controller
    boot_step("[boot] PS/2 controller\n");
    keyboard_controller_init();
    debug_print("      ✓ Keyboard controller initialized\n");

    // Configure timer
    boot_step("[boot] Timer\n");
    // Calibrate the TSC (PIT), then measure the LAPIC timer against it and
    // program a 10 ms periodic tick. The tick drives preemption and wakes
    // processes whose wait deadlines have passed.
    let tsc_hz = rustux::arch::amd64::tsc::x86_calibrate_tsc();
    debug_print("[TSC] ");
    print_hex(tsc_hz);
    debug_print(" Hz\n");
    unsafe {
        let lapic = rustux::arch::amd64::mm::kernel_map::phys_to_virt(0xFEE0_0000) as usize;
        write_volatile((lapic + 0x3E0) as *mut u32, 0x03); // divide by 16
        write_volatile((lapic + 0x320) as *mut u32, 32 | (1 << 16)); // one-shot, masked
        write_volatile((lapic + 0x380) as *mut u32, u32::MAX);
        rustux::arch::amd64::tsc::delay_ms(10);
        let left = read_volatile((lapic + 0x390) as *const u32);
        let per_10ms = match u32::MAX - left {
            0 => 10_000_000, // timer did not count: old fixed value
            n => n,
        };
        write_volatile((lapic + 0x320) as *mut u32, 32 | (1 << 17)); // periodic
        write_volatile((lapic + 0x380) as *mut u32, per_10ms);
        rustux::arch::amd64::smp::set_timer_count(per_10ms);
        debug_print("[TIMER] 10 ms tick = ");
        print_hex(per_10ms as u64);
        debug_print(" LAPIC counts\n");
    }
    debug_print("      ✓ Timer configured\n\n");


    // USB keyboards (xHCI, hubs), after the console so the log is visible.
    // (The TSC was calibrated with the timer.)
    // The IOMMU (AI7b): found always, turned on for the Lab session or
    // iommu=on (devices stay untranslated until one is confined)
    rustux::drivers::iommu::init(cmdline_value("iommu") != Some("off") && (cmdline_has("lab") || cmdline_value("iommu") == Some("on")));

    boot_step("[boot] USB\n");
    rustux::drivers::usb::init();

    // Start init from the boot image
    debug_print("╔══════════════════════════════════════════════════════════╗\n");
    debug_print("║  PHASE 5D: Loading Init Process                         ║\n");
    debug_print("╚══════════════════════════════════════════════════════════╝\n\n");

    unsafe {
        use rustux::process::table::{Process, PROCESS_TABLE};

        // Load bin/init from the boot image into a new process in the root job
        // and hand the CPU to the scheduler; init runs first. The boot
        // context is never resumed.
        // Start the other CPU cores (they park until the scheduler can use
        // them)
        // Wall-clock time from the CMOS real-time clock
        rustux::arch::amd64::platform::init_clock();
        boot_step("[boot] Clock done; starting the other CPUs\n");
        let aps = rustux::arch::amd64::smp::start_aps();
        debug_print("[SMP] ");
        print_hex(1 + aps as u64);
        debug_print(" CPU(s) online\n");
        {
            let mut b = [0u8; 40];
            let n = aps + 1;
            let msg = b"[SMP] CPUs online: ";
            b[..msg.len()].copy_from_slice(msg);
            let mut i = msg.len();
            if n >= 10 { b[i] = b'0' + (n / 10) as u8; i += 1; }
            b[i] = b'0' + (n % 10) as u8;
            b[i + 1] = b'\n';
            rustux::drivers::display::kernel_message(core::str::from_utf8_unchecked(&b[..i + 2]));
        }

        // init gets the root resource (to start drivers), the kernel's
        // input channel (USB keystrokes) and the boot image as a VMO (for
        // the filesystem service) besides the usual bootstrap handles
        use rustux::kobj::{KObject, Rights};
        use rustux::process::launch::{self, pa};
        // The image is page aligned and padded to whole pages (build.rs), so
        // its pages inside the kernel become the VMO as they are: no copy,
        // which saves its size in RAM (18 MB with the commands)
        #[repr(C, align(4096))]
        struct PageAligned<B: ?Sized>(B);
        static BOOT_PAGES: &PageAligned<[u8]> = &PageAligned(*include_bytes!(concat!(env!("OUT_DIR"), "/bootfs.img")));
        // bootfs=PATH on the command line: that file, loaded before
        // ExitBootServices (step 19); else the image built into the kernel
        let (loaded, loaded_len) = *BOOTFS_FILE.get();
        let boot_image: &[u8] = if loaded != 0 {
            debug_print("[INIT] boot image from bootfs=\n");
            core::slice::from_raw_parts(rustux::arch::amd64::mm::kernel_map::phys_to_virt(loaded) as *const u8, loaded_len)
        } else {
            &BOOT_PAGES.0
        };
        let base = if loaded != 0 { loaded } else { rustux::arch::amd64::mm::kernel_map::virt_to_phys(boot_image.as_ptr() as u64) };
        let (kbase, ksize) = rustux::arch::amd64::mm::kernel_map::kernel_image();
        assert!(loaded != 0 || (base >= kbase && base + boot_image.len() as u64 <= kbase + ksize), "boot image outside the kernel image");
        let bootfs = rustux::kobj::Vmo::new_wired(base, boot_image.len() as u64).expect("boot image VMO");
        let read_only = Rights::BASIC | Rights::READ | Rights::MAP | Rights::GET_PROPERTY;
        let extra = alloc::vec![
            (pa::ROOT_RESOURCE, KObject::Resource(rustux::kobj::interrupt::Resource::root()), Rights(Rights::RESOURCE)),
            (pa::KERNEL_INPUT, KObject::Channel(rustux::drivers::keyboard::take_input_channel()), Rights(Rights::CHANNEL)),
            (pa::VMO_BOOTFS, KObject::Vmo(bootfs), Rights(read_only)),
        ];
        let init_elf = launch::boot_image_find(boot_image, "bin/init").expect("bin/init missing from the boot image");
        // The command line's words become init's arguments (as on Linux)
        let mut args = launch::ProcArgs::default();
        args.args.extend_from_slice(b"/bin/init\0");
        args.argc = 1;
        let line = cmdline();
        if !line.is_empty() {
            debug_print("[BOOT] Command line: ");
            debug_print(line);
            debug_print("\n");
        }
        // A test of boot counting (package step E4): an image that fails
        // to start, as a broken one would (with panic=N it restarts)
        if cmdline_value("crash") == Some("boot") {
            panic!("crash=boot on the command line: failing to start, as asked (a test)");
        }
        for word in line.split(' ').filter(|w| !w.is_empty()) {
            args.args.extend_from_slice(word.as_bytes());
            args.args.push(0);
            args.argc += 1;
        }
        match launch::spawn_init("/bin/init", init_elf, &rustux::kobj::task::Job::root(), extra, args) {
            Ok((_, tid)) => {
                rustux::drivers::keyboard::start_polling();
                debug_print("[INIT] init started\n");
                debug_print("╔══════════════════════════════════════════════════════════╗\n");
                debug_print("║  Jumping to Init Process (Userspace)                   ║\n");
                debug_print("╚══════════════════════════════════════════════════════════╝\n\n");
                let _ = tid;
                rustux::process::run::idle_loop();
            }
            Err(_) => {
                debug_print("[INIT] could not start /bin/init\n");
                loop { rustux::arch::cpu::halt(); }
            }
        }

        // Unreachable
        loop { rustux::arch::cpu::halt(); }
    }

    // Enable interrupts
    debug_print("╔══════════════════════════════════════════════════════════╗\n");
    debug_print("║  PHASE 4A: Testing Userspace Execution                  ║\n");
    debug_print("╚══════════════════════════════════════════════════════════╝\n\n");

    rustux::arch::cpu::irq_enable();

    // TEST: Userspace execution (Phase 4A) - MOVED BEFORE exit_boot_services
    // Load and execute the userspace ELF binary
    // NOTE: This is now done in main() before exiting boot services
    // because the UEFI allocator is needed for heap allocations

    debug_print("╔══════════════════════════════════════════════════════════╗\n");
    debug_print("║  Userspace test moved to UEFI mode                   ║\n");
    debug_print("╚══════════════════════════════════════════════════════════╝\n\n");

    // Never reached
    loop { rustux::arch::cpu::halt(); }
}

/// Wake IPI: only makes a halted CPU look for work
pub extern "x86-interrupt" fn wake_ipi_handler(_frame: InterruptFrame) {
    unsafe {
        let lapic = rustux::arch::amd64::mm::kernel_map::phys_to_virt(0xFEE0_0000) as usize;
        write_volatile((lapic + 0xB0) as *mut u32, 0);
    }
}

/// TLB shootdown IPI
pub extern "x86-interrupt" fn flush_ipi_handler(_frame: InterruptFrame) {
    rustux::arch::amd64::smp::service_flush();
    unsafe {
        let lapic = rustux::arch::amd64::mm::kernel_map::phys_to_virt(0xFEE0_0000) as usize;
        write_volatile((lapic + 0xB0) as *mut u32, 0);
    }
}

// Keyboard handler (IRQ1 = Vector 33)
#[no_mangle]
pub extern "x86-interrupt" fn keyboard_handler(_sf: idt::X86Iframe) {
    use rustux::drivers::keyboard;

    unsafe {
        // The PS/2 keyboard belongs to the userspace driver (/bin/ps2kbd):
        // just tell its interrupt object. With no driver bound the byte stays
        // in the 8042 until one starts and reads it.
        rustux::kobj::interrupt::Interrupt::dispatch(1);

        // Debug: show we received an interrupt
        // debug_print("[K]\n");

        // Send EOI to LAPIC (write 0 to EOI register at offset 0xB0)
        let lapic = rustux::arch::amd64::mm::kernel_map::phys_to_virt(0xFEE0_0000) as usize;
        write_volatile((lapic + 0xB0) as *mut u32, 0);
    }
}

// PS/2 mouse (IRQ 12 = vector 44): like the keyboard, for /bin/ps2kbd
#[no_mangle]
pub extern "x86-interrupt" fn mouse_handler(_sf: idt::X86Iframe) {
    unsafe {
        rustux::kobj::interrupt::Interrupt::dispatch(12);
        let lapic = rustux::arch::amd64::mm::kernel_map::phys_to_virt(0xFEE0_0000) as usize;
        write_volatile((lapic + 0xB0) as *mut u32, 0);
    }
}

/// Frame pushed by the CPU on an interrupt (what the x86-interrupt ABI
/// passes to the handler)
#[repr(C)]
pub struct InterruptFrame {
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

// ---------------------------------------------------------------------------
// CPU exceptions (vectors 0-31)
// ---------------------------------------------------------------------------

const EXCEPTION_NAMES: [&str; 21] = [
    "divide error", "debug", "NMI", "breakpoint", "overflow", "bound range",
    "invalid opcode", "device not available", "double fault", "coprocessor overrun",
    "invalid TSS", "segment not present", "stack fault", "general protection",
    "page fault", "reserved", "x87 error", "alignment check", "machine check",
    "SIMD error", "virtualization",
];

/// Report a CPU exception. User-mode faults kill the current process;
/// kernel-mode faults halt the machine.
fn handle_exception(vector: u64, code: Option<u64>, frame: &InterruptFrame) {
    handle_exception_regs(vector, code, frame, None)
}

/// The exceptions a program may handle (rustux::arch::amd64::uexc's
/// stubs): as handle_exception, but a user fault the demand paging does
/// not resolve goes to the program's handler if it has one
#[no_mangle]
extern "sysv64" fn rustux_exception_dispatch(r: &mut rustux::arch::amd64::uexc::ExcRegs) {
    let frame = InterruptFrame { rip: r.rip, cs: r.cs, rflags: r.rflags, rsp: r.rsp, ss: r.ss };
    let code = if matches!(r.vector, 8 | 10 | 11 | 12 | 13 | 14 | 17) { Some(r.error) } else { None };
    handle_exception_regs(r.vector, code, &frame, Some(r));
}

/// The fault handed to the program (W6): its registers and what happened
/// written below its stack (past the red zone), the thread sent to the
/// handler it registered (exception_entry, 0x34) with RDI pointing at
/// them; exception_return (0x35) resumes. Layout (docs/SYSCALL.md):
/// r15 ... rax, rip, rflags, rsp, vector, error, address, 5 spare, then
/// 512 bytes the C library saves the FPU/SSE registers in.
fn deliver_to_program(vector: u64, code: u64, addr: u64, r: &mut rustux::arch::amd64::uexc::ExcRegs) -> bool {
    use core::sync::atomic::Ordering;
    let Some((_, t)) = rustux::process::run::current_thread() else { return false };
    let entry = t.process.exc_entry.load(Ordering::Relaxed);
    // (a fault in the handler, again and again, ends when the stack does)
    if entry == 0 {
        return false;
    }
    const FIXED: usize = 26 * 8;
    const SIZE: usize = FIXED + 512;
    let Some(f) = (r.rsp as usize).checked_sub(128 + SIZE) else { return false };
    let f = f & !15;
    let mut b = [0u8; FIXED];
    let v: [u64; 26] = [
        r.r15, r.r14, r.r13, r.r12, r.r11, r.r10, r.r9, r.r8, r.rbp, r.rdi, r.rsi, r.rdx, r.rcx, r.rbx, r.rax,
        r.rip, r.rflags, r.rsp, vector, code, addr, 0, 0, 0, 0, 0,
    ];
    for (i, x) in v.iter().enumerate() {
        b[i * 8..i * 8 + 8].copy_from_slice(&x.to_le_bytes());
    }
    if rustux::syscall::user::write_bytes(f, &b).is_err() || rustux::syscall::user::check(f, SIZE, true).is_err()
        || rustux::syscall::user::write_u64(f - 8, 0).is_err()
    {
        return false;
    }
    r.rip = entry;
    r.rsp = (f - 8) as u64;
    r.rdi = f as u64;
    // (no single-stepping, string ops forward, no alignment checks)
    r.rflags &= !(0x100 | 0x400 | 0x4_0000);
    true
}

/// exception_return (0x35): the registers in the frame at RDI (changed by
/// the handler, perhaps) become the thread's, where the IRETQ goes back to
fn exception_return(regs: &mut Int80Regs) {
    let f = regs.rdi as usize;
    let Ok(b) = rustux::syscall::user::read_bytes(f, 18 * 8) else {
        regs.rax = rustux::syscall::err_to_ret(rustux::arch::amd64::mm::RxStatus::ERR_INVALID_ARGS) as u64;
        return;
    };
    let v: alloc_free_u64s::U = alloc_free_u64s::read(&b);
    let (rip, rflags, rsp) = (v.0[15], v.0[16], v.0[17]);
    if rip >= 0x0000_8000_0000_0000 || rsp >= 0x0000_8000_0000_0000 {
        regs.rax = rustux::syscall::err_to_ret(rustux::arch::amd64::mm::RxStatus::ERR_INVALID_ARGS) as u64;
        return;
    }
    let x = &v.0;
    regs.r15 = x[0]; regs.r14 = x[1]; regs.r13 = x[2]; regs.r12 = x[3]; regs.r11 = x[4]; regs.r10 = x[5];
    regs.r9 = x[6]; regs.r8 = x[7]; regs.rbp = x[8]; regs.rdi = x[9]; regs.rsi = x[10]; regs.rdx = x[11];
    regs.rcx = x[12]; regs.rbx = x[13]; regs.rax = x[14];
    // The IRETQ frame above the saved registers: RIP, CS, RFLAGS, RSP, SS
    let iret = unsafe { (regs as *mut Int80Regs).add(1) as *mut u64 };
    unsafe {
        iret.write(rip);
        // (the arithmetic flags and direction only; interrupts on)
        iret.add(2).write((rflags & 0xCD5) | 0x202);
        iret.add(3).write(rsp);
    }
}

mod alloc_free_u64s {
    pub struct U(pub [u64; 18]);
    pub fn read(b: &[u8]) -> U {
        let mut u = [0u64; 18];
        for (i, x) in u.iter_mut().enumerate() {
            *x = u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
        }
        U(u)
    }
}

fn handle_exception_regs(vector: u64, code: Option<u64>, frame: &InterruptFrame, regs: Option<&mut rustux::arch::amd64::uexc::ExcRegs>) {
    let cr2 = rustux::arch::cpu::fault_address();
    let name = EXCEPTION_NAMES.get(vector as usize).copied().unwrap_or("exception");
    let user = frame.cs & 3 == 3;
    // Demand paging (step F1): a user page not present yet is committed and
    // mapped, and the instruction runs again. Error code bit 0: present
    // (a protection fault), bit 1: write, bit 4: instruction fetch.
    let mut oom = false;
    if vector == 14 && user {
        let c = code.unwrap_or(0);
        // (not present: demand paging; present and written: a page shared
        // copy-on-write, SV2b)
        if c & 1 == 0 || c & 3 == 3 {
            if let Some((_, t)) = rustux::process::run::current_thread() {
                match t.process.aspace.fault_in(cr2, c & 2 != 0, c & 0x10 != 0) {
                    Ok(()) => return,
                    Err(e) => oom = e == rustux::arch::amd64::mm::RxStatus::ERR_NO_MEMORY,
                }
            }
        }
    }
    // The program's own handler, if it has one (W6)
    if user && !oom {
        if let Some(r) = regs {
            if deliver_to_program(vector, code.unwrap_or(0), if vector == 14 { cr2 } else { 0 }, r) {
                return;
            }
        }
    }
    let pid = rustux::process::table::PROCESS_TABLE.lock().current_pid().unwrap_or(0);

    // Debug port: full detail
    DEBUG_ENABLED.store(true, core::sync::atomic::Ordering::Relaxed);
    debug_print("\n[FAULT] ");
    debug_print(name);
    debug_print(" (vector 0x");
    print_hex(vector);
    debug_print(") in ");
    debug_print(if user { "user mode, pid 0x" } else { "KERNEL mode, pid 0x" });
    print_hex(pid as u64);
    debug_print(" rip=0x");
    print_hex(frame.rip);
    debug_print(" rsp=0x");
    print_hex(frame.rsp);
    if let Some(c) = code {
        debug_print(" error=0x");
        print_hex(c);
    }
    if vector == 14 {
        debug_print(" addr=0x");
        print_hex(cr2);
        if oom {
            debug_print(" (out of memory: no page for it)");
        }
    }
    // Which program: its name and koid (what ps shows)
    if user {
        if let Some((_, t)) = rustux::process::run::current_thread() {
            debug_print(" program=");
            debug_print(&t.process.name());
            debug_print(" koid=");
            print_dec(t.process.koid);
        }
    }
    debug_print("\n");

    // Screen: one line, for kernel faults only. A crashed program is
    // reported by the shell (its output is still queued in the console
    // service, so a line from here would appear before it); the details
    // above go to the debug port (readable with `dmesg` from step 9).
    if !user && rustux::drivers::display::is_initialized() {
        let mut b = [0u8; 96];
        let mut n = 0;
        let mut put = |s: &[u8]| {
            for &c in s {
                if n < b.len() {
                    b[n] = c;
                    n += 1;
                }
            }
        };
        let hex = |v: u64, out: &mut dyn FnMut(&[u8])| {
            let mut d = [0u8; 16];
            for i in 0..16 {
                let x = ((v >> (60 - 4 * i)) & 0xF) as u8;
                d[i] = if x < 10 { b'0' + x } else { b'a' + x - 10 };
            }
            out(&d);
        };
        put(b"\n[");
        put(name.as_bytes());
        put(b": kernel halted] rip=");
        hex(frame.rip, &mut put);
        if vector == 14 {
            put(b" addr=");
            hex(cr2, &mut put);
        }
        if let Some(c) = code {
            put(b" err=");
            hex(c, &mut put);
        }
        put(b"\n");
        rustux::drivers::display::write_str(core::str::from_utf8(&b[..n]).unwrap_or("\n[kernel halted]\n"));
    }

    if user {
        rustux::process::run::exit_current(rustux::kobj::task::RETCODE_EXCEPTION);
    }
    rustux::arch::cpu::halt_forever()
}

macro_rules! exception_handler {
    ($name:ident, $vector:expr) => {
        extern "x86-interrupt" fn $name(frame: InterruptFrame) {
            handle_exception($vector, None, &frame);
        }
    };
    ($name:ident, $vector:expr, error_code) => {
        extern "x86-interrupt" fn $name(frame: InterruptFrame, code: u64) {
            handle_exception($vector, Some(code), &frame);
        }
    };
}

exception_handler!(exc_divide, 0);
exception_handler!(exc_debug, 1);
exception_handler!(exc_nmi, 2);
exception_handler!(exc_breakpoint, 3);
exception_handler!(exc_overflow, 4);
exception_handler!(exc_bound, 5);
exception_handler!(exc_invalid_opcode, 6);
exception_handler!(exc_no_device, 7);
exception_handler!(exc_double_fault, 8, error_code);
exception_handler!(exc_invalid_tss, 10, error_code);
exception_handler!(exc_segment, 11, error_code);
exception_handler!(exc_stack, 12, error_code);
exception_handler!(exc_gp, 13, error_code);
exception_handler!(exc_page_fault, 14, error_code);
exception_handler!(exc_x87, 16);
exception_handler!(exc_alignment, 17, error_code);
exception_handler!(exc_machine_check, 18);
exception_handler!(exc_simd, 19);

/// Install handlers for CPU exceptions 0-19
unsafe fn install_exception_handlers() {
    let handlers: [(u8, u64); 18] = [
        (0, exc_divide as u64),
        (1, exc_debug as u64),
        (2, exc_nmi as u64),
        (3, exc_breakpoint as u64),
        (4, exc_overflow as u64),
        (5, exc_bound as u64),
        (6, exc_invalid_opcode as u64),
        (7, exc_no_device as u64),
        (8, exc_double_fault as u64),
        (10, exc_invalid_tss as u64),
        (11, exc_segment as u64),
        (12, exc_stack as u64),
        (13, exc_gp as u64),
        (14, exc_page_fault as u64),
        (16, exc_x87 as u64),
        (17, exc_alignment as u64),
        (18, exc_machine_check as u64),
        (19, exc_simd as u64),
    ];
    for (vector, handler) in handlers {
        idt::idt_set_gate(vector, handler, 0x08, 0x8E);
    }
    // Those a program may handle: entries that keep every register (W6)
    for (vector, handler) in rustux::arch::amd64::uexc::stubs() {
        // (int3 may be used from user mode: a breakpoint, SIGTRAP)
        idt::idt_set_gate(vector, handler, 0x08, if vector == 3 { 0xEE } else { 0x8E });
    }
}

// Timer handler (Vector 32)
#[no_mangle]
pub extern "x86-interrupt" fn timer_handler(frame: InterruptFrame) {
    // From user mode the thread may be switched out (and resumed on another
    // CPU): keep its FPU/SSE registers on its own kernel stack meanwhile
    let from_user = frame.cs & 3 == 3;
    let mut fx = rustux::arch::cpu::FpuArea::new();
    if from_user {
        fx.save();
    }
    unsafe {
        // Report the first tick only (test-qemu.sh looks for it); a line per
        // tick at 100 Hz just floods the debug port
        static TICKS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
        if TICKS.fetch_add(1, core::sync::atomic::Ordering::Relaxed) == 0 {
            for &b in b"[TICK]\n" {
                rustux::klog::put(b);
            }
        }
        let lapic = rustux::arch::amd64::mm::kernel_map::phys_to_virt(0xFEE0_0000) as usize;
        write_volatile((lapic + 0xB0) as *mut u32, 0);
    }
    // USB keyboards (polled) -> kernel input channel; CPU 0 only
    if rustux::arch::amd64::percpu::this().index == 0 {
        rustux::drivers::keyboard::tick();
        // the IOMMU's event log, about once a second
        static N: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
        if N.fetch_add(1, core::sync::atomic::Ordering::Relaxed) % 100 == 50 {
            rustux::drivers::iommu::tick();
        }
    }
    // Preempt only user mode: kernel code may hold spin locks that the next
    // process would need.
    if frame.cs & 3 == 3 {
        rustux::process::run::yield_now();
        // A thread killed while it was preempted exits instead of
        // returning to user mode
        rustux::process::run::exit_if_killed();
    }
    if from_user {
        fx.restore();
    }
}

// int 0x80 system call entry
//
// ABI: syscall number in RAX, arguments in RDI, RSI, RDX, R10, R8, R9
// (the System V order documented in docs/SYSCALL.md);
// result returned in RAX. The CPU pushes SS/RSP/RFLAGS/CS/RIP (switching to
// TSS.RSP0 when coming from ring 3); the stub saves every general register,
// calls the Rust dispatcher with a pointer to them, and restores them with
// RAX replaced by the result. The gate is an interrupt gate (type 0xE), so
// the call runs with interrupts off; a call that blocks switches threads,
// and a CPU with nothing to run takes interrupts in its idle wait (`sti;
// hlt; cli`). The timer's work (the keyboard poll) relies on this: it never
// interrupts kernel code holding a lock.
core::arch::global_asm!(
    ".global rustux_int80_entry",
    "rustux_int80_entry:",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "cld",
    // 5 CPU-pushed + 15 saved qwords keep RSP 16-byte aligned. The user's
    // FPU/SSE registers are saved below them: kernel code uses SSE too, and
    // the thread may be switched out and resumed on another CPU.
    "mov rdi, rsp",
    "sub rsp, 512",
    "fxsave64 [rsp]",
    // Interrupts stay disabled in the kernel (see process::run)
    "call rustux_int80_dispatch",
    "fxrstor64 [rsp]",
    "add rsp, 512",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop r11",
    "pop r10",
    "pop r9",
    "pop r8",
    "pop rbp",
    "pop rdi",
    "pop rsi",
    "pop rdx",
    "pop rcx",
    "pop rbx",
    "pop rax",
    "iretq",
);

extern "C" {
    fn rustux_int80_entry();
}

/// Registers saved by `rustux_int80_entry` (lowest address first)
#[repr(C)]
struct Int80Regs {
    r15: u64, r14: u64, r13: u64, r12: u64, r11: u64, r10: u64, r9: u64, r8: u64,
    rbp: u64, rdi: u64, rsi: u64, rdx: u64, rcx: u64, rbx: u64, rax: u64,
}

#[no_mangle]
extern "sysv64" fn rustux_int80_dispatch(regs: &mut Int80Regs) {
    use rustux::syscall::{SyscallArgs, syscall_dispatch};

    // process_exec (SV2b): a new program in this process, started here
    if regs.rax as u32 == 0x3A {
        match rustux::syscall::task::exec_into(regs.rdi as u32, regs.rsi as u32) {
            Ok(boot) => {
                let (entry, sp) = (regs.rdx, regs.r10);
                *regs = Int80Regs { r15: 0, r14: 0, r13: 0, r12: 0, r11: 0, r10: 0, r9: 0, r8: 0, rbp: 0, rdi: boot as u64, rsi: 0, rdx: 0, rcx: 0, rbx: 0, rax: 0 };
                let iret = unsafe { (regs as *mut Int80Regs).add(1) as *mut u64 };
                unsafe {
                    iret.write(entry);
                    iret.add(2).write(0x202);
                    iret.add(3).write(sp);
                }
            }
            Err(e) => regs.rax = rustux::syscall::err_to_ret(e) as u64,
        }
        rustux::process::run::exit_if_killed();
        return;
    }
    // exception_return (W6) changes the registers the IRETQ restores
    if regs.rax as u32 == 0x35 {
        exception_return(regs);
        rustux::process::run::exit_if_killed();
        return;
    }
    let args = SyscallArgs::new(
        regs.rax as u32,
        [
            regs.rdi as usize,
            regs.rsi as usize,
            regs.rdx as usize,
            regs.r10 as usize,
            regs.r8 as usize,
            regs.r9 as usize,
        ],
    );
    // (noted per thread for `threads`: 2026-12-10, DG1)
    rustux::process::run::syscall_enter(args.number);
    regs.rax = syscall_dispatch(args) as u64;
    rustux::process::run::syscall_exit();
    // A killed thread exits instead of returning to user mode
    rustux::process::run::exit_if_killed();
}

fn find_acpi_rsdp() -> Option<u64> {
    use uefi::table::cfg::ConfigTableEntry;
    let mut result = None;
    uefi::system::with_config_table(|slice| {
        for entry in slice {
            if entry.guid == ConfigTableEntry::ACPI2_GUID && !entry.address.is_null() {
                result = Some(entry.address as u64);
                break;
            }
        }
    });
    result
}

/// Framebuffer information saved from GOP before ExitBootServices
struct FbInfo {
    addr: u64,
    size: u64,      // bytes
    width: usize,   // visible pixels
    height: usize,
    stride: usize,  // pixels per scan line (>= width)
    /// true when byte 0 of a pixel is blue (UEFI PixelBlueGreenRedReserved)
    blue_first: bool,
}

/// Set once while boot services run; read-only afterwards
static FB: rustux::sync::BootCell<FbInfo> = rustux::sync::BootCell::new(FbInfo {
    addr: 0, size: 0, width: 0, height: 0, stride: 0, blue_first: true,
});

/// Query GOP once, while boot services are active, and save the
/// framebuffer address, geometry and pixel layout.
fn capture_framebuffer() {
    use uefi::boot;
    use uefi::proto::console::gop::{GraphicsOutput, PixelFormat as GopFormat};

    let Ok(handle) = boot::get_handle_for_protocol::<GraphicsOutput>() else {
        return;
    };
    choose_mode(handle);
    survey_gops(handle);
    let Ok(mut gop) = boot::open_protocol_exclusive::<GraphicsOutput>(handle) else {
        return;
    };
    let mode = gop.current_mode_info();
    let blue_first = match mode.pixel_format() {
        GopFormat::Bgr => true,
        GopFormat::Rgb => false,
        // A bit mask that is one of the two byte orders
        GopFormat::Bitmask => match mode.pixel_bitmask() {
            Some(m) if (m.red, m.green, m.blue) == (0xFF0000, 0xFF00, 0xFF) => true,
            Some(m) if (m.red, m.green, m.blue) == (0xFF, 0xFF00, 0xFF0000) => false,
            // Other masks (16-bit, 10-bit colour): neither the console
            // nor the display service draws them yet
            _ => return,
        },
        // BltOnly: no linear framebuffer to draw to
        _ => return,
    };
    let (width, height) = mode.resolution();
    let mut fb = gop.frame_buffer();
    // Boot, one CPU
    unsafe {
        *FB.boot_mut() = FbInfo {
            addr: fb.as_mut_ptr() as u64,
            size: fb.size() as u64,
            width,
            height,
            stride: mode.stride(),
            blue_first,
        };
    }
    // For the display service (DESKTOP.md step F2)
    let (red, blue) = if blue_first { (0xFF0000, 0xFF) } else { (0xFF, 0xFF0000) };
    rustux::kobj::display::set_boot_framebuffer(rustux::kobj::display::BootFb {
        addr: fb.as_mut_ptr() as u64,
        size: fb.size() as u64,
        width: width as u32,
        height: height as u32,
        stride: mode.stride() as u32,
        red,
        green: 0xFF00,
        blue,
    });
}

// ---- the screen's mode (2026-12-10, LB3) ----
//
// The firmware often leaves its graphics output at a small mode (the
// laptop: 1024x768 of 5 offered) though the screen has a resolution of
// its own. Before the framebuffer is recorded, the kernel picks a mode:
//   video=keep       the firmware's, as before
//   video=WxH        that one, if the output offers it
//   video=max        the largest it offers
//   (nothing)        the screen's own, from its EDID (the firmware's EDID
//                    Active or Discovered protocol: the first detailed
//                    timing is the preferred mode), if offered; without an
//                    EDID the firmware's is kept
// Logged with the outputs ("[gop] mode ..."). The boot menu's editor
// (e) can add video=keep if a mode ever shows nothing.

#[repr(C)]
struct EdidRaw {
    size: u32,
    edid: *const u8,
}

#[repr(transparent)]
#[uefi::proto::unsafe_protocol("bd8c1056-9f36-44ec-92a8-a6337f817986")]
struct EdidActive(EdidRaw);

#[repr(transparent)]
#[uefi::proto::unsafe_protocol("1c0c34f6-d380-41fa-a049-8ad06c1a66aa")]
struct EdidDiscovered(EdidRaw);

/// Why the mode is what it is (logged later): the firmware's mode, the
/// one chosen, the reason
#[derive(Clone, Copy)]
struct ModeNote {
    from: (u32, u32),
    to: (u32, u32),
    edid: (u32, u32),
    why: u8,
}
const WHY_KEPT_NO_EDID: u8 = 0;
const WHY_EDID: u8 = 1;
const WHY_ASKED: u8 = 2;
const WHY_MAX: u8 = 3;
const WHY_KEEP: u8 = 4;
const WHY_ALREADY: u8 = 5;
const WHY_NOT_OFFERED: u8 = 6;
const WHY_SET_FAILED: u8 = 7;

static MODE_NOTE: rustux::sync::BootCell<Option<ModeNote>> = rustux::sync::BootCell::new(None);

/// The screen's preferred resolution from an EDID block
fn edid_preferred(e: &[u8]) -> Option<(u32, u32)> {
    if e.len() < 128 || e[0..8] != [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0] {
        return None;
    }
    let d = &e[54..72];
    if d[0] == 0 && d[1] == 0 {
        return None; // not a detailed timing
    }
    let w = d[2] as u32 | ((d[4] as u32 >> 4) << 8);
    let h = d[5] as u32 | ((d[7] as u32 >> 4) << 8);
    if w < 320 || h < 200 {
        return None;
    }
    Some((w, h))
}

fn edid_of(handle: uefi::Handle) -> Option<(u32, u32)> {
    use uefi::boot::{self, OpenProtocolAttributes, OpenProtocolParams};
    let params = || OpenProtocolParams { handle, agent: boot::image_handle(), controller: None };
    let read = |r: &EdidRaw| {
        if r.edid.is_null() || r.size < 128 {
            return None;
        }
        // The firmware's buffer, valid while boot services run
        edid_preferred(unsafe { core::slice::from_raw_parts(r.edid, r.size as usize) })
    };
    if let Ok(p) = unsafe { boot::open_protocol::<EdidActive>(params(), OpenProtocolAttributes::GetProtocol) } {
        if let Some(r) = read(&p.0) {
            return Some(r);
        }
    }
    if let Ok(p) = unsafe { boot::open_protocol::<EdidDiscovered>(params(), OpenProtocolAttributes::GetProtocol) } {
        if let Some(r) = read(&p.0) {
            return Some(r);
        }
    }
    None
}

fn choose_mode(handle: uefi::Handle) {
    use uefi::boot;
    use uefi::proto::console::gop::{GraphicsOutput, PixelFormat as GopFormat};
    let asked = cmdline_value("video");
    let edid = edid_of(handle);
    let Ok(mut gop) = boot::open_protocol_exclusive::<GraphicsOutput>(handle) else {
        return;
    };
    let cur = gop.current_mode_info().resolution();
    let cur = (cur.0 as u32, cur.1 as u32);
    let mut note = ModeNote { from: cur, to: cur, edid: edid.unwrap_or((0, 0)), why: WHY_KEPT_NO_EDID };
    let usable = |f: GopFormat| matches!(f, GopFormat::Rgb | GopFormat::Bgr | GopFormat::Bitmask);
    let want: Option<(u32, u32)> = match asked {
        Some("keep") => {
            note.why = WHY_KEEP;
            None
        }
        Some("max") => {
            note.why = WHY_MAX;
            gop.modes()
                .filter(|m| usable(m.info().pixel_format()))
                .map(|m| (m.info().resolution().0 as u32, m.info().resolution().1 as u32))
                .max_by_key(|&(w, h)| w as u64 * h as u64)
        }
        Some(v) => {
            note.why = WHY_ASKED;
            v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        }
        None => {
            if edid.is_some() {
                note.why = WHY_EDID;
            }
            edid
        }
    };
    if let Some(w) = want {
        if w == cur {
            if note.why == WHY_EDID {
                note.why = WHY_ALREADY;
            }
        } else {
            let found = gop.modes().find(|m| usable(m.info().pixel_format()) && (m.info().resolution().0 as u32, m.info().resolution().1 as u32) == w);
            match found {
                Some(m) => match gop.set_mode(&m) {
                    Ok(()) => note.to = w,
                    Err(_) => note.why = WHY_SET_FAILED,
                },
                None => {
                    note.to = cur;
                    note.edid = w;
                    note.why = WHY_NOT_OFFERED;
                }
            }
        }
    }
    // Boot, one CPU
    unsafe { *MODE_NOTE.boot_mut() = Some(note) };
}

/// One graphics output the firmware offers
#[derive(Clone, Copy)]
struct GopSeen {
    width: u32,
    height: u32,
    fb: u64,
    size: u64,
    modes: u32,
    /// It has a device path (a real output, not the console splitter's)
    physical: bool,
    /// The one the kernel draws on
    used: bool,
}

const GOP_NONE: GopSeen = GopSeen { width: 0, height: 0, fb: 0, size: 0, modes: 0, physical: false, used: false };

/// Every graphics output the firmware offers, logged at boot (2026-11-26:
/// the desktop PC shows only one of its two monitors). A second output
/// with a framebuffer of its own could be a second head; one the firmware
/// did not light needs a display driver for the card.
static GOPS: rustux::sync::BootCell<([GopSeen; 8], usize)> = rustux::sync::BootCell::new(([GOP_NONE; 8], 0));

fn survey_gops(used: uefi::Handle) {
    use uefi::boot::{self, OpenProtocolAttributes, OpenProtocolParams, SearchType};
    use uefi::proto::console::gop::GraphicsOutput;
    use uefi::proto::device_path::DevicePath;
    use uefi::Identify;
    let Ok(handles) = boot::locate_handle_buffer(SearchType::ByProtocol(&GraphicsOutput::GUID)) else {
        return;
    };
    // Boot, one CPU
    let (list, n) = unsafe { GOPS.boot_mut() };
    for &h in handles.iter() {
        if *n >= list.len() {
            break;
        }
        let params = OpenProtocolParams { handle: h, agent: boot::image_handle(), controller: None };
        // Looked at, not taken: the console splitter holds them
        let Ok(mut gop) = (unsafe { boot::open_protocol::<GraphicsOutput>(params, OpenProtocolAttributes::GetProtocol) }) else {
            continue;
        };
        let mode = gop.current_mode_info();
        let (w, hh) = mode.resolution();
        let modes = gop.modes().count() as u32;
        // A Blt-only output has no framebuffer (the uefi crate panics if
        // asked for one): recorded with none
        let (fb, size) = if mode.pixel_format() == uefi::proto::console::gop::PixelFormat::BltOnly {
            (0, 0)
        } else {
            let mut fb = gop.frame_buffer();
            (fb.as_mut_ptr() as u64, fb.size() as u64)
        };
        let params = OpenProtocolParams { handle: h, agent: boot::image_handle(), controller: None };
        let physical = unsafe { boot::open_protocol::<DevicePath>(params, OpenProtocolAttributes::GetProtocol) }.is_ok();
        list[*n] = GopSeen { width: w as u32, height: hh as u32, fb, size, modes, physical, used: h == used };
        *n += 1;
    }
}

/// A line of text in a buffer on the stack
struct Line {
    buf: [u8; 160],
    len: usize,
}

impl core::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for &b in s.as_bytes() {
            if self.len < self.buf.len() {
                self.buf[self.len] = b;
                self.len += 1;
            }
        }
        Ok(())
    }
}

/// The graphics outputs the firmware offered, into the kernel log (dmesg)
fn log_gops() {
    use core::fmt::Write;
    let (list, n) = GOPS.get();
    let mut l = Line { buf: [0; 160], len: 0 };
    let _ = write!(l, "[gop] {} graphics output{} from the firmware\n", n, if *n == 1 { "" } else { "s" });
    debug_print(core::str::from_utf8(&l.buf[..l.len]).unwrap_or(""));
    for (k, g) in list.iter().take(*n).enumerate() {
        let mut l = Line { buf: [0; 160], len: 0 };
        let _ = write!(
            l,
            "[gop] #{}: {}x{}, framebuffer {:#x} ({} KiB), {} modes{}{}\n",
            k,
            g.width,
            g.height,
            g.fb,
            g.size / 1024,
            g.modes,
            if g.physical { ", an output" } else { ", the console's" },
            if g.used { ", used" } else { "" }
        );
        debug_print(core::str::from_utf8(&l.buf[..l.len]).unwrap_or(""));
    }
    if let Some(m) = *MODE_NOTE.get() {
        let mut l = Line { buf: [0; 160], len: 0 };
        let (fw, fh) = m.from;
        let (tw, th) = m.to;
        let (ew, eh) = m.edid;
        let _ = match m.why {
            WHY_EDID => write!(l, "[gop] mode {}x{}, the screen's own (its EDID); the firmware had {}x{}\n", tw, th, fw, fh),
            WHY_ALREADY => write!(l, "[gop] mode {}x{}: already the screen's own (its EDID)\n", tw, th),
            WHY_ASKED => write!(l, "[gop] mode {}x{} (video= on the command line); the firmware had {}x{}\n", tw, th, fw, fh),
            WHY_MAX => write!(l, "[gop] mode {}x{}, the largest offered (video=max); the firmware had {}x{}\n", tw, th, fw, fh),
            WHY_KEEP => write!(l, "[gop] mode {}x{}: the firmware's (video=keep)\n", tw, th),
            WHY_NOT_OFFERED => write!(l, "[gop] mode {}x{} kept: {}x{} is not among the modes offered\n", tw, th, ew, eh),
            WHY_SET_FAILED => write!(l, "[gop] mode {}x{} kept: the firmware refused to switch\n", tw, th),
            _ => write!(l, "[gop] mode {}x{}: the firmware's (no EDID from the screen; video=max or video=WxH to choose)\n", tw, th),
        };
        debug_print(core::str::from_utf8(&l.buf[..l.len]).unwrap_or(""));
    }
}

/// The kernel command line (step 15): the UEFI load options (a boot
/// manager's entry), or else the first line of `\EFI\BOOT\cmdline.txt` on
/// the partition the kernel was loaded from (a USB stick, QEMU). Printable
/// ASCII only; at most 511 bytes. Kept in a static buffer: the UEFI
/// allocator is gone after ExitBootServices.
static CMDLINE: rustux::sync::BootCell<([u8; 512], usize)> = rustux::sync::BootCell::new(([0; 512], 0));

fn cmdline() -> &'static str {
    let (buf, len) = CMDLINE.get();
    core::str::from_utf8(&buf[..*len]).unwrap_or("")
}

fn set_cmdline(text: &[u8]) -> bool {
    // A shell may pass the program's own name first ("bootx64.efi root=...")
    let mut words = text.split(|&b| b == b' ').filter(|w| !w.is_empty()).peekable();
    if let Some(first) = words.peek() {
        if first.len() >= 4 && first[first.len() - 4..].eq_ignore_ascii_case(b".efi") {
            words.next();
        }
    }
    let mut n = 0usize;
    // Written once, before ExitBootServices, while only this CPU runs
    let (buf, len) = unsafe { CMDLINE.boot_mut() };
    {
        for w in words {
            if n + w.len() + 1 > buf.len() - 1 {
                break;
            }
            if n > 0 {
                buf[n] = b' ';
                n += 1;
            }
            buf[n..n + w.len()].copy_from_slice(w);
            n += w.len();
        }
        *len = n;
    }
    n > 0
}

/// Whether the command line has `word` (alone, or as `word=...`)
fn cmdline_has(word: &str) -> bool {
    cmdline().split(' ').any(|w| w == word)
}

/// The value of `key=` on the command line
fn cmdline_value(key: &str) -> Option<&'static str> {
    cmdline().split(' ').find_map(|w| w.strip_prefix(key).and_then(|r| r.strip_prefix('=')))
}

/// A boot image from the EFI partition (`bootfs=\EFI\Rustica\bootfs.img`):
/// physical address (page aligned, padded with zeros) and length
static BOOTFS_FILE: rustux::sync::BootCell<(u64, usize)> = rustux::sync::BootCell::new((0, 0));

fn capture_bootfs() {
    use uefi::boot::{self, AllocateType, MemoryType};
    use uefi::proto::media::file::{File, FileAttribute, FileInfo, FileMode};
    let Some(path) = cmdline_value("bootfs") else { return };
    let mut wide = [0u16; 260];
    let mut n = 0;
    for b in path.bytes() {
        if n == wide.len() - 1 {
            return;
        }
        wide[n] = if b == b'/' { b'\\' as u16 } else { b as u16 };
        n += 1;
    }
    let Ok(name) = uefi::CStr16::from_u16_with_nul(&wide[..n + 1]) else { return };
    let Ok(mut sfs) = boot::get_image_file_system(boot::image_handle()) else { return };
    let Ok(mut root) = sfs.open_volume() else { return };
    let Ok(handle) = root.open(name, FileMode::Read, FileAttribute::empty()) else { return };
    let Some(mut file) = handle.into_regular_file() else { return };
    let mut info_buf = [0u8; 512];
    let Ok(info) = file.get_info::<FileInfo>(&mut info_buf) else { return };
    let size = info.file_size() as usize;
    if size == 0 {
        return;
    }
    let pages = (size + 4095) / 4096;
    // LOADER_DATA: the kernel's PMM leaves it alone
    let Ok(mem) = boot::allocate_pages(AllocateType::AnyPages, MemoryType::LOADER_DATA, pages) else { return };
    let buf = unsafe { core::slice::from_raw_parts_mut(mem.as_ptr(), pages * 4096) };
    buf.fill(0);
    let mut got = 0;
    while got < size {
        match file.read(&mut buf[got..size]) {
            Ok(0) | Err(_) => break,
            Ok(k) => got += k,
        }
    }
    if got == size {
        unsafe { *BOOTFS_FILE.boot_mut() = (mem.as_ptr() as u64, pages * 4096) };
    }
}

fn printable(text: &[u8]) -> bool {
    !text.is_empty() && text.iter().all(|&b| (0x20..0x7f).contains(&b))
}

// No heap here: the kernel's allocator does not exist yet
fn capture_cmdline() {
    use uefi::boot;
    use uefi::proto::loaded_image::LoadedImage;
    use uefi::proto::media::file::{File, FileAttribute, FileMode};

    let mut text = [0u8; 512];
    if let Ok(image) = boot::open_protocol_exclusive::<LoadedImage>(boot::image_handle()) {
        if let Ok(opts) = image.load_options_as_cstr16() {
            let mut n = 0;
            for c in opts.iter() {
                if n == text.len() {
                    break;
                }
                let u = u16::from(*c);
                text[n] = if u < 0x80 { u as u8 } else { 0 };
                n += 1;
            }
            if printable(&text[..n]) && set_cmdline(&text[..n]) {
                return;
            }
        }
    }
    let Ok(mut sfs) = boot::get_image_file_system(boot::image_handle()) else { return };
    let Ok(mut root) = sfs.open_volume() else { return };
    let Ok(handle) = root.open(uefi::cstr16!("\\EFI\\BOOT\\cmdline.txt"), FileMode::Read, FileAttribute::empty()) else { return };
    let Some(mut file) = handle.into_regular_file() else { return };
    let Ok(n) = file.read(&mut text) else { return };
    let mut len = 0;
    while len < n && text[len] != b'\n' && text[len] != b'\r' {
        if text[len] == b'\t' {
            text[len] = b' ';
        }
        len += 1;
    }
    if printable(&text[..len]) {
        set_cmdline(&text[..len]);
    }
}

/// Record where UEFI loaded this image, so user address spaces can keep the
/// kernel mapped (call before ExitBootServices).
fn record_kernel_image() {
    use uefi::boot;
    use uefi::proto::loaded_image::LoadedImage;

    if let Ok(image) = boot::open_protocol_exclusive::<LoadedImage>(boot::image_handle()) {
        let (base, size) = image.info();
        rustux::arch::amd64::mm::kernel_map::set_kernel_image(base as u64, size);
    }
}

/// Record what the kernel needs from the UEFI memory map:
/// - the highest physical address (RAM and MMIO) and the framebuffer, so
///   the direct map covers all of it;
/// - every free (`EfiConventionalMemory`) region, for the PMM.
///
/// Boot services code/data is not reclaimed yet: the firmware stack the
/// kernel is still running on lives there until the stack switch.
fn record_phys_limit(map: &impl uefi::mem::memory_map::MemoryMap) {
    use rustux::arch::amd64::mm::kernel_map::note_phys_limit;
    use uefi::mem::memory_map::MemoryType;
    for desc in map.entries() {
        rustux::efi::note_descriptor(desc);
        note_phys_limit(desc.phys_start + desc.page_count * 4096);
        if desc.ty == MemoryType::CONVENTIONAL {
            rustux::mm::pmm::note_usable_memory(desc.phys_start, desc.page_count);
        }
        // Everything but device memory counts as RAM: physical VMOs
        // (drivers) may not cover it. Firmware marks some device memory
        // (PCI ECAM, chipset registers) as reserved, so reserved is not RAM.
        if desc.ty != MemoryType::MMIO && desc.ty != MemoryType::MMIO_PORT_SPACE && desc.ty != MemoryType::RESERVED {
            rustux::mm::pmm::note_ram(desc.phys_start, desc.page_count);
        }
    }
    // Two pages below 1 MiB for starting the other CPUs, before the PMM
    // hands memory out
    rustux::arch::amd64::smp::reserve_low_memory();
    unsafe {
        if FB.get().addr != 0 {
            note_phys_limit(FB.get().addr + FB.get().size);
        }
    }
}

/// Fill the visible screen with one colour (32 bits per pixel).
/// Works before and after ExitBootServices; does nothing without a framebuffer.
fn fill_screen(r: u8, g: u8, b: u8) {
    unsafe {
        if FB.get().addr == 0 {
            return;
        }
        let pixel: u32 = if FB.get().blue_first {
            (b as u32) | ((g as u32) << 8) | ((r as u32) << 16)
        } else {
            (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
        };
        let Some(base) = fb_base() else { return };
        let base = base as *mut u32;
        let limit = FB.get().size as usize / 4;
        for y in 0..FB.get().height {
            for x in 0..FB.get().width {
                let i = y * FB.get().stride + x;
                if i < limit {
                    write_volatile(base.add(i), pixel);
                }
            }
        }
    }
}

/// Where the kernel draws the framebuffer: its physical address while the
/// firmware's identity map is in use, then the direct map, or, for a
/// framebuffer above the direct map (a graphics card's large BAR, as AMD's
/// with Resizable BAR), a mapping of its own in the device window
fn fb_base() -> Option<u64> {
    use core::sync::atomic::{AtomicU64, Ordering};
    use rustux::arch::amd64::mm::kernel_map;
    static MAPPED: AtomicU64 = AtomicU64::new(0);
    let (addr, size) = unsafe { (FB.get().addr, FB.get().size) };
    if addr == 0 {
        return None;
    }
    if !kernel_map::hhdm_ready() {
        return Some(addr);
    }
    if addr + size <= kernel_map::direct_map_end() {
        return Some(kernel_map::phys_to_virt(addr));
    }
    let m = MAPPED.load(Ordering::Acquire);
    if m != 0 {
        return Some(m);
    }
    match unsafe { kernel_map::map_mmio(addr, size, || rustux::mm::pmm::pmm_alloc_kernel_page().ok()) } {
        Ok(v) => {
            MAPPED.store(v, Ordering::Release);
            Some(v)
        }
        Err(_) => None,
    }
}

/// Early boot progress, before the text console: a white segment per
/// step along the top of the green screen, so that a computer that stops
/// there shows how far it got (12 segments, see the calls)
fn boot_mark(step: usize) {
    unsafe {
        if FB.get().addr == 0 || rustux::drivers::display::is_initialized() {
            return;
        }
        let Some(base) = fb_base() else { return };
        let base = base as *mut u32;
        let (w, stride) = (FB.get().width, FB.get().stride);
        let seg = w / 12;
        let limit = FB.get().size as usize / 4;
        for y in 8..40usize.min(FB.get().height) {
            for x in step * seg + 4..(step + 1) * seg - 4 {
                let i = y * stride + x;
                if x < w && i < limit {
                    write_volatile(base.add(i), 0x00FF_FFFF);
                }
            }
        }
    }
}

/// A boot step: in the kernel log, and on the screen unless `quiet`
fn boot_step(s: &str) {
    debug_print(s);
    rustux::drivers::display::kernel_message(s);
}

/// Fill framebuffer red - EFI entry point reached
fn fb_red() {
    fill_screen(0xFF, 0x00, 0x00);
}

/// Fill framebuffer green - ExitBootServices succeeded
fn fb_green() {
    fill_screen(0x00, 0xFF, 0x00);
}

/// Fill framebuffer blue - CR3 load succeeded (works after ExitBootServices)
#[no_mangle]
pub extern "C" fn fb_blue() {
    fill_screen(0x00, 0x00, 0xFF);
}

/// Get framebuffer address (for use after ExitBootServices)
pub fn get_framebuffer_addr() -> u64 {
    unsafe { FB.get().addr }
}

/// Get the framebuffer size (for passing to userspace)
pub fn get_framebuffer_size() -> u64 {
    unsafe { FB.get().size }
}

/// Get the framebuffer width (for display console)
pub fn get_framebuffer_width() -> usize {
    unsafe { FB.get().width }
}

/// Get the framebuffer height (for display console)
pub fn get_framebuffer_height() -> usize {
    unsafe { FB.get().height }
}

/// Initialize the display console
///
/// This function should be called after fb_green() to initialize
/// the text console using the framebuffer information.
pub unsafe fn init_display_console() {
    use rustux::drivers::display::{Framebuffer, PixelFormat, init as display_init};

    if FB.get().addr == 0 {
        debug_print("[DISPLAY] No framebuffer available, skipping console init\n");
        return;
    }

    // GOP framebuffers are 32 bits per pixel; rows are `stride` pixels apart.
    // The display driver's PixelFormat::RGB stores blue in byte 0 (UEFI Bgr).
    let bpp = 32;
    let pitch = FB.get().stride * 4;
    let format = if FB.get().blue_first { PixelFormat::RGB } else { PixelFormat::BGR };

    // Draw through the direct map so the console also works while a user
    // address space is active (e.g. during sys_write).
    let Some(base) = fb_base() else {
        debug_print("[DISPLAY] Framebuffer cannot be mapped, skipping console init\n");
        return;
    };
    let framebuffer = Framebuffer::new(
        base,
        FB.get().width,
        FB.get().height,
        pitch,
        bpp,
        format,
    );

    display_init(framebuffer);

    debug_print("[DISPLAY] Text console initialized\n");
    debug_print("[DISPLAY] Resolution: ");
    print_hex(FB.get().width as u64);
    debug_print("x");
    print_hex(FB.get().height as u64);
    debug_print("\n");
}

/// Fill framebuffer yellow - Process exited
/// Works after ExitBootServices
pub extern "C" fn fb_yellow() {
    fill_screen(0xFF, 0xFF, 0x00);
}

const QEMU_DEBUGCON_PORT: u16 = 0xE9;

fn qemu_debugcon_write_byte(b: u8) {
    unsafe {
        rustux::klog::put(b);
    }
}

// UEFI-safe debug functions (no-op before exit_boot_services)
static DEBUG_ENABLED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[inline(always)]
fn debug_print(s: &str) {
    if !DEBUG_ENABLED.load(core::sync::atomic::Ordering::Relaxed) {
        return;
    }
    for &b in s.as_bytes() {
        unsafe { rustux::klog::put(b); }
    }
}

#[inline(always)]
fn print_dec(n: u64) {
    let mut d = [0u8; 20];
    let mut i = d.len();
    let mut n = n;
    loop {
        i -= 1;
        d[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    debug_print(core::str::from_utf8(&d[i..]).unwrap_or("?"));
}

fn print_hex(n: u64) {
    if !DEBUG_ENABLED.load(core::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let mut digits = [0u8; 16];
    let mut i = 0;
    let mut n = n;
    loop {
        let d = (n & 0xF) as u8;
        digits[i] = if d < 10 { b'0' + d } else { b'a' + d - 10 };
        n >>= 4;
        i += 1;
        if n == 0 { break; }
    }
    while i > 0 {
        i -= 1;
        unsafe { rustux::klog::put(digits[i]); }
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    // Report where and why, then stop this CPU for good
    rustux::arch::cpu::irq_disable();
    struct Out;
    impl core::fmt::Write for Out {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            rustux::kobj::debugcon(s);
            // Never wait for the console lock here: this CPU may hold it
            rustux::drivers::display::try_write_str(s);
            Ok(())
        }
    }
    use core::fmt::Write;
    // The text console comes back even if the display service has the screen
    rustux::drivers::display::force_show();
    let _ = write!(Out, "\n[PANIC] {}\n", info);
    // panic=N (as Linux's): restart after N seconds, so that the boot
    // manager can try again or fall back to the previous image (package
    // step E4). Without it the CPU stops, the message stays on the screen.
    if let Some(secs) = cmdline_value("panic").and_then(|v| v.parse::<u64>().ok()).filter(|&n| n > 0) {
        let _ = write!(Out, "Restarting in {} s (panic={})\n", secs, secs);
        rustux::arch::amd64::tsc::delay_ms(secs.min(3600) * 1000);
        rustux::arch::amd64::platform::reboot();
    }
    rustux::arch::cpu::halt_forever()
}
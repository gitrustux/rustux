// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! System information, clocks and power. Signatures are in
//! docs/SYSCALL.md.

use super::driver::{require_resource, require_resource_kind};
use super::object::{ret, R};
use super::{user, SyscallArgs, SyscallRet};
use crate::arch::types::RxStatus;
use crate::arch::platform;
use core::sync::atomic::Ordering;

/// Clocks for clock_get
pub const CLOCK_MONOTONIC: u32 = 0;
pub const CLOCK_UTC: u32 = 1;

/// Kernel name, version and build (for `uname`)
pub const VERSION: &str = concat!("Rustux ", env!("CARGO_PKG_VERSION"), " (", env!("RUSTUX_BUILD_INFO"), ") x86_64");

/// clock_get(clock_id) — ns: monotonic since power-on (0) or UTC since
/// 1970 (1, from the real-time clock at boot)
pub fn sys_clock_get(args: SyscallArgs) -> SyscallRet {
    match args.arg_u32(0) {
        CLOCK_MONOTONIC => crate::kobj::now_ns() as SyscallRet,
        CLOCK_UTC => platform::utc_now() as SyscallRet,
        _ => super::err_to_ret(RxStatus::ERR_INVALID_ARGS),
    }
}

/// clock_set_utc(resource, utc_ns, flags, rtc_secs) — set the wall clock
/// (root resource); with flags bit 0 (CLOCK_SET_RTC) the hardware clock
/// too, to `rtc_secs` (seconds since 1970 in the clock's own zone: UTC, or
/// local time, which init knows). ERR_NOT_SUPPORTED, the wall clock set,
/// where the hardware clock cannot be written (aarch64, riscv64);
/// ERR_OUT_OF_RANGE for a year it cannot hold (2000-2399)
pub fn sys_clock_set_utc(args: SyscallArgs) -> SyscallRet {
    let (res, utc, flags, rtc) = (args.arg_u32(0), args.arg_i64(1), args.arg(2), args.arg_i64(3));
    ret((|| {
        require_resource(res)?;
        if utc < 0 || flags & !1 != 0 || (flags & 1 != 0 && rtc < 0) {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        platform::set_utc(utc);
        if flags & 1 != 0 {
            if !platform::rtc_writable() {
                return Err(RxStatus::ERR_NOT_SUPPORTED);
            }
            if !platform::rtc_write(rtc) {
                return Err(RxStatus::ERR_OUT_OF_RANGE);
            }
        }
        Ok(0)
    })())
}

/// system_get_version(*buf, len) — the version string, NUL-terminated;
/// returns its length
pub fn sys_system_get_version(args: SyscallArgs) -> SyscallRet {
    let (buf, len) = (args.arg(0), args.arg(1));
    ret((|| {
        let v = VERSION.as_bytes();
        if len < v.len() + 1 {
            return Err(RxStatus::ERR_BUFFER_TOO_SMALL);
        }
        user::write_bytes(buf, v)?;
        user::write_bytes(buf + v.len(), &[0])?;
        Ok(v.len())
    })())
}

/// system_get_firmware(*buf, len, *actual) — the firmware's names as
/// `key=value` lines (`smbios.rs`; FoxLabs AI1): as much as fits, the
/// whole length in `actual`. Anyone may ask: nothing in it names this
/// machine (no serial numbers or UUIDs)
pub fn sys_system_get_firmware(args: SyscallArgs) -> SyscallRet {
    let (buf, len, actual) = (args.arg(0), args.arg(1), args.arg(2));
    ret((|| {
        let t = crate::smbios::text();
        let n = t.len().min(len);
        if n > 0 {
            user::write_bytes(buf, &t[..n])?;
        }
        if actual != 0 {
            user::write_u64(actual, t.len() as u64)?;
        }
        Ok(n)
    })())
}

/// system_get_stats(*buf, len) — `rx_system_stats_t`: memory, CPUs,
/// uptime, idle time; then the number of CPUs and each one's idle time
pub fn sys_system_get_stats(args: SyscallArgs) -> SyscallRet {
    let (buf, len) = (args.arg(0), args.arg(1));
    ret((|| -> R<usize> {
        use crate::arch::percpu;
        let page = 4096u64;
        let total = crate::mm::pmm::pmm_count_total_pages() * page;
        let free = crate::mm::pmm::pmm_count_free_pages() * page;
        let mut idle = 0u64;
        for c in percpu::all() {
            idle += c.idle_ns.load(Ordering::Relaxed);
        }
        let (cols, rows) = crate::drivers::display::size();
        let fields: [u64; 11] = [
            total,
            free,
            platform::boot_ns(),
            crate::kobj::now_ns().saturating_sub(platform::boot_ns()),
            percpu::online_count() as u64,
            idle,
            crate::process::table::PROCESS_TABLE.lock().count() as u64,
            cols as u64,
            rows as u64,
            // The kernel heap (DESKTOP.md step F6: free shows it)
            crate::mm::allocator::heap_size() as u64,
            crate::mm::allocator::heap_usage() as u64,
        ];
        let mut bytes: alloc::vec::Vec<u8> = fields.iter().flat_map(|v| v.to_le_bytes()).collect();
        // Then (0.2.61, System Monitor's per-core graphs) how many CPUs
        // follow and each one's idle time, in the order they started (at
        // most 64); a shorter buffer gets the fields above as before
        let cpus: alloc::vec::Vec<u64> = percpu::all().iter().filter(|c| c.is_online()).take(64).map(|c| c.idle_ns.load(Ordering::Relaxed)).collect();
        bytes.extend_from_slice(&(cpus.len() as u64).to_le_bytes());
        for v in &cpus {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        // Programs built before the console size was added pass 7 fields
        if len < 7 * 8 {
            return Err(RxStatus::ERR_BUFFER_TOO_SMALL);
        }
        let n = core::cmp::min(len, bytes.len()) / 8 * 8;
        user::write_bytes(buf, &bytes[..n])?;
        Ok(0)
    })())
}

/// Commands for system_powerctl
pub const POWER_REBOOT: u32 = 1;
pub const POWER_OFF: u32 = 2;
/// A deliberate kernel panic: the crash log's test (AI2b R3; `reboot
/// --test-panic`)
pub const POWER_TEST_PANIC: u32 = 3;

/// system_powerctl(resource, cmd) — restart (1), power off (2) or a test
/// panic (3); needs
/// the root or the power resource. Returns only if power-off failed.
pub fn sys_system_powerctl(args: SyscallArgs) -> SyscallRet {
    let (res, cmd) = (args.arg_u32(0), args.arg_u32(1));
    ret((|| {
        require_resource_kind(res, Some(crate::kobj::interrupt::kind::POWER))?;
        match cmd {
            POWER_REBOOT => {
                crate::klog::write(b"[POWER] restarting\n");
                #[cfg(feature = "uefi")]
                crate::pstore::clean();
                platform::reboot()
            }
            POWER_OFF => {
                crate::klog::write(b"[POWER] powering off\n");
                #[cfg(feature = "uefi")]
                crate::pstore::clean();
                platform::power_off();
                crate::klog::write(b"[POWER] ACPI power-off did not work\n");
                Err(RxStatus::ERR_NOT_SUPPORTED)
            }
            POWER_TEST_PANIC => {
                crate::klog::write(b"[POWER] a test panic, as asked\n");
                panic!("a test panic (system_powerctl 3: the crash log's test)")
            }
            _ => Err(RxStatus::ERR_INVALID_ARGS),
        }
    })())
}

/// The argument block of efi_variable (`rx_efi_var_t` in <rustux/syscalls.h>)
#[repr(C)]
#[derive(Clone, Copy)]
struct EfiVarArg {
    guid: [u8; 16],
    attributes: u32,
    name_len: u32, // u16 units: GET/SET the name with its NUL; NEXT the buffer's room
    name: u64,
    data: u64,
    data_len: u64, // GET: in the room, out the size (or the size needed)
}

pub const EFI_VAR_GET: u32 = 0;
pub const EFI_VAR_SET: u32 = 1;
pub const EFI_VAR_NEXT: u32 = 2;

/// efi_variable(op, *rx_efi_var_t) — the firmware's variables (step 19):
/// GET (anyone), SET (root; no data deletes), NEXT (anyone: name and guid
/// become the next variable's; "" starts). NOT_SUPPORTED without runtime
/// services (`noefi`, or not booted through UEFI); BUFFER_TOO_SMALL with
/// the size needed in data_len (GET) or name_len (NEXT).
pub fn sys_efi_variable(args: SyscallArgs) -> SyscallRet {
    let (op, ptr) = (args.arg_u32(0), args.arg(1));
    ret((|| -> R<usize> {
        #[cfg(not(feature = "uefi"))]
        {
            let _ = (op, ptr);
            return Err(RxStatus::ERR_NOT_SUPPORTED);
        }
        #[cfg(feature = "uefi")]
        {
            let raw = user::read_bytes(ptr, core::mem::size_of::<EfiVarArg>())?;
            let mut a: EfiVarArg = unsafe { core::ptr::read_unaligned(raw.as_ptr() as *const EfiVarArg) };
            if a.name_len == 0 || a.name_len > 1024 || a.data_len > 64 * 1024 {
                return Err(RxStatus::ERR_INVALID_ARGS);
            }
            let nb = user::read_bytes(a.name as usize, a.name_len as usize * 2)?;
            let mut name: alloc::vec::Vec<u16> = nb.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let write_back = |a: &EfiVarArg| -> R<()> {
                let bytes = unsafe { core::slice::from_raw_parts(a as *const EfiVarArg as *const u8, core::mem::size_of::<EfiVarArg>()) };
                user::write_bytes(ptr, bytes)
            };
            match op {
                EFI_VAR_GET => {
                    let mut buf = alloc::vec![0u8; a.data_len as usize];
                    match crate::efi::get(&name, a.guid, &mut buf) {
                        Ok((attrs, n)) => {
                            user::write_bytes(a.data as usize, &buf[..n])?;
                            a.attributes = attrs;
                            a.data_len = n as u64;
                            write_back(&a)?;
                            Ok(0)
                        }
                        Err((e, need)) => {
                            if e == RxStatus::ERR_BUFFER_TOO_SMALL {
                                a.data_len = need as u64;
                                write_back(&a)?;
                            }
                            Err(e)
                        }
                    }
                }
                EFI_VAR_SET => {
                    if !super::object::current_process()?.creds.lock().is_root() {
                        return Err(RxStatus::ERR_ACCESS_DENIED);
                    }
                    let data = user::read_bytes(a.data as usize, a.data_len as usize)?;
                    crate::efi::set(&name, a.guid, a.attributes, &data).map(|_| 0)
                }
                EFI_VAR_NEXT => {
                    let mut guid = a.guid;
                    match crate::efi::next(&mut name, &mut guid) {
                        Ok(()) => {
                            let len = name.iter().position(|&c| c == 0).map_or(name.len(), |p| p + 1);
                            let out: alloc::vec::Vec<u8> = name[..len].iter().flat_map(|c| c.to_le_bytes()).collect();
                            user::write_bytes(a.name as usize, &out)?;
                            a.guid = guid;
                            write_back(&a)?;
                            Ok(0)
                        }
                        Err(e) => Err(e),
                    }
                }
                _ => Err(RxStatus::ERR_INVALID_ARGS),
            }
        }
    })())
}

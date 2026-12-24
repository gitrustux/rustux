// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Driver syscalls: interrupt objects and I/O port access. Both need the
//! root resource handle, which only `init` gets from the kernel.

use super::object::{current_process, install, lookup, ret, R};
use super::{user, SyscallArgs, SyscallRet};
use crate::arch::cpu::IO_MAP_BYTES;
use crate::arch::types::RxStatus;
use crate::kobj::interrupt::Interrupt;
use crate::kobj::{KObject, Rights};
use alloc::sync::Arc;

/// Check that `h` is the root resource (or, with `also`, a resource of
/// that kind) with WRITE
pub fn require_resource_kind(h: u32, also: Option<u32>) -> R<()> {
    let (obj, rights) = lookup(h, 0)?;
    let KObject::Resource(r) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
    if !rights.has(Rights::WRITE) {
        return Err(RxStatus::ERR_ACCESS_DENIED);
    }
    if r.kind != crate::kobj::interrupt::kind::ROOT && Some(r.kind) != also {
        return Err(RxStatus::ERR_ACCESS_DENIED);
    }
    Ok(())
}

/// Check that `h` is the root resource with WRITE
pub fn require_resource(h: u32) -> R<()> {
    require_resource_kind(h, None)
}

/// Check that `h` allows ports [port, port+len): the root resource, or an
/// IOPORT resource covering them
fn require_ports(h: u32, port: u64, len: u64) -> R<()> {
    let (obj, rights) = lookup(h, 0)?;
    let KObject::Resource(r) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
    if !rights.has(Rights::WRITE) {
        return Err(RxStatus::ERR_ACCESS_DENIED);
    }
    match r.kind {
        crate::kobj::interrupt::kind::ROOT => Ok(()),
        crate::kobj::interrupt::kind::IOPORT if port >= r.base && port + len <= r.base + r.size => Ok(()),
        _ => Err(RxStatus::ERR_ACCESS_DENIED),
    }
}

fn interrupt_of(h: u32, right: u32) -> R<Arc<Interrupt>> {
    let (obj, rights) = lookup(h, 0)?;
    let KObject::Interrupt(i) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
    if !rights.has(right) {
        return Err(RxStatus::ERR_ACCESS_DENIED);
    }
    Ok(i)
}

/// Option of debuglog_create: a read-only handle for the kernel log
/// (needs no resource), as Zircon's ZX_LOG_FLAG_READABLE
pub const LOG_FLAG_READABLE: usize = 0x4000_0000;
/// Option of debuglog_create: what is written also goes into the kernel
/// log (devmgr's handles for its drivers' output)
pub const LOG_FLAG_RING: usize = 0x1;
/// Option of debuglog_read: the previous boot's log (the crash log, AI2b R3)
pub const LOG_READ_PREVIOUS: usize = 0x1;
/// debuglog_write's option: into the log and the debug port, not on the
/// screen (devmgr, for drivers' output: 0.3.0)
pub const LOG_WRITE_NO_SCREEN: usize = 0x1;

/// debuglog_create(resource, options, *out) — a debug log handle: for
/// writing (needs the root resource) or, with LOG_FLAG_READABLE, for
/// reading the kernel log (anyone)
pub fn sys_debuglog_create(args: SyscallArgs) -> SyscallRet {
    let (res, options, out) = (args.arg_u32(0), args.arg(1), args.arg(2));
    ret((|| {
        let rights = match options {
            0 | LOG_FLAG_RING => {
                require_resource(res)?;
                Rights::LOG
            }
            LOG_FLAG_READABLE => Rights::BASIC | Rights::READ,
            _ => return Err(RxStatus::ERR_INVALID_ARGS),
        };
        user::check(out, 4, true)?;
        let v = install(KObject::DebugLog(crate::kobj::debuglog::DebugLog::with_ring(options == LOG_FLAG_RING)), rights)?;
        user::write_u32(out, v)?;
        Ok(0)
    })())
}

/// debuglog_write(handle, options, *buf, len) — print `len` bytes (at most
/// 4096) on the kernel console; with LOG_WRITE_NO_SCREEN not on the screen
pub fn sys_debuglog_write(args: SyscallArgs) -> SyscallRet {
    let (h, options, buf, len) = (args.arg_u32(0), args.arg(1), args.arg(2), args.arg(3));
    ret((|| {
        let (obj, rights) = lookup(h, 0)?;
        let KObject::DebugLog(log) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
        if !rights.has(Rights::WRITE) {
            return Err(RxStatus::ERR_ACCESS_DENIED);
        }
        if options & !LOG_WRITE_NO_SCREEN != 0 || len > crate::kobj::debuglog::MAX_WRITE {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let bytes = user::read_bytes(buf, len)?;
        log.write_to(&bytes, options & LOG_WRITE_NO_SCREEN == 0);
        Ok(0)
    })())
}

/// debuglog_read(handle, options, *buf, len) — kernel log bytes not read
/// yet through this handle (from the oldest kept, 64 KiB); SHOULD_WAIT when
/// there are none. Returns the count. Option 1 (LOG_READ_PREVIOUS): the
/// previous boot's log, kept by the crash log (`pstore`), from its start
/// (give 64 KiB of room); NOT_FOUND if there is none.
pub fn sys_debuglog_read(args: SyscallArgs) -> SyscallRet {
    let (h, options, buf, len) = (args.arg_u32(0), args.arg(1), args.arg(2), args.arg(3));
    ret((|| {
        let (obj, rights) = lookup(h, 0)?;
        let KObject::DebugLog(log) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
        if !rights.has(Rights::READ) {
            return Err(RxStatus::ERR_ACCESS_DENIED);
        }
        if options == LOG_READ_PREVIOUS {
            user::check(buf, len, true)?;
            let mut tmp = alloc::vec![0u8; len.min(crate::klog::RING)];
            #[cfg(feature = "uefi")]
            let got = crate::pstore::previous(&mut tmp);
            #[cfg(not(feature = "uefi"))]
            let got: Option<usize> = None;
            let n = got.ok_or(RxStatus::ERR_NOT_FOUND)?;
            user::write_bytes(buf, &tmp[..n])?;
            return Ok(n);
        }
        if options != 0 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        user::check(buf, len, true)?;
        let mut tmp = alloc::vec![0u8; len.min(crate::klog::RING)];
        let n = log.read(&mut tmp);
        if n == 0 {
            return Err(RxStatus::ERR_SHOULD_WAIT);
        }
        user::write_bytes(buf, &tmp[..n])?;
        Ok(n)
    })())
}

/// resource_create(parent, kind, *out, base, size) — a narrower resource
/// from the root resource: POWER (1), or IOPORT (2) for ports
/// [base, base+size)
pub fn sys_resource_create(args: SyscallArgs) -> SyscallRet {
    let (parent, kind, out) = (args.arg_u32(0), args.arg_u32(1), args.arg(2));
    let (base, size) = (args.arg_u64(3), args.arg_u64(4));
    ret((|| {
        use crate::kobj::interrupt::{kind as k, Resource};
        require_resource(parent)?;
        let r = match kind {
            k::POWER => Resource::new(kind),
            k::IOPORT => {
                if size == 0 || base.checked_add(size).map_or(true, |e| e > 65536) {
                    return Err(RxStatus::ERR_INVALID_ARGS);
                }
                Resource::new_range(kind, base, size)
            }
            _ => return Err(RxStatus::ERR_INVALID_ARGS),
        };
        user::check(out, 4, true)?;
        let v = install(KObject::Resource(r), Rights::RESOURCE)?;
        user::write_u32(out, v)?;
        Ok(0)
    })())
}

/// interrupt_create option: an MSI vector instead of an ISA IRQ
pub const INTERRUPT_MSI: usize = 0x100;
/// interrupt_create option: a PCI device's wired interrupt (INTx)
pub const INTERRUPT_PCI_INTX: usize = 0x200;

/// interrupt_create(resource, irq, options, *out) — bind a legacy ISA IRQ
/// (1, the PS/2 keyboard; 12, the mouse), or with INTERRUPT_MSI a free MSI
/// slot, `irq` then the device's PCI requester ID (bus << 8 | device << 3 |
/// function; aarch64's ITS translates by it; 0 when unknown);
/// object_get_info(INTERRUPT_MSI) then tells the address and data to
/// program into the device. With INTERRUPT_PCI_INTX the device's wired
/// interrupt, `irq` then its requester ID | pin << 16 (pin 1-4, INTA-INTD:
/// configuration register 0x3D), where there is no MSI (riscv64 with the
/// PLIC alone; NOT_SUPPORTED elsewhere): level-triggered, held back from
/// its firing until interrupt_ack, so the driver quiets its device first
pub fn sys_interrupt_create(args: SyscallArgs) -> SyscallRet {
    let (res, irq, options, out) = (args.arg_u32(0), args.arg_u32(1), args.arg(2), args.arg(3));
    ret((|| {
        require_resource(res)?;
        let i = match options {
            0 => Interrupt::bind(irq)?,
            INTERRUPT_MSI if irq <= 0xffff => Interrupt::bind_msi(irq)?,
            INTERRUPT_PCI_INTX if (1..=4).contains(&(irq >> 16)) => Interrupt::bind_intx(irq & 0xffff, irq >> 16)?,
            _ => return Err(RxStatus::ERR_INVALID_ARGS),
        };
        user::check(out, 4, true)?;
        let v = install(KObject::Interrupt(i), Rights::INTERRUPT)?;
        user::write_u32(out, v)?;
        Ok(0)
    })())
}

/// interrupt_wait(handle, *timestamp) — block until the IRQ fires
pub fn sys_interrupt_wait(args: SyscallArgs) -> SyscallRet {
    let (h, out) = (args.arg_u32(0), args.arg(1));
    // deadline: monotonic ns; 0 = none (older callers pass 0)
    let deadline = match args.arg(2) as u64 { 0 => crate::kobj::INFINITE, d => d };
    ret((|| {
        let i = interrupt_of(h, Rights::WAIT)?;
        if out != 0 {
            user::check(out, 8, true)?;
        }
        let ts = i.wait(deadline)?;
        if out != 0 {
            user::write_u64(out, ts)?;
        }
        Ok(0)
    })())
}

/// interrupt_ack(handle)
pub fn sys_interrupt_ack(args: SyscallArgs) -> SyscallRet {
    ret(interrupt_of(args.arg_u32(0), Rights::WRITE).and_then(|i| i.ack()).map(|_| 0))
}

/// interrupt_destroy(handle) — a thread in interrupt_wait returns
/// ERR_CANCELED; the IRQ is unbound once the last handle is closed
pub fn sys_interrupt_destroy(args: SyscallArgs) -> SyscallRet {
    ret(interrupt_of(args.arg_u32(0), Rights::WRITE).map(|i| {
        i.destroy();
        0
    }))
}

fn set_ports(res: u32, port: u64, len: u64, allow: bool) -> R<usize> {
    if len == 0 || port.checked_add(len).map_or(true, |e| e > 65536) {
        return Err(RxStatus::ERR_INVALID_ARGS);
    }
    require_ports(res, port, len)?;
    let p = current_process()?;
    let mut m = p.io_map.lock();
    let map = m.get_or_insert_with(|| alloc::boxed::Box::new([0xFF; IO_MAP_BYTES]));
    for port in port..port + len {
        let (byte, bit) = ((port / 8) as usize, port % 8);
        if allow {
            map[byte] &= !(1 << bit);
        } else {
            map[byte] |= 1 << bit;
        }
    }
    // The caller is running: reload its bitmap now
    let enabled = crate::arch::cpu::irq_save();
    unsafe {
        crate::arch::cpu::load_io_map(p.koid, m.as_deref(), true);
    }
    crate::arch::cpu::irq_restore(enabled);
    Ok(0)
}

/// ioports_request(resource, port, len) — let the calling process use
/// `in`/`out` on ports [port, port+len)
pub fn sys_ioports_request(args: SyscallArgs) -> SyscallRet {
    ret(set_ports(args.arg_u32(0), args.arg_u64(1) & 0xFFFF, args.arg_u64(2), true))
}

/// ioports_release(resource, port, len)
pub fn sys_ioports_release(args: SyscallArgs) -> SyscallRet {
    ret(set_ports(args.arg_u32(0), args.arg_u64(1) & 0xFFFF, args.arg_u64(2), false))
}

// ---------------------------------------------------------------------
// DMA: bus transaction initiators and pinned memory
// ---------------------------------------------------------------------

fn bti_of(h: u32, right: u32) -> R<Arc<crate::kobj::bti::Bti>> {
    let (obj, rights) = lookup(h, 0)?;
    let KObject::Bti(b) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
    if !rights.has(right) {
        return Err(RxStatus::ERR_ACCESS_DENIED);
    }
    Ok(b)
}

/// bti_create option (Rustica's, AI7b): the device's DMA confined by the
/// IOMMU to the pages pinned through this BTI; ERR_NOT_SUPPORTED without
/// an IOMMU in use
pub const BTI_CONFINED: u64 = 1;

/// bti_create(resource, options, bti_id, *out) — a BTI for one device
/// (the device manager passes bus:device.function as the id). An ordinary
/// BTI for a device that was confined makes it untranslated again.
pub fn sys_bti_create(args: SyscallArgs) -> SyscallRet {
    let (res, options, id, out) = (args.arg_u32(0), args.arg(1) as u64, args.arg_u64(2), args.arg(3));
    ret((|| {
        require_resource(res)?;
        if options & !BTI_CONFINED != 0 || (options & BTI_CONFINED != 0 && id > 0xFFFF) {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        user::check(out, 4, true)?;
        let bti = if options & BTI_CONFINED != 0 {
            let gen = crate::drivers::iommu::confine(id as u16);
            if gen == 0 {
                return Err(RxStatus::ERR_NOT_SUPPORTED);
            }
            crate::kobj::bti::Bti::new_confined(id, gen)
        } else {
            if id <= 0xFFFF {
                crate::drivers::iommu::release(id as u16);
            }
            crate::kobj::bti::Bti::new(id)
        };
        let v = install(KObject::Bti(bti), Rights::BTI)?;
        user::write_u32(out, v)?;
        Ok(0)
    })())
}

/// bti_pin options (Zircon values)
pub const BTI_PERM_READ: u64 = 1 << 0;
pub const BTI_PERM_WRITE: u64 = 1 << 1;
pub const BTI_CONTIGUOUS: u64 = 1 << 3;

/// bti_pin(bti | options << 32, vmo, offset, size, *addrs, *pmt) — pin
/// [offset, offset+size) of a VMO for DMA and write the device address of
/// each page to `addrs` (size / 4096 entries; one entry with
/// BTI_CONTIGUOUS, which needs a contiguous VMO). The pages stay until
/// pmt_unpin or the PMT handle is closed. Physical VMOs cannot be pinned.
pub fn sys_bti_pin(args: SyscallArgs) -> SyscallRet {
    let (h, options) = ((args.arg_u64(0) & 0xFFFF_FFFF) as u32, args.arg_u64(0) >> 32);
    let (vh, offset, size, addrs, out) = (args.arg_u32(1), args.arg_u64(2), args.arg_u64(3), args.arg(4), args.arg(5));
    ret((|| {
        use crate::kobj::vmo::{VmoKind, PAGE};
        let bti = bti_of(h, Rights::MAP)?;
        if options & !(BTI_PERM_READ | BTI_PERM_WRITE | BTI_CONTIGUOUS) != 0
            || options & (BTI_PERM_READ | BTI_PERM_WRITE) == 0
            || size == 0 || offset % PAGE != 0 || size % PAGE != 0 || size > crate::kobj::vmo::MAX_SIZE
        {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let (obj, rights) = lookup(vh, Rights::MAP)?;
        let KObject::Vmo(vmo) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
        if (options & BTI_PERM_READ != 0 && !rights.has(Rights::READ))
            || (options & BTI_PERM_WRITE != 0 && !rights.has(Rights::WRITE))
        {
            return Err(RxStatus::ERR_ACCESS_DENIED);
        }
        if vmo.kind == VmoKind::Physical {
            return Err(RxStatus::ERR_NOT_SUPPORTED);
        }
        let contiguous = options & BTI_CONTIGUOUS != 0;
        if contiguous && vmo.kind != VmoKind::Contiguous {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let n = if contiguous { 1 } else { (size / PAGE) as usize };
        user::check(addrs, n * 8, true)?;
        user::check(out, 4, true)?;
        let pages = vmo.phys_pages(offset, size)?;
        for (i, p) in pages.iter().take(n).enumerate() {
            user::write_u64(addrs + i * 8, *p)?;
        }
        let pmt = crate::kobj::bti::Pmt::new(bti, vmo, offset, size, &pages, options & BTI_PERM_WRITE != 0).ok_or(RxStatus::ERR_NO_MEMORY)?;
        let v = install(KObject::Pmt(pmt), Rights::PMT)?;
        user::write_u32(out, v)?;
        Ok(0)
    })())
}

/// pmt_unpin(pmt) — release pinned pages; the handle is closed
pub fn sys_pmt_unpin(args: SyscallArgs) -> SyscallRet {
    ret((|| {
        let (obj, _) = lookup(args.arg_u32(0), 0)?;
        let KObject::Pmt(p) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
        p.unpin();
        drop(p);
        let _ = super::object::take(args.arg_u32(0))?;
        Ok(0)
    })())
}

// ---------------------------------------------------------------------
// ACPI tables
// ---------------------------------------------------------------------

/// acpi_table_read(resource, signature, index, *buf, len) — copy the
/// `index`th ACPI table with this signature (four ASCII bytes, little
/// endian: "MCFG" is 0x4746434D) into buf; returns the table's length
/// (call with len 0 to learn it). NOT_FOUND if there is none.
pub fn sys_acpi_table_read(args: SyscallArgs) -> SyscallRet {
    let (res, sig, index, buf, len) = (args.arg_u32(0), args.arg_u32(1), args.arg(2), args.arg(3), args.arg(4));
    ret((|| {
        require_resource(res)?;
        let sig = sig.to_le_bytes();
        let t = unsafe { crate::arch::smp::find_table_nth(&sig, index) }.ok_or(RxStatus::ERR_NOT_FOUND)?;
        let virt = crate::arch::mmu::phys_to_virt(t);
        let tlen = unsafe { core::ptr::read_unaligned((virt + 4) as *const u32) } as usize;
        let n = tlen.min(len);
        if n > 0 {
            user::check(buf, n, true)?;
            let bytes = unsafe { core::slice::from_raw_parts(virt as *const u8, n) };
            user::write_bytes(buf, bytes)?;
        }
        Ok(tlen)
    })())
}

// ---------------------------------------------------------------------
// USB mass storage (step 13)
// ---------------------------------------------------------------------

/// The fixed layout usb_list fills (rx_usb_info_t in <rustux/syscalls.h>)
const USB_INFO_SIZE: usize = 64;

fn usb_of(h: u32, rights: u32) -> R<u32> {
    let (obj, _) = lookup(h, rights)?;
    let KObject::Usb(u) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
    Ok(u.id)
}

fn storage_status(e: crate::drivers::usb::StorageError) -> RxStatus {
    use crate::drivers::usb::StorageError::*;
    match e {
        Gone => RxStatus::ERR_PEER_CLOSED,
        Stall => RxStatus::ERR_IO_REFUSED,
        Timeout => RxStatus::ERR_TIMED_OUT,
        Io => RxStatus::ERR_IO,
        Invalid => RxStatus::ERR_INVALID_ARGS,
    }
}

/// usb_list(resource, *buf, count) — the USB mass-storage devices: up to
/// `count` rx_usb_info_t records; returns how many there are
pub fn sys_usb_list(args: SyscallArgs) -> SyscallRet {
    let (res, buf, count) = (args.arg_u32(0), args.arg(1), args.arg(2));
    ret((|| {
        require_resource(res)?;
        let list = crate::drivers::usb::storage_list();
        let n = list.len().min(count);
        if n > 0 {
            user::check(buf, n * USB_INFO_SIZE, true)?;
            let mut out = alloc::vec![0u8; n * USB_INFO_SIZE];
            for (k, s) in list.iter().take(n).enumerate() {
                let o = &mut out[k * USB_INFO_SIZE..(k + 1) * USB_INFO_SIZE];
                o[0..4].copy_from_slice(&s.id.to_le_bytes());
                o[4..6].copy_from_slice(&s.vid.to_le_bytes());
                o[6..8].copy_from_slice(&s.pid.to_le_bytes());
                o[8] = 8; // class: mass storage
                o[9] = s.subclass;
                o[10] = s.protocol;
                o[11] = s.speed;
                o[12] = s.root_port;
                o[13] = s.interface;
                o[16..64].copy_from_slice(&s.product);
            }
            user::write_bytes(buf, &out)?;
        }
        Ok(list.len())
    })())
}

/// usb_devices(resource, *buf, count) — every USB device the kernel
/// enumerated (2026-12-10, FoxLabs AI0: lsusb, hwinfo): up to `count`
/// 32-byte rx_usb_dev_t records; returns how many there are
pub fn sys_usb_devices(args: SyscallArgs) -> SyscallRet {
    let (res, buf, count) = (args.arg_u32(0), args.arg(1), args.arg(2));
    ret((|| {
        require_resource(res)?;
        let list = crate::drivers::usb::devices();
        let n = list.len().min(count);
        if n > 0 {
            user::check(buf, n * 32, true)?;
            let mut out = alloc::vec![0u8; n * 32];
            for (k, d) in list.iter().take(n).enumerate() {
                let o = &mut out[k * 32..(k + 1) * 32];
                o[0] = d.ctrl;
                o[1] = d.slot;
                o[2] = d.root_port;
                o[3] = d.depth;
                o[4..8].copy_from_slice(&d.route.to_le_bytes());
                o[8] = d.speed;
                o[9] = d.kind;
                o[10..12].copy_from_slice(&d.vid.to_le_bytes());
                o[12..14].copy_from_slice(&d.pid.to_le_bytes());
                o[14] = d.class;
                o[15] = d.subclass;
                o[16] = d.protocol;
                o[17] = d.iclass;
                o[18] = d.isubclass;
                o[19] = d.iprotocol;
                o[20..24].copy_from_slice(&d.storage_id.to_le_bytes());
            }
            user::write_bytes(buf, &out)?;
        }
        Ok(list.len())
    })())
}

/// usb_open(resource, id, *out) — a handle to USB device `id`
pub fn sys_usb_open(args: SyscallArgs) -> SyscallRet {
    let (res, id, out) = (args.arg_u32(0), args.arg_u32(1), args.arg(2));
    ret((|| {
        require_resource(res)?;
        user::check(out, 4, true)?;
        if !crate::drivers::usb::storage_exists(id) {
            return Err(RxStatus::ERR_NOT_FOUND);
        }
        let h = install(KObject::Usb(crate::kobj::usb::UsbDevice::new(id)), Rights::USB)?;
        user::write_u32(out, h)?;
        Ok(0)
    })())
}

/// usb_bulk(handle, options, *buf, len, timeout_ms) — one bulk transfer:
/// options bit 0 set = IN (device to buf), clear = OUT. At most 64 KiB.
/// Returns the bytes moved; IO_REFUSED when the endpoint stalled (clear
/// it with usb_clear_halt), PEER_CLOSED when the device is gone.
pub fn sys_usb_bulk(args: SyscallArgs) -> SyscallRet {
    let (h, opts, buf, len, ms) = (args.arg_u32(0), args.arg_u32(1), args.arg(2), args.arg(3), args.arg(4) as u64);
    ret((|| {
        let input = opts & 1 != 0;
        let id = usb_of(h, if input { Rights::READ } else { Rights::WRITE })?;
        if len > crate::drivers::usb::BULK_MAX {
            return Err(RxStatus::ERR_OUT_OF_RANGE);
        }
        let ms = if ms == 0 || ms > 30000 { 5000 } else { ms };
        if input {
            user::check(buf, len, true)?;
            let mut data = alloc::vec![0u8; len];
            let n = crate::drivers::usb::storage_bulk_in(id, &mut data, ms).map_err(storage_status)?;
            user::write_bytes(buf, &data[..n])?;
            Ok(n)
        } else {
            let data = if len > 0 { user::read_bytes(buf, len)? } else { alloc::vec::Vec::new() };
            crate::drivers::usb::storage_bulk_out(id, &data, ms).map_err(storage_status)
        }
    })())
}

/// usb_control(handle, *setup8, *buf, len) — a control request for the
/// device's storage interface (class requests such as Get Max LUN and
/// Bulk-Only Reset, GET_DESCRIPTOR); IN data or none. Returns the bytes
/// received.
pub fn sys_usb_control(args: SyscallArgs) -> SyscallRet {
    let (h, setup, buf, len) = (args.arg_u32(0), args.arg(1), args.arg(2), args.arg(3));
    ret((|| {
        let id = usb_of(h, Rights::WRITE)?;
        let s = user::read_bytes(setup, 8)?;
        let mut st = [0u8; 8];
        st.copy_from_slice(&s);
        let len = len.min(4096);
        if len > 0 {
            user::check(buf, len, true)?;
        }
        let mut data = alloc::vec![0u8; len];
        let n = crate::drivers::usb::storage_control(id, st, &mut data).map_err(storage_status)?;
        if n > 0 {
            user::write_bytes(buf, &data[..n])?;
        }
        Ok(n)
    })())
}

/// usb_clear_halt(handle, options) — recover a stalled bulk endpoint
/// (bit 0: the IN endpoint, else OUT)
/// usb_reset(handle) — the stick does not answer: reset its root port and
/// enumerate it again (it comes back with a new id; this handle is then
/// gone). ERR_INVALID_ARGS if no root port is known for it.
pub fn sys_usb_reset(args: SyscallArgs) -> SyscallRet {
    let h = args.arg_u32(0);
    ret((|| {
        let id = usb_of(h, Rights::WRITE)?;
        crate::drivers::usb::storage_reset(id).map_err(storage_status)?;
        Ok(0)
    })())
}

pub fn sys_usb_clear_halt(args: SyscallArgs) -> SyscallRet {
    let (h, opts) = (args.arg_u32(0), args.arg_u32(1));
    ret((|| {
        let id = usb_of(h, Rights::WRITE)?;
        crate::drivers::usb::storage_clear_halt(id, opts & 1 != 0).map_err(storage_status)?;
        Ok(0)
    })())
}

// ---------------------------------------------------------------------
// The boot framebuffer (DESKTOP.md step F2)
// ---------------------------------------------------------------------

/// rx_display_info_t in <rustux/syscalls.h>
const DISPLAY_INFO_SIZE: usize = 40;

/// display_claim(root, info, vmo_out, claim_out): the boot framebuffer's
/// geometry, a physical VMO over it (write-combining) and the claim on the
/// screen. NOT_FOUND without a framebuffer, BUSY while someone
/// holds the claim.
pub fn sys_display_claim(args: SyscallArgs) -> SyscallRet {
    let (res, info, vmo_out, claim_out) = (args.arg_u32(0), args.arg(1), args.arg(2), args.arg(3));
    ret((|| {
        require_resource(res)?;
        // No info and no VMO asked for: the claim alone, which says whether
        // the text console or graphics have the screen (display_console),
        // for a display driver on a machine whose firmware left no
        // framebuffer (virtio-gpu-pci; aarch64's QEMU virt). Without it the
        // console counted as shown and the input service kept every key
        // for it, away from the desktop.
        if info == 0 && vmo_out == 0 {
            user::check(claim_out, 4, true)?;
            let claim = crate::kobj::display::DisplayClaim::take().ok_or(RxStatus::ERR_BUSY)?;
            let c = install(KObject::Display(claim), Rights::DISPLAY)?;
            user::write_u32(claim_out, c)?;
            return Ok(0);
        }
        let fb = crate::kobj::display::boot_framebuffer().ok_or(RxStatus::ERR_NOT_FOUND)?;
        user::check(info, DISPLAY_INFO_SIZE, true)?;
        user::check(vmo_out, 4, true)?;
        user::check(claim_out, 4, true)?;
        let base = fb.addr & !0xFFF;
        let size = (fb.addr - base + fb.size + 0xFFF) & !0xFFF;
        let vmo = crate::kobj::vmo::Vmo::new_physical(base, size)?;
        vmo.set_cache_policy(crate::kobj::vmo::cache::WRITE_COMBINING)?;
        let claim = crate::kobj::display::DisplayClaim::take().ok_or(RxStatus::ERR_BUSY)?;
        let mut b = [0u8; DISPLAY_INFO_SIZE];
        b[0..8].copy_from_slice(&fb.addr.to_le_bytes());
        b[8..16].copy_from_slice(&size.to_le_bytes());
        b[16..20].copy_from_slice(&fb.width.to_le_bytes());
        b[20..24].copy_from_slice(&fb.height.to_le_bytes());
        b[24..28].copy_from_slice(&(fb.stride * 4).to_le_bytes());
        b[28..32].copy_from_slice(&fb.red.to_le_bytes());
        b[32..36].copy_from_slice(&fb.green.to_le_bytes());
        b[36..40].copy_from_slice(&fb.blue.to_le_bytes());
        // Offset of the first pixel in the VMO goes with the address
        // (addr - base); GOP framebuffers are page aligned in practice
        user::write_bytes(info, &b)?;
        let v = install(KObject::Vmo(vmo), Rights::VMO)?;
        let c = install(KObject::Display(claim), Rights::DISPLAY)?;
        user::write_u32(vmo_out, v)?;
        user::write_u32(claim_out, c)?;
        Ok(0)
    })())
}

/// display_console(claim, mode, vmo): mode 0 shows the text console, 1
/// the claim holder's graphics (the console stops drawing); 2 (any
/// handle) returns which is shown, 0 or 1. Step F8, for a display driver
/// whose device does not show the framebuffer: 3 makes the console draw
/// into `vmo` (contiguous, the framebuffer's size and layout), 4 back
/// into the framebuffer, 5 returns 1 if it drew since the last 5
pub fn sys_display_console(args: SyscallArgs) -> SyscallRet {
    let (h, mode, vh) = (args.arg_u32(0), args.arg_u32(1), args.arg_u32(2));
    ret((|| {
        if mode == 2 {
            return Ok(if crate::drivers::display::shown() { 0 } else { 1 });
        }
        let (obj, _) = lookup(h, Rights::WRITE)?;
        let KObject::Display(_) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
        match mode {
            0 => crate::drivers::display::show(),
            1 => crate::drivers::display::hide(),
            3 => {
                let (vobj, rights) = lookup(vh, 0)?;
                let KObject::Vmo(v) = vobj else { return Err(RxStatus::ERR_WRONG_TYPE) };
                if !rights.has(Rights::WRITE) {
                    return Err(RxStatus::ERR_ACCESS_DENIED);
                }
                crate::kobj::display::redirect_console(Some(v))?;
            }
            4 => crate::kobj::display::redirect_console(None)?,
            5 => return Ok(crate::drivers::display::console::take_drawn() as usize),
            _ => return Err(RxStatus::ERR_INVALID_ARGS),
        }
        Ok(0)
    })())
}

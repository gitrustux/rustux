// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! rustica-driver: writing a Rustica driver in Rust (AI5, LB10 2026-12-16;
//! docs/DRIVERS.md "Rust drivers").
//!
//! The same model as the C drivers (`<rustux/driver.h>`): devmgr starts the
//! driver with a device channel; through it the driver gets its device's
//! configuration space, its memory BARs (mapped uncached), an interrupt
//! (MSI-X or MSI) and a BTI for DMA. The crate wraps the C library's
//! `rx_drv_*` calls in safe types:
//!
//! - [`Device::take`]: the device channel devmgr gave the program
//! - [`Device::info`], [`Device::cfg_read32`] and friends, [`Device::find_cap`]
//! - [`Mmio`]: a mapped BAR, read and written by offset, bounds-checked,
//!   always volatile; the only way a driver touches registers
//! - [`Interrupt::wait`]: with a time limit (a lost interrupt never hangs
//!   a driver: it says so in its status line instead)
//! - [`DmaBuf`]: physically contiguous, pinned, zeroed memory; `pa()` for
//!   the device, `read`/`write`/`slice` for the driver; [`dma_barrier`]
//!   between filling it and telling the device (the one place a port to
//!   another architecture adds cache maintenance)
//! - [`status`]: the driver's status line (`status: ready link=1000M`),
//!   which devmgr keeps as its current state (docs/DRIVERS.md)
//!
//! Not yet (AI6, with the first network candidate): netd's and soundd's
//! device protocols. `edu-rs` (src/bin) is the proof: QEMU's edu device,
//! checked as the C `edu` does, its report on /svc/edu.

pub mod rx;

use std::time::Duration;

pub type Result<T> = std::result::Result<T, Error>;

/// What went wrong, with the C library's errno where there is one
#[derive(Debug, Clone)]
pub struct Error {
    pub what: String,
    pub code: i32,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.code != 0 {
            write!(f, "{} ({})", self.what, self.code)
        } else {
            write!(f, "{}", self.what)
        }
    }
}

fn err(what: impl Into<String>, code: i32) -> Error {
    Error { what: what.into(), code }
}

pub const IRQ_ANY: u32 = 0;
pub const IRQ_MSI: u32 = 1;
pub const IRQ_MSIX: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Bar {
    pub address: u64,
    pub size: u64,
    pub kind: u32, // 0 none, 1 memory, 2 I/O
    pub flags: u32,
}

/// The device as devmgr describes it (rx_pci_info_t)
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PciInfo {
    pub segment: u16,
    pub bus: u8,
    pub dev: u8,
    pub func: u8,
    _pad0: u8,
    pub vendor: u16,
    pub device: u16,
    pub subsystem_vendor: u16,
    pub subsystem: u16,
    pub class_code: u8,
    pub subclass: u8,
    pub prog_if: u8,
    pub revision: u8,
    pub header_type: u8,
    pub irq_line: u8,
    pub irq_pin: u8,
    pub msi: u8,
    pub msix: u8,
    pub pcie: u8,
    pub msix_count: u16,
    pub msi_count: u16,
    pub command: u16,
    pub status: u16,
    pub bars: [Bar; 6],
    driver: [u8; 32],
    pub driver_koid: u64,
    pub restarts: u32,
    pub flags: u32,
}

impl PciInfo {
    /// "00:1f.3"
    pub fn address(&self) -> String {
        format!("{:02x}:{:02x}.{}", self.bus, self.dev, self.func)
    }
}

#[repr(C)]
struct RawDma {
    va: *mut u8,
    pa: u64,
    size: usize,
    vmo: u32,
    pmt: u32,
}

extern "C" {
    fn rx_drv_device() -> u32;
    fn rx_drv_info(dev: u32, info: *mut PciInfo) -> i32;
    fn rx_drv_cfg_read(dev: u32, off: u16, width: i32) -> u32;
    fn rx_drv_cfg_write(dev: u32, off: u16, width: i32, value: u32) -> i32;
    fn rx_drv_find_cap(dev: u32, id: u8, from: u8) -> u8;
    fn rx_drv_map_bar(dev: u32, index: u32, bar: *mut Bar) -> *mut u8;
    fn rx_drv_interrupt(dev: u32, mode: u32, index: u32, irq: *mut u32, used: *mut u32) -> i32;
    fn rx_drv_bti(dev: u32, bti: *mut u32) -> i32;
    fn rx_drv_bus_master(dev: u32, on: i32) -> i32;
    fn rx_drv_wait_irq(irq: u32, ms: u32) -> i32;
    fn rx_dma_alloc(bti: u32, size: usize, low: i32, out: *mut RawDma) -> i32;
    fn rx_take_startup_handle(info: u32) -> u32;
}

/// The device channel devmgr hands its driver
pub struct Device {
    h: u32,
}

impl Device {
    /// The device this program was started for; an error if not started by devmgr
    pub fn take() -> Result<Device> {
        let h = unsafe { rx_drv_device() };
        if h == 0 {
            return Err(err("started without a device (devmgr starts drivers: devctl bind ADDRESS PROGRAM)", 0));
        }
        Ok(Device { h })
    }

    /// True if the program was also given the root resource (drivers are not)
    pub fn holds_root_resource() -> bool {
        let h = unsafe { rx_take_startup_handle(0x3F) };
        if h != 0 {
            rx::close(h);
        }
        h != 0
    }

    pub fn info(&self) -> Result<PciInfo> {
        let mut i: PciInfo = unsafe { std::mem::zeroed() };
        let r = unsafe { rx_drv_info(self.h, &mut i) };
        if r < 0 {
            return Err(err("the device's description", r));
        }
        Ok(i)
    }

    pub fn cfg_read8(&self, off: u16) -> u8 {
        unsafe { rx_drv_cfg_read(self.h, off, 1) as u8 }
    }
    pub fn cfg_read16(&self, off: u16) -> u16 {
        unsafe { rx_drv_cfg_read(self.h, off, 2) as u16 }
    }
    pub fn cfg_read32(&self, off: u16) -> u32 {
        unsafe { rx_drv_cfg_read(self.h, off, 4) }
    }
    pub fn cfg_write(&self, off: u16, width: i32, value: u32) -> Result<()> {
        let r = unsafe { rx_drv_cfg_write(self.h, off, width, value) };
        if r < 0 {
            Err(err(format!("config write at {off:#x}"), r))
        } else {
            Ok(())
        }
    }

    /// The offset of capability `id` (0x05 MSI, 0x10 PCIe, 0x11 MSI-X), if present
    pub fn find_cap(&self, id: u8) -> Option<u8> {
        let o = unsafe { rx_drv_find_cap(self.h, id, 0) };
        (o != 0).then_some(o)
    }

    /// Memory BAR `index`, mapped uncached
    pub fn map_bar(&self, index: u32) -> Result<Mmio> {
        let mut bar = Bar::default();
        let p = unsafe { rx_drv_map_bar(self.h, index, &mut bar) };
        if p.is_null() {
            return Err(err(format!("BAR {index} could not be mapped (is it a memory BAR?)"), 0));
        }
        Ok(Mmio { base: p, len: bar.size as usize, bar })
    }

    /// An interrupt: IRQ_ANY (MSI-X, else MSI), IRQ_MSI or IRQ_MSIX, vector `index`
    pub fn interrupt(&self, mode: u32, index: u32) -> Result<Interrupt> {
        let (mut h, mut used) = (0u32, 0u32);
        let r = unsafe { rx_drv_interrupt(self.h, mode, index, &mut h, &mut used) };
        if r < 0 || h == 0 {
            return Err(err("no interrupt", r));
        }
        Ok(Interrupt { h, mode: used })
    }

    pub fn bti(&self) -> Result<Bti> {
        let mut h = 0u32;
        let r = unsafe { rx_drv_bti(self.h, &mut h) };
        if r < 0 || h == 0 {
            return Err(err("no BTI", r));
        }
        Ok(Bti { h })
    }

    pub fn bus_master(&self, on: bool) -> Result<()> {
        let r = unsafe { rx_drv_bus_master(self.h, on as i32) };
        if r < 0 {
            Err(err("bus mastering", r))
        } else {
            Ok(())
        }
    }
}

/// A mapped memory BAR: registers by offset, volatile, bounds-checked
/// (an offset past the BAR panics: a driver bug, not a wild write)
pub struct Mmio {
    base: *mut u8,
    len: usize,
    pub bar: Bar,
}

unsafe impl Send for Mmio {}
unsafe impl Sync for Mmio {}

macro_rules! access {
    ($r:ident, $w:ident, $t:ty) => {
        #[inline]
        pub fn $r(&self, off: usize) -> $t {
            self.check(off, std::mem::size_of::<$t>());
            unsafe { std::ptr::read_volatile(self.base.add(off) as *const $t) }
        }
        #[inline]
        pub fn $w(&self, off: usize, v: $t) {
            self.check(off, std::mem::size_of::<$t>());
            unsafe { std::ptr::write_volatile(self.base.add(off) as *mut $t, v) }
        }
    };
}

impl Mmio {
    fn check(&self, off: usize, n: usize) {
        assert!(self.len == 0 || off + n <= self.len, "register {off:#x} is outside the BAR ({} bytes)", self.len);
        assert!(off % n == 0, "register {off:#x} is not aligned for a {n}-byte access");
    }
    access!(read8, write8, u8);
    access!(read16, write16, u16);
    access!(read32, write32, u32);
    access!(read64, write64, u64);

    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Poll `off` until `(value & mask) == want`, at most `limit`: true if it got there
    pub fn wait32(&self, off: usize, mask: u32, want: u32, limit: Duration) -> bool {
        let end = std::time::Instant::now() + limit;
        loop {
            if self.read32(off) & mask == want {
                return true;
            }
            if std::time::Instant::now() >= end {
                return false;
            }
            std::hint::spin_loop();
        }
    }
}

/// An interrupt from the device
pub struct Interrupt {
    h: u32,
    /// The mode devmgr gave (IRQ_MSI or IRQ_MSIX)
    pub mode: u32,
}

impl Interrupt {
    /// Wait at most `limit`: Ok(true) if it fired (it is acknowledged), Ok(false) on time-out
    pub fn wait(&self, limit: Duration) -> Result<bool> {
        let ms = limit.as_millis().clamp(1, u32::MAX as u128) as u32;
        match unsafe { rx_drv_wait_irq(self.h, ms) } {
            1 => Ok(true),
            0 => Ok(false),
            r => Err(err("interrupt wait", r)),
        }
    }
}

impl Drop for Interrupt {
    fn drop(&mut self) {
        rx::close(self.h);
    }
}

/// The device's DMA permissions (its addresses come from here)
pub struct Bti {
    h: u32,
}

impl Bti {
    /// `size` bytes of contiguous, zeroed, pinned memory; `low`: below 4 GiB
    pub fn dma_alloc(&self, size: usize, low: bool) -> Result<DmaBuf> {
        let mut raw = RawDma { va: std::ptr::null_mut(), pa: 0, size: 0, vmo: 0, pmt: 0 };
        let r = unsafe { rx_dma_alloc(self.h, size, low as i32, &mut raw) };
        if r < 0 || raw.va.is_null() {
            return Err(err(format!("{size} bytes of DMA memory"), r));
        }
        Ok(DmaBuf { va: raw.va, pa: raw.pa, size: raw.size, _vmo: raw.vmo, _pmt: raw.pmt })
    }

    pub fn handle(&self) -> u32 {
        self.h
    }
}

/// Memory the device reads and writes: kept pinned while the driver lives
/// (devmgr's restart of a driver frees it with the process)
pub struct DmaBuf {
    va: *mut u8,
    pa: u64,
    size: usize,
    _vmo: u32,
    _pmt: u32,
}

unsafe impl Send for DmaBuf {}

impl DmaBuf {
    /// The address the device uses
    pub fn pa(&self) -> u64 {
        self.pa
    }
    pub fn len(&self) -> usize {
        self.size
    }
    pub fn is_empty(&self) -> bool {
        self.size == 0
    }
    /// The driver's view (the device may change it at any time it owns it)
    pub fn slice(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.va, self.size) }
    }
    pub fn read32(&self, off: usize) -> u32 {
        assert!(off + 4 <= self.size);
        unsafe { std::ptr::read_volatile(self.va.add(off) as *const u32) }
    }
    pub fn write32(&self, off: usize, v: u32) {
        assert!(off + 4 <= self.size);
        unsafe { std::ptr::write_volatile(self.va.add(off) as *mut u32, v) }
    }
    pub fn write64(&self, off: usize, v: u64) {
        assert!(off + 8 <= self.size);
        unsafe { std::ptr::write_volatile(self.va.add(off) as *mut u64, v) }
    }
}

/// Between filling DMA memory and telling the device (and after the
/// device says it wrote, before reading): a full barrier on x86-64; where
/// DMA is not coherent (some RISC-V and ARM systems) cache maintenance
/// joins it here
#[inline]
pub fn dma_barrier() {
    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
}

/// The driver's status line: devmgr keeps the last one as the driver's
/// state (`devctl status`, hwinfo, FoxLabs); `ready ...` or `error ...`
pub fn status(line: &str) {
    use std::io::Write;
    let mut o = std::io::stdout();
    let _ = writeln!(o, "status: {line}");
    let _ = o.flush();
}

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The crash log that survives a reset (FoxLabs AI2b, R3; docs/LAB.md
//! "The crash log"). Two places, as Linux's ramoops and efi-pstore:
//!
//! - **A region of RAM** (68 KiB) the kernel reserves before
//!   ExitBootServices ([`reserve`]) at the same address each boot: the one
//!   the firmware variable `RustuxCrashLog` names (written only when it
//!   changes), else the first free of a few fixed addresses (64 MiB and up:
//!   below, OVMF decompresses its DXE volume at every boot), else anywhere
//!   (machines whose memory starts higher). A header page
//!   (a magic, a checksum, the boot's number, how it ended, a panic's
//!   message with its own checksum), then a copy of the kernel log's ring
//!   ([`mirror`]: every byte as `klog` stores it, through the direct map;
//!   the line's cache line written back at each newline, so a reset loses
//!   at most the line being written). The next boot ([`init`]) copies what
//!   it holds before reusing it, and says how that boot ended: in a panic,
//!   a restart or power-off ([`clean`]), or neither (a reset, a hang, the
//!   power lost). Firmware that clears or tests memory at a reset leaves
//!   nothing: then only the variable below.
//! - **A firmware variable**, `RustuxPanic`, written by the panic handler
//!   ([`panicked`]) when the firmware's lock is free: the message and the
//!   log's last 1.5 KiB, which survive the power too. Read and deleted at
//!   the next boot.
//!
//! The previous boot's log is `dmesg --previous` (debuglog_read's option
//! 1); the summary lines start with `[pstore]` (diagreport's crash scan
//! reads them). `nopstore` on the command line turns it all off.

use crate::klog::RING;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// The region: a header page, then the ring
pub const PAGES: usize = 1 + RING / 4096;
const HDR: usize = 4096;
const MAGIC: u64 = u64::from_le_bytes(*b"RXPSTOR1");
const VERSION: u32 = 1;
/// How the boot ended (`Header::flags`)
pub const PANICKED: u32 = 1;
pub const CLEAN: u32 = 2;
const MSG_MAX: usize = HDR - 48;
/// Where to look first (after the variable's address)
const CANDIDATES: [u64; 4] = [0x0400_0000, 0x0600_0000, 0x0800_0000, 0x1000_0000];

/// The firmware variables' vendor GUID (a8f230f8-03f7-4553-b9dc-bc527352d517)
#[cfg(feature = "uefi")]
const VENDOR: uefi::Guid = uefi::guid!("a8f230f8-03f7-4553-b9dc-bc527352d517");

#[repr(C)]
#[derive(Clone, Copy)]
struct Header {
    // (offsets: magic 0, version 8, ring 12, boot 16, sum 24, flags 28,
    // written 32, msg_len 40, msg_sum 44; the message from 48)
    magic: u64,
    version: u32,
    ring: u32,
    boot: u64,
    sum: u32,
    flags: u32,
    written: u64,
    msg_len: u32,
    msg_sum: u32,
}

/// The region's physical address (0: none)
static PHYS: AtomicU64 = AtomicU64::new(0);
/// Its address in the direct map, once this boot uses it
static BASE: AtomicPtr<u8> = AtomicPtr::new(core::ptr::null_mut());

/// The previous boot's log, copied before the region is reused
static PREV: crate::sync::BootCell<[u8; RING]> = crate::sync::BootCell::new([0; RING]);
static PREV_LEN: AtomicUsize = AtomicUsize::new(0);
static PANIC_ONCE: AtomicBool = AtomicBool::new(false);
static THIS_BOOT: AtomicU64 = AtomicU64::new(0);
static FLAGS_SEEN: AtomicU32 = AtomicU32::new(0);

fn fnv(data: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in data {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

fn hdr_sum(h: &Header) -> u32 {
    let mut b = [0u8; 24];
    b[..8].copy_from_slice(&h.magic.to_le_bytes());
    b[8..12].copy_from_slice(&h.version.to_le_bytes());
    b[12..16].copy_from_slice(&h.ring.to_le_bytes());
    b[16..24].copy_from_slice(&h.boot.to_le_bytes());
    fnv(&b)
}

/// Write the cache line holding `p` back to memory (a reset may drop what
/// is only in the cache)
#[inline(always)]
fn flush(p: *const u8) {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        core::arch::asm!("clflush [{}]", in(reg) p, options(nostack, preserves_flags))
    };
    #[cfg(target_arch = "aarch64")]
    unsafe {
        core::arch::asm!("dc cvac, {}", in(reg) p, options(nostack, preserves_flags))
    };
    // (riscv64: no standard instruction; Zicbom's cbo.clean where the hart
    // has it. Not used yet: QEMU keeps memory either way.)
    #[cfg(target_arch = "riscv64")]
    let _ = p;
}

fn flush_range(p: *const u8, len: usize) {
    let mut a = (p as usize) & !63;
    while a < p as usize + len {
        flush(a as *const u8);
        a += 64;
    }
    #[cfg(target_arch = "x86_64")]
    unsafe {
        core::arch::asm!("sfence", options(nostack, preserves_flags))
    };
}

/// Before ExitBootServices: reserve the region (LOADER_DATA: the page
/// allocator leaves it alone). `enabled`: not `nopstore`.
#[cfg(feature = "uefi")]
pub fn reserve(enabled: bool) {
    use uefi::boot::{allocate_pages, AllocateType};
    use uefi::mem::memory_map::MemoryType;
    use uefi::runtime::{VariableAttributes, VariableVendor};
    if !enabled {
        return;
    }
    let name = uefi::cstr16!("RustuxCrashLog");
    let vendor = VariableVendor(VENDOR);
    let mut buf = [0u8; 8];
    let kept = match uefi::runtime::get_variable(name, &vendor, &mut buf) {
        Ok((d, _)) if d.len() == 8 => u64::from_le_bytes(buf),
        _ => 0,
    };
    let mut chosen = 0;
    for c in core::iter::once(kept).chain(CANDIDATES) {
        if c != 0 && c % 4096 == 0 && allocate_pages(AllocateType::Address(c), MemoryType::LOADER_DATA, PAGES).is_ok() {
            chosen = c;
            break;
        }
    }
    // (aarch64 and riscv64 machines whose memory starts higher: anywhere;
    // the variable keeps where, for the next boot)
    if chosen == 0 {
        if let Ok(p) = allocate_pages(AllocateType::AnyPages, MemoryType::LOADER_DATA, PAGES) {
            chosen = p.as_ptr() as u64;
        }
    }
    if chosen != 0 && chosen != kept {
        let a = VariableAttributes::NON_VOLATILE | VariableAttributes::BOOTSERVICE_ACCESS | VariableAttributes::RUNTIME_ACCESS;
        let _ = uefi::runtime::set_variable(name, &vendor, a, &chosen.to_le_bytes());
    }
    PHYS.store(chosen, Ordering::Relaxed);
}

/// Once the direct map is there and the runtime services are moved (the
/// variable is read): keep the previous boot's log, start this boot's
pub fn init() {
    let phys = PHYS.load(Ordering::Relaxed);
    if phys == 0 {
        crate::klog::write(b"[pstore] no crash log (nopstore, or none of its addresses was free)\n");
        #[cfg(feature = "uefi")]
        efi_previous(None);
        return;
    }
    let base = crate::arch::mmu::phys_to_virt(phys) as *mut u8;
    let h = base as *mut Header;
    let old = unsafe { core::ptr::read_volatile(h) };
    let valid = old.magic == MAGIC && old.version == VERSION && old.ring as usize == RING && old.sum == hdr_sum(&old);
    let mut msg = [0u8; 300];
    let mut msg_n = 0;
    let boot = if valid { old.boot.wrapping_add(1) } else { 1 };
    if valid {
        let n = (old.written as usize).min(RING);
        let start = old.written - n as u64;
        // Boot, one CPU
        let prev = unsafe { PREV.boot_mut() };
        for (i, p) in prev[..n].iter_mut().enumerate() {
            *p = unsafe { core::ptr::read_volatile(base.add(HDR + ((start + i as u64) % RING as u64) as usize)) };
        }
        PREV_LEN.store(n, Ordering::Release);
        FLAGS_SEEN.store(old.flags | 0x8000_0000, Ordering::Relaxed);
        let ml = old.msg_len as usize;
        if old.flags & PANICKED != 0 && ml <= MSG_MAX {
            let m = unsafe { core::slice::from_raw_parts(base.add(48), ml) };
            if fnv(m) == old.msg_sum {
                // on one line ("panicked at FILE:LINE:COL:" and the message)
                msg_n = one_line(m, &mut msg);
            }
        }
    }
    // This boot's header, then what the log holds so far
    let mut nh = Header { magic: MAGIC, version: VERSION, ring: RING as u32, boot, sum: 0, flags: 0, written: 0, msg_len: 0, msg_sum: 0 };
    nh.sum = hdr_sum(&nh);
    let w = crate::klog::written();
    nh.written = w;
    unsafe { core::ptr::write_volatile(h, nh) };
    let n = (w as usize).min(RING);
    for i in 0..n {
        let at = w - n as u64 + i as u64;
        unsafe { core::ptr::write_volatile(base.add(HDR + (at % RING as u64) as usize), crate::klog::byte_at(at)) };
    }
    THIS_BOOT.store(boot, Ordering::Relaxed);
    BASE.store(base, Ordering::Release);
    flush_range(base, HDR + RING);
    // What became of the previous boot
    let mut line = Line::new();
    if !valid {
        line.s("[pstore] the crash log at 0x").hex(phys).s(" (68 KiB): nothing from a previous boot (the first, or the firmware cleared memory)\n");
    } else if old.flags & PANICKED != 0 {
        line.s("[pstore] the previous boot (").num(old.boot).s(") ended in a kernel panic: ").b(&msg[..msg_n]).s("\n");
        line.s("[pstore] its log is kept: dmesg --previous\n");
    } else if old.flags & CLEAN != 0 {
        line.s("[pstore] the previous boot (").num(old.boot).s(") ended with a restart or power-off\n");
    } else {
        line.s("[pstore] the previous boot (").num(old.boot).s(") ended without a shutdown or a panic (a reset, a hang, or the power): dmesg --previous has its last lines\n");
        // its last 3 lines
        let prev = &PREV.get()[..PREV_LEN.load(Ordering::Acquire)];
        let mut starts = [0usize; 4];
        let mut k = 0;
        let end = prev.iter().rposition(|&c| c != b'\n' && c != 0).map(|i| i + 1).unwrap_or(0);
        let mut i = end;
        while i > 0 && k < 4 {
            i -= 1;
            if prev[i] == b'\n' {
                starts[k] = i + 1;
                k += 1;
            }
        }
        let from = if k == 4 { starts[2] } else { 0 };
        for l in prev[from..end].split(|&c| c == b'\n') {
            line.s("[pstore] | ").b(&l[..l.len().min(200)]).s("\n");
        }
    }
    crate::klog::write(line.as_bytes());
    #[cfg(feature = "uefi")]
    efi_previous(if valid && old.flags & PANICKED != 0 { Some(old.boot) } else { None });
}

/// The variable a panic wrote: said (unless the region already told of
/// the same panic) and deleted; its text is the previous log when the
/// region had none
#[cfg(feature = "uefi")]
fn efi_previous(told: Option<u64>) {
    if !crate::efi::ready() {
        return;
    }
    let name: [u16; 12] = utf16(b"RustuxPanic");
    // Boot, one CPU: PREV is free when the region gave nothing
    static BUF: crate::sync::BootCell<[u8; 4096]> = crate::sync::BootCell::new([0; 4096]);
    let buf = unsafe { BUF.boot_mut() };
    let Ok((_, n)) = crate::efi::get(&name, VENDOR.to_bytes(), buf) else { return };
    let d = &buf[..n];
    let _ = crate::efi::set(&name, VENDOR.to_bytes(), 0, &[]);
    // "boot N\n" then the message's first line
    let boot = d.strip_prefix(b"boot ").map(|r| r.iter().take_while(|c| c.is_ascii_digit()).fold(0u64, |v, &c| v * 10 + (c - b'0') as u64)).unwrap_or(0);
    if told == Some(boot) {
        return;
    }
    let body = d.iter().position(|&c| c == b'\n').map(|i| &d[i + 1..]).unwrap_or(d);
    let marker = b"\n-- the log's last lines --";
    let m = body.windows(marker.len()).position(|w| w == marker).map(|i| &body[..i]).unwrap_or(body);
    let mut msg = [0u8; 300];
    let k = one_line(m, &mut msg);
    let mut line = Line::new();
    line.s("[pstore] the firmware kept a kernel panic of boot ").num(boot).s(": ").b(&msg[..k]).s("\n");
    if PREV_LEN.load(Ordering::Acquire) == 0 {
        let prev = unsafe { PREV.boot_mut() };
        prev[..n].copy_from_slice(d);
        PREV_LEN.store(n, Ordering::Release);
        line.s("[pstore] its text: dmesg --previous\n");
    }
    crate::klog::write(line.as_bytes());
}

/// A panic's text on one line, into `out`: its newlines as spaces; the
/// length
fn one_line(m: &[u8], out: &mut [u8]) -> usize {
    let mut k = 0;
    for &c in m {
        if k == out.len() {
            break;
        }
        if c == b'\n' || c == b'\r' {
            if k > 0 && out[k - 1] != b' ' {
                out[k] = b' ';
                k += 1;
            }
        } else {
            out[k] = c;
            k += 1;
        }
    }
    while k > 0 && out[k - 1] == b' ' {
        k -= 1;
    }
    k
}

/// klog's byte at position `at`, into the region too
#[inline(always)]
pub fn mirror(at: u64, b: u8) {
    let base = BASE.load(Ordering::Relaxed);
    if base.is_null() {
        return;
    }
    unsafe {
        let p = base.add(HDR + (at % RING as u64) as usize);
        core::ptr::write_volatile(p, b);
        // (Header::written, at 32)
        let w = &*(base.add(32) as *const AtomicU64);
        w.fetch_max(at + 1, Ordering::Relaxed);
        if b == b'\n' {
            // the line (it may span two cache lines) and the header
            flush(p);
            flush(p.wrapping_sub(core::cmp::min(at as usize % RING, 63)));
            flush(base.add(32));
        }
    }
}

/// A restart or power-off asked for (system_powerctl)
pub fn clean() {
    set_flag(CLEAN);
}

fn set_flag(f: u32) {
    let base = BASE.load(Ordering::Acquire);
    if base.is_null() {
        return;
    }
    unsafe {
        // (Header::flags, at 28)
        let fl = &*(base.add(28) as *const AtomicU32);
        fl.fetch_or(f, Ordering::Relaxed);
        flush(base);
    }
}

/// From the panic handler, once: the message into the region, the region
/// written back to memory, and the firmware variable (if its lock is free)
pub fn panicked(msg: &[u8]) {
    if PANIC_ONCE.swap(true, Ordering::AcqRel) {
        return;
    }
    let base = BASE.load(Ordering::Acquire);
    if !base.is_null() {
        let n = msg.len().min(MSG_MAX);
        unsafe {
            for (i, &c) in msg[..n].iter().enumerate() {
                core::ptr::write_volatile(base.add(48 + i), c);
            }
            core::ptr::write_volatile(base.add(40) as *mut u32, n as u32);
            core::ptr::write_volatile(base.add(44) as *mut u32, fnv(&msg[..n]));
        }
        set_flag(PANICKED);
        flush_range(base, HDR + RING);
    }
    #[cfg(feature = "uefi")]
    {
        // "boot N\n", the message, the log's last 1.5 KiB
        static VAR: AtomicBool = AtomicBool::new(false);
        if VAR.swap(true, Ordering::AcqRel) {
            return;
        }
        let mut d = Line::new();
        d.s("boot ").num(THIS_BOOT.load(Ordering::Relaxed)).s("\n").b(&msg[..msg.len().min(400)]).s("\n-- the log's last lines --\n");
        let w = crate::klog::written();
        let k = (w as usize).min(1536);
        for i in 0..k {
            d.b(&[crate::klog::byte_at(w - k as u64 + i as u64)]);
        }
        let name: [u16; 12] = utf16(b"RustuxPanic");
        let a = 0x7; // NON_VOLATILE | BOOTSERVICE_ACCESS | RUNTIME_ACCESS
        let r = crate::efi::try_set(&name, VENDOR.to_bytes(), a, d.as_bytes());
        crate::kobj::debugcon(match r {
            Ok(()) => "[pstore] the panic kept in the firmware variable RustuxPanic too\n",
            Err(_) => "[pstore] the firmware variable could not be written (no runtime services, or busy)\n",
        });
    }
}

/// [`panicked`] with the panic's own text (each architecture's panic
/// handler calls it after printing the message)
pub fn panic_info(info: &core::panic::PanicInfo) {
    struct B {
        b: [u8; 1024],
        n: usize,
    }
    impl core::fmt::Write for B {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let k = s.len().min(self.b.len() - self.n);
            self.b[self.n..self.n + k].copy_from_slice(&s.as_bytes()[..k]);
            self.n += k;
            Ok(())
        }
    }
    let mut b = B { b: [0; 1024], n: 0 };
    let _ = core::fmt::Write::write_fmt(&mut b, format_args!("{}", info));
    panicked(&b.b[..b.n]);
}

/// The previous boot's log (debuglog_read's option 1): bytes copied, or
/// None if there is none
pub fn previous(out: &mut [u8]) -> Option<usize> {
    let n = PREV_LEN.load(Ordering::Acquire);
    if n == 0 {
        return None;
    }
    let k = n.min(out.len());
    out[..k].copy_from_slice(&PREV.get()[..k]);
    Some(k)
}

#[cfg(feature = "uefi")]
const fn utf16<const N: usize>(s: &[u8]) -> [u16; N] {
    let mut o = [0u16; N];
    let mut i = 0;
    while i < s.len() && i < N - 1 {
        o[i] = s[i] as u16;
        i += 1;
    }
    o
}

/// A line put together without allocating (the panic path)
struct Line {
    b: [u8; 2048],
    n: usize,
}

impl Line {
    const fn new() -> Self {
        Self { b: [0; 2048], n: 0 }
    }
    fn b(&mut self, s: &[u8]) -> &mut Self {
        let k = s.len().min(self.b.len() - self.n);
        self.b[self.n..self.n + k].copy_from_slice(&s[..k]);
        self.n += k;
        self
    }
    fn s(&mut self, s: &str) -> &mut Self {
        self.b(s.as_bytes())
    }
    fn num(&mut self, mut v: u64) -> &mut Self {
        let mut d = [0u8; 20];
        let mut i = d.len();
        loop {
            i -= 1;
            d[i] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        self.b(&d[i..])
    }
    fn hex(&mut self, v: u64) -> &mut Self {
        let mut d = [0u8; 16];
        for (i, c) in d.iter_mut().enumerate() {
            let x = ((v >> (60 - 4 * i)) & 0xf) as u8;
            *c = if x < 10 { b'0' + x } else { b'a' + x - 10 };
        }
        let first = d.iter().position(|&c| c != b'0').unwrap_or(15);
        self.b(&d[first..])
    }
    fn as_bytes(&self) -> &[u8] {
        &self.b[..self.n]
    }
}

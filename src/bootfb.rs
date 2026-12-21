// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The firmware's framebuffer (UEFI GOP), on every architecture: chosen
//! and recorded while boot services run (`capture`), logged later
//! (`log_gops`), and the text console started on it (`init_console`) at
//! an address the architecture maps it at (x86-64: the direct map, or
//! the device window for a framebuffer above it; aarch64 and riscv64:
//! the device window, write-combining or non-cacheable, `map_wc`). The
//! display service gets it through `display_claim` (kobj::display).
//! Moved here from x86-64's kmain (2026-12-20, for aarch64 and riscv64).

fn say(s: &str) {
    crate::klog::write(s.as_bytes());
}

/// Framebuffer information saved from GOP before ExitBootServices
#[derive(Clone, Copy)]
pub struct FbInfo {
    /// Physical address
    pub addr: u64,
    pub size: u64,      // bytes
    pub width: usize,   // visible pixels
    pub height: usize,
    pub stride: usize,  // pixels per scan line (>= width)
    /// true when byte 0 of a pixel is blue (UEFI PixelBlueGreenRedReserved)
    pub blue_first: bool,
}

/// Set once while boot services run; read-only afterwards
static FB: crate::sync::BootCell<FbInfo> = crate::sync::BootCell::new(FbInfo {
    addr: 0, size: 0, width: 0, height: 0, stride: 0, blue_first: true,
});

/// The framebuffer GOP described (None: the firmware left none the
/// kernel can draw on)
pub fn info() -> Option<FbInfo> {
    let f = *FB.get();
    if f.addr == 0 { None } else { Some(f) }
}

/// Query GOP once, while boot services are active, and save the
/// framebuffer address, geometry and pixel layout; `video` is the
/// command line's `video=` (the mode; see below)
pub fn capture(video: Option<&str>) {
    use uefi::boot;
    use uefi::proto::console::gop::{GraphicsOutput, PixelFormat as GopFormat};

    let Ok(handle) = boot::get_handle_for_protocol::<GraphicsOutput>() else {
        return;
    };
    choose_mode(handle, video);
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
    crate::kobj::display::set_boot_framebuffer(crate::kobj::display::BootFb {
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

static MODE_NOTE: crate::sync::BootCell<Option<ModeNote>> = crate::sync::BootCell::new(None);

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

fn choose_mode(handle: uefi::Handle, asked: Option<&str>) {
    use uefi::boot;
    use uefi::proto::console::gop::{GraphicsOutput, PixelFormat as GopFormat};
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
static GOPS: crate::sync::BootCell<([GopSeen; 8], usize)> = crate::sync::BootCell::new(([GOP_NONE; 8], 0));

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
pub fn log_gops() {
    use core::fmt::Write;
    let (list, n) = GOPS.get();
    let mut l = Line { buf: [0; 160], len: 0 };
    let _ = write!(l, "[gop] {} graphics output{} from the firmware\n", n, if *n == 1 { "" } else { "s" });
    say(core::str::from_utf8(&l.buf[..l.len]).unwrap_or(""));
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
        say(core::str::from_utf8(&l.buf[..l.len]).unwrap_or(""));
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
        say(core::str::from_utf8(&l.buf[..l.len]).unwrap_or(""));
    }
}

/// The text console on the framebuffer, drawn at `base` (the kernel's
/// address of `info().addr`); false if there is no framebuffer
///
/// # Safety
/// `base` maps the whole framebuffer, writable, for good.
pub unsafe fn init_console(base: u64) -> bool {
    use crate::drivers::display::{init as display_init, Framebuffer, PixelFormat};
    let Some(f) = info() else { return false };
    // GOP framebuffers are 32 bits per pixel; rows are `stride` pixels
    // apart. The display driver's PixelFormat::RGB stores blue in byte 0
    // (UEFI Bgr).
    let format = if f.blue_first { PixelFormat::RGB } else { PixelFormat::BGR };
    display_init(Framebuffer::new(base, f.width, f.height, f.stride * 4, 32, format));
    true
}

/// The text console on the framebuffer for an architecture that maps it
/// in its device window (aarch64, riscv64): `map` gives the kernel's
/// address of (physical address, size); `quiet` as the command line's.
/// Says what came of it, then the outputs (`log_gops`).
pub fn start_console(map: impl FnOnce(u64, u64) -> Result<u64, &'static str>, quiet: bool) {
    use core::fmt::Write;
    let Some(f) = info() else {
        say("[DISPLAY] no framebuffer from the firmware (GOP)\n");
        return;
    };
    crate::drivers::display::set_quiet(quiet);
    let mut l = Line { buf: [0; 160], len: 0 };
    let _ = match map(f.addr, f.size) {
        // (mapped for good: the device window is never unmapped)
        Ok(base) => {
            unsafe { init_console(base) };
            write!(l, "[DISPLAY] text console on the firmware's framebuffer: {}x{} at {:#x}\n", f.width, f.height, f.addr)
        }
        Err(e) => write!(l, "[DISPLAY] the framebuffer is not mapped: {}\n", e),
    };
    say(core::str::from_utf8(&l.buf[..l.len]).unwrap_or(""));
    log_gops();
}

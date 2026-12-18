// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The system image from a file (`bootfs=PATH` on the command line), read
//! through the firmware before ExitBootServices, from the volume the kernel
//! itself was loaded from: the boot partition (XBOOTLDR) for an installed
//! system, the live medium's FAT partition otherwise (docs/BOOT.md "The
//! boot partition"). The same on every architecture.

use uefi::boot::{self, AllocateType, MemoryType};
use uefi::proto::media::file::{File, FileAttribute, FileInfo, FileMode};

/// Read PATH (`/` or `\` separated, from the volume's root) into pages of
/// LOADER_DATA (the kernel's page allocator leaves them alone): their
/// physical address and length, whole pages padded with zeros. None when
/// the file is missing, empty or unreadable.
pub fn load_file(path: &str) -> Option<(u64, usize)> {
    let mut wide = [0u16; 260];
    let mut n = 0;
    for b in path.bytes() {
        if n == wide.len() - 1 || !b.is_ascii() {
            return None;
        }
        wide[n] = if b == b'/' { b'\\' as u16 } else { b as u16 };
        n += 1;
    }
    load_wide(&wide[..n + 1])
}

/// The image named after this kernel's own file, beside it: a kernel
/// started as \EFI\Rustica\rustux-0.2.60.efi reads system-0.2.60.img (and
/// rustux.efi, system.img). So entries need no bootfs=, and an older rpg's
/// entries (the old layout) start a kernel without an image too.
pub fn load_beside_kernel() -> Option<(u64, usize)> {
    use uefi::proto::device_path::{DeviceSubType, DeviceType};
    use uefi::proto::loaded_image::LoadedImage;
    let mut wide = [0u16; 260];
    let mut n = 0;
    {
        let li = boot::open_protocol_exclusive::<LoadedImage>(boot::image_handle()).ok()?;
        let fp = li.file_path()?;
        for node in fp.node_iter() {
            if node.device_type() != DeviceType::MEDIA || node.sub_type() != DeviceSubType::MEDIA_FILE_PATH {
                continue;
            }
            let d = node.data();
            if n > 0 && wide[n - 1] != b'\\' as u16 && n < wide.len() - 1 {
                wide[n] = b'\\' as u16;
                n += 1;
            }
            for c in d.chunks_exact(2) {
                let u = u16::from_le_bytes([c[0], c[1]]);
                if u == 0 {
                    break;
                }
                if n == wide.len() - 1 {
                    return None;
                }
                wide[n] = if u == b'/' as u16 { b'\\' as u16 } else { u };
                n += 1;
            }
        }
    }
    // ...\rustux[-V].efi -> ...\system[-V].img
    let name_at = wide[..n].iter().rposition(|&c| c == b'\\' as u16).map_or(0, |i| i + 1);
    let name = &wide[name_at..n];
    let lower = |c: u16| if (b'A' as u16..=b'Z' as u16).contains(&c) { c + 32 } else { c };
    let starts = name.len() >= 6 && name[..6].iter().map(|&c| lower(c)).eq("rustux".bytes().map(u16::from));
    let ends = name.len() >= 10 && name[name.len() - 4..].iter().map(|&c| lower(c)).eq(".efi".bytes().map(u16::from));
    if !starts || !ends {
        return None;
    }
    // (no heap yet this early: fixed buffers only)
    let mut out = [0u16; 260];
    let mut k = 0;
    let mut push = |c: u16| {
        if k < out.len() - 1 {
            out[k] = c;
            k += 1;
        }
    };
    wide[..name_at].iter().for_each(|&c| push(c));
    "system".bytes().for_each(|b| push(b as u16));
    name[6..name.len() - 4].iter().for_each(|&c| push(c));
    ".img".bytes().for_each(|b| push(b as u16));
    if k >= out.len() - 1 {
        return None;
    }
    load_wide(&out[..k + 1])
}

/// load_file for a NUL-terminated UTF-16 path
fn load_wide(wide: &[u16]) -> Option<(u64, usize)> {
    let name = uefi::CStr16::from_u16_with_nul(wide).ok()?;
    let mut sfs = boot::get_image_file_system(boot::image_handle()).ok()?;
    let mut root = sfs.open_volume().ok()?;
    let mut file = root.open(name, FileMode::Read, FileAttribute::empty()).ok()?.into_regular_file()?;
    let mut info_buf = [0u8; 512];
    let size = file.get_info::<FileInfo>(&mut info_buf).ok()?.file_size() as usize;
    if size == 0 {
        return None;
    }
    let pages = size.div_ceil(4096);
    let mem = boot::allocate_pages(AllocateType::AnyPages, MemoryType::LOADER_DATA, pages).ok()?;
    // (UEFI runs identity mapped: the pointer is the physical address)
    let buf = unsafe { core::slice::from_raw_parts_mut(mem.as_ptr(), pages * 4096) };
    buf.fill(0);
    let mut got = 0;
    while got < size {
        match file.read(&mut buf[got..size]) {
            Ok(0) | Err(_) => break,
            Ok(k) => got += k,
        }
    }
    if got != size {
        unsafe { let _ = boot::free_pages(mem, pages); }
        return None;
    }
    Some((mem.as_ptr() as u64, pages * 4096))
}

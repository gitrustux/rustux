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
    let name = uefi::CStr16::from_u16_with_nul(&wide[..n + 1]).ok()?;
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

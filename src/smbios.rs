// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The firmware's names (FoxLabs AI1, 2026-12-22): the UEFI firmware's
//! vendor and revision, and from the SMBIOS tables the BIOS's vendor,
//! version and date, the computer's maker, model, version and family, and
//! the board's maker, model and version. Read once before
//! ExitBootServices (the tables are the firmware's, found through the
//! configuration table), kept as `key=value` lines that
//! `system_get_firmware` (0x9E) gives to anyone: no serial numbers, UUIDs
//! or asset tags, which identify the machine.

use crate::sync::BootCell;

const MAX: usize = 1536;
static TEXT: BootCell<([u8; MAX], usize)> = BootCell::new(([0; MAX], 0));

struct Out<'a> {
    buf: &'a mut [u8; MAX],
    n: usize,
}

impl Out<'_> {
    fn put(&mut self, b: &[u8]) {
        let k = b.len().min(MAX - self.n);
        self.buf[self.n..self.n + k].copy_from_slice(&b[..k]);
        self.n += k;
    }

    /// One `key=value` line; a value that is empty or a maker's placeholder
    /// is left out
    fn line(&mut self, key: &[u8], value: &[u8]) {
        let v = trim(value);
        if v.is_empty() || is_placeholder(v) || self.n + key.len() + v.len() + 2 > MAX {
            return;
        }
        self.put(key);
        self.put(b"=");
        for &c in v {
            self.put(&[if (0x20..0x7f).contains(&c) { c } else { b'?' }]);
        }
        self.put(b"\n");
    }

    fn number(&mut self, key: &[u8], mut v: u64) {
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
        let digits = d;
        self.line(key, &digits[i..]);
    }
}

fn trim(v: &[u8]) -> &[u8] {
    let s = v.iter().position(|&c| c != b' ').unwrap_or(v.len());
    let e = v.iter().rposition(|&c| c != b' ').map_or(s, |e| e + 1);
    &v[s..e.max(s)]
}

/// What makers leave in fields they did not fill
fn is_placeholder(v: &[u8]) -> bool {
    const P: [&[u8]; 6] = [b"to be filled by o.e.m.", b"default string", b"not applicable", b"not specified", b"none", b"o.e.m."];
    P.iter().any(|p| p.len() == v.len() && p.iter().zip(v).all(|(a, b)| *a == b.to_ascii_lowercase()))
}

/// The `n`th string (from 1) of a structure whose strings start at `s`
fn string(s: &[u8], n: u8) -> &[u8] {
    if n == 0 {
        return b"";
    }
    let mut k = 1;
    for part in s.split(|&c| c == 0) {
        if part.is_empty() {
            return b"";
        }
        if k == n {
            return part;
        }
        k += 1;
    }
    b""
}

/// The structures of an SMBIOS table: each one's type, formatted part and
/// strings
fn structures(table: &[u8], mut f: impl FnMut(u8, &[u8], &[u8])) {
    let mut i = 0;
    while i + 4 <= table.len() {
        let (t, len) = (table[i], table[i + 1] as usize);
        if len < 4 || i + len > table.len() {
            return;
        }
        let fmt = &table[i..i + len];
        // The strings end with two NULs
        let mut j = i + len;
        while j + 1 < table.len() && !(table[j] == 0 && table[j + 1] == 0) {
            j += 1;
        }
        if j + 1 >= table.len() {
            return;
        }
        f(t, fmt, &table[i + len..j + 1]);
        if t == 127 {
            return;
        }
        i = j + 2;
    }
}

fn field(fmt: &[u8], at: usize) -> u8 {
    fmt.get(at).copied().unwrap_or(0)
}

/// The SMBIOS table an entry point describes: its address, length and
/// version, if the anchor and checksum hold
fn entry_point(p: u64) -> Option<(u64, usize, u8, u8)> {
    // SAFETY: the configuration table's address, identity-mapped by the
    // firmware before ExitBootServices; the entry point is at most 32 bytes
    let e = unsafe { core::slice::from_raw_parts(p as *const u8, 32) };
    if &e[..5] == b"_SM3_" {
        let len = (e[6] as usize).min(32);
        if e[..len].iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0 {
            return None;
        }
        let max = u32::from_le_bytes(e[12..16].try_into().ok()?) as usize;
        let addr = u64::from_le_bytes(e[16..24].try_into().ok()?);
        return Some((addr, max, e[7], e[8]));
    }
    if &e[..4] == b"_SM_" {
        let len = (e[5] as usize).min(32);
        if e[..len].iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0 {
            return None;
        }
        let tlen = u16::from_le_bytes([e[22], e[23]]) as usize;
        let addr = u32::from_le_bytes(e[24..28].try_into().ok()?) as u64;
        return Some((addr, tlen, e[6], e[7]));
    }
    None
}

/// Read the firmware's names (one CPU, before ExitBootServices; no heap)
pub fn capture() {
    use uefi::table::cfg::ConfigTableEntry;
    // SAFETY: one CPU, before anything reads it
    let cell = unsafe { TEXT.boot_mut() };
    let mut o = Out { buf: &mut cell.0, n: 0 };
    // The UEFI firmware's own vendor (UTF-16) and revision
    let mut v = [0u8; 96];
    let mut k = 0;
    for c in uefi::system::firmware_vendor().iter() {
        if k == v.len() {
            break;
        }
        let c = u16::from(*c);
        v[k] = if (0x20..0x7f).contains(&c) { c as u8 } else { b'?' };
        k += 1;
    }
    o.line(b"firmware.vendor", &v[..k]);
    let r = uefi::system::firmware_revision();
    o.number(b"firmware.revision", r as u64);
    let rev = uefi::system::uefi_revision();
    let mut uv = [0u8; 8];
    let (maj, min) = (rev.major() as u8, (rev.minor() / 10) as u8);
    uv[0] = b'0' + maj % 10;
    uv[1] = b'.';
    uv[2] = b'0' + min % 10;
    o.line(b"uefi.version", &uv[..3]);
    let mut ep3 = None;
    let mut ep2 = None;
    uefi::system::with_config_table(|t| {
        for e in t {
            if e.guid == ConfigTableEntry::SMBIOS3_GUID {
                ep3 = Some(e.address as u64);
            } else if e.guid == ConfigTableEntry::SMBIOS_GUID {
                ep2 = Some(e.address as u64);
            }
        }
    });
    let Some((addr, len, maj, min)) = ep3.and_then(entry_point).or_else(|| ep2.and_then(entry_point)) else {
        o.line(b"smbios", b"none");
        cell.1 = o.n;
        return;
    };
    if addr == 0 || len == 0 || len > 1 << 20 {
        o.line(b"smbios", b"unreadable");
        cell.1 = o.n;
        return;
    }
    let mut sv = [0u8; 8];
    sv[0] = b'0' + maj % 10;
    sv[1] = b'.';
    sv[2] = b'0' + min % 10;
    o.line(b"smbios.version", &sv[..3]);
    // SAFETY: the table the checked entry point names, identity-mapped
    // before ExitBootServices
    let table = unsafe { core::slice::from_raw_parts(addr as *const u8, len) };
    let mut seen = [false; 3];
    structures(table, |t, fmt, s| match t {
        0 if !seen[0] => {
            seen[0] = true;
            o.line(b"bios.vendor", string(s, field(fmt, 4)));
            o.line(b"bios.version", string(s, field(fmt, 5)));
            o.line(b"bios.date", string(s, field(fmt, 8)));
        }
        1 if !seen[1] => {
            seen[1] = true;
            o.line(b"system.manufacturer", string(s, field(fmt, 4)));
            o.line(b"system.product", string(s, field(fmt, 5)));
            o.line(b"system.version", string(s, field(fmt, 6)));
            // (7, the serial number, and 8-23, the UUID, are left out)
            if fmt.len() > 0x1A {
                o.line(b"system.family", string(s, field(fmt, 0x1A)));
            }
        }
        2 if !seen[2] => {
            seen[2] = true;
            o.line(b"board.manufacturer", string(s, field(fmt, 4)));
            o.line(b"board.product", string(s, field(fmt, 5)));
            o.line(b"board.version", string(s, field(fmt, 6)));
        }
        _ => {}
    });
    cell.1 = o.n;
}

/// The lines read at boot
pub fn text() -> &'static [u8] {
    let (buf, n) = TEXT.get();
    &buf[..*n]
}

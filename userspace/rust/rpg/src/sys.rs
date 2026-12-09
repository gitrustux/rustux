// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The few C library calls rpg needs beyond std: the same on Rustux's C
//! library and on Linux (the publishing side runs rpg build there).

extern "C" {
    fn geteuid() -> u32;
    fn getpid() -> i32;
    fn kill(pid: i32, sig: i32) -> i32;
    fn sync();
    fn clock_gettime(clock: i32, ts: *mut [i64; 2]) -> i32;
    fn lchown(path: *const u8, uid: u32, gid: u32) -> i32;
    fn statvfs(path: *const u8, s: *mut [u64; 16]) -> i32;
}

/// Bytes free on the filesystem PATH is on (None: not known). struct
/// statvfs starts f_bsize, f_frsize, f_blocks, f_bfree, f_bavail on
/// Rustux's C library and glibc alike, each 8 bytes
pub fn free_bytes(path: &std::path::Path) -> Option<u64> {
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    let mut s = [0u64; 16];
    if unsafe { statvfs(c.as_ptr() as *const u8, &mut s) } != 0 || s[2] == 0 {
        return None;
    }
    let unit = if s[1] != 0 { s[1] } else { s[0] };
    Some(s[4].saturating_mul(unit))
}

pub fn is_root() -> bool {
    unsafe { geteuid() == 0 }
}

pub fn pid() -> i32 {
    unsafe { getpid() }
}

/// Is there a process with this ID?
pub fn alive(pid: i32) -> bool {
    pid > 0 && unsafe { kill(pid, 0) } == 0
}

/// Everything written so far on its way to the disks
pub fn sync_all() {
    unsafe { sync() }
}

/// Seconds since this computer started (CLOCK_MONOTONIC): smaller than
/// a lock's means the computer was restarted since
pub fn uptime() -> i64 {
    let mut ts = [0i64; 2];
    unsafe { clock_gettime(1, &mut ts) };
    ts[0]
}

pub fn chown(path: &std::path::Path, uid: u32, gid: u32) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let mut p = path.as_os_str().as_bytes().to_vec();
    p.push(0);
    if unsafe { lchown(p.as_ptr(), uid, gid) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The few Rustux system calls a service and its clients need
//! (<rustux/syscalls.h>, <rustux/service.h>): channels with their
//! sender's credentials, sockets, waiting, publishing and connecting to
//! /svc/... (from netd's, LB9 2026-12-11, for labd and its clients).


pub type Handle = u32;

pub const OK: i64 = 0;
pub const ERR_SHOULD_WAIT: i64 = -13;
pub const ERR_TIMED_OUT: i64 = -12;
pub const CHANNEL_READABLE: u32 = 1 << 0;
pub const WRITABLE: u32 = 1 << 1;
pub const PEER_CLOSED: u32 = 1 << 2;
pub const TIME_INFINITE: u64 = u64::MAX;

extern "C" {
    // The C library's system call (each architecture's in <rustux/arch.h>)
    fn __rx_syscall(n: i64, a: i64, b: i64, c: i64, d: i64, e: i64, f: i64) -> i64;
}

#[inline]
unsafe fn syscall(n: i64, a: i64, b: i64, c: i64, d: i64, e: i64, f: i64) -> i64 {
    __rx_syscall(n, a, b, c, d, e, f)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WaitItem {
    pub handle: Handle,
    pub waitfor: u32,
    pub pending: u32,
}

/// Who wrote a message (rx_sender_t)
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Sender {
    pub pid: u64,
    pub uid: u32,
    pub gid: u32,
    pub euid: u32,
    pub egid: u32,
    pub ngroups: u32,
    pub _pad: u32,
    pub groups: [u32; 16],
}

pub fn close(h: Handle) {
    unsafe { syscall(0x07, h as i64, 0, 0, 0, 0, 0) };
}

pub fn channel_create() -> Option<(Handle, Handle)> {
    let (mut a, mut b) = (0u32, 0u32);
    let r = unsafe { syscall(0x20, 0, &mut a as *mut u32 as i64, &mut b as *mut u32 as i64, 0, 0, 0) };
    (r == OK).then_some((a, b))
}

pub fn channel_write(h: Handle, data: &[u8], handles: &[Handle]) -> i64 {
    unsafe {
        syscall(0x21, h as i64, 0, data.as_ptr() as i64, data.len() as i64, handles.as_ptr() as i64, handles.len() as i64)
    }
}

/// One message: Ok((bytes, handle)), Err(status) (SHOULD_WAIT: none)
pub fn channel_read(h: Handle, buf: &mut [u8], sender: Option<&mut Sender>) -> Result<(usize, Option<Handle>), i64> {
    #[repr(C)]
    struct Actual {
        n: [u32; 2],
        s: Sender,
    }
    let mut a = Actual { n: [0, 0], s: Sender::default() };
    let mut hs = [0u32; 1];
    let caps = buf.len() as u64 | (1u64 << 32);
    let opts = if sender.is_some() { 1 } else { 0 };
    let r = unsafe { syscall(0x22, h as i64, opts, buf.as_mut_ptr() as i64, hs.as_mut_ptr() as i64, caps as i64, &mut a as *mut Actual as i64) };
    if r != OK {
        return Err(r);
    }
    if let Some(s) = sender {
        *s = a.s;
    }
    Ok((a.n[0] as usize, (a.n[1] > 0).then_some(hs[0])))
}

pub fn socket_create() -> Option<(Handle, Handle)> {
    let (mut a, mut b) = (0u32, 0u32);
    let r = unsafe { syscall(0x2A, 0, &mut a as *mut u32 as i64, &mut b as *mut u32 as i64, 0, 0, 0) };
    (r == OK).then_some((a, b))
}

/// Bytes written (Err SHOULD_WAIT when full, PEER_CLOSED when the other end is gone)
pub fn socket_write(h: Handle, data: &[u8]) -> Result<usize, i64> {
    let mut n = 0u64;
    let r = unsafe { syscall(0x2B, h as i64, 0, data.as_ptr() as i64, data.len() as i64, &mut n as *mut u64 as i64, 0) };
    if r == OK { Ok(n as usize) } else { Err(r) }
}

/// Write no more on this end (the other end reads end-of-stream)
pub fn socket_shutdown_write(h: Handle) {
    let mut n = 0u64;
    unsafe { syscall(0x2B, h as i64, 1, 0, 0, &mut n as *mut u64 as i64, 0) };
}

/// Bytes read (Err SHOULD_WAIT when none yet, PEER_CLOSED at the end)
pub fn socket_read(h: Handle, buf: &mut [u8]) -> Result<usize, i64> {
    let mut n = 0u64;
    let r = unsafe { syscall(0x2C, h as i64, 0, buf.as_mut_ptr() as i64, buf.len() as i64, &mut n as *mut u64 as i64, 0) };
    if r == OK { Ok(n as usize) } else { Err(r) }
}

pub fn wait_many(items: &mut [WaitItem], deadline: u64) -> i64 {
    unsafe { syscall(0x27, items.as_mut_ptr() as i64, items.len() as i64, deadline as i64, 0, 0, 0) }
}

pub fn monotonic() -> u64 {
    unsafe { syscall(0x40, 0, 0, 0, 0, 0, 0) as u64 }
}

extern "C" {
    fn rx_service_publish(path: *const u8, h: Handle) -> i32;
}

/// Publish a service: the handle to read new connections from
pub fn publish(path: &str) -> Option<Handle> {
    let (ours, theirs) = channel_create()?;
    let p = std::ffi::CString::new(path).ok()?;
    if unsafe { rx_service_publish(p.as_ptr() as *const u8, theirs) } < 0 {
        close(ours);
        return None;
    }
    Some(ours)
}

/// New connections to a published service (each a channel)
pub fn accept_all(listener: Handle) -> Vec<Handle> {
    let mut out = Vec::new();
    let mut buf = [0u8; 64];
    while let Ok((_, h)) = channel_read(listener, &mut buf, None) {
        if let Some(h) = h {
            out.push(h);
        }
    }
    out
}

extern "C" {
    fn rx_service_connect(path: *const u8, out: *mut Handle) -> i32;
}

/// Connect to a service (/svc/lab): the channel, or the negative errno
pub fn connect(path: &str) -> Result<Handle, i32> {
    let p = std::ffi::CString::new(path).map_err(|_| -22)?;
    let mut h: Handle = 0;
    let r = unsafe { rx_service_connect(p.as_ptr() as *const u8, &mut h) };
    if r < 0 { Err(r) } else { Ok(h) }
}

/// Wait for one handle's signals (or the deadline, monotonic ns)
pub fn wait_one(h: Handle, signals: u32, deadline: u64) -> u32 {
    let mut it = [WaitItem { handle: h, waitfor: signals, pending: 0 }];
    wait_many(&mut it, deadline);
    it[0].pending
}

/// Everything until the other end stops writing (or closes)
pub fn socket_read_all(h: Handle, limit: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 65536];
    loop {
        match socket_read(h, &mut buf) {
            Ok(0) => return Ok(out),
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() > limit {
                    return Err(format!("more than {} bytes", limit));
                }
            }
            Err(ERR_SHOULD_WAIT) => {
                wait_one(h, CHANNEL_READABLE | PEER_CLOSED, TIME_INFINITE);
            }
            Err(_) => return Ok(out), // the other end is gone: what came is all
        }
    }
}

/// All of `data`, waiting while the socket is full; false if the other end went away
pub fn socket_write_all(h: Handle, mut data: &[u8]) -> bool {
    while !data.is_empty() {
        match socket_write(h, data) {
            Ok(n) => data = &data[n..],
            Err(ERR_SHOULD_WAIT) => {
                wait_one(h, WRITABLE | PEER_CLOSED, TIME_INFINITE);
            }
            Err(_) => return false,
        }
    }
    true
}

/// Read one line (without its '\n'), buffering what comes after it in `pending`; None at the end
pub fn socket_read_line(h: Handle, pending: &mut Vec<u8>) -> Option<String> {
    socket_read_line_max(h, pending, usize::MAX)
}

/// The same, None also past `max` bytes
pub fn socket_read_line_max(h: Handle, pending: &mut Vec<u8>, max: usize) -> Option<String> {
    let mut buf = vec![0u8; 65536];
    loop {
        if pending.len() > max && !pending.contains(&b'\n') {
            return None;
        }
        if let Some(i) = pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = pending.drain(..=i).collect();
            return Some(String::from_utf8_lossy(&line[..line.len() - 1]).to_string());
        }
        match socket_read(h, &mut buf) {
            Ok(0) => {}
            Ok(n) => {
                pending.extend_from_slice(&buf[..n]);
                continue;
            }
            Err(ERR_SHOULD_WAIT) => {
                wait_one(h, CHANNEL_READABLE | PEER_CLOSED, TIME_INFINITE);
                continue;
            }
            Err(_) => {}
        }
        // the end: a last line without '\n'
        if pending.is_empty() {
            return None;
        }
        let line = String::from_utf8_lossy(pending).to_string();
        pending.clear();
        return Some(line);
    }
}

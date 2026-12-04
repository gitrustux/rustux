// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by the GNU General Public License,
// version 2 (NetSurf's), found in userspace/ports/netsurf/src/COPYING.

//! NetSurf's core, through its Rustica frontend's C interface (rxns.h in
//! userspace/ports/netsurf/src/frontends/rustica). Everything on the
//! browser's one thread.

use std::ffi::{c_char, c_int, c_void, CStr, CString};

#[repr(C)]
pub struct RxTab {
    _p: [u8; 0],
}

#[repr(C)]
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct State {
    pub loading: c_int,
    pub can_back: c_int,
    pub can_forward: c_int,
    pub pointer: c_int,
    pub found: c_int,
    pub width: c_int,
    pub height: c_int,
    pub scroll_x: c_int,
    pub scroll_y: c_int,
    pub zoom: f32,
}

#[repr(C)]
#[allow(dead_code)]
struct RawDownload {
    name: *const c_char,
    path: *const c_char,
    done: u64,
    total: u64,
    state: c_int,
    error: *const c_char,
}

extern "C" {
    fn rxns_init(width: c_int, height: c_int, scale: f32) -> c_int;
    fn rxns_finish();
    fn rxns_poll() -> c_int;
    fn rxns_resize(width: c_int, height: c_int);
    fn rxns_tab_new(url: *const c_char, parent: *mut RxTab) -> *mut RxTab;
    fn rxns_tab_opened() -> *mut RxTab;
    fn rxns_tab_close(t: *mut RxTab);
    fn rxns_set_active(t: *mut RxTab);
    fn rxns_navigate(t: *mut RxTab, url: *const c_char) -> c_int;
    fn rxns_back(t: *mut RxTab);
    fn rxns_forward(t: *mut RxTab);
    fn rxns_reload(t: *mut RxTab, all: c_int);
    fn rxns_stop(t: *mut RxTab);
    fn rxns_title(t: *mut RxTab) -> *const c_char;
    fn rxns_url(t: *mut RxTab) -> *const c_char;
    fn rxns_status(t: *mut RxTab) -> *const c_char;
    fn rxns_state(t: *mut RxTab, s: *mut State);
    fn rxns_zoom(t: *mut RxTab, v: f32, absolute: c_int);
    fn rxns_mouse(t: *mut RxTab, kind: c_int, button: c_int, x: c_int, y: c_int, mods: c_int);
    fn rxns_wheel(t: *mut RxTab, x: c_int, y: c_int, dx: c_int, dy: c_int);
    fn rxns_key(t: *mut RxTab, key: u32) -> c_int;
    fn rxns_scroll(t: *mut RxTab, x: c_int, y: c_int, absolute: c_int);
    fn rxns_find(t: *mut RxTab, text: *const c_char, flags: c_int);
    fn rxns_pixels(width: *mut c_int, height: *mut c_int, stride: *mut c_int, changed: *mut c_int) -> *const u32;
    fn rxns_caret(x: *mut c_int, y: *mut c_int, h: *mut c_int) -> c_int;
    fn rxns_clipboard_offer(text: *const c_char);
    fn rxns_clipboard_take() -> *mut c_char;
    fn rxns_free(p: *mut c_void);
    fn rxns_complete(prefix: *const c_char, out: *mut *mut c_char, max: c_int) -> c_int;
    #[allow(dead_code)]
    fn rxns_download(i: c_int, d: *mut RawDownload) -> c_int;
    fn rxns_message() -> *const c_char;
}

fn text(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}

pub const MOD_SHIFT: i32 = 1;
pub const MOD_CTRL: i32 = 2;
pub const MOD_ALT: i32 = 4;
pub const FIND_CASE: i32 = 1;
pub const FIND_BACK: i32 = 2;

/// NetSurf's keys (netsurf/keypress.h) other than characters
pub mod key {
    pub const SELECT_ALL: u32 = 1;
    pub const COPY: u32 = 3;
    pub const DELETE_LEFT: u32 = 8;
    pub const TAB: u32 = 9;
    pub const SHIFT_TAB: u32 = 11;
    pub const CR: u32 = 13;
    pub const PASTE: u32 = 22;
    pub const CUT: u32 = 24;
    pub const ESCAPE: u32 = 27;
    pub const LEFT: u32 = 28;
    pub const RIGHT: u32 = 29;
    pub const UP: u32 = 30;
    pub const DOWN: u32 = 31;
    pub const DELETE_RIGHT: u32 = 127;
    pub const LINE_START: u32 = 128;
    pub const LINE_END: u32 = 129;
    pub const TEXT_START: u32 = 130;
    pub const TEXT_END: u32 = 131;
    pub const WORD_LEFT: u32 = 132;
    pub const WORD_RIGHT: u32 = 134;
    pub const PAGE_UP: u32 = 136;
    pub const PAGE_DOWN: u32 = 137;
    pub const UNDO: u32 = 140;
    pub const REDO: u32 = 141;
}

pub fn init(width: i32, height: i32, scale: f32) -> Result<(), ()> {
    if unsafe { rxns_init(width, height, scale) } == 0 {
        Ok(())
    } else {
        Err(())
    }
}

pub fn finish() {
    unsafe { rxns_finish() }
}

/// Run what is due: milliseconds until more is (None: nothing waits)
pub fn poll() -> Option<u64> {
    let t = unsafe { rxns_poll() };
    if t < 0 {
        None
    } else {
        Some(t as u64)
    }
}

pub fn resize(width: i32, height: i32) {
    unsafe { rxns_resize(width, height) }
}

/// The content area's pixels (0x00RRGGBB), its width, height and stride,
/// and whether they changed
pub fn pixels<'a>() -> (&'a [u32], usize, usize, usize, bool) {
    let (mut w, mut h, mut s, mut c) = (0, 0, 0, 0);
    let p = unsafe { rxns_pixels(&mut w, &mut h, &mut s, &mut c) };
    if p.is_null() || w <= 0 || h <= 0 {
        return (&[], 0, 0, 0, false);
    }
    let px = unsafe { std::slice::from_raw_parts(p, (s * (h - 1) + w) as usize) };
    (px, w as usize, h as usize, s as usize, c != 0)
}

/// The text cursor in the content area: x, y, height
pub fn caret() -> Option<(i32, i32, i32)> {
    let (mut x, mut y, mut h) = (0, 0, 0);
    if unsafe { rxns_caret(&mut x, &mut y, &mut h) } != 0 {
        Some((x, y, h))
    } else {
        None
    }
}

pub fn clipboard_offer(t: &str) {
    let c = cstr(t);
    unsafe { rxns_clipboard_offer(c.as_ptr()) }
}

/// Text a page copied (once)
pub fn clipboard_take() -> Option<String> {
    let p = unsafe { rxns_clipboard_take() };
    if p.is_null() {
        return None;
    }
    let t = text(p);
    unsafe { rxns_free(p as *mut c_void) };
    Some(t)
}

/// Addresses visited matching prefix (no scheme, no www.)
pub fn complete(prefix: &str, max: usize) -> Vec<String> {
    let c = cstr(prefix);
    let mut out: Vec<*mut c_char> = vec![std::ptr::null_mut(); max];
    let n = unsafe { rxns_complete(c.as_ptr(), out.as_mut_ptr(), max as c_int) };
    let mut v = Vec::new();
    for p in out.into_iter().take(n.max(0) as usize) {
        v.push(text(p));
        unsafe { rxns_free(p as *mut c_void) };
    }
    v
}

#[allow(dead_code)] // the downloads window (WF2)
pub struct Download {
    pub name: String,
    pub path: String,
    pub done: u64,
    pub total: u64,
    /// 0 running, 1 done, 2 failed
    pub state: i32,
    pub error: String,
}

#[allow(dead_code)]
pub fn downloads() -> Vec<Download> {
    let mut v = Vec::new();
    let mut i = 0;
    loop {
        let mut d = RawDownload { name: std::ptr::null(), path: std::ptr::null(), done: 0, total: 0, state: 0, error: std::ptr::null() };
        if unsafe { rxns_download(i, &mut d) } == 0 {
            return v;
        }
        v.push(Download { name: text(d.name), path: text(d.path), done: d.done, total: d.total, state: d.state, error: text(d.error) });
        i += 1;
    }
}

/// A line to tell the user (once)
pub fn message() -> Option<String> {
    let p = unsafe { rxns_message() };
    if p.is_null() {
        None
    } else {
        Some(text(p))
    }
}

/// A NetSurf browser window: a tab
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tab(*mut RxTab);

impl Tab {
    pub fn new(url: Option<&str>, parent: Option<Tab>) -> Option<Tab> {
        let c = url.map(cstr);
        let p = unsafe { rxns_tab_new(c.as_ref().map(|c| c.as_ptr()).unwrap_or(std::ptr::null()), parent.map(|t| t.0).unwrap_or(std::ptr::null_mut())) };
        if p.is_null() {
            None
        } else {
            Some(Tab(p))
        }
    }
    /// A tab NetSurf opened (a link to a new window), each once
    pub fn opened() -> Option<Tab> {
        let p = unsafe { rxns_tab_opened() };
        if p.is_null() {
            None
        } else {
            Some(Tab(p))
        }
    }
    pub fn close(self) {
        unsafe { rxns_tab_close(self.0) }
    }
    pub fn activate(self) {
        unsafe { rxns_set_active(self.0) }
    }
    pub fn navigate(self, url: &str) -> bool {
        let c = cstr(url);
        unsafe { rxns_navigate(self.0, c.as_ptr()) == 0 }
    }
    pub fn back(self) {
        unsafe { rxns_back(self.0) }
    }
    pub fn forward(self) {
        unsafe { rxns_forward(self.0) }
    }
    pub fn reload(self, all: bool) {
        unsafe { rxns_reload(self.0, all as c_int) }
    }
    pub fn stop(self) {
        unsafe { rxns_stop(self.0) }
    }
    pub fn title(self) -> String {
        text(unsafe { rxns_title(self.0) })
    }
    pub fn url(self) -> String {
        text(unsafe { rxns_url(self.0) })
    }
    pub fn status(self) -> String {
        text(unsafe { rxns_status(self.0) })
    }
    pub fn state(self) -> State {
        let mut s = State::default();
        unsafe { rxns_state(self.0, &mut s) };
        s
    }
    pub fn zoom(self, v: f32, absolute: bool) {
        unsafe { rxns_zoom(self.0, v, absolute as c_int) }
    }
    /// kind 0 move, 1 press, 2 release; button 1 left, 2 right
    pub fn mouse(self, kind: i32, button: i32, x: i32, y: i32, mods: i32) {
        unsafe { rxns_mouse(self.0, kind, button, x, y, mods) }
    }
    pub fn wheel(self, x: i32, y: i32, dx: i32, dy: i32) {
        unsafe { rxns_wheel(self.0, x, y, dx, dy) }
    }
    /// A character or a key::*: whether the page used it
    pub fn key(self, k: u32) -> bool {
        unsafe { rxns_key(self.0, k) != 0 }
    }
    pub fn scroll(self, x: i32, y: i32, absolute: bool) {
        unsafe { rxns_scroll(self.0, x, y, absolute as c_int) }
    }
    /// Find text (empty: stop)
    pub fn find(self, t: &str, flags: i32) {
        let c = cstr(t);
        unsafe { rxns_find(self.0, if t.is_empty() { std::ptr::null() } else { c.as_ptr() }, flags) }
    }
}

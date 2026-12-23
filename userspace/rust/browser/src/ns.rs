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
    /// The tab's only page was a download (nothing to show)
    pub download_only: c_int,
}

#[repr(C)]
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
    fn rxns_download(i: c_int, d: *mut RawDownload) -> c_int;
    fn rxns_message() -> *const c_char;
    fn rxns_download_cancel(i: c_int) -> c_int;
    fn rxns_download_pause(i: c_int) -> c_int;
    fn rxns_download_resume(i: c_int) -> c_int;
    fn rxns_features(t: *mut RxTab, x: c_int, y: c_int, f: *mut RawFeatures) -> c_int;
    fn rxns_features_free(f: *mut RawFeatures);
    fn rxns_save(t: *mut RxTab, url: *const c_char) -> c_int;
    fn rxns_source(t: *mut RxTab, path: *const c_char) -> c_int;
    fn rxns_history(out: *mut *mut RawVisit) -> c_int;
    fn rxns_history_free(v: *mut RawVisit, n: c_int);
    fn rxns_history_forget(url: *const c_char);
    fn rxns_history_clear();
    fn rxns_private(on: c_int, clear_cookies: c_int);
    fn rxns_option(name: *const c_char, value: c_int) -> c_int;
    fn rxns_page_state(t: *mut RxTab) -> c_int;
    fn rxns_cookies(host: *const c_char, since: i64, remove: c_int) -> c_int;
    fn rxns_cache_clear();
    // The C library's portal (appctl: the file chooser, opening files)
    fn rx_portal_open(title: *const c_char, patterns: *const c_char, name: *mut c_char, cap: usize) -> c_int;
    fn rx_portal_save(title: *const c_char, suggested: *const c_char, name: *mut c_char, cap: usize) -> c_int;
    fn rx_portal_drop(title: *const c_char, path: *const c_char, name: *mut c_char, cap: usize) -> c_int;
    fn rx_portal_launch(path: *const c_char) -> c_int;
    fn rx_portal_reveal(path: *const c_char) -> c_int;
    fn rx_portal_settings(section: *const c_char) -> c_int;
    fn rx_portal_again(arg: *const c_char) -> c_int;
    fn rx_portal_url(url: *const c_char) -> c_int;
}

#[repr(C)]
struct RawFeatures {
    link: *mut c_char,
    link_title: *mut c_char,
    image: *mut c_char,
    editable: c_int,
    can_copy: c_int,
    can_cut: c_int,
    can_paste: c_int,
}

#[repr(C)]
struct RawVisit {
    url: *mut c_char,
    title: *mut c_char,
    time: i64,
    visits: c_int,
}

/// What is under the pointer (the right-click menu)
#[derive(Default, Debug, Clone)]
pub struct Features {
    pub link: Option<String>,
    pub link_title: String,
    pub image: Option<String>,
    pub editable: bool,
    pub can_copy: bool,
    pub can_cut: bool,
    pub can_paste: bool,
    /// A video under the pointer: its address (http/https; None for a
    /// stream a page feeds, as YouTube's) and whether there is one at all,
    /// with the time it is at (LB7)
    pub video: Option<String>,
    pub is_video: bool,
    pub video_time: f64,
}

#[derive(Clone, Debug)]
pub struct Visit {
    pub url: String,
    pub title: String,
    /// Seconds since 1970
    pub time: i64,
    #[allow(dead_code)] // (the history's order could use it)
    pub visits: i32,
}

/// The pages visited, newest first
pub fn history() -> Vec<Visit> {
    let mut p: *mut RawVisit = std::ptr::null_mut();
    let n = unsafe { rxns_history(&mut p) };
    let mut v = Vec::new();
    if !p.is_null() {
        for r in unsafe { std::slice::from_raw_parts(p, n.max(0) as usize) } {
            v.push(Visit { url: text(r.url), title: text(r.title), time: r.time, visits: r.visits });
        }
        unsafe { rxns_history_free(p, n) };
    }
    v.sort_by(|a, b| b.time.cmp(&a.time));
    v
}

pub fn history_forget(url: &str) {
    let c = cstr(url);
    unsafe { rxns_history_forget(c.as_ptr()) }
}

pub fn history_clear() {
    unsafe { rxns_history_clear() }
}

// ---- WF3 ----

/// Before init: a private window (nothing read or kept), cookies cleared
/// at the end
pub fn set_private(on: bool, clear_cookies: bool) {
    unsafe { rxns_private(on as c_int, clear_cookies as c_int) }
}

/// One of NetSurf's choices (rxns_option): "javascript", "images",
/// "do_not_track", "referer", "font_size", "clear_cookies_on_exit"
pub fn option(name: &str, value: i32) {
    let c = cstr(name);
    unsafe { rxns_option(c.as_ptr(), value) };
}

pub const PAGE_INTERNAL: i32 = 1;
pub const PAGE_LOCAL: i32 = 2;
pub const PAGE_INSECURE: i32 = 3;
pub const PAGE_OVERRIDE: i32 = 4;
pub const PAGE_MIXED: i32 = 5;
pub const PAGE_SECURE: i32 = 6;

/// The cookies of host and below (None: all), used since (0: any): how
/// many, removed if remove
pub fn cookies(host: Option<&str>, since: i64, remove: bool) -> usize {
    let c = host.map(cstr);
    unsafe { rxns_cookies(c.as_ref().map(|c| c.as_ptr()).unwrap_or(std::ptr::null()), since, remove as c_int) }.max(0) as usize
}

pub fn cache_clear() {
    unsafe { rxns_cache_clear() }
}

/// Settings opened at a section (appctl allows "default apps")
pub fn portal_settings(section: &str) -> i32 {
    let c = cstr(section);
    -unsafe { rx_portal_settings(c.as_ptr()) }.min(0)
}

/// Another window of the app (its own start, with arg): 0 or an errno
pub fn portal_again(arg: &str) -> i32 {
    let c = cstr(arg);
    -unsafe { rx_portal_again(c.as_ptr()) }.min(0)
}

/// An http(s) address opened in the user's web browser (appctl's "url"
/// request, WEBAPPS.md): 0 or an errno
pub fn portal_url(url: &str) -> i32 {
    let c = cstr(url);
    -unsafe { rx_portal_url(c.as_ptr()) }.min(0)
}

pub fn download_cancel(i: usize) -> bool {
    unsafe { rxns_download_cancel(i as c_int) != 0 }
}

/// Pause a running download (its part stays; resume asks for the rest)
pub fn download_pause(i: usize) -> bool {
    unsafe { rxns_download_pause(i as c_int) != 0 }
}

/// Resume a paused or failed download from its part (an HTTP range)
pub fn download_resume(i: usize) -> bool {
    unsafe { rxns_download_resume(i as c_int) != 0 }
}

/// The file chooser: a file to read (its name and contents)
pub fn portal_open(title: &str, patterns: &str) -> Result<(String, Vec<u8>), i32> {
    use std::io::Read;
    use std::os::fd::FromRawFd;
    let (t, p) = (cstr(title), cstr(patterns));
    let mut name = vec![0 as c_char; 256];
    let fd = unsafe { rx_portal_open(t.as_ptr(), p.as_ptr(), name.as_mut_ptr(), name.len()) };
    if fd < 0 {
        return Err(-fd);
    }
    let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
    let mut data = Vec::new();
    f.read_to_end(&mut data).map_err(|e| e.raw_os_error().unwrap_or(5))?;
    Ok((text(name.as_ptr()), data))
}

/// A file dropped on the window: the chooser opens on it, the user's Open
/// gives it (B7): its name and bytes, or an errno (ECANCELED: said no)
pub fn portal_drop(title: &str, path: &str) -> Result<(String, Vec<u8>), i32> {
    use std::io::Read;
    use std::os::fd::FromRawFd;
    let (t, p) = (cstr(title), cstr(path));
    let mut name = vec![0 as c_char; 256];
    let fd = unsafe { rx_portal_drop(t.as_ptr(), p.as_ptr(), name.as_mut_ptr(), name.len()) };
    if fd < 0 {
        return Err(-fd);
    }
    let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
    let mut data = Vec::new();
    f.read_to_end(&mut data).map_err(|e| e.raw_os_error().unwrap_or(5))?;
    Ok((text(name.as_ptr()), data))
}

/// The file chooser: a file to write (its name), written with data
pub fn portal_save(title: &str, suggested: &str, data: &[u8]) -> Result<String, i32> {
    use std::io::Write;
    use std::os::fd::FromRawFd;
    let (t, p) = (cstr(title), cstr(suggested));
    let mut name = vec![0 as c_char; 256];
    let fd = unsafe { rx_portal_save(t.as_ptr(), p.as_ptr(), name.as_mut_ptr(), name.len()) };
    if fd < 0 {
        return Err(-fd);
    }
    let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
    f.write_all(data).map_err(|e| e.raw_os_error().unwrap_or(5))?;
    Ok(text(name.as_ptr()))
}

/// A file opened with its app (or a folder's file shown in Files): 0 or
/// an errno
pub fn portal_launch(path: &str, reveal: bool) -> i32 {
    let c = cstr(path);
    let r = unsafe { if reveal { rx_portal_reveal(c.as_ptr()) } else { rx_portal_launch(c.as_ptr()) } };
    -r.min(0)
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

pub struct Download {
    pub name: String,
    pub path: String,
    pub done: u64,
    pub total: u64,
    /// 0 running, 1 done, 2 failed, 3 cancelled, 4 paused (Servo's)
    pub state: i32,
    pub error: String,
}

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
    /// What is at x, y of the page
    pub fn features(self, x: i32, y: i32) -> Features {
        let mut r = RawFeatures {
            link: std::ptr::null_mut(),
            link_title: std::ptr::null_mut(),
            image: std::ptr::null_mut(),
            editable: 0,
            can_copy: 0,
            can_cut: 0,
            can_paste: 0,
        };
        if unsafe { rxns_features(self.0, x, y, &mut r) } == 0 {
            return Features::default();
        }
        let opt = |p: *mut c_char| if p.is_null() { None } else { Some(text(p)) };
        let f = Features {
            link: opt(r.link),
            link_title: text(r.link_title),
            image: opt(r.image),
            editable: r.editable != 0,
            can_copy: r.can_copy != 0,
            can_cut: r.can_cut != 0,
            can_paste: r.can_paste != 0,
            ..Default::default()
        };
        unsafe { rxns_features_free(&mut r) };
        f
    }
    /// Download url into ~/Downloads
    pub fn save(self, url: &str) -> bool {
        let c = cstr(url);
        unsafe { rxns_save(self.0, c.as_ptr()) == 0 }
    }
    /// The page's source into path
    pub fn source(self, path: &str) -> bool {
        let c = cstr(path);
        unsafe { rxns_source(self.0, c.as_ptr()) == 0 }
    }
    /// How the page came: PAGE_*
    pub fn page_state(self) -> i32 {
        unsafe { rxns_page_state(self.0) }
    }
    /// Find text (empty: stop)
    pub fn find(self, t: &str, flags: i32) {
        let c = cstr(t);
        unsafe { rxns_find(self.0, if t.is_empty() { std::ptr::null() } else { c.as_ptr() }, flags) }
    }
}

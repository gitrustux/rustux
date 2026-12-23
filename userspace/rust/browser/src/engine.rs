// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by the GNU General Public License,
// version 2 (NetSurf's), found in userspace/ports/netsurf/src/COPYING.

//! The engine that draws the pages (2026-12-07, W4e; docs/BROWSER.md):
//! Servo (sv.rs) unless the settings or --netsurf choose NetSurf (ns.rs),
//! or Servo cannot start. One engine per window; the window around the
//! pages (main.rs) talks to this, the same interface for both.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::{netsurf, sv};

pub use crate::netsurf::{
    key, portal_again, portal_drop, portal_url, portal_launch, portal_open, portal_save, portal_settings, Download, Features, State, Visit,
    FIND_BACK, FIND_CASE, MOD_ALT, MOD_CTRL, MOD_SHIFT, PAGE_INSECURE, PAGE_INTERNAL, PAGE_LOCAL, PAGE_MIXED,
    PAGE_OVERRIDE, PAGE_SECURE,
};

static SERVO: AtomicBool = AtomicBool::new(false);

/// Whether Servo draws the pages
pub fn is_servo() -> bool {
    SERVO.load(Ordering::Relaxed)
}

/// The engine's name, for the window's title and the About page
pub fn name() -> &'static str {
    if is_servo() {
        "Servo"
    } else {
        "NetSurf"
    }
}

macro_rules! both {
    ($s:expr, $n:expr) => {
        if is_servo() {
            $s
        } else {
            $n
        }
    };
}

pub fn set_private(on: bool, clear_cookies: bool) {
    sv::set_private(on);
    netsurf::set_private(on, clear_cookies);
}

/// Start an engine: Servo if want_servo (NetSurf if it does not start)
pub fn init(width: i32, height: i32, scale: f32, want_servo: bool) -> Result<(), ()> {
    if want_servo && sv::init(width, height, scale).is_ok() {
        SERVO.store(true, Ordering::Relaxed);
        return Ok(());
    }
    SERVO.store(false, Ordering::Relaxed);
    netsurf::init(width, height, scale)
}

pub fn finish() {
    both!(sv::finish(), netsurf::finish())
}

pub fn poll() -> Option<u64> {
    both!(sv::poll(), netsurf::poll())
}

pub fn resize(width: i32, height: i32) {
    both!(sv::resize(width, height), netsurf::resize(width, height))
}

pub fn pixels<'a>() -> (&'a [u32], usize, usize, usize, bool) {
    both!(sv::pixels(), netsurf::pixels())
}

/// The text cursor NetSurf draws through the window (Servo draws its own)
pub fn caret() -> Option<(i32, i32, i32)> {
    both!(None, netsurf::caret())
}

pub fn clipboard_offer(t: &str) {
    both!(sv::clipboard_offer(t), netsurf::clipboard_offer(t))
}

pub fn clipboard_take() -> Option<String> {
    both!(sv::clipboard_take(), netsurf::clipboard_take())
}

pub fn complete(prefix: &str, max: usize) -> Vec<String> {
    both!(sv::complete(prefix, max), netsurf::complete(prefix, max))
}

pub fn downloads() -> Vec<Download> {
    both!(sv::downloads(), netsurf::downloads())
}

pub fn download_cancel(i: usize) -> bool {
    both!(sv::download_cancel(i), netsurf::download_cancel(i))
}

/// Pause and resume (Servo's downloads, and NetSurf's by curl ranges)
pub fn download_pause(i: usize) -> bool {
    both!(sv::download_pause(i), netsurf::download_pause(i))
}

pub fn download_resume(i: usize) -> bool {
    both!(sv::download_resume(i), netsurf::download_resume(i))
}

pub fn can_pause_downloads() -> bool {
    true
}

pub fn message() -> Option<String> {
    both!(sv::message(), netsurf::message())
}

pub fn history() -> Vec<Visit> {
    both!(sv::history(), netsurf::history())
}

pub fn history_forget(url: &str) {
    both!(sv::history_forget(url), netsurf::history_forget(url))
}

pub fn history_clear() {
    both!(sv::history_clear(), netsurf::history_clear())
}

/// One of the settings NetSurf has (rxns_option); Servo takes the text's
/// size (its other settings are its own)
pub fn option(name: &str, value: i32) {
    if is_servo() {
        if name == "font_size" {
            sv::set_font_size(value);
        }
    } else {
        netsurf::option(name, value)
    }
}

pub fn cookies(host: Option<&str>, since: i64, remove: bool) -> usize {
    both!(sv::cookies(host, since, remove), netsurf::cookies(host, since, remove))
}

pub fn cache_clear() {
    both!(sv::cache_clear(), netsurf::cache_clear())
}

/// A list a page asked for (Servo: a <select>'s, confirm()): where in
/// the page, its lines
pub fn menu() -> Option<(i32, i32, Vec<String>)> {
    both!(sv::menu(), None)
}

pub fn choose(i: Option<usize>) {
    if is_servo() {
        sv::choose(i)
    }
}

/// A right click the page let through (Servo; NetSurf's pages have no
/// contextmenu event, and the browser's menu shows at once)
pub fn context_asked() -> bool {
    is_servo() && sv::context_asked()
}

pub fn menu_waiting() -> bool {
    is_servo() && sv::menu_waiting()
}

/// An address an app window's page went to outside its Scope (Servo
/// only: app windows are Servo's, webapp.rs), and its tab
pub fn external() -> Option<(Tab, String)> {
    if is_servo() {
        sv::external().map(|(t, u)| (Tab::S(t), u))
    } else {
        None
    }
}

pub fn set_waker(w: rustica_ui::rustica_window::Waker) {
    sv::set_waker(w)
}

pub fn set_dark(dark: bool) {
    if is_servo() {
        sv::set_dark(dark)
    }
}

/// A tab of the engine's
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    N(netsurf::Tab),
    S(sv::Tab),
}

macro_rules! tab {
    ($self:expr, $t:ident => $e:expr) => {
        match $self {
            Tab::N($t) => $e,
            Tab::S($t) => $e,
        }
    };
}

impl Tab {
    pub fn new(url: Option<&str>, parent: Option<Tab>) -> Option<Tab> {
        if is_servo() {
            let p = match parent {
                Some(Tab::S(t)) => Some(t),
                _ => None,
            };
            sv::Tab::new(url, p).map(Tab::S)
        } else {
            let p = match parent {
                Some(Tab::N(t)) => Some(t),
                _ => None,
            };
            netsurf::Tab::new(url, p).map(Tab::N)
        }
    }
    pub fn opened() -> Option<Tab> {
        both!(sv::Tab::opened().map(Tab::S), netsurf::Tab::opened().map(Tab::N))
    }
    pub fn close(self) {
        tab!(self, t => t.close())
    }
    pub fn activate(self) {
        tab!(self, t => t.activate())
    }
    pub fn navigate(self, url: &str) -> bool {
        tab!(self, t => t.navigate(url))
    }
    pub fn back(self) {
        tab!(self, t => t.back())
    }
    pub fn forward(self) {
        tab!(self, t => t.forward())
    }
    pub fn reload(self, all: bool) {
        tab!(self, t => t.reload(all))
    }
    pub fn stop(self) {
        tab!(self, t => t.stop())
    }
    pub fn title(self) -> String {
        tab!(self, t => t.title())
    }
    pub fn url(self) -> String {
        tab!(self, t => t.url())
    }
    pub fn status(self) -> String {
        tab!(self, t => t.status())
    }
    pub fn state(self) -> State {
        tab!(self, t => t.state())
    }
    pub fn zoom(self, v: f32, absolute: bool) {
        tab!(self, t => t.zoom(v, absolute))
    }
    pub fn mouse(self, kind: i32, button: i32, x: i32, y: i32, mods: i32) {
        tab!(self, t => t.mouse(kind, button, x, y, mods))
    }
    /// Reader view on or off (Servo only): false with NetSurf
    pub fn reader(self) -> bool {
        match self {
            Tab::S(t) => {
                t.reader();
                true
            }
            Tab::N(_) => false,
        }
    }
    /// Its sound off or on again (G2; Servo only, a no-op with NetSurf)
    pub fn set_muted(self, on: bool) {
        if let Tab::S(t) = self {
            t.set_muted(on);
        }
    }
    pub fn muted(self) -> bool {
        matches!(self, Tab::S(t) if t.muted())
    }
    /// Its media playing (Servo only)
    pub fn playing(self) -> bool {
        matches!(self, Tab::S(t) if t.playing())
    }
    /// Ads and trackers blocked on the page (Servo only)
    pub fn blocked(self) -> usize {
        match self {
            Tab::S(t) => t.blocked(),
            Tab::N(_) => 0,
        }
    }
    /// Files dropped on the page (B7): Servo only; false with NetSurf
    pub fn drop_files(self, x: i32, y: i32, files: &[(String, Vec<u8>)]) -> bool {
        match self {
            Tab::S(t) => {
                t.drop_files(x, y, files);
                true
            }
            Tab::N(_) => false,
        }
    }
    pub fn wheel(self, x: i32, y: i32, dx: i32, dy: i32) {
        tab!(self, t => t.wheel(x, y, dx, dy))
    }
    pub fn key(self, k: u32) -> bool {
        tab!(self, t => t.key(k))
    }
    pub fn scroll(self, x: i32, y: i32, absolute: bool) {
        tab!(self, t => t.scroll(x, y, absolute))
    }
    pub fn features(self, x: i32, y: i32) -> Features {
        tab!(self, t => t.features(x, y))
    }
    pub fn save(self, url: &str) -> bool {
        tab!(self, t => t.save(url))
    }
    pub fn source(self, path: &str) -> bool {
        tab!(self, t => t.source(path))
    }
    pub fn page_state(self) -> i32 {
        tab!(self, t => t.page_state())
    }
    pub fn find(self, text: &str, flags: i32) {
        tab!(self, t => t.find(text, flags))
    }
}

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by the GNU General Public License,
// version 2 (NetSurf's), found in userspace/ports/netsurf/src/COPYING.

//! netsurf: Rustica's web browser (W2, 2026-12-04; docs/BROWSER.md).
//! NetSurf's engine (the netsurf port's Rustica frontend, a C library:
//! ns.rs) draws the pages; the window around them is rustica-ui's, in the
//! desktop's theme: tabs, a toolbar with the address bar (an address, or
//! words to search for, with suggestions from the bookmarks and the
//! addresses visited), the bookmarks bar, a start page, find in page,
//! zoom and full screen.
//!
//!   netsurf [ADDRESS | FILE]
//!
//! Prints "browser: ..." lines for the tests.

mod ns;
mod store;

use rustica_ui::gfx::Rect;
use rustica_ui::rustica_window::{Cursor, Event};
use rustica_ui::tiny_skia::PathBuilder;
use rustica_ui::ui::{keys, mix, MOD_ALT, MOD_CTRL, MOD_SHIFT};
use rustica_ui::{Control, Key, Request, Ui};
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;
use std::time::{Duration, Instant};
use store::{Bookmark, Settings};

fn say(s: &str) {
    println!("browser: {s}");
    let _ = std::io::stdout().flush();
}

// HID usages of the shortcuts' keys
const K_B: u32 = 0x05;
const K_D: u32 = 0x07;
const K_F: u32 = 0x09;
const K_L: u32 = 0x0F;
const K_Q: u32 = 0x14;
const K_R: u32 = 0x15;
const K_T: u32 = 0x17;
const K_W: u32 = 0x1A;
const K_Y: u32 = 0x1C;
const K_Z: u32 = 0x1D;
const K_0: u32 = 0x27;
const K_MINUS: u32 = 0x2D;
const K_EQUALS: u32 = 0x2E;
const K_F3: u32 = 0x3C;
const K_F5: u32 = 0x3E;
const K_F6: u32 = 0x3F;
const K_F11: u32 = 0x44;
const K_KP_MINUS: u32 = 0x56;
const K_KP_PLUS: u32 = 0x57;
const K_KP_0: u32 = 0x62;

/// What the menus, shortcuts and buttons do
#[derive(Clone, Debug)]
enum Act {
    Back,
    Forward,
    Reload(bool),
    Stop,
    Home,
    FocusAddress,
    NewTab,
    CloseTab,
    Bookmark,
    ToggleBar,
    Find,
    FindNext(bool),
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Fullscreen,
    Open(String),
    RemoveBookmark(usize),
    SetHome,
    Engine(String),
    About,
    Quit,
}

struct TabUi {
    tab: ns::Tab,
    /// The address bar's text
    address: String,
    editing: bool,
    was_loading: bool,
}

struct Find {
    text: String,
    case: bool,
}

/// What the window shows, to tell whether a frame is needed
#[derive(PartialEq, Default)]
struct Shown {
    state: ns::State,
    title: String,
    url: String,
    status: String,
    tabs: Vec<(String, bool)>,
}

struct Browser {
    tabs: Vec<TabUi>,
    cur: usize,
    settings: Settings,
    bookmarks: Vec<Bookmark>,
    start_url: String,
    find: Option<Find>,
    fullscreen: bool,
    size: (i32, i32),
    /// The page's area last frame
    content: Rect,
    mouse: (i32, i32),
    pressed: bool,
    right_down: bool,
    content_focus: bool,
    scroll_drag: Option<f32>,
    field: Rect,
    sugg: Vec<(String, String)>,
    sugg_sel: Option<usize>,
    sugg_open: bool,
    note: Option<(String, Instant)>,
    shown: Shown,
    last_frame: Instant,
    menu_acts: Vec<Option<Act>>,
    quit: bool,
}

/// A small picture in a toolbar button
#[derive(Clone, Copy)]
enum Glyph {
    Back,
    Forward,
    Reload,
    Stop,
    Home,
    Star(bool),
    Menu,
    Up,
    Down,
    Close,
    Plus,
}

fn glyph(ui: &mut Ui, g: Glyph, r: Rect, c: u32) {
    let s = ui.scale;
    let sz = (r.h * 0.46).round();
    let (x0, y0) = ((r.x + (r.w - sz) / 2.0).round(), (r.y + (r.h - sz) / 2.0).round());
    let p = |fx: f32, fy: f32| (x0 + fx * sz, y0 + fy * sz);
    let mut pb = PathBuilder::new();
    let line = |pb: &mut PathBuilder, pts: &[(f32, f32)]| {
        for (i, &(fx, fy)) in pts.iter().enumerate() {
            let (x, y) = p(fx, fy);
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
    };
    let mut fill = false;
    match g {
        Glyph::Back => {
            line(&mut pb, &[(0.9, 0.5), (0.1, 0.5)]);
            line(&mut pb, &[(0.45, 0.15), (0.1, 0.5), (0.45, 0.85)]);
        }
        Glyph::Forward => {
            line(&mut pb, &[(0.1, 0.5), (0.9, 0.5)]);
            line(&mut pb, &[(0.55, 0.15), (0.9, 0.5), (0.55, 0.85)]);
        }
        Glyph::Reload => {
            let pts: Vec<(f32, f32)> = (0..=24)
                .map(|i| {
                    let a = (-50.0 + i as f32 * 275.0 / 24.0).to_radians();
                    (0.5 + 0.42 * a.cos(), 0.5 + 0.42 * a.sin())
                })
                .collect();
            line(&mut pb, &pts);
            let (ex, ey) = pts[0];
            line(&mut pb, &[(ex - 0.02, ey - 0.3), (ex, ey), (ex - 0.3, ey + 0.02)]);
        }
        Glyph::Stop | Glyph::Close => {
            let k = if matches!(g, Glyph::Close) { 0.22 } else { 0.12 };
            line(&mut pb, &[(k, k), (1.0 - k, 1.0 - k)]);
            line(&mut pb, &[(1.0 - k, k), (k, 1.0 - k)]);
        }
        Glyph::Home => {
            line(&mut pb, &[(0.05, 0.5), (0.5, 0.08), (0.95, 0.5)]);
            line(&mut pb, &[(0.2, 0.38), (0.2, 0.92), (0.8, 0.92), (0.8, 0.38)]);
        }
        Glyph::Star(on) => {
            let pts: Vec<(f32, f32)> = (0..=10)
                .map(|i| {
                    let a = (-90.0 + i as f32 * 36.0f32).to_radians();
                    let rad = if i % 2 == 0 { 0.52 } else { 0.22 };
                    (0.5 + rad * a.cos(), 0.54 + rad * a.sin())
                })
                .collect();
            line(&mut pb, &pts);
            pb.close();
            fill = on;
        }
        Glyph::Menu => {
            for y in [0.2, 0.5, 0.8] {
                line(&mut pb, &[(0.1, y), (0.9, y)]);
            }
        }
        Glyph::Up => line(&mut pb, &[(0.15, 0.68), (0.5, 0.32), (0.85, 0.68)]),
        Glyph::Down => line(&mut pb, &[(0.15, 0.32), (0.5, 0.68), (0.85, 0.32)]),
        Glyph::Plus => {
            line(&mut pb, &[(0.5, 0.12), (0.5, 0.88)]);
            line(&mut pb, &[(0.12, 0.5), (0.88, 0.5)]);
        }
    }
    if let Some(path) = pb.finish() {
        if fill {
            ui.canvas.fill_path(&path, c);
        }
        ui.canvas.stroke_path(&path, (1.7 * s).max(1.5), c);
    }
}

fn cursor_of(p: i32) -> Cursor {
    match p {
        1 => Cursor::Hand,
        2 => Cursor::Text,
        3 => Cursor::Wait,
        4 => Cursor::Move,
        5 => Cursor::ResizeH,
        6 => Cursor::ResizeV,
        7 => Cursor::ResizeNwse,
        8 => Cursor::ResizeNesw,
        _ => Cursor::Arrow,
    }
}

fn ns_mods(m: u32) -> i32 {
    let mut o = 0;
    if m & MOD_SHIFT != 0 {
        o |= ns::MOD_SHIFT;
    }
    if m & MOD_CTRL != 0 {
        o |= ns::MOD_CTRL;
    }
    if m & MOD_ALT != 0 {
        o |= ns::MOD_ALT;
    }
    o
}

/// An address without its scheme and www., for matching what is typed
fn bare(u: &str) -> &str {
    let u = u.split_once("://").map(|(_, r)| r).unwrap_or(u);
    u.strip_prefix("www.").unwrap_or(u)
}

impl Browser {
    fn tab(&self) -> ns::Tab {
        self.tabs[self.cur].tab
    }

    fn shown_address(&self, url: &str) -> String {
        if url == self.start_url {
            String::new()
        } else {
            url.to_string()
        }
    }

    fn home_url(&self) -> String {
        if self.settings.home == "start" {
            self.start_url.clone()
        } else {
            self.settings.home.clone()
        }
    }

    fn engine(&self) -> String {
        self.settings.engine.clone()
    }

    /// The start page again (the bookmarks or the theme changed)
    fn write_start(&mut self, ui: &Ui) {
        let path = store::write_start_page(&self.bookmarks, &ui.theme, &self.engine());
        self.start_url = format!("file://{}", path.display());
    }

    fn load(&mut self, url: &str) {
        let t = self.tab();
        say(&format!("load {url}"));
        if !t.navigate(url) {
            self.note = Some((format!("Not an address: {url}"), Instant::now()));
            return;
        }
        let shown = self.shown_address(url);
        let tu = &mut self.tabs[self.cur];
        tu.address = shown;
        tu.editing = false;
        self.content_focus = true;
        self.sugg_open = false;
    }

    /// What was typed into the address bar: an address, else a search
    fn go(&mut self, text: &str) {
        let t = text.trim();
        if t.is_empty() {
            return;
        }
        let url = store::as_address(t).unwrap_or_else(|| self.settings.search_url(t));
        self.load(&url);
    }

    fn new_tab(&mut self, url: Option<String>, ui: &mut Ui) {
        let url = url.unwrap_or_else(|| self.home_url());
        let Some(t) = ns::Tab::new(Some(&url), Some(self.tab())) else { return };
        let address = self.shown_address(&url);
        self.tabs.insert(self.cur + 1, TabUi { tab: t, address, editing: false, was_loading: false });
        self.switch(self.cur + 1, ui);
        if url == self.start_url {
            self.focus_address(ui);
        }
        say(&format!("tab new {} of {}", self.cur + 1, self.tabs.len()));
    }

    fn switch(&mut self, i: usize, ui: &mut Ui) {
        if i >= self.tabs.len() {
            return;
        }
        if let Some(f) = &self.find {
            if !f.text.is_empty() {
                self.tab().find("", 0);
            }
        }
        self.cur = i;
        self.tab().activate();
        self.sugg_open = false;
        if ui.has_focus("url") {
            ui.clear_focus();
        }
    }

    fn close_tab(&mut self, i: usize, ui: &mut Ui) {
        if self.tabs.len() == 1 {
            self.quit = true;
            return;
        }
        let t = self.tabs.remove(i);
        t.tab.close();
        if self.cur > i || self.cur >= self.tabs.len() {
            self.cur = self.cur.saturating_sub(1);
        }
        let c = self.cur;
        self.cur = usize::MAX;
        self.switch(c, ui);
        say(&format!("tab closed, {} left", self.tabs.len()));
    }

    fn focus_address(&mut self, ui: &mut Ui) {
        ui.set_focus("url");
        let a = self.tabs[self.cur].address.clone();
        ui.select_all("url", &a);
        self.tabs[self.cur].editing = true;
        self.content_focus = false;
    }

    fn bookmarked(&self, url: &str) -> Option<usize> {
        self.bookmarks.iter().position(|b| b.url == url)
    }

    fn bookmarks_changed(&mut self, ui: &Ui) {
        store::save_bookmarks(&self.bookmarks);
        self.write_start(ui);
        // the start page shown: again, with the change
        for tu in &self.tabs {
            if tu.tab.url() == self.start_url {
                tu.tab.reload(false);
            }
        }
    }

    fn zoom_pct(&self, ui: &Ui) -> i32 {
        (self.tab().state().zoom / ui.scale * 100.0).round() as i32
    }

    fn act(&mut self, a: Act, ui: &mut Ui, ctl: &mut Control) {
        let t = self.tab();
        match a {
            Act::Back => t.back(),
            Act::Forward => t.forward(),
            Act::Reload(all) => t.reload(all),
            Act::Stop => t.stop(),
            Act::Home => {
                let h = self.home_url();
                self.load(&h);
            }
            Act::FocusAddress => self.focus_address(ui),
            Act::NewTab => self.new_tab(None, ui),
            Act::CloseTab => self.close_tab(self.cur, ui),
            Act::Bookmark => {
                let url = t.url();
                if url.is_empty() || url == self.start_url {
                    return;
                }
                if let Some(i) = self.bookmarked(&url) {
                    self.bookmarks.remove(i);
                    self.note = Some(("Bookmark removed".into(), Instant::now()));
                    say(&format!("bookmark removed {url}"));
                } else {
                    let title = t.title();
                    let title = if title.trim().is_empty() { bare(&url).to_string() } else { title };
                    self.bookmarks.push(Bookmark { title, url: url.clone() });
                    self.note = Some(("Bookmarked".into(), Instant::now()));
                    say(&format!("bookmark added {url}"));
                }
                self.bookmarks_changed(ui);
            }
            Act::RemoveBookmark(i) => {
                if i < self.bookmarks.len() {
                    let b = self.bookmarks.remove(i);
                    say(&format!("bookmark removed {}", b.url));
                    self.bookmarks_changed(ui);
                }
            }
            Act::ToggleBar => {
                self.settings.bookmarks_bar = !self.settings.bookmarks_bar;
                self.settings.save();
            }
            Act::Find => {
                if self.find.is_none() {
                    self.find = Some(Find { text: String::new(), case: false });
                }
                ui.set_focus("find");
                let text = self.find.as_ref().unwrap().text.clone();
                ui.select_all("find", &text);
                self.content_focus = false;
            }
            Act::FindNext(back) => {
                if let Some(f) = &self.find {
                    if !f.text.is_empty() {
                        let flags = if f.case { ns::FIND_CASE } else { 0 } | if back { ns::FIND_BACK } else { 0 };
                        t.find(&f.text, flags);
                    }
                } else {
                    self.act(Act::Find, ui, ctl);
                }
            }
            Act::ZoomIn | Act::ZoomOut | Act::ZoomReset => {
                let s = ui.scale;
                let now = self.zoom_pct(ui);
                let steps = [30, 50, 67, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300];
                let to = match a {
                    Act::ZoomIn => *steps.iter().find(|&&p| p > now).unwrap_or(&300),
                    Act::ZoomOut => *steps.iter().rev().find(|&&p| p < now).unwrap_or(&30),
                    _ => 100,
                };
                t.zoom(to as f32 / 100.0 * s, true);
                self.note = Some((format!("Zoom {to}%"), Instant::now()));
                say(&format!("zoom {to}%"));
            }
            // the window's state comes back as an event (frame)
            Act::Fullscreen => ctl.requests.push(Request::Fullscreen(!self.fullscreen)),
            Act::Open(url) => self.load(&url),
            Act::SetHome => {
                let url = t.url();
                self.settings.home = if url == self.start_url || url.is_empty() { "start".into() } else { url };
                self.settings.save();
                self.note = Some(("Home page set".into(), Instant::now()));
            }
            Act::Engine(e) => {
                self.settings.engine = e;
                self.settings.save();
                self.write_start(ui);
            }
            Act::About => self.load("about:credits"),
            Act::Quit => self.quit = true,
        }
    }

    /// New tabs NetSurf opened, its messages, the page's copies
    fn pump(&mut self, ui: Option<&mut Ui>) {
        while let Some(t) = ns::Tab::opened() {
            self.tabs.insert(self.cur + 1, TabUi { tab: t, address: String::new(), editing: false, was_loading: true });
            self.cur += 1;
            t.activate();
            say(&format!("tab opened {} of {}", self.cur + 1, self.tabs.len()));
        }
        if let Some(m) = ns::message() {
            self.note = Some((m, Instant::now()));
        }
        if let Some(ui) = ui {
            if let Some(c) = ns::clipboard_take() {
                ui.clipboard_set(&c);
            }
        }
        for tu in &mut self.tabs {
            let loading = tu.tab.state().loading != 0;
            if tu.was_loading && !loading {
                say(&format!("loaded {} \"{}\"", tu.tab.url(), tu.tab.title()));
            }
            tu.was_loading = loading;
        }
    }

    fn now_shown(&self) -> Shown {
        let t = self.tab();
        Shown {
            state: t.state(),
            title: t.title(),
            url: t.url(),
            status: t.status(),
            tabs: self.tabs.iter().map(|tu| (tu.tab.title(), tu.tab.state().loading != 0)).collect(),
        }
    }

    /// The time until something needs a frame
    fn wake(&self, poll: Option<u64>) -> Option<Duration> {
        let mut w = poll.map(Duration::from_millis);
        let mut take = |d: Duration| w = Some(w.map_or(d, |x| x.min(d)));
        if self.tabs.iter().any(|t| t.was_loading) {
            take(Duration::from_millis(60));
        }
        if let Some((_, at)) = &self.note {
            take((*at + Duration::from_secs(4)).saturating_duration_since(Instant::now()) + Duration::from_millis(10));
        }
        w
    }

    /// Between frames: NetSurf's timers; whether a frame is needed
    fn tick(&mut self, ctl: &mut Control) -> bool {
        let poll = ns::poll();
        self.pump(None);
        let (_, _, _, _, changed) = ns::pixels();
        let now = self.now_shown();
        let busy = self.tabs.iter().any(|t| t.was_loading) && self.last_frame.elapsed() >= Duration::from_millis(60);
        let note_ended = self.note.as_ref().is_some_and(|(_, at)| at.elapsed() >= Duration::from_secs(4));
        ctl.wake_after = self.wake(poll);
        changed || busy || note_ended || now != self.shown
    }

    // ---- the frame ----

    fn frame(&mut self, ui: &mut Ui, ctl: &mut Control) {
        ui.padding = 0.0;
        self.last_frame = Instant::now();
        for e in ctl.events.clone() {
            match e {
                Event::Appearance { .. } => {
                    self.write_start(ui);
                    for tu in &self.tabs {
                        if tu.tab.url() == self.start_url {
                            tu.tab.reload(false);
                        }
                    }
                }
                Event::State { fullscreen, .. } => {
                    // (F11 may be the compositor's, which then tells us)
                    if fullscreen != self.fullscreen {
                        say(&format!("full screen {}", if fullscreen { "on" } else { "off" }));
                        if fullscreen {
                            self.note = Some(("Full screen: F11 to leave".into(), Instant::now()));
                        }
                    }
                    self.fullscreen = fullscreen;
                }
                _ => {}
            }
        }
        let poll = ns::poll();
        self.pump(Some(ui));
        if self.note.as_ref().is_some_and(|(_, at)| at.elapsed() >= Duration::from_secs(4)) {
            self.note = None;
        }
        self.shortcuts(ui, ctl);
        if self.quit {
            ctl.quit = true;
            return;
        }

        let (w, h) = (ui.canvas.width(), ui.canvas.height());
        let bar_h = ui.row_h() + ui.u(12.0);
        let mut y = 0.0;
        if !self.fullscreen {
            self.tab_strip(ui, ctl, Rect::new(0.0, 0.0, w, ui.row_h() + ui.u(4.0)));
            y += ui.row_h() + ui.u(4.0);
            self.toolbar(ui, ctl, Rect::new(0.0, y, w, bar_h));
            y += bar_h;
            if self.settings.bookmarks_bar {
                let bh = ui.line_h() + ui.u(12.0);
                self.bookmarks_bar(ui, Rect::new(0.0, y, w, bh));
                y += bh;
            }
        }
        let find_h = if self.find.is_some() { bar_h } else { 0.0 };
        let content = Rect::new(0.0, y, w, (h - y - find_h).max(1.0));
        self.page(ui, content);
        if self.find.is_some() {
            self.find_bar(ui, ctl, Rect::new(0.0, h - find_h, w, find_h));
        }
        self.suggestions(ui);
        self.page_input(ui, content);
        self.popups(ui, ctl);
        if self.quit {
            ctl.quit = true;
            return;
        }
        ui.tab_moves_focus = !(self.content_focus && !ui.has_focus("url") && !ui.has_focus("find"));

        // The window's title and pointer
        let t = self.tab();
        let title = t.title();
        let title = if t.url() == self.start_url || title.is_empty() { "New tab".to_string() } else { title };
        ctl.requests.push(Request::Title(format!("{title} \u{2014} NetSurf")));
        let (mx, my) = ui.input.mouse;
        let over_page = content.contains(mx, my) && ui.input_free() && self.scroll_drag.is_none() && mx < content.right() - ui.u(12.0);
        ctl.requests.push(Request::Cursor(if over_page { cursor_of(t.state().pointer) } else { Cursor::Arrow }));
        let found = t.state().found;
        if found != self.shown.state.found && found >= 0 {
            say(if found == 1 { "find: found" } else { "find: not found" });
        }
        self.shown = self.now_shown();
        ctl.wake_after = self.wake(poll);
    }

    fn shortcuts(&mut self, ui: &mut Ui, ctl: &mut Control) {
        let keys_now: Vec<Key> = ui.input.keys.clone();
        let url_focus = ui.has_focus("url");
        let find_focus = ui.has_focus("find");
        for (i, k) in keys_now.iter().enumerate() {
            if ui.key_consumed(i) {
                continue;
            }
            let (c, sh, al) = (k.ctrl(), k.shift(), k.alt());
            let act = match k.usage {
                K_L if c => Act::FocusAddress,
                K_D if al => Act::FocusAddress,
                K_F6 => Act::FocusAddress,
                K_R if c => Act::Reload(sh),
                K_F5 => Act::Reload(c),
                keys::LEFT if al => Act::Back,
                keys::RIGHT if al => Act::Forward,
                keys::HOME if al => Act::Home,
                K_T if c => Act::NewTab,
                K_W if c => Act::CloseTab,
                keys::TAB if c => {
                    let n = self.tabs.len();
                    let to = if sh { (self.cur + n - 1) % n } else { (self.cur + 1) % n };
                    ui.consume_key(i);
                    self.switch(to, ui);
                    continue;
                }
                K_D if c => Act::Bookmark,
                K_B if c && sh => Act::ToggleBar,
                K_F if c => Act::Find,
                K_F3 => Act::FindNext(sh),
                K_EQUALS | K_KP_PLUS if c => Act::ZoomIn,
                K_MINUS | K_KP_MINUS if c => Act::ZoomOut,
                K_0 | K_KP_0 if c => Act::ZoomReset,
                K_F11 => Act::Fullscreen,
                K_Q if c => Act::Quit,
                keys::ESC if find_focus => {
                    ui.consume_key(i);
                    self.close_find(ui);
                    continue;
                }
                keys::ESC if url_focus => {
                    ui.consume_key(i);
                    if self.sugg_open {
                        self.sugg_open = false;
                    } else {
                        ui.clear_focus();
                        self.content_focus = true;
                    }
                    continue;
                }
                keys::UP | keys::DOWN if url_focus && self.sugg_open && !self.sugg.is_empty() => {
                    ui.consume_key(i);
                    let n = self.sugg.len();
                    self.sugg_sel = Some(match (self.sugg_sel, k.usage == keys::DOWN) {
                        (None, true) => 0,
                        (None, false) => n - 1,
                        (Some(s), true) => (s + 1) % n,
                        (Some(s), false) => (s + n - 1) % n,
                    });
                    continue;
                }
                _ => continue,
            };
            ui.consume_key(i);
            self.act(act, ui, ctl);
        }
    }

    fn close_find(&mut self, ui: &mut Ui) {
        self.find = None;
        self.tab().find("", 0);
        ui.clear_focus();
        self.content_focus = true;
    }

    fn tab_strip(&mut self, ui: &mut Ui, ctl: &mut Control, r: Rect) {
        let th = ui.theme;
        ui.canvas.fill_rect(r, mix(th.surface, th.background, 0.5));
        let pad = ui.u(6.0);
        let plus = ui.row_h() - ui.u(4.0);
        let n = self.tabs.len();
        let tw = ((r.w - 2.0 * pad - plus - ui.u(8.0)) / n as f32).min(ui.u(240.0)).floor();
        let th_ = ui.row_h();
        let mut switch_to = None;
        let mut close = None;
        for i in 0..n {
            let x = r.x + pad + i as f32 * tw;
            let tr = Rect::new(x, r.y + ui.u(4.0), tw - ui.u(2.0), th_);
            let t = self.tabs[i].tab;
            let title = t.title();
            let title = if t.url() == self.start_url || title.is_empty() { "New tab".to_string() } else { title };
            let active = i == self.cur;
            let hot = ui.hover(tr);
            let bg = if active { th.surface } else if hot { th.surface_hover } else { mix(th.surface, th.background, 0.5) };
            ui.canvas.fill_rounded(Rect::new(tr.x, tr.y, tr.w, tr.h + ui.u(6.0)), ui.u(6.0), bg);
            if active {
                ui.canvas.fill_rect(Rect::new(tr.x + ui.u(8.0), tr.y, tr.w - ui.u(16.0), ui.u(2.0)), th.accent);
            }
            let cb = Rect::new(tr.right() - ui.u(24.0), tr.y + (tr.h - ui.u(20.0)) / 2.0, ui.u(20.0), ui.u(20.0));
            let room = cb.x - tr.x - ui.u(14.0);
            let mut label = String::new();
            if t.state().loading != 0 {
                label.push_str("\u{2022} ");
            }
            label.push_str(&title);
            let label = ui.elide(&label, room, false);
            ui.text_at(tr.x + ui.u(10.0), tr.y + ui.u(6.0), &label, if active { th.text } else { th.dim }, false);
            if ui.hover(cb) {
                ui.canvas.fill_rounded(cb, ui.u(4.0), th.surface_hi);
            }
            if hot || active {
                glyph(ui, Glyph::Close, cb, th.dim);
            }
            if ui.input.pressed && ui.hover(tr) {
                if ui.hover(cb) {
                    close = Some(i);
                } else {
                    switch_to = Some(i);
                }
            }
        }
        let new = ui.place(Rect::new(r.x + pad + n as f32 * tw + ui.u(4.0), r.y + ui.u(5.0), plus, plus), |ui| {
            let b = ui.tool_button("newtab", plus, plus, true);
            glyph(ui, Glyph::Plus, b.rect, ui.theme.text);
            b.clicked
        });
        if new {
            self.act(Act::NewTab, ui, ctl);
        }
        if let Some(i) = close {
            self.close_tab(i, ui);
        } else if let Some(i) = switch_to {
            self.switch(i, ui);
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, ctl: &mut Control, r: Rect) {
        let th = ui.theme;
        ui.canvas.fill_rect(r, th.surface);
        ui.canvas.fill_rect(Rect::new(r.x, r.bottom() - 1.0, r.w, 1.0), th.border);
        let b = ui.row_h();
        let gap = ui.u(8.0);
        let pad = ui.u(6.0);
        let t = self.tab();
        let st = t.state();
        let y = r.y + (r.h - b) / 2.0;
        let url = t.url();
        let starred = self.bookmarked(&url).is_some();
        let zoom = self.zoom_pct(ui);
        let badge = format!("{zoom}%");
        let badge_w = if zoom != 100 { ui.small_text_width(&badge) + ui.u(16.0) } else { 0.0 };
        let mut acts = Vec::new();
        let field_x = r.x + pad + 4.0 * (b + gap);
        let field_w = (r.w - field_x - pad - 2.0 * (b + gap) - if zoom != 100 { badge_w + gap } else { 0.0 }).max(ui.u(80.0));
        let field_w = ui.u(field_w / ui.scale);
        self.field = Rect::new(field_x, y, field_w, b);
        let focused_before = ui.has_focus("url");
        let mut submitted = None;
        let mut changed = false;
        let mut menu_at = None;
        ui.place(Rect::new(r.x + pad, y, r.w - 2.0 * pad, b), |ui| {
            let fg = |on: bool| if on { th.text } else { mix(th.dim, th.surface, 0.4) };
            let bk = ui.tool_button("back", b, b, st.can_back != 0);
            glyph(ui, Glyph::Back, bk.rect, fg(st.can_back != 0));
            if bk.clicked {
                acts.push(Act::Back);
            }
            let fw = ui.tool_button("forward", b, b, st.can_forward != 0);
            glyph(ui, Glyph::Forward, fw.rect, fg(st.can_forward != 0));
            if fw.clicked {
                acts.push(Act::Forward);
            }
            let rl = ui.tool_button("reload", b, b, true);
            glyph(ui, if st.loading != 0 { Glyph::Stop } else { Glyph::Reload }, rl.rect, th.text);
            if rl.clicked {
                acts.push(if st.loading != 0 { Act::Stop } else { Act::Reload(ui.input.mods & MOD_SHIFT != 0) });
            }
            let hm = ui.tool_button("home", b, b, true);
            glyph(ui, Glyph::Home, hm.rect, th.text);
            if hm.clicked {
                acts.push(Act::Home);
            }
            let tu = &mut self.tabs[self.cur];
            let (c, s) = ui.text_field("url", &mut tu.address, field_w / ui.scale);
            changed = c;
            if s {
                submitted = Some(tu.address.clone());
            }
            let sr = ui.tool_button("star", b, b, !url.is_empty() && url != self.start_url);
            glyph(ui, Glyph::Star(starred), sr.rect, if starred { th.accent } else { th.text });
            if sr.clicked {
                acts.push(Act::Bookmark);
            }
            if zoom != 100 {
                let zb = ui.tool_button("zoom", badge_w, b, true);
                let tw = ui.small_text_width(&badge);
                ui.small_text_at(zb.rect.x + (zb.rect.w - tw) / 2.0, zb.rect.y + ui.u(7.0), &badge, th.text);
                if zb.clicked {
                    acts.push(Act::ZoomReset);
                }
            }
            let mn = ui.tool_button("menu", b, b, true);
            glyph(ui, Glyph::Menu, mn.rect, th.text);
            if mn.clicked {
                menu_at = Some(mn.rect);
            }
        });
        if let Some(r) = menu_at {
            self.open_menu(ui, r);
        }
        // The address bar: editing while it has the focus, else the page's
        let focused = ui.has_focus("url");
        let tu = &mut self.tabs[self.cur];
        if focused && !focused_before && !tu.editing {
            tu.editing = true;
            let a = tu.address.clone();
            ui.select_all("url", &a);
            self.content_focus = false;
        }
        if !focused {
            tu.editing = false;
            let shown = if url == self.start_url { String::new() } else { url.clone() };
            if tu.address != shown {
                tu.address = shown;
            }
            self.sugg_open = false;
        }
        if tu.address.is_empty() && !focused {
            let hint = format!("Search with {} or type an address", self.settings.engine);
            let f = self.field;
            ui.text_at(f.x + ui.u(8.0), f.y + ui.u(6.0), &hint, th.dim, false);
        }
        if changed {
            self.make_suggestions();
        }
        if let Some(text) = submitted {
            let pick = self.sugg_sel.filter(|_| self.sugg_open).and_then(|i| self.sugg.get(i)).map(|s| s.1.clone());
            ui.clear_focus();
            match pick {
                Some(u) => self.load(&u),
                None => self.go(&text),
            }
        }
        // Loading: a line moving under the toolbar
        if st.loading != 0 {
            let ms = Instant::now().duration_since(START.with(|s| *s)).as_millis() as f32;
            let lw = r.w * 0.25;
            let x = ((ms / 1400.0).fract() * (r.w + lw)) - lw;
            ui.canvas.fill_rect(Rect::new(x.max(0.0).round(), r.bottom() - ui.u(2.0), (lw + x.min(0.0)).round().max(1.0), ui.u(2.0)), th.accent);
        }
        for a in acts {
            self.act(a, ui, ctl);
        }
    }

    fn open_menu(&mut self, ui: &mut Ui, at: Rect) {
        let zoom = self.zoom_pct(ui);
        let t = self.tab();
        let url = t.url();
        let mut items: Vec<(String, Option<Act>)> = vec![
            ("New tab        Ctrl+T".into(), Some(Act::NewTab)),
            ("-".into(), None),
            (
                if self.bookmarked(&url).is_some() { "Remove bookmark        Ctrl+D" } else { "Bookmark this page        Ctrl+D" }.into(),
                Some(Act::Bookmark),
            ),
            (format!("{} Bookmarks bar        Ctrl+Shift+B", if self.settings.bookmarks_bar { "\u{2713}" } else { "   " }), Some(Act::ToggleBar)),
            ("Find in page\u{2026}        Ctrl+F".into(), Some(Act::Find)),
            ("-".into(), None),
            ("Zoom in        Ctrl++".into(), Some(Act::ZoomIn)),
            (format!("Zoom {zoom}% (reset)        Ctrl+0"), Some(Act::ZoomReset)),
            ("Zoom out        Ctrl+\u{2212}".into(), Some(Act::ZoomOut)),
            (format!("{} Full screen        F11", if self.fullscreen { "\u{2713}" } else { "   " }), Some(Act::Fullscreen)),
            ("-".into(), None),
            ("Use this page as the home page".into(), Some(Act::SetHome)),
        ];
        for (name, _) in store::ENGINES {
            let on = self.settings.engine == name;
            items.push((format!("{} Search with {name}", if on { "\u{2713}" } else { "   " }), Some(Act::Engine(name.to_string()))));
        }
        items.push(("-".into(), None));
        items.push(("About NetSurf".into(), Some(Act::About)));
        items.push(("Quit        Ctrl+Q".into(), Some(Act::Quit)));
        let labels: Vec<String> = items.iter().map(|i| i.0.clone()).collect();
        self.menu_acts = items.into_iter().map(|i| i.1).collect();
        ui.open_popup("menu", at.right() - ui.u(300.0), at.bottom() + ui.u(4.0), &labels);
    }

    fn bookmarks_bar(&mut self, ui: &mut Ui, r: Rect) {
        let th = ui.theme;
        ui.canvas.fill_rect(r, th.surface);
        ui.canvas.fill_rect(Rect::new(r.x, r.bottom() - 1.0, r.w, 1.0), th.border);
        let h = r.h - ui.u(6.0);
        let pad = ui.u(6.0);
        let more_w = ui.u(30.0);
        let mut x = r.x + pad;
        let mut open = None;
        let mut ctx = None;
        let mut hidden = Vec::new();
        for (i, b) in self.bookmarks.clone().iter().enumerate() {
            let label = ui.elide(&b.title, ui.u(150.0), false);
            let w = ui.small_text_width(&label) + ui.u(20.0);
            if x + w > r.right() - pad - more_w || !hidden.is_empty() {
                hidden.push(i);
                continue;
            }
            let br = ui.place(Rect::new(x, r.y + ui.u(3.0), w, h), |ui| ui.tool_button(&format!("bm{i}"), w, h, true));
            ui.small_text_at(br.rect.x + ui.u(10.0), br.rect.y + (h - ui.line_h() * 0.85) / 2.0, &label, th.text);
            if br.clicked {
                open = Some(b.url.clone());
            }
            if br.right_clicked {
                ctx = Some((i, br.rect));
            }
            x += w + ui.u(2.0);
        }
        if self.bookmarks.is_empty() {
            ui.small_text_at(x + ui.u(4.0), r.y + (r.h - ui.line_h() * 0.85) / 2.0, "Bookmarks: the star in the address bar adds the page", th.dim);
        }
        if !hidden.is_empty() {
            let mr = ui.place(Rect::new(r.right() - pad - more_w, r.y + ui.u(3.0), more_w, h), |ui| ui.tool_button("bm-more", more_w, h, true));
            ui.small_text_at(mr.rect.x + ui.u(9.0), mr.rect.y + (h - ui.line_h() * 0.85) / 2.0, "\u{bb}", th.text);
            if mr.clicked {
                let labels: Vec<String> = hidden.iter().map(|&i| self.bookmarks[i].title.clone()).collect();
                self.menu_acts = hidden.iter().map(|&i| Some(Act::Open(self.bookmarks[i].url.clone()))).collect();
                ui.open_popup("menu", mr.rect.right() - ui.u(220.0), mr.rect.bottom() + ui.u(2.0), &labels);
            }
        }
        if let Some((i, rect)) = ctx {
            let url = self.bookmarks[i].url.clone();
            self.menu_acts = vec![Some(Act::Open(url)), Some(Act::RemoveBookmark(i))];
            ui.open_popup("menu", rect.x, rect.bottom() + ui.u(2.0), &["Open".to_string(), "Remove bookmark".to_string()]);
        }
        if let Some(u) = open {
            self.load(&u);
        }
    }

    fn popups(&mut self, ui: &mut Ui, ctl: &mut Control) {
        if let Some(i) = ui.popup("menu") {
            if let Some(Some(a)) = self.menu_acts.get(i).cloned() {
                self.act(a, ui, ctl);
            }
        }
    }

    fn find_bar(&mut self, ui: &mut Ui, ctl: &mut Control, r: Rect) {
        let th = ui.theme;
        ui.canvas.fill_rect(r, th.surface);
        ui.canvas.fill_rect(Rect::new(r.x, r.y, r.w, 1.0), th.border);
        let b = ui.row_h();
        let pad = ui.u(8.0);
        let y = r.y + (r.h - b) / 2.0;
        let t = self.tab();
        let found = t.state().found;
        let mut acts = Vec::new();
        let mut close = false;
        let mut search = None;
        let f = self.find.as_mut().unwrap();
        ui.place(Rect::new(r.x + pad, y, r.w - 2.0 * pad, b), |ui| {
            let (changed, submitted) = ui.text_field("find", &mut f.text, 260.0);
            if changed {
                search = Some(false);
            }
            if submitted {
                acts.push(Act::FindNext(ui.input.mods & MOD_SHIFT != 0));
            }
            let up = ui.tool_button("find-prev", b, b, !f.text.is_empty());
            glyph(ui, Glyph::Up, up.rect, th.text);
            if up.clicked {
                acts.push(Act::FindNext(true));
            }
            let dn = ui.tool_button("find-next", b, b, !f.text.is_empty());
            glyph(ui, Glyph::Down, dn.rect, th.text);
            if dn.clicked {
                acts.push(Act::FindNext(false));
            }
            let mut case = f.case;
            if ui.checkbox(&mut case, "Match case") {
                f.case = case;
                search = Some(true);
            }
            if !f.text.is_empty() && found == 0 {
                let sr = ui.alloc(ui.u(90.0), b);
                ui.text_at(sr.x, sr.y + ui.u(6.0), "Not found", th.danger, false);
            }
        });
        let cr = Rect::new(r.right() - pad - b, y, b, b);
        ui.place(cr, |ui| {
            let c = ui.tool_button("find-close", b, b, true);
            glyph(ui, Glyph::Close, c.rect, th.text);
            if c.clicked {
                close = true;
            }
        });
        if search.is_some() {
            let f = self.find.as_ref().unwrap();
            let flags = if f.case { ns::FIND_CASE } else { 0 };
            t.find(&f.text, flags);
            if !f.text.is_empty() {
                say(&format!("find {}", f.text));
            }
        }
        if close {
            self.close_find(ui);
        }
        for a in acts {
            self.act(a, ui, ctl);
        }
    }

    fn make_suggestions(&mut self) {
        let text = self.tabs[self.cur].address.trim().to_string();
        self.sugg.clear();
        self.sugg_sel = None;
        if text.is_empty() {
            self.sugg_open = false;
            return;
        }
        let engine = self.settings.engine.clone();
        match store::as_address(&text) {
            Some(u) => {
                self.sugg.push((format!("Go to {u}"), u));
                self.sugg.push((format!("Search {engine} for \u{201c}{text}\u{201d}"), self.settings.search_url(&text)));
            }
            None => self.sugg.push((format!("Search {engine} for \u{201c}{text}\u{201d}"), self.settings.search_url(&text))),
        }
        let low = text.to_lowercase();
        for b in &self.bookmarks {
            if self.sugg.len() >= 5 {
                break;
            }
            if b.title.to_lowercase().contains(&low) || bare(&b.url).to_lowercase().contains(&low) {
                self.sugg.push((format!("\u{2605} {} \u{2014} {}", b.title, bare(&b.url)), b.url.clone()));
            }
        }
        // NetSurf's addresses visited: by host (without a port) and path
        let b = bare(&text);
        let (host, path) = b.split_once('/').map(|(h, p)| (h, Some(p))).unwrap_or((b, None));
        let host = host.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map(|(h, _)| h).unwrap_or(host);
        let prefix = match path {
            Some(p) => format!("{host}/{p}"),
            None => host.to_string(),
        };
        for u in ns::complete(&prefix, 12) {
            if self.sugg.len() >= 9 {
                break;
            }
            if u == self.start_url || self.sugg.iter().any(|s| s.1 == u) {
                continue;
            }
            self.sugg.push((bare(&u).trim_end_matches('/').to_string(), u));
        }
        self.sugg_open = true;
    }

    fn suggestions(&mut self, ui: &mut Ui) {
        if !self.sugg_open || self.sugg.is_empty() || !ui.has_focus("url") {
            return;
        }
        let th = ui.theme;
        let rh = ui.row_h();
        let f = self.field;
        let r = Rect::new(f.x, f.bottom() + ui.u(2.0), f.w, rh * self.sugg.len() as f32 + ui.u(8.0));
        ui.canvas.fill_rounded(Rect::new(r.x + ui.u(3.0), r.y + ui.u(3.0), r.w, r.h), ui.u(6.0), 0x16171F);
        ui.canvas.fill_rounded(r, ui.u(6.0), th.surface);
        ui.canvas.stroke_rounded(r, ui.u(6.0), 1.0, th.border);
        let (mx, my) = ui.input.mouse;
        let mut pick = None;
        for i in 0..self.sugg.len() {
            let ir = Rect::new(r.x + ui.u(4.0), r.y + ui.u(4.0) + i as f32 * rh, r.w - ui.u(8.0), rh);
            if ir.contains(mx, my) && (ui.input.pressed || self.sugg_sel != Some(i)) {
                if ui.input.pressed {
                    pick = Some(i);
                }
            }
            if self.sugg_sel == Some(i) || ir.contains(mx, my) {
                ui.canvas.fill_rounded(ir, ui.u(4.0), th.selection);
            }
            let label = ui.elide(&self.sugg[i].0, ir.w - ui.u(20.0), false);
            ui.text_at(ir.x + ui.u(10.0), ir.y + ui.u(6.0), &label, if i == 0 { th.text } else { mix(th.text, th.dim, 0.3) }, false);
        }
        if ui.input.pressed {
            ui.input.pressed = false;
            ui.input.released = false;
            if let Some(i) = pick {
                let u = self.sugg[i].1.clone();
                ui.clear_focus();
                self.load(&u);
            } else if !r.contains(mx, my) && !f.contains(mx, my) {
                self.sugg_open = false;
            }
        }
    }

    /// The page: NetSurf's pixels, the text cursor, a scroll bar, the
    /// status
    fn page(&mut self, ui: &mut Ui, r: Rect) {
        let th = ui.theme;
        self.content = r;
        let (cw, ch) = (r.w as i32, r.h as i32);
        if (cw, ch) != self.size {
            ns::resize(cw, ch);
            self.size = (cw, ch);
        }
        let (px, pw, ph, stride, _) = ns::pixels();
        if !px.is_empty() {
            ui.canvas.blit_xrgb(px, stride, pw.min(cw as usize), ph.min(ch as usize), r.x as i32, r.y as i32);
        }
        if self.content_focus && !ui.has_focus("url") && !ui.has_focus("find") {
            if let Some((x, y, h)) = ns::caret() {
                ui.canvas.fill_rect(Rect::new(r.x + x as f32, r.y + y as f32, ui.u(1.0).max(1.0), h as f32), 0x000000);
            }
        }
        // The scroll bar, over the page's right edge
        let st = self.tab().state();
        if st.height > ch {
            let track = Rect::new(r.right() - ui.u(10.0), r.y, ui.u(10.0), r.h);
            let th_h = (r.h * ch as f32 / st.height as f32).max(ui.u(30.0));
            let range = (st.height - ch).max(1) as f32;
            let ty = r.y + (r.h - th_h) * (st.scroll_y as f32 / range).clamp(0.0, 1.0);
            let hot = ui.hover(track) || self.scroll_drag.is_some();
            let wdt = if hot { ui.u(8.0) } else { ui.u(5.0) };
            ui.canvas.fill_rounded(Rect::new(track.right() - wdt - ui.u(2.0), ty + ui.u(2.0), wdt, th_h - ui.u(4.0)), wdt / 2.0, mix(th.dim, 0x808080, 0.3));
            let (mx, my) = ui.input.mouse;
            if ui.input.pressed && ui.input_free() && track.contains(mx, my) {
                if my >= ty && my <= ty + th_h {
                    self.scroll_drag = Some(my - ty);
                } else {
                    let d = if my < ty { -(ch as f32 * 0.9) } else { ch as f32 * 0.9 };
                    self.tab().scroll(0, d as i32, false);
                }
                ui.input.pressed = false;
            }
            if let Some(off) = self.scroll_drag {
                if ui.input.down {
                    let k = ((my - off - r.y) / (r.h - th_h).max(1.0)).clamp(0.0, 1.0);
                    self.tab().scroll(st.scroll_x, (k * range) as i32, true);
                } else {
                    self.scroll_drag = None;
                }
            }
        } else {
            self.scroll_drag = None;
        }
        // The status: a note, else NetSurf's (a link's address)
        // NetSurf's own while a page loads and over a link (its "Done"
        // and the like after are not shown)
        let status = match &self.note {
            Some((n, _)) => n.clone(),
            None if st.loading != 0 || st.pointer == 1 => self.tab().status(),
            None => String::new(),
        };
        if !status.is_empty() && !self.fullscreen || self.note.is_some() {
            let text = ui.elide(&status, r.w * 0.6, false);
            if !text.is_empty() {
                let tw = ui.small_text_width(&text);
                let sh = ui.line_h() + ui.u(6.0);
                let sr = Rect::new(r.x + ui.u(4.0), r.bottom() - sh - ui.u(4.0), tw + ui.u(16.0), sh);
                ui.canvas.fill_rounded(sr, ui.u(5.0), th.surface);
                ui.canvas.stroke_rounded(sr, ui.u(5.0), 1.0, th.border);
                ui.small_text_at(sr.x + ui.u(8.0), sr.y + ui.u(4.0), &text, th.text);
            }
        }
    }

    fn page_input(&mut self, ui: &mut Ui, r: Rect) {
        let t = self.tab();
        let (mx, my) = ui.input.mouse;
        let x = (mx - r.x) as i32;
        let y = (my - r.y) as i32;
        let mods = ns_mods(ui.input.mods);
        let free = ui.input_free();
        let inside = free && r.contains(mx, my) && self.scroll_drag.is_none() && mx < r.right() - ui.u(10.0);
        if ui.input.pressed && inside {
            self.content_focus = true;
            ui.clear_focus();
            self.sugg_open = false;
            t.mouse(1, 1, x, y, mods);
            self.pressed = true;
        }
        if ui.input.right_pressed && inside {
            t.mouse(1, 2, x, y, mods);
            self.right_down = true;
        }
        if (x, y) != self.mouse && (inside || self.pressed) {
            t.mouse(0, 0, x, y, mods);
            self.mouse = (x, y);
        }
        if self.pressed && (ui.input.released || !ui.input.down) {
            t.mouse(2, 1, x, y, mods);
            self.pressed = false;
        }
        if self.right_down && !ui.input.right_held {
            t.mouse(2, 2, x, y, mods);
            self.right_down = false;
        }
        if free && r.contains(mx, my) && ui.input.wheel != 0.0 {
            let wh = ui.input.wheel;
            ui.input.wheel = 0.0;
            if ui.input.mods & MOD_CTRL != 0 {
                let a = if wh > 0.0 { Act::ZoomIn } else { Act::ZoomOut };
                let mut dummy = Control::default();
                self.act(a, ui, &mut dummy);
            } else {
                let d = (-wh * 57.0 * ui.scale) as i32;
                if ui.input.mods & MOD_SHIFT != 0 {
                    t.wheel(x, y, d, 0);
                } else {
                    t.wheel(x, y, 0, d);
                }
            }
        }
        // Keys: the page's while it has the focus
        if self.content_focus && free && !ui.has_focus("url") && !ui.has_focus("find") {
            for k in ui.take_keys() {
                self.page_key(ui, t, &k);
            }
        }
        if let Some(c) = ns::clipboard_take() {
            ui.clipboard_set(&c);
        }
    }

    fn page_key(&mut self, ui: &mut Ui, t: ns::Tab, k: &Key) {
        use ns::key;
        let (c, sh) = (k.ctrl(), k.shift());
        let line = (40.0 * ui.scale) as i32;
        let page = (self.size.1 as f32 * 0.9) as i32;
        match k.usage {
            0x04 if c => {
                t.key(key::SELECT_ALL);
            }
            0x06 if c => {
                t.key(key::COPY);
            }
            0x1B if c => {
                t.key(key::CUT);
            }
            0x19 if c => {
                ns::clipboard_offer(&ui.clipboard_get());
                t.key(key::PASTE);
            }
            K_Z if c => {
                t.key(if sh { key::REDO } else { key::UNDO });
            }
            K_Y if c => {
                t.key(key::REDO);
            }
            keys::ENTER | keys::KP_ENTER => {
                t.key(key::CR);
            }
            keys::TAB => {
                t.key(if sh { key::SHIFT_TAB } else { key::TAB });
            }
            keys::BACKSPACE => {
                t.key(key::DELETE_LEFT);
            }
            keys::DELETE => {
                t.key(key::DELETE_RIGHT);
            }
            keys::ESC => {
                if !t.key(key::ESCAPE) && t.state().loading != 0 {
                    t.stop();
                }
            }
            keys::LEFT => {
                let k = if c { key::LINE_START } else if sh { key::WORD_LEFT } else { key::LEFT };
                if !t.key(k) {
                    t.scroll(-line, 0, false);
                }
            }
            keys::RIGHT => {
                let k = if c { key::LINE_END } else if sh { key::WORD_RIGHT } else { key::RIGHT };
                if !t.key(k) {
                    t.scroll(line, 0, false);
                }
            }
            keys::UP => {
                if !t.key(key::UP) {
                    t.scroll(0, -line, false);
                }
            }
            keys::DOWN => {
                if !t.key(key::DOWN) {
                    t.scroll(0, line, false);
                }
            }
            keys::HOME => {
                if !t.key(if c { key::TEXT_START } else { key::LINE_START }) {
                    t.scroll(0, 0, true);
                }
            }
            keys::END => {
                if !t.key(if c { key::TEXT_END } else { key::LINE_END }) {
                    t.scroll(0, i32::MAX / 2, true);
                }
            }
            keys::PAGE_UP => {
                if !t.key(key::PAGE_UP) {
                    t.scroll(0, -page, false);
                }
            }
            keys::PAGE_DOWN => {
                if !t.key(key::PAGE_DOWN) {
                    t.scroll(0, page, false);
                }
            }
            _ => {
                if c || k.alt() {
                    return;
                }
                for ch in k.text.chars() {
                    if ch.is_control() {
                        continue;
                    }
                    if !t.key(ch as u32) && ch == ' ' {
                        t.scroll(0, if sh { -page } else { page }, false);
                    }
                }
            }
        }
    }
}

thread_local! {
    static START: Instant = Instant::now();
}

fn main() {
    let arg = std::env::args().nth(1);
    let scale = rustica_ui::app::scale_from_env();
    START.with(|_| ());
    if ns::init(1100, 600, scale).is_err() {
        eprintln!("browser: NetSurf did not start");
        std::process::exit(1);
    }
    let settings = Settings::load();
    let bookmarks = store::load_bookmarks();
    let start = store::write_start_page(&bookmarks, &rustica_ui::current_theme(), &settings.engine);
    let start_url = format!("file://{}", start.display());
    let mut b = Browser {
        tabs: Vec::new(),
        cur: 0,
        settings,
        bookmarks,
        start_url,
        find: None,
        fullscreen: false,
        size: (1100, 600),
        content: Rect::new(0.0, 0.0, 1.0, 1.0),
        mouse: (-1, -1),
        pressed: false,
        right_down: false,
        content_focus: true,
        scroll_drag: None,
        field: Rect::new(0.0, 0.0, 1.0, 1.0),
        sugg: Vec::new(),
        sugg_sel: None,
        sugg_open: false,
        note: None,
        shown: Shown::default(),
        last_frame: Instant::now(),
        menu_acts: Vec::new(),
        quit: false,
    };
    let first = match &arg {
        Some(a) if a.starts_with('/') => a.clone(),
        Some(a) => store::as_address(a).unwrap_or_else(|| b.settings.search_url(a)),
        None => b.home_url(),
    };
    let Some(tab) = ns::Tab::new(Some(&first), None) else {
        eprintln!("browser: no window for {first}");
        std::process::exit(1);
    };
    tab.activate();
    let address = b.shown_address(&first);
    let on_start = first == b.start_url;
    b.tabs.push(TabUi { tab, address, editing: false, was_loading: true });
    say(&format!("start {first}"));
    let b = Rc::new(RefCell::new(b));
    let ticker = b.clone();
    let mut first_frame = true;
    let r = rustica_ui::run("NetSurf", 1100, 640, None, move |ui, ctl| {
        if ctl.tick.is_none() {
            let t = ticker.clone();
            ctl.tick = Some(Box::new(move |ctl| t.borrow_mut().tick(ctl)));
        }
        let mut br = b.borrow_mut();
        if first_frame {
            first_frame = false;
            br.write_start(ui);
            if on_start {
                br.focus_address(ui);
            }
        }
        br.frame(ui, ctl);
    });
    ns::finish();
    if let Err(e) = r {
        eprintln!("browser: {e}");
        std::process::exit(1);
    }
}

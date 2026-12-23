// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by the GNU General Public License,
// version 2 (NetSurf's), found in userspace/ports/netsurf/src/COPYING.

//! netsurf: Rustica's web browser (W2, 2026-12-04; docs/BROWSER.md).
//! Servo draws the pages (sv.rs, 2026-12-07, W4e), or NetSurf's engine
//! (the netsurf port's Rustica frontend, a C library: ns.rs) when the
//! settings or --netsurf say so, or Servo cannot start (engine.rs). The
//! window around them is rustica-ui's, in the desktop's theme: tabs, a
//! toolbar with the address bar (an address, or words to search for, with
//! suggestions from the bookmarks and the addresses visited), the
//! bookmarks bar, a start page, find in page, zoom and full screen.
//!
//!   netsurf [--private] [--netsurf | --servo] [ADDRESS | FILE]
//!   netsurf --app ID [ADDRESS]    a web app's window (webapp.rs)
//!
//! Prints "browser: ..." lines for the tests.

mod block;
mod engine;
mod library;
mod media;
#[path = "ns.rs"]
mod netsurf;
mod passwords;
mod prefs;
mod store;
mod sv;
mod swgl_context;
mod webapp;

// (the window speaks to the engine as it spoke to NetSurf)
use engine as ns;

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

/// A line for the log (2026-12-10: never blocks). A thread of its own
/// writes them: when the log falls behind, lines are dropped and counted
/// rather than the caller waiting (the media code logs from Servo's
/// threads, and a full pipe stalled the page)
fn say(s: &str) {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
    use std::sync::OnceLock;
    static TX: OnceLock<SyncSender<String>> = OnceLock::new();
    static DROPPED: AtomicU64 = AtomicU64::new(0);
    let tx = TX.get_or_init(|| {
        let (tx, rx) = sync_channel::<String>(512);
        std::thread::Builder::new()
            .name("log".into())
            .spawn(move || {
                let mut out = std::io::stdout();
                for line in rx {
                    let d = DROPPED.swap(0, Ordering::Relaxed);
                    if d > 0 {
                        let _ = writeln!(out, "browser: ({d} log lines dropped: the log was behind)");
                    }
                    let _ = writeln!(out, "browser: {line}");
                    let _ = out.flush();
                }
            })
            .expect("the log's thread");
        tx
    });
    if let Err(TrySendError::Full(_)) = tx.try_send(s.to_string()) {
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
}

/// Servo's own warnings and errors, into the log (2026-12-10, DG1: they
/// were dropped, with no logger set). BROWSER_LOG=info or debug shows
/// more, BROWSER_LOG=info:net only targets starting with "net". At most
/// 20 lines a second; a message is cut at 300 characters.
struct ServoLog {
    level: log::LevelFilter,
    prefix: String,
}

impl log::Log for ServoLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn
            || (m.level() <= self.level && m.target().starts_with(self.prefix.as_str()))
    }
    fn log(&self, r: &log::Record) {
        use std::sync::atomic::{AtomicU64, Ordering};
        if !self.enabled(r.metadata()) {
            return;
        }
        static SECOND: AtomicU64 = AtomicU64::new(0);
        static IN_SECOND: AtomicU64 = AtomicU64::new(0);
        static OVER: AtomicU64 = AtomicU64::new(0);
        static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let now = T0.get_or_init(Instant::now).elapsed().as_secs();
        if SECOND.swap(now, Ordering::Relaxed) != now {
            IN_SECOND.store(0, Ordering::Relaxed);
            let o = OVER.swap(0, Ordering::Relaxed);
            if o > 0 {
                say(&format!("servo: ({o} more lines in that second not shown)"));
            }
        }
        // (errors are always shown: LB6, an error may be the one line that matters)
        if IN_SECOND.fetch_add(1, Ordering::Relaxed) >= 20 && r.level() > log::Level::Error {
            OVER.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let mut msg = r.args().to_string();
        if msg.len() > 300 {
            let mut k = 300;
            while !msg.is_char_boundary(k) {
                k -= 1;
            }
            msg.truncate(k);
            msg.push_str("...");
        }
        let thread = std::thread::current();
        say(&format!("servo {} [{}] {}: {}", r.level(), thread.name().unwrap_or("?"), r.target(), msg));
    }
    fn flush(&self) {}
}

fn start_servo_log() {
    let v = std::env::var("BROWSER_LOG").unwrap_or_default();
    let (lv, prefix) = v.split_once(':').unwrap_or((v.as_str(), ""));
    let level = match lv {
        "info" => log::LevelFilter::Info,
        "debug" => log::LevelFilter::Debug,
        "trace" => log::LevelFilter::Trace,
        _ => log::LevelFilter::Warn,
    };
    let l = Box::leak(Box::new(ServoLog { level, prefix: prefix.to_string() }));
    if log::set_logger(l).is_ok() {
        log::set_max_level(level);
    }
}

// HID usages of the shortcuts' keys
const K_B: u32 = 0x05;
const K_D: u32 = 0x07;
const K_H: u32 = 0x0B;
const K_J: u32 = 0x0D;
const K_O: u32 = 0x12;
const K_U: u32 = 0x18;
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
const K_N: u32 = 0x11;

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
    // WF2
    /// A new tab with this address (true: behind the current one)
    OpenTab(String, bool),
    ReopenTab,
    CopyText(String),
    /// Download this address
    Save(String),
    /// A NetSurf key into the page (copy, cut, select all)
    Key(u32),
    Paste,
    ViewSource,
    /// Reader view (2026-12-22, M-rv): the page's article alone, or the page
    /// again
    Reader,
    Library(usize),
    CloseLibrary,
    CancelDownload(usize),
    PauseDownload(usize),
    ResumeDownload(usize),
    /// A file opened with its app, or shown in Files (appctl's portal)
    Launch(String),
    Reveal(String),
    EditBookmarks,
    /// Every bookmark of a folder, each in a tab
    OpenAll(String),
    ImportBookmarks,
    ExportBookmarks,
    // WF3
    /// The settings, at one of their tabs (prefs::GENERAL...)
    Prefs(usize),
    PrivateWindow,
    DefaultBrowser,
    ClearSiteCookies(String),
    ForgetSiteZoom(String),
    /// Let a site's ads through (true) or block them again
    AllowAds(String, bool),
    /// An address opened in the user's web browser (an app window's
    /// "Open in web browser", a link outside its Scope)
    OpenExternal(String),
    // The tab's menu (G2, 2026-12-22): each for the tab right-clicked
    TabReload(ns::Tab),
    TabDuplicate(ns::Tab),
    TabMute(ns::Tab),
    TabBookmark(ns::Tab),
    TabClose(ns::Tab),
    CloseOthers(ns::Tab),
    CloseRight(ns::Tab),
}

struct TabUi {
    tab: ns::Tab,
    /// The address bar's text
    address: String,
    editing: bool,
    was_loading: bool,
    /// The site whose zoom was last set on the tab (None: not yet)
    zsite: Option<Option<String>>,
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
    tabs: Vec<(String, bool, bool, bool)>,
    downloads: Vec<(u64, i32)>,
}

struct Browser {
    tabs: Vec<TabUi>,
    cur: usize,
    settings: Settings,
    bookmarks: Vec<Bookmark>,
    start_url: String,
    find: Option<Find>,
    /// A password a page sent, offered to be kept (passwords.rs)
    pw_offer: Option<passwords::Offer>,
    fullscreen: bool,
    size: (i32, i32),
    /// The page's area last frame
    content: Rect,
    mouse: (i32, i32),
    pressed: bool,
    /// A right click sent to the page (Servo): where, in the page and in
    /// the window, for the browser's menu if the page lets it through;
    /// and whether the button is still down there
    right_at: Option<(i32, i32, f32, f32)>,
    /// Where the page was drawn last (files dropped on it: B7)
    page_rect: Option<Rect>,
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
    // WF2
    /// The tabs closed, newest last (Ctrl+Shift+T)
    closed: Vec<String>,
    library: Option<library::Lib>,
    /// Downloads removed from the library's list
    hidden_downloads: Vec<usize>,
    /// A tab being dragged: its index and where it was grabbed
    tab_drag: Option<(usize, f32, bool)>,
    sources: u32,
    /// The source files shown, and whose source each is
    source_of: Vec<(String, String)>,
    // WF3
    prefs: Option<prefs::Prefs>,
    /// A private window: nothing kept (history, cookies, the session)
    private: bool,
    /// Sites' own zoom (percent)
    site_zoom: Vec<(String, i32)>,
    /// The session as last written (the current tab, the addresses)
    session: (usize, Vec<String>),
    scale: f32,
    /// An app window's web app (WEBAPPS.md): no tabs or address bar
    app: Option<&'static webapp::WebApp>,
    /// When appctl's request to come forward was last looked for
    raise_at: Instant,
    /// The window's size (logical), kept for an app window
    win: (i32, i32),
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
    Download,
    /// The site's icon: a padlock (secure), else a circled i
    Lock,
    Info,
    /// A tab that plays sound; struck through when muted (G2)
    Speaker(bool),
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
        Glyph::Download => {
            line(&mut pb, &[(0.5, 0.05), (0.5, 0.68)]);
            line(&mut pb, &[(0.22, 0.42), (0.5, 0.7), (0.78, 0.42)]);
            line(&mut pb, &[(0.1, 0.92), (0.9, 0.92)]);
        }
        Glyph::Lock => {
            line(&mut pb, &[(0.18, 0.45), (0.82, 0.45), (0.82, 0.95), (0.18, 0.95)]);
            pb.close();
            let pts: Vec<(f32, f32)> = (0..=12)
                .map(|i| {
                    let a = (180.0 + i as f32 * 15.0f32).to_radians();
                    (0.5 + 0.22 * a.cos(), 0.36 + 0.26 * a.sin())
                })
                .collect();
            let mut arc = vec![(0.28, 0.45)];
            arc.extend(pts);
            arc.push((0.72, 0.45));
            line(&mut pb, &arc);
        }
        Glyph::Info => {
            let pts: Vec<(f32, f32)> = (0..=32)
                .map(|i| {
                    let a = (i as f32 * 360.0 / 32.0).to_radians();
                    (0.5 + 0.45 * a.cos(), 0.5 + 0.45 * a.sin())
                })
                .collect();
            line(&mut pb, &pts);
            line(&mut pb, &[(0.5, 0.44), (0.5, 0.75)]);
            line(&mut pb, &[(0.5, 0.26), (0.5, 0.3)]);
        }
        Glyph::Speaker(muted) => {
            // the box and the cone, then the waves or a cross
            line(&mut pb, &[(0.08, 0.38), (0.28, 0.38), (0.52, 0.14), (0.52, 0.86), (0.28, 0.62), (0.08, 0.62), (0.08, 0.38)]);
            if muted {
                line(&mut pb, &[(0.66, 0.36), (0.94, 0.64)]);
                line(&mut pb, &[(0.94, 0.36), (0.66, 0.64)]);
            } else {
                let arc = |r: f32| -> Vec<(f32, f32)> {
                    (0..=8)
                        .map(|i| {
                            let a = (-45.0 + i as f32 * 90.0 / 8.0).to_radians();
                            (0.52 + r * a.cos(), 0.5 + r * a.sin())
                        })
                        .collect()
                };
                line(&mut pb, &arc(0.2));
                line(&mut pb, &arc(0.38));
            }
        }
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

/// A menu's labels for open_popup: "        " before a shortcut becomes
/// its column (a tab), and items with nothing to do are dimmed
/// A video's page with its time (YouTube's t=, others' #t=)
fn video_page_at(page: &str, t: f64) -> String {
    let secs = t.max(0.0) as u64;
    if secs == 0 {
        return page.to_string();
    }
    let base: String = page.split('#').next().unwrap_or(page).to_string();
    if base.contains("youtube.com/") || base.contains("youtu.be/") {
        // without an old t=
        let (path, q) = base.split_once('?').unwrap_or((&base, ""));
        let kept: Vec<&str> = q.split('&').filter(|p| !p.is_empty() && !p.starts_with("t=")).collect();
        let mut q = kept.join("&");
        if !q.is_empty() {
            q.push('&');
        }
        format!("{path}?{q}t={secs}s")
    } else {
        format!("{base}#t={secs}")
    }
}

fn menu_labels(items: &[(String, Option<Act>)]) -> Vec<String> {
    items
        .iter()
        .map(|(l, a)| {
            let l = match l.split_once("        ") {
                Some((a, b)) => format!("{a}\t{}", b.trim()),
                None => l.clone(),
            };
            if a.is_none() && l != "-" {
                format!("\u{2}{l}")
            } else {
                l
            }
        })
        .collect()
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

    /// A tab's title as shown: "New tab" for the start page, "Source of
    /// ADDRESS" for a page's source
    fn title_of(&self, t: ns::Tab, title: String) -> String {
        let url = t.url();
        if url == self.start_url || (title.is_empty() && url.is_empty()) {
            return "New tab".into();
        }
        if let Some((_, of)) = self.source_of.iter().find(|(p, _)| *p == url) {
            return format!("Source of {of}");
        }
        if title.is_empty() {
            url
        } else {
            title
        }
    }

    fn home_url(&self) -> String {
        if let Some(a) = self.app {
            return a.start.clone();
        }
        if self.settings.home == "start" || self.settings.home.is_empty() {
            self.start_url.clone()
        } else if self.settings.home == "blank" {
            "about:blank".into()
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

    /// A tab for url after the current one; bg: left behind it
    fn open_tab(&mut self, url: String, bg: bool, ui: &mut Ui) {
        let Some(t) = ns::Tab::new(Some(&url), Some(self.tab())) else { return };
        let address = self.shown_address(&url);
        // after the tabs this one opened before it, as other browsers
        let at = self.cur + 1;
        self.tabs.insert(at, TabUi { tab: t, address, editing: false, was_loading: true, zsite: None });
        if bg {
            self.note = Some(("Opened in a new tab".into(), Instant::now()));
            say(&format!("tab behind {} of {}", at + 1, self.tabs.len()));
        } else {
            self.switch(at, ui);
            say(&format!("tab new {} of {}", self.cur + 1, self.tabs.len()));
        }
    }

    fn new_tab(&mut self, url: Option<String>, ui: &mut Ui) {
        let url = url.unwrap_or_else(|| self.home_url());
        let Some(t) = ns::Tab::new(Some(&url), Some(self.tab())) else { return };
        let address = self.shown_address(&url);
        self.tabs.insert(self.cur + 1, TabUi { tab: t, address, editing: false, was_loading: false, zsite: None });
        self.switch(self.cur + 1, ui);
        if url == self.start_url {
            self.focus_address(ui);
        }
        say(&format!("tab new {} of {}", self.cur + 1, self.tabs.len()));
    }

    /// Where a tab is now (a menu's tab may have moved or closed)
    fn index_of(&self, t: ns::Tab) -> Option<usize> {
        self.tabs.iter().position(|x| x.tab == t)
    }

    /// The tab's own menu, at its right click (G2, 2026-12-22)
    fn tab_menu(&mut self, i: usize, at: Rect, ui: &mut Ui) {
        let t = self.tabs[i].tab;
        let n = self.tabs.len();
        let starred = self.bookmarked(&t.url()).is_some();
        let mut items: Vec<(&str, Option<Act>)> = vec![
            ("New tab", Some(Act::NewTab)),
            ("Reload", Some(Act::TabReload(t))),
            ("Duplicate", Some(Act::TabDuplicate(t))),
            (if t.muted() { "Unmute tab" } else { "Mute tab" }, Some(Act::TabMute(t))),
            (if starred { "Remove bookmark" } else { "Bookmark tab" }, Some(Act::TabBookmark(t))),
            ("-", None),
            ("Close tab", Some(Act::TabClose(t))),
        ];
        if n > 1 {
            items.push(("Close other tabs", Some(Act::CloseOthers(t))));
        }
        if i + 1 < n {
            items.push(("Close tabs to the right", Some(Act::CloseRight(t))));
        }
        if !self.closed.is_empty() {
            items.push(("Reopen closed tab", Some(Act::ReopenTab)));
        }
        let labels: Vec<String> = items.iter().map(|x| x.0.to_string()).collect();
        self.menu_acts = items.into_iter().map(|x| x.1).collect();
        say(&format!("tab menu: {}", labels.iter().filter(|l| *l != "-").cloned().collect::<Vec<_>>().join(", ")));
        let (mx, my) = ui.input.mouse;
        ui.open_popup("menu", mx.min(at.right()), my.max(at.bottom() - ui.u(4.0)), &labels);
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
            say("last tab closed: quit");
            self.quit = true;
            return;
        }
        let t = self.tabs.remove(i);
        let u = t.tab.url();
        if !u.is_empty() && u != self.start_url {
            self.closed.push(u);
            if self.closed.len() > 25 {
                self.closed.remove(0);
            }
        }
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

    /// What an app window does of the browser's (no tabs of its own, no
    /// address bar, bookmarks, history or settings)
    fn app_allows(&self, a: &Act) -> bool {
        self.app.is_none()
            || matches!(
                a,
                Act::Back
                    | Act::Forward
                    | Act::Reload(_)
                    | Act::Stop
                    | Act::Home
                    | Act::Find
                    | Act::FindNext(_)
                    | Act::ZoomIn
                    | Act::ZoomOut
                    | Act::ZoomReset
                    | Act::Fullscreen
                    | Act::Open(_)
                    | Act::About
                    | Act::Quit
                    | Act::OpenTab(..)
                    | Act::CopyText(_)
                    | Act::Save(_)
                    | Act::Key(_)
                    | Act::Paste
                    | Act::Library(library::DOWNLOADS)
                    | Act::CloseLibrary
                    | Act::CancelDownload(_)
                    | Act::PauseDownload(_)
                    | Act::ResumeDownload(_)
                    | Act::Launch(_)
                    | Act::Reveal(_)
                    | Act::CloseTab
                    | Act::OpenExternal(_)
            )
    }

    fn open_external(&mut self, url: &str) {
        let e = ns::portal_url(url);
        if e == 0 {
            say(&format!("app: {url} opened in the web browser"));
        } else {
            say(&format!("app: {url} not opened in the web browser (error {e})"));
            self.note = Some((format!("Could not open {url} in the web browser"), Instant::now()));
        }
    }

    fn act(&mut self, a: Act, ui: &mut Ui, ctl: &mut Control) {
        if !self.app_allows(&a) {
            return;
        }
        let t = self.tab();
        match a {
            Act::OpenExternal(url) => self.open_external(&url),
            Act::About if self.app.is_some() => {
                let a = self.app.unwrap();
                self.note = Some((format!("{} {}: a web app, shown by the Web Browser (Servo)", a.name, a.version), Instant::now()));
            }
            Act::OpenTab(url, _) if self.app.is_some_and(|a| !a.stays(&url)) => self.open_external(&url),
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
            Act::TabReload(x) => x.reload(false),
            Act::TabDuplicate(x) => {
                if let Some(i) = self.index_of(x) {
                    let url = x.url();
                    let c = self.cur;
                    self.cur = i;
                    self.new_tab(Some(if url.is_empty() { self.home_url() } else { url }), ui);
                    say(&format!("tab duplicated (from {}), {} tabs", c + 1, self.tabs.len()));
                }
            }
            Act::TabMute(x) => {
                let on = !x.muted();
                x.set_muted(on);
                say(&format!("tab {}", if on { "muted" } else { "unmuted" }));
            }
            Act::TabBookmark(x) => {
                if let Some(i) = self.index_of(x) {
                    let c = self.cur;
                    self.cur = i;
                    self.act(Act::Bookmark, ui, ctl);
                    self.cur = c.min(self.tabs.len() - 1);
                }
            }
            Act::TabClose(x) => {
                if let Some(i) = self.index_of(x) {
                    self.close_tab(i, ui);
                }
            }
            Act::CloseOthers(x) => {
                let others: Vec<ns::Tab> = self.tabs.iter().map(|t| t.tab).filter(|&t| t != x).collect();
                for o in others {
                    if let Some(i) = self.index_of(o) {
                        self.close_tab(i, ui);
                    }
                }
            }
            Act::CloseRight(x) => {
                if let Some(i) = self.index_of(x) {
                    let right: Vec<ns::Tab> = self.tabs[i + 1..].iter().map(|t| t.tab).collect();
                    for o in right {
                        if let Some(k) = self.index_of(o) {
                            self.close_tab(k, ui);
                        }
                    }
                }
            }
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
                    self.bookmarks.push(Bookmark { title, url: url.clone(), folder: String::new() });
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
                    _ => self.settings.zoom,
                };
                t.zoom(to as f32 / 100.0 * s, true);
                self.note = Some((format!("Zoom {to}%"), Instant::now()));
                say(&format!("zoom {to}%"));
                // kept for the page's site (WF3)
                if let Some(site) = store::site(&t.url()) {
                    self.site_zoom.retain(|(h, _)| *h != site);
                    if to != self.settings.zoom {
                        self.site_zoom.push((site.clone(), to));
                        say(&format!("site zoom {site} {to}%"));
                    }
                    if !self.private {
                        store::save_site_zoom(&self.site_zoom);
                    }
                    let zs = Some(Some(site));
                    self.tabs[self.cur].zsite = zs;
                }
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
            Act::About => self.load(if ns::is_servo() { "https://servo.org/" } else { "about:credits" }),
            Act::Quit => self.quit = true,
            Act::OpenTab(url, bg) => self.open_tab(url, bg, ui),
            Act::ReopenTab => {
                if let Some(u) = self.closed.pop() {
                    say(&format!("tab reopened {u}"));
                    self.open_tab(u, false, ui);
                }
            }
            Act::CopyText(text) => {
                ui.clipboard_set(&text);
                self.note = Some(("Copied".into(), Instant::now()));
            }
            Act::Save(url) => {
                say(&format!("save {url}"));
                if !t.save(&url) {
                    self.note = Some((format!("Cannot save {url}"), Instant::now()));
                }
            }
            Act::Key(k) => {
                t.key(k);
            }
            Act::Paste => {
                ns::clipboard_offer(&ui.clipboard_get());
                t.key(ns::key::PASTE);
            }
            Act::Reader => {
                if !self.tab().reader() {
                    self.note = Some(("Reader view needs the Servo engine".into(), Instant::now()));
                }
            }
            Act::ViewSource => {
                let url = t.url();
                self.sources += 1;
                let dir = std::env::var("XDG_CACHE_HOME").unwrap_or_else(|_| "/tmp".into());
                let path = format!("{dir}/source-{}.txt", self.sources);
                if t.source(&path) {
                    say(&format!("source of {url}"));
                    self.source_of.push((format!("file://{path}"), url.clone()));
                    self.open_tab(path, false, ui);
                } else {
                    self.note = Some(("This page has no source to show".into(), Instant::now()));
                }
            }
            Act::Library(tab) => self.open_library(tab, ui),
            Act::CloseLibrary => self.close_library(ui),
            Act::CancelDownload(i) => {
                ns::download_cancel(i);
            }
            Act::PauseDownload(i) => {
                ns::download_pause(i);
            }
            Act::ResumeDownload(i) => {
                ns::download_resume(i);
            }
            Act::Launch(path) => self.launch(&path, false),
            Act::Reveal(path) => self.launch(&path, true),
            Act::EditBookmarks => self.open_library(library::BOOKMARKS, ui),
            Act::OpenAll(f) => {
                let urls: Vec<String> = self.bookmarks.iter().filter(|m| m.folder == f).map(|m| m.url.clone()).collect();
                for u in urls {
                    self.open_tab(u, true, ui);
                }
            }
            Act::ImportBookmarks => self.import_bookmarks(ui),
            Act::ExportBookmarks => self.export_bookmarks(),
            Act::Prefs(tab) => self.open_prefs(tab, ui),
            Act::PrivateWindow => self.private_window(),
            Act::DefaultBrowser => {
                let e = ns::portal_settings("default apps");
                if e != 0 {
                    self.note = Some(("Settings > Default apps chooses the default browser".into(), Instant::now()));
                }
                say(&format!("default browser: settings ({e})"));
            }
            Act::ClearSiteCookies(site) => {
                let n = ns::cookies(Some(&site), 0, true);
                self.note = Some((format!("Deleted {n} cookie{} of {site}", if n == 1 { "" } else { "s" }), Instant::now()));
                say(&format!("site cookies deleted {site} {n}"));
            }
            Act::ForgetSiteZoom(site) => self.forget_site_zoom(&site),
            Act::AllowAds(site, allow) => {
                block::allow_site(&site, allow);
                say(&format!("blocker: {site} {}", if allow { "allowed" } else { "blocked again" }));
                self.note = Some((format!("{} on {site}: reloading", if allow { "Ads allowed" } else { "Ads blocked" }), Instant::now()));
                self.tab().reload(false);
            }
        }
    }

    fn launch(&mut self, path: &str, reveal: bool) {
        {
            {
                let e = ns::portal_launch(path, reveal);
                if e != 0 {
                    self.note = Some((format!("Cannot open {path} (error {e})"), Instant::now()));
                } else {
                    say(&format!("{} {path}", if reveal { "reveal" } else { "launch" }));
                }
            }
        }
    }

    /// Another window, private: another start of the app through appctl
    /// (its own sandbox), or of this program when it runs outside one
    fn private_window(&mut self) {
        let e = ns::portal_again("--private");
        if e == 0 {
            say("private window");
            return;
        }
        let me = std::env::args().next().unwrap_or_else(|| "netsurf".into());
        match std::process::Command::new(&me).arg("--private").spawn() {
            Ok(_) => say("private window (started here)"),
            Err(x) => self.note = Some((format!("No private window: {x}"), Instant::now())),
        }
    }

    /// The open tabs written down (not in a private window), when they
    /// changed
    fn keep_session(&mut self, running: bool) {
        if self.private || self.app.is_some() {
            return;
        }
        let urls: Vec<String> = self
            .tabs
            .iter()
            .map(|tu| {
                let u = tu.tab.url();
                if u == self.start_url || u.is_empty() {
                    "start".to_string()
                } else if let Some((_, of)) = self.source_of.iter().find(|(p, _)| *p == u) {
                    of.clone()
                } else {
                    u
                }
            })
            .collect();
        let now = (self.cur, urls);
        if running && now == self.session {
            return;
        }
        store::save_session(running, now.0, &now.1);
        self.session = now;
    }

    /// The zoom of each tab's site (or the default) when its site changed
    fn site_zooms(&mut self) {
        let scale = self.scale;
        for tu in &mut self.tabs {
            let url = tu.tab.url();
            if url.is_empty() {
                continue;
            }
            let site = store::site(&url);
            if tu.zsite.as_ref() == Some(&site) {
                continue;
            }
            let z = site.as_ref().and_then(|s| self.site_zoom.iter().find(|(h, _)| h == s)).map(|(_, z)| *z).unwrap_or(self.settings.zoom);
            let have = (tu.tab.state().zoom / scale * 100.0).round() as i32;
            if have != z {
                tu.tab.zoom(z as f32 / 100.0 * scale, true);
                say(&format!("zoom for {} {z}%", site.as_deref().unwrap_or("this page")));
            }
            tu.zsite = Some(site);
        }
    }

    /// New tabs NetSurf opened, its messages, the page's copies
    fn pump(&mut self, ui: Option<&mut Ui>) {
        while let Some(t) = ns::Tab::opened() {
            self.tabs.insert(self.cur + 1, TabUi { tab: t, address: String::new(), editing: false, was_loading: true, zsite: None });
            self.cur += 1;
            t.activate();
            say(&format!("tab opened {} of {}", self.cur + 1, self.tabs.len()));
        }
        if let Some(m) = ns::message() {
            self.note = Some((m, Instant::now()));
        }
        // An app window's page that went outside its Scope: the address
        // to the web browser; a page the site opened for it (window.open),
        // with nothing else, closed
        while let Some((t, url)) = ns::external() {
            say(&format!("app: outside the scope: {url}"));
            self.open_external(&url);
            let u = t.url();
            if self.tabs.len() > 1 && (u.is_empty() || u == "about:blank") {
                if let Some(i) = self.tabs.iter().position(|tu| tu.tab == t) {
                    let tu = self.tabs.remove(i);
                    tu.tab.close();
                    if self.cur > i || self.cur >= self.tabs.len() {
                        self.cur = self.cur.saturating_sub(1);
                    }
                    self.tab().activate();
                    say(&format!("app: the page it opened closed, {} left", self.tabs.len()));
                }
            }
        }
        if let Some(ui) = ui {
            if let Some(c) = ns::clipboard_take() {
                ui.clipboard_set(&c);
            }
        }
        // A tab opened for a link that turned out a download, which has
        // nothing to show: closed (not the last)
        if self.tabs.len() > 1 {
            if let Some(i) = self.tabs.iter().position(|tu| tu.tab.state().download_only != 0) {
                let t = self.tabs.remove(i);
                t.tab.close();
                if self.cur > i || self.cur >= self.tabs.len() {
                    self.cur = self.cur.saturating_sub(1);
                }
                self.tab().activate();
                say(&format!("tab closed (a download), {} left", self.tabs.len()));
            }
        }
        for tu in &mut self.tabs {
            let loading = tu.tab.state().loading != 0;
            if tu.was_loading && !loading {
                say(&format!("loaded {} \"{}\"", tu.tab.url(), tu.tab.title()));
            }
            tu.was_loading = loading;
        }
        self.site_zooms();
        self.keep_session(true);
    }

    fn now_shown(&self) -> Shown {
        let t = self.tab();
        Shown {
            state: t.state(),
            title: t.title(),
            url: t.url(),
            status: t.status(),
            tabs: self.tabs.iter().map(|tu| (tu.tab.title(), tu.tab.state().loading != 0, tu.tab.playing(), tu.tab.muted())).collect(),
            downloads: ns::downloads().iter().map(|d| (d.done >> 16, d.state)).collect(),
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
        // (an app window looks for appctl's request to come forward)
        if self.app.is_some() {
            take(Duration::from_millis(300));
        }
        w
    }

    /// Between frames: NetSurf's timers; whether a frame is needed
    fn tick(&mut self, ctl: &mut Control) -> bool {
        let raised = self.app_raise(ctl);
        let poll = ns::poll();
        self.pump(None);
        let (_, _, _, _, changed) = ns::pixels();
        let now = self.now_shown();
        let busy = self.tabs.iter().any(|t| t.was_loading) && self.last_frame.elapsed() >= Duration::from_millis(60);
        let note_ended = self.note.as_ref().is_some_and(|(_, at)| at.elapsed() >= Duration::from_secs(4));
        ctl.wake_after = self.wake(poll);
        changed || busy || note_ended || raised || now != self.shown
    }

    /// An app window started again (appctl's request): it comes forward
    fn app_raise(&mut self, ctl: &mut Control) -> bool {
        let Some(a) = self.app else { return false };
        if self.raise_at.elapsed() < Duration::from_millis(250) {
            return false;
        }
        self.raise_at = Instant::now();
        if a.raise_asked() {
            say("app: started again, the window brought forward");
            ctl.requests.push(Request::Activate(-1));
            return true;
        }
        false
    }

    // ---- the frame ----

    fn frame(&mut self, ui: &mut Ui, ctl: &mut Control) {
        ui.padding = 0.0;
        if self.scale != ui.scale {
            self.scale = ui.scale;
            for tu in &mut self.tabs {
                tu.zsite = None;
            }
        }
        self.last_frame = Instant::now();
        for e in ctl.events.clone() {
            match e {
                Event::Appearance { .. } => {
                    ns::set_dark(sv::theme_dark());
                    self.write_start(ui);
                    for tu in &self.tabs {
                        if tu.tab.url() == self.start_url {
                            tu.tab.reload(false);
                        }
                    }
                }
                Event::Drop { x, y, same: false, text, .. } => self.dropped(x, y, &text),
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
        self.app_raise(ctl);
        self.shortcuts(ui, ctl);
        if self.quit {
            ctl.quit = true;
            return;
        }

        let (w, h) = (ui.canvas.width(), ui.canvas.height());
        self.win = ((w / ui.scale).round() as i32, (h / ui.scale).round() as i32);
        let bar_h = ui.row_h() + ui.u(12.0);
        let mut y = 0.0;
        if !self.fullscreen && self.app.is_some() {
            // An app window: its toolbar; the pages the site opened (a
            // sign-in's window) as a strip only while there are some
            if self.tabs.len() > 1 {
                self.tab_strip(ui, ctl, Rect::new(0.0, 0.0, w, ui.row_h() + ui.u(4.0)));
                y += ui.row_h() + ui.u(4.0);
            }
            let ah = ui.row_h() + ui.u(8.0);
            self.app_toolbar(ui, ctl, Rect::new(0.0, y, w, ah));
            y += ah;
        } else if !self.fullscreen {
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
        if self.pw_offer.is_none() {
            self.pw_offer = passwords::take_offer();
        }
        let find_h = if self.find.is_some() { bar_h } else { 0.0 };
        let pw_h = if self.pw_offer.is_some() && self.library.is_none() && self.prefs.is_none() { bar_h } else { 0.0 };
        let content = Rect::new(0.0, y, w, (h - y - find_h - pw_h).max(1.0));
        if self.library.is_some() {
            self.content = content;
            self.library(ui, ctl, content);
        } else if self.prefs.is_some() {
            self.content = content;
            self.prefs(ui, ctl, content);
        } else {
            self.page(ui, content);
        }
        if self.find.is_some() {
            self.find_bar(ui, ctl, Rect::new(0.0, h - find_h, w, find_h));
        }
        if pw_h > 0.0 {
            self.password_bar(ui, Rect::new(0.0, h - find_h - pw_h, w, pw_h));
        }
        self.suggestions(ui);
        if self.library.is_none() && self.prefs.is_none() {
            self.page_rect = Some(content);
            self.page_input(ui, content);
            if let Some((x, y, lines)) = ns::menu() {
                say(&format!("page list of {}", lines.len()));
                ui.open_popup("pagemenu", content.x + x as f32, content.y + y as f32, &lines);
            }
        }
        // The mouse's back and forward buttons (buttons 4 and 5)
        if ui.input.buttons_pressed & 8 != 0 {
            self.act(Act::Back, ui, ctl);
        }
        if ui.input.buttons_pressed & 16 != 0 {
            self.act(Act::Forward, ui, ctl);
        }
        self.popups(ui, ctl);
        if self.quit {
            ctl.quit = true;
            return;
        }
        ui.tab_moves_focus = !(self.content_focus && !ui.has_focus("url") && !ui.has_focus("find"));

        // The window's title and pointer
        let t = self.tab();
        let title = t.title();
        let title = self.title_of(t, title);
        if let Some(a) = self.app {
            // (the page's title; the app's name while it has none)
            let u = t.url();
            let shown = t.title();
            ctl.requests.push(Request::Title(if shown.trim().is_empty() || u.is_empty() || u == "about:blank" { a.name.clone() } else { shown }));
        } else {
            ctl.requests.push(Request::Title(format!("{title} \u{2014} {}{}", if ns::is_servo() { "Browser" } else { "NetSurf" }, if self.private { " (private)" } else { "" })));
        }
        let (mx, my) = ui.input.mouse;
        let over_page = self.library.is_none() && self.prefs.is_none() && content.contains(mx, my) && ui.input_free() && self.scroll_drag.is_none() && mx < content.right() - ui.u(12.0);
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
                K_R if c && al => Act::Reader,
                K_R if c => Act::Reload(sh),
                K_F5 => Act::Reload(c),
                keys::LEFT if al => Act::Back,
                keys::RIGHT if al => Act::Forward,
                keys::HOME if al => Act::Home,
                K_T if c && sh => Act::ReopenTab,
                K_T if c => Act::NewTab,
                K_H if c => Act::Library(library::HISTORY),
                K_J if c => Act::Library(library::DOWNLOADS),
                K_O if c && sh => Act::Library(library::BOOKMARKS),
                K_U if c => Act::ViewSource,
                K_N if c && sh => Act::PrivateWindow,
                keys::DELETE if c && sh => Act::Prefs(prefs::PRIVACY),
                keys::ESC if self.prefs.is_some() && !ui.has_focus("home-url") => {
                    ui.consume_key(i);
                    self.close_prefs(ui);
                    continue;
                }
                keys::ESC if self.library.is_some() && !ui.has_focus("bm-title") && !ui.has_focus("bm-url") && !ui.has_focus("bm-folder") => {
                    ui.consume_key(i);
                    self.close_library(ui);
                    continue;
                }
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
            if !self.app_allows(&act) {
                continue;
            }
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
        let mut menu = None;
        let mut mute = None;
        for i in 0..n {
            let x = r.x + pad + i as f32 * tw;
            let tr = Rect::new(x, r.y + ui.u(4.0), tw - ui.u(2.0), th_);
            let t = self.tabs[i].tab;
            let title = t.title();
            let title = self.title_of(t, title);
            let active = i == self.cur;
            let hot = ui.hover(tr);
            let bg = if active { th.surface } else if hot { th.surface_hover } else { mix(th.surface, th.background, 0.5) };
            ui.canvas.fill_rounded(Rect::new(tr.x, tr.y, tr.w, tr.h + ui.u(6.0)), ui.u(6.0), bg);
            if active {
                ui.canvas.fill_rect(Rect::new(tr.x + ui.u(8.0), tr.y, tr.w - ui.u(16.0), ui.u(2.0)), th.accent);
            }
            let cb = Rect::new(tr.right() - ui.u(24.0), tr.y + (tr.h - ui.u(20.0)) / 2.0, ui.u(20.0), ui.u(20.0));
            // a tab with sound: its speaker before the close button,
            // clickable (G2)
            let sound = t.playing() || t.muted();
            let sp = Rect::new(cb.x - ui.u(22.0), cb.y, ui.u(20.0), ui.u(20.0));
            let room = if sound { sp.x } else { cb.x } - tr.x - ui.u(14.0);
            if sound {
                if ui.hover(sp) {
                    ui.canvas.fill_rounded(sp, ui.u(4.0), th.surface_hi);
                }
                glyph(ui, Glyph::Speaker(t.muted()), sp, if t.muted() { th.dim } else { th.text });
            }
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
            if ui.input.right_pressed && ui.hover(tr) {
                menu = Some((i, tr));
            }
            if ui.input.pressed && ui.hover(tr) {
                if ui.hover(cb) {
                    close = Some(i);
                } else if sound && ui.hover(sp) {
                    mute = Some(t);
                } else {
                    switch_to = Some(i);
                    self.tab_drag = Some((i, ui.input.mouse.0, false));
                }
            }
            if ui.input.buttons_pressed & 4 != 0 && ui.hover(tr) {
                close = Some(i);
            }
        }
        // Dragging a tab sideways moves it among the others
        if let Some((i, x0, moved)) = self.tab_drag {
            if !ui.input.down {
                self.tab_drag = None;
            } else {
                let mx = ui.input.mouse.0;
                let moved = moved || (mx - x0).abs() > ui.u(8.0);
                let mut i = i;
                if moved {
                    let to = (((mx - r.x - pad) / tw).floor().max(0.0) as usize).min(n - 1);
                    if to != i {
                        let t = self.tabs.remove(i);
                        self.tabs.insert(to, t);
                        if self.cur == i {
                            self.cur = to;
                        } else if i < self.cur && to >= self.cur {
                            self.cur -= 1;
                        } else if i > self.cur && to <= self.cur {
                            self.cur += 1;
                        }
                        say(&format!("tab moved to {}", to + 1));
                        i = to;
                        switch_to = None;
                    }
                }
                self.tab_drag = Some((i, x0, moved));
            }
        }
        let new = self.app.is_none()
            && ui.place(Rect::new(r.x + pad + n as f32 * tw + ui.u(4.0), r.y + ui.u(5.0), plus, plus), |ui| {
                let b = ui.tool_button("newtab", plus, plus, true);
                glyph(ui, Glyph::Plus, b.rect, ui.theme.text);
                b.clicked
            });
        if new {
            self.act(Act::NewTab, ui, ctl);
        }
        if let Some(t) = mute {
            self.act(Act::TabMute(t), ui, ctl);
        } else if let Some(i) = close {
            self.close_tab(i, ui);
        } else if let Some(i) = switch_to {
            self.switch(i, ui);
        }
        if let Some((i, tr)) = menu {
            if self.app.is_none() {
                self.tab_menu(i, tr, ui);
            }
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, ctl: &mut Control, r: Rect) {
        let th = ui.theme;
        // a private window's toolbar tinted with the accent (WF3)
        ui.canvas.fill_rect(r, if self.private { mix(th.surface, th.accent, 0.18) } else { th.surface });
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
        let zdef = self.settings.zoom;
        let badge = format!("{zoom}%");
        let badge_w = if zoom != zdef { ui.small_text_width(&badge) + ui.u(16.0) } else { 0.0 };
        let dls = ns::downloads();
        let has_dl = !dls.is_empty();
        let mut acts = Vec::new();
        let priv_w = if self.private { ui.small_text_width("Private") + ui.u(16.0) + gap } else { 0.0 };
        let field_x = r.x + pad + 5.0 * (b + gap) + priv_w;
        let field_w = (r.w - field_x - pad - 2.0 * (b + gap) - if zoom != zdef { badge_w + gap } else { 0.0 } - if has_dl { b + gap } else { 0.0 }).max(ui.u(80.0));
        let field_w = ui.u(field_w / ui.scale);
        self.field = Rect::new(field_x, y, field_w, b);
        let focused_before = ui.has_focus("url");
        let mut submitted = None;
        let mut changed = false;
        let mut menu_at = None;
        let mut site_at = None;
        let page_state = if url == self.start_url { ns::PAGE_INTERNAL } else { t.page_state() };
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
            if self.private {
                let pw = ui.small_text_width("Private") + ui.u(16.0);
                let pr = ui.alloc(pw, b);
                let pill = Rect::new(pr.x, pr.y + ui.u(5.0), pr.w, pr.h - ui.u(10.0));
                ui.canvas.fill_rounded(pill, pill.h / 2.0, th.accent);
                ui.small_text_at(pill.x + ui.u(8.0), pill.y + (pill.h - ui.line_h() * 0.85) / 2.0, "Private", th.background);
            }
            // The site's icon, joined to the address field: what it is,
            // its cookies and zoom (WF3)
            let sb = ui.tool_button("site", b, b, true);
            let secure = page_state == ns::PAGE_SECURE || page_state == ns::PAGE_MIXED;
            let warn = page_state == ns::PAGE_INSECURE || page_state == ns::PAGE_OVERRIDE;
            glyph(ui, if secure { Glyph::Lock } else { Glyph::Info }, sb.rect, if warn { th.dim } else { th.text });
            if sb.clicked {
                site_at = Some(sb.rect);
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
            if zoom != zdef {
                let zb = ui.tool_button("zoom", badge_w, b, true);
                let tw = ui.small_text_width(&badge);
                ui.small_text_at(zb.rect.x + (zb.rect.w - tw) / 2.0, zb.rect.y + ui.u(7.0), &badge, th.text);
                if zb.clicked {
                    acts.push(Act::ZoomReset);
                }
            }
            if has_dl {
                let db = ui.tool_button("downloads", b, b, true);
                glyph(ui, Glyph::Download, db.rect, th.text);
                // the running downloads' progress under it
                let (done, total): (u64, u64) = dls.iter().filter(|d| d.state == 0).fold((0, 0), |a, d| (a.0 + d.done, a.1 + d.total.max(d.done)));
                if total > 0 {
                    let bar = Rect::new(db.rect.x + ui.u(6.0), db.rect.bottom() - ui.u(5.0), db.rect.w - ui.u(12.0), ui.u(3.0));
                    ui.canvas.fill_rect(bar, th.border);
                    ui.canvas.fill_rect(Rect::new(bar.x, bar.y, (bar.w * done as f32 / total as f32).max(1.0), bar.h), th.accent);
                }
                if db.clicked {
                    acts.push(Act::Library(library::DOWNLOADS));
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
        if let Some(r) = site_at {
            self.site_menu(ui, r);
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

    /// An app window's toolbar (WEBAPPS.md): Back, Forward, Reload, Home,
    /// the site's padlock, the page's title, the menu; in the web app's
    /// Theme-Color
    fn app_toolbar(&mut self, ui: &mut Ui, ctl: &mut Control, r: Rect) {
        let th = ui.theme;
        let bg = self.app.and_then(|a| a.theme).unwrap_or(th.surface);
        // light text on a dark colour, dark on a light one
        let lum = |c: u32| 0.299 * ((c >> 16) & 255) as f32 + 0.587 * ((c >> 8) & 255) as f32 + 0.114 * (c & 255) as f32;
        let fg = if self.app.and_then(|a| a.theme).is_some() { if lum(bg) < 140.0 { 0xF4F4F4 } else { 0x141414 } } else { th.text };
        let off = mix(fg, bg, 0.55);
        ui.canvas.fill_rect(r, bg);
        let b = ui.row_h() - ui.u(4.0);
        let gap = ui.u(4.0);
        let pad = ui.u(6.0);
        let t = self.tab();
        let st = t.state();
        let y = r.y + (r.h - b) / 2.0;
        let mut acts = Vec::new();
        let mut menu_at = None;
        let mut site_at = None;
        let page_state = t.page_state();
        // (the menu button at the right edge, the title between it and the
        // site button, from where the buttons really are)
        let menu_x = r.x + r.w - pad - b;
        let mut title_x = r.x + pad;
        ui.place(Rect::new(r.x + pad, y, menu_x - gap - r.x - pad, b), |ui| {
            let bk = ui.tool_button("back", b, b, st.can_back != 0);
            glyph(ui, Glyph::Back, bk.rect, if st.can_back != 0 { fg } else { off });
            if bk.clicked {
                acts.push(Act::Back);
            }
            let fw = ui.tool_button("forward", b, b, st.can_forward != 0);
            glyph(ui, Glyph::Forward, fw.rect, if st.can_forward != 0 { fg } else { off });
            if fw.clicked {
                acts.push(Act::Forward);
            }
            let rl = ui.tool_button("reload", b, b, true);
            glyph(ui, if st.loading != 0 { Glyph::Stop } else { Glyph::Reload }, rl.rect, fg);
            if rl.clicked {
                acts.push(if st.loading != 0 { Act::Stop } else { Act::Reload(ui.input.mods & MOD_SHIFT != 0) });
            }
            let hm = ui.tool_button("home", b, b, true);
            glyph(ui, Glyph::Home, hm.rect, fg);
            if hm.clicked {
                acts.push(Act::Home);
            }
            let sb = ui.tool_button("site", b, b, true);
            let secure = page_state == ns::PAGE_SECURE || page_state == ns::PAGE_MIXED;
            glyph(ui, if secure { Glyph::Lock } else { Glyph::Info }, sb.rect, fg);
            if sb.clicked {
                site_at = Some(sb.rect);
            }
            title_x = sb.rect.x + sb.rect.w + ui.u(6.0);
        });
        let title_w = (menu_x - gap - title_x).max(0.0);
        ui.place(Rect::new(menu_x, y, b, b), |ui| {
            let mn = ui.tool_button("menu", b, b, true);
            glyph(ui, Glyph::Menu, mn.rect, fg);
            if mn.clicked {
                menu_at = Some(mn.rect);
            }
        });
        // The page's title (or, away from the app's own site, its address)
        let url = t.url();
        let label = if self.app.is_some_and(|a| !a.in_scope(&url)) && !url.is_empty() { bare(&url).to_string() } else { t.title() };
        let label = ui.elide(&label, title_w, false);
        ui.text_at(title_x, r.y + (r.h - ui.line_h()) / 2.0, &label, fg, false);
        if st.loading != 0 {
            let ms = Instant::now().duration_since(START.with(|s| *s)).as_millis() as f32;
            let lw = r.w * 0.25;
            let x = ((ms / 1400.0).fract() * (r.w + lw)) - lw;
            ui.canvas.fill_rect(Rect::new(x.max(0.0).round(), r.bottom() - ui.u(2.0), (lw + x.min(0.0)).round().max(1.0), ui.u(2.0)), mix(fg, bg, 0.3));
        }
        if let Some(r) = menu_at {
            self.app_menu(ui, r);
        }
        if let Some(r) = site_at {
            self.site_menu(ui, r);
        }
        for a in acts {
            self.act(a, ui, ctl);
        }
    }

    fn app_menu(&mut self, ui: &mut Ui, at: Rect) {
        let zoom = self.zoom_pct(ui);
        let url = self.tab().url();
        let name = self.app.map(|a| a.name.clone()).unwrap_or_default();
        let web = url.starts_with("http://") || url.starts_with("https://");
        let items: Vec<(String, Option<Act>)> = vec![
            ("Copy page address".into(), if url.is_empty() { None } else { Some(Act::CopyText(url.clone())) }),
            ("Open in web browser".into(), if web { Some(Act::OpenExternal(url.clone())) } else { None }),
            ("-".into(), None),
            ("Find in page\u{2026}        Ctrl+F".into(), Some(Act::Find)),
            ("Zoom in        Ctrl++".into(), Some(Act::ZoomIn)),
            (format!("Zoom {zoom}% (reset)        Ctrl+0"), Some(Act::ZoomReset)),
            ("Zoom out        Ctrl+\u{2212}".into(), Some(Act::ZoomOut)),
            ("Downloads        Ctrl+J".into(), Some(Act::Library(library::DOWNLOADS))),
            ("-".into(), None),
            (format!("About {name}"), Some(Act::About)),
            ("Quit        Ctrl+Q".into(), Some(Act::Quit)),
        ];
        let labels = menu_labels(&items);
        self.menu_acts = items.into_iter().map(|i| i.1).collect();
        say("app: menu");
        ui.open_popup("menu", at.right() - ui.u(260.0), at.bottom() + ui.u(4.0), &labels);
    }

    fn open_menu(&mut self, ui: &mut Ui, at: Rect) {
        let zoom = self.zoom_pct(ui);
        let t = self.tab();
        let url = t.url();
        let mut items: Vec<(String, Option<Act>)> = vec![
            ("New tab        Ctrl+T".into(), Some(Act::NewTab)),
            ("New private window        Ctrl+Shift+N".into(), Some(Act::PrivateWindow)),
            ("Reopen closed tab        Ctrl+Shift+T".into(), if self.closed.is_empty() { None } else { Some(Act::ReopenTab) }),
            ("-".into(), None),
            ("History        Ctrl+H".into(), Some(Act::Library(library::HISTORY))),
            ("Downloads        Ctrl+J".into(), Some(Act::Library(library::DOWNLOADS))),
            ("Bookmarks        Ctrl+Shift+O".into(), Some(Act::Library(library::BOOKMARKS))),
            ("Passwords".into(), Some(Act::Library(library::PASSWORDS))),
            ("-".into(), None),
            (
                if self.bookmarked(&url).is_some() { "Remove bookmark        Ctrl+D" } else { "Bookmark this page        Ctrl+D" }.into(),
                Some(Act::Bookmark),
            ),
            (format!("{} Bookmarks bar        Ctrl+Shift+B", if self.settings.bookmarks_bar { "\u{2713}" } else { "   " }), Some(Act::ToggleBar)),
            ("Find in page\u{2026}        Ctrl+F".into(), Some(Act::Find)),
            ("Reader view        Ctrl+Alt+R".into(), Some(Act::Reader)),
            ("View page source        Ctrl+U".into(), Some(Act::ViewSource)),
            ("Save page\u{2026}".into(), Some(Act::Save(url.clone()))),
            ("-".into(), None),
            ("Zoom in        Ctrl++".into(), Some(Act::ZoomIn)),
            (format!("Zoom {zoom}% (reset)        Ctrl+0"), Some(Act::ZoomReset)),
            ("Zoom out        Ctrl+\u{2212}".into(), Some(Act::ZoomOut)),
            (format!("{} Full screen        F11", if self.fullscreen { "\u{2713}" } else { "   " }), Some(Act::Fullscreen)),
            ("-".into(), None),
            ("Use this page as the home page".into(), Some(Act::SetHome)),
        ];
        items.push(("-".into(), None));
        items.push(("Clear browsing data\u{2026}        Ctrl+Shift+Del".into(), Some(Act::Prefs(prefs::PRIVACY))));
        items.push(("Settings".into(), Some(Act::Prefs(prefs::GENERAL))));
        items.push((format!("About {}", ns::name()), Some(Act::About)));
        items.push(("Quit        Ctrl+Q".into(), Some(Act::Quit)));
        let labels = menu_labels(&items);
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
        let mut folder_at = None;
        // The bar's own bookmarks, then a button for each folder (WF2)
        enum Item {
            Mark(usize),
            Folder(String),
        }
        let mut items: Vec<Item> = (0..self.bookmarks.len()).filter(|&i| self.bookmarks[i].folder.is_empty()).map(Item::Mark).collect();
        items.extend(store::folders(&self.bookmarks).into_iter().map(Item::Folder));
        let mut hidden: Vec<usize> = Vec::new();
        let mut hidden_folders: Vec<String> = Vec::new();
        for (k, it) in items.iter().enumerate() {
            let label = match it {
                Item::Mark(i) => ui.elide(&self.bookmarks[*i].title, ui.u(150.0), false),
                Item::Folder(f) => format!("{} \u{25be}", ui.elide(f, ui.u(130.0), false)),
            };
            let w = ui.small_text_width(&label) + ui.u(20.0);
            if x + w > r.right() - pad - more_w || !hidden.is_empty() || !hidden_folders.is_empty() {
                match it {
                    Item::Mark(i) => hidden.push(*i),
                    Item::Folder(f) => hidden_folders.push(f.clone()),
                }
                continue;
            }
            let br = ui.place(Rect::new(x, r.y + ui.u(3.0), w, h), |ui| ui.tool_button(&format!("bmbar{k}"), w, h, true));
            ui.small_text_at(br.rect.x + ui.u(10.0), br.rect.y + (h - ui.line_h() * 0.85) / 2.0, &label, th.text);
            match it {
                Item::Mark(i) => {
                    if br.clicked {
                        open = Some((self.bookmarks[*i].url.clone(), false));
                    }
                    if br.right_clicked {
                        ctx = Some((*i, br.rect));
                    }
                    if ui.input.buttons_pressed & 4 != 0 && ui.hover(br.rect) {
                        open = Some((self.bookmarks[*i].url.clone(), true));
                    }
                }
                Item::Folder(f) => {
                    if br.clicked {
                        folder_at = Some((f.clone(), br.rect));
                    }
                }
            }
            x += w + ui.u(2.0);
        }
        if self.bookmarks.is_empty() {
            ui.small_text_at(x + ui.u(4.0), r.y + (r.h - ui.line_h() * 0.85) / 2.0, "Bookmarks: the star in the address bar adds the page", th.dim);
        }
        if !hidden.is_empty() || !hidden_folders.is_empty() {
            let mr = ui.place(Rect::new(r.right() - pad - more_w, r.y + ui.u(3.0), more_w, h), |ui| ui.tool_button("bm-more", more_w, h, true));
            ui.small_text_at(mr.rect.x + ui.u(9.0), mr.rect.y + (h - ui.line_h() * 0.85) / 2.0, "\u{bb}", th.text);
            if mr.clicked {
                let mut labels: Vec<String> = hidden.iter().map(|&i| self.bookmarks[i].title.clone()).collect();
                self.menu_acts = hidden.iter().map(|&i| Some(Act::Open(self.bookmarks[i].url.clone()))).collect();
                for f in &hidden_folders {
                    for m in self.bookmarks.iter().filter(|m| &m.folder == f) {
                        labels.push(format!("{f} \u{203a} {}", m.title));
                        self.menu_acts.push(Some(Act::Open(m.url.clone())));
                    }
                }
                ui.open_popup("menu", mr.rect.right() - ui.u(260.0), mr.rect.bottom() + ui.u(2.0), &labels);
            }
        }
        if let Some((f, rect)) = folder_at {
            let marks: Vec<&Bookmark> = self.bookmarks.iter().filter(|m| m.folder == f).collect();
            let mut labels: Vec<String> = marks.iter().map(|m| m.title.clone()).collect();
            self.menu_acts = marks.iter().map(|m| Some(Act::Open(m.url.clone()))).collect();
            labels.push("-".into());
            self.menu_acts.push(None);
            labels.push("Open all in tabs".into());
            self.menu_acts.push(Some(Act::OpenAll(f.clone())));
            ui.open_popup("menu", rect.x, rect.bottom() + ui.u(2.0), &labels);
        }
        if let Some((i, rect)) = ctx {
            let url = self.bookmarks[i].url.clone();
            self.menu_acts = vec![Some(Act::Open(url.clone())), Some(Act::OpenTab(url, false)), Some(Act::EditBookmarks), Some(Act::RemoveBookmark(i))];
            let labels = ["Open", "Open in new tab", "Edit bookmarks\u{2026}", "Remove bookmark"].map(String::from);
            ui.open_popup("menu", rect.x, rect.bottom() + ui.u(2.0), &labels);
        }
        match open {
            Some((u, false)) => self.load(&u),
            Some((u, true)) => {
                let mut dummy = Control::default();
                self.act(Act::OpenTab(u, true), ui, &mut dummy);
            }
            None => {}
        }
    }

    fn popups(&mut self, ui: &mut Ui, ctl: &mut Control) {
        if let Some(i) = ui.popup("menu") {
            if let Some(Some(a)) = self.menu_acts.get(i).cloned() {
                self.act(a, ui, ctl);
            }
        }
        // A list the page asked for (Servo: a <select>, confirm())
        if let Some(i) = ui.popup("pagemenu") {
            say(&format!("page list: chose {i}"));
            ns::choose(Some(i));
        } else if ns::menu_waiting() && !ui.popup_is_open("pagemenu") {
            ns::choose(None);
        }
    }

    /// "Save the password for NAME on SITE?" (passwords.rs)
    fn password_bar(&mut self, ui: &mut Ui, r: Rect) {
        let th = ui.theme;
        ui.canvas.fill_rect(r, th.surface);
        ui.canvas.fill_rect(Rect::new(r.x, r.y, r.w, 1.0), th.border);
        let b = ui.row_h();
        let pad = ui.u(12.0);
        let y = r.y + (r.h - b) / 2.0;
        let Some(o) = self.pw_offer.clone() else { return };
        let host = url::Url::parse(&o.login.site).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| o.login.site.clone());
        let who = if o.login.user.is_empty() { String::new() } else { format!(" for {}", o.login.user) };
        let text = if o.update { format!("Update the saved password{who} on {host}?") } else { format!("Save the password{who} on {host}?") };
        let (hit, left) = library::buttons_left_of(ui, "pw-bar", &["Not now", "Never for this site", if o.update { "Update" } else { "Save" }], r.right() - pad, y, b);
        let t = ui.elide(&text, (left - r.x - 2.0 * pad).max(ui.u(40.0)), false);
        ui.text_at(r.x + pad, y + ui.u(6.0), &t, th.text, false);
        match hit {
            Some(2) => {
                passwords::save(&o.login);
                self.note = Some(("Password saved".into(), Instant::now()));
                self.pw_offer = None;
            }
            Some(1) => {
                passwords::never(&o.login.site);
                self.pw_offer = None;
            }
            Some(0) => {
                say("passwords: not now");
                self.pw_offer = None;
            }
            _ => {}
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
                // Black on a light field, white on a dark one (2026-12-04:
                // black was lost on dark pages, Rustica's start page
                // among them): the page's pixels around it decide
                let mut lum = 0u32;
                let mut n = 0u32;
                for (dx, dy) in [(3, 1), (3, h - 2), (-4, 1), (-4, h - 2), (6, h / 2), (-7, h / 2)] {
                    let (sx, sy) = (x + dx, y + dy);
                    if sx >= 0 && sy >= 0 && (sx as usize) < pw && (sy as usize) < ph {
                        let p = px[sy as usize * stride + sx as usize];
                        lum += ((p >> 16) & 0xff) * 3 + ((p >> 8) & 0xff) * 6 + (p & 0xff);
                        n += 1;
                    }
                }
                let dark = n > 0 && lum / n < 1280;
                let col = if dark { 0xFFFFFF } else { 0x000000 };
                ui.canvas.fill_rect(Rect::new(r.x + x as f32, r.y + y as f32, ui.u(1.0).max(1.0), h as f32), col);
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

    fn context_menu(&mut self, ui: &mut Ui, t: ns::Tab, x: i32, y: i32, at: (f32, f32)) {
        let f = t.features(x, y);
        let st = t.state();
        let mut items: Vec<(String, Option<Act>)> = Vec::new();
        if let Some(l) = &f.link {
            items.push(("Open link in new tab".into(), Some(Act::OpenTab(l.clone(), false))));
            items.push(("Open link behind this tab".into(), Some(Act::OpenTab(l.clone(), true))));
            items.push(("Copy link address".into(), Some(Act::CopyText(l.clone()))));
            if !f.link_title.trim().is_empty() {
                items.push(("Copy link text".into(), Some(Act::CopyText(f.link_title.trim().to_string()))));
            }
            items.push(("Save link\u{2026}".into(), Some(Act::Save(l.clone()))));
            items.push(("-".into(), None));
        }
        if f.is_video {
            match &f.video {
                Some(v) => {
                    items.push(("Open video in new tab".into(), Some(Act::OpenTab(v.clone(), false))));
                    items.push(("Copy video address".into(), Some(Act::CopyText(v.clone()))));
                    items.push(("Save video\u{2026}".into(), Some(Act::Save(v.clone()))));
                }
                None => {
                    // (a stream the page feeds, as YouTube's: no address of
                    // its own; the page's, at this time, opens it elsewhere)
                    let page = t.url();
                    let at = video_page_at(&page, f.video_time);
                    items.push(("Open video page in new tab".into(), Some(Act::OpenTab(at.clone(), false))));
                    items.push(("Copy video address at this time".into(), Some(Act::CopyText(at))));
                }
            }
            items.push(("-".into(), None));
        }
        if let Some(i) = &f.image {
            items.push(("Open image in new tab".into(), Some(Act::OpenTab(i.clone(), false))));
            items.push(("Copy image address".into(), Some(Act::CopyText(i.clone()))));
            items.push(("Save image\u{2026}".into(), Some(Act::Save(i.clone()))));
            items.push(("-".into(), None));
        }
        if f.can_cut {
            items.push(("Cut        Ctrl+X".into(), Some(Act::Key(ns::key::CUT))));
        }
        if f.can_copy {
            items.push(("Copy        Ctrl+C".into(), Some(Act::Key(ns::key::COPY))));
        }
        if f.can_paste || f.editable {
            items.push(("Paste        Ctrl+V".into(), Some(Act::Paste)));
        }
        items.push(("Select all        Ctrl+A".into(), Some(Act::Key(ns::key::SELECT_ALL))));
        items.push(("-".into(), None));
        items.push(("Back        Alt+Left".into(), if st.can_back != 0 { Some(Act::Back) } else { None }));
        items.push(("Forward        Alt+Right".into(), if st.can_forward != 0 { Some(Act::Forward) } else { None }));
        items.push(("Reload        Ctrl+R".into(), Some(Act::Reload(false))));
        items.push(("-".into(), None));
        let url = t.url();
        items.push((if self.bookmarked(&url).is_some() { "Remove bookmark" } else { "Bookmark this page" }.into(), Some(Act::Bookmark)));
        items.push(("Save page\u{2026}".into(), Some(Act::Save(url))));
        items.push(("View page source        Ctrl+U".into(), Some(Act::ViewSource)));
        say(&format!("context menu{}{}{}", if f.link.is_some() { " link" } else { "" }, if f.image.is_some() { " image" } else { "" }, if f.is_video { " video" } else { "" }));
        let labels = menu_labels(&items);
        self.menu_acts = items.into_iter().map(|i| i.1).collect();
        ui.open_popup("menu", at.0, at.1, &labels);
    }

    /// Files dropped on the window (B7, 2026-12-22): on the page, the
    /// first file asked of the system (the chooser opens on it: the user's
    /// Open gives it, appctl's "drop"), then given to the page
    fn dropped(&mut self, x: i32, y: i32, text: &str) {
        let Some(r) = self.page_rect else { return };
        if !r.contains(x as f32, y as f32) {
            return;
        }
        let paths: Vec<&str> = text.lines().map(str::trim).filter(|l| l.starts_with('/')).collect();
        let Some(first) = paths.first() else { return };
        if !ns::is_servo() {
            self.note = Some(("Dropping files on a page needs the Servo engine".into(), Instant::now()));
            return;
        }
        let base = first.rsplit('/').next().unwrap_or(first);
        say(&format!("drop: {} file{} on the page, asking for {base}", paths.len(), if paths.len() == 1 { "" } else { "s" }));
        match ns::portal_drop(&format!("Send {base}, dropped on the page, to the site"), first) {
            Ok((name, data)) => {
                const MAX: usize = 32 << 20;
                if data.len() > MAX {
                    self.note = Some((format!("{name} is too large to drop (32 MB at most): use the page's upload button"), Instant::now()));
                    return;
                }
                let (px, py) = ((x as f32 - r.x) as i32, (y as f32 - r.y) as i32);
                self.tab().drop_files(px, py, &[(name, data)]);
                if paths.len() > 1 {
                    self.note = Some(("Only the first file was sent: drop the others one at a time".into(), Instant::now()));
                }
            }
            Err(125) => say("drop: the user said no"), // ECANCELED
            Err(e) => {
                say(&format!("drop: {base}: error {e}"));
                self.note = Some((format!("{base} could not be read (error {e})"), Instant::now()));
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
        // Right click: the menu of what is under the pointer (WF2). With
        // Servo the page has it first (B1, 2026-12-21): its contextmenu
        // event, which a site such as Google Drive uses for its own menu;
        // the browser's shows when the page does not cancel it
        if ui.input.right_pressed && inside {
            if ns::is_servo() {
                t.mouse(1, 2, x, y, mods);
                self.right_at = Some((x, y, mx, my));
                self.right_down = true;
            } else {
                self.context_menu(ui, t, x, y, (mx, my));
            }
        }
        if ns::context_asked() {
            if let Some((px, py, wx, wy)) = self.right_at.take() {
                self.context_menu(ui, t, px, py, (wx, wy));
            }
        }
        // Middle click on a link: it opens in a tab behind this one
        if ui.input.buttons_pressed & 4 != 0 && inside {
            if let Some(l) = t.features(x, y).link {
                let mut dummy = Control::default();
                self.act(Act::OpenTab(l, true), ui, &mut dummy);
            }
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
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let private = args.iter().any(|a| a == "--private");
    let force = args.iter().find(|a| *a == "--netsurf" || *a == "--servo").cloned();
    args.retain(|a| a != "--private" && a != "--netsurf" && a != "--servo");
    // An app window (WEBAPPS.md): --app ID, before the engine starts (its
    // folders are the web app's, its user agent and scripts its own)
    let mut app = None;
    if let Some(i) = args.iter().position(|a| a == "--app") {
        let Some(id) = args.get(i + 1).cloned() else {
            eprintln!("browser: --app ID");
            std::process::exit(2);
        };
        args.drain(i..i + 2);
        match webapp::init(&id) {
            Ok(a) => app = Some(a),
            Err(e) => {
                eprintln!("browser: {e}");
                std::process::exit(1);
            }
        }
    }
    let arg = args.into_iter().next();
    let scale = rustica_ui::app::scale_from_env();
    START.with(|_| ());
    start_servo_log();
    let settings = Settings::load();
    ns::set_private(private, settings.cookies == "session");
    sv::set_intersection_observer(settings.intersection_observer);
    sv::set_indexeddb(settings.indexeddb);
    block::init(settings.block_ads);
    // (an app window is Servo's: NetSurf has no scripts for the bridge)
    let want_servo = match force.as_deref() {
        _ if app.is_some() => true,
        Some("--netsurf") => false,
        Some(_) => true,
        None => settings.renderer == "servo",
    };
    let (win_w, win_h) = app.map(|a| a.window_size()).unwrap_or((1100, 640));
    if ns::init(win_w, (win_h - 40).max(100), scale, want_servo).is_err() {
        eprintln!("browser: the engine did not start");
        std::process::exit(1);
    }
    say(&format!("engine {}", ns::name()));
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
        pw_offer: None,
        fullscreen: false,
        size: (1100, 600),
        content: Rect::new(0.0, 0.0, 1.0, 1.0),
        mouse: (-1, -1),
        pressed: false,
        right_at: None,
        page_rect: None,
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
        closed: Vec::new(),
        library: None,
        hidden_downloads: Vec::new(),
        tab_drag: None,
        sources: 0,
        source_of: Vec::new(),
        prefs: None,
        private,
        site_zoom: if private { Vec::new() } else { store::load_site_zoom() },
        session: (usize::MAX, Vec::new()),
        scale,
        app,
        raise_at: Instant::now(),
        win: (win_w, win_h),
    };
    b.apply_options();
    // The tabs from last time: after a crash, or when the settings say so
    // (WF3); never in a private window, nor while another browser has them (G6)
    let restore = if private || app.is_some() || store::another_browser() { None } else { store::load_session() }.filter(|s| s.crashed || b.settings.startup == "last");
    let mut firsts: Vec<String> = Vec::new();
    let mut cur = 0;
    if let Some(s) = &restore {
        firsts = s.urls.iter().map(|u| if u == "start" { b.start_url.clone() } else { u.clone() }).collect();
        cur = s.cur.min(firsts.len() - 1);
        if s.restarted {
            b.note = Some(("The system restarted while the browser was open: its tabs are back".into(), Instant::now()));
        } else if s.crashed {
            b.note = Some(("The browser did not close properly: its tabs are back".into(), Instant::now()));
        }
        // (FoxLabs counts "after a crash" as the browser's crash, diag.rs;
        // the system going down is not one)
        say(&format!("restored {} tabs{}", firsts.len(), if s.restarted { " after the system restarted" } else if s.crashed { " after a crash" } else { "" }));
    }
    match &arg {
        // (an app window: an address of its own only, else its start)
        Some(a) if app.is_some_and(|w| !w.stays(a) || a.starts_with('/')) => firsts.push(b.home_url()),
        Some(a) => {
            firsts.push(if a.starts_with('/') { a.clone() } else { store::as_address(a).unwrap_or_else(|| b.settings.search_url(a)) });
            cur = firsts.len() - 1;
        }
        None if firsts.is_empty() => firsts.push(b.home_url()),
        None => {}
    }
    for u in &firsts {
        let Some(tab) = ns::Tab::new(Some(u), None) else {
            eprintln!("browser: no window for {u}");
            continue;
        };
        let address = b.shown_address(u);
        b.tabs.push(TabUi { tab, address, editing: false, was_loading: true, zsite: None });
    }
    if b.tabs.is_empty() {
        std::process::exit(1);
    }
    b.cur = cur.min(b.tabs.len() - 1);
    b.tab().activate();
    let first = firsts.get(b.cur).cloned().unwrap_or_default();
    let on_start = first == b.start_url;
    say(&format!("start {first}{}", if private { " (private)" } else { "" }));
    if let Some(a) = app {
        a.running(true);
        say(&format!("app {} \"{}\" {}x{}{}", a.id, a.name, win_w, win_h, if a.bridge.is_some() { ", its bridge" } else { "" }));
    }
    let title = app.map(|a| a.name.clone()).unwrap_or_else(|| "Web Browser".into());
    let b = Rc::new(RefCell::new(b));
    let ticker = b.clone();
    let fin = b.clone();
    let mut first_frame = true;
    // a web app's Window-Min-Size, kept by the compositor (2026-12-22)
    let min_size = app.map(|a| (a.min_size.0.max(0) as u32, a.min_size.1.max(0) as u32));
    let r = rustica_ui::run(&title, win_w as u32, win_h as u32, None, move |ui, ctl| {
        if ctl.tick.is_none() {
            let t = ticker.clone();
            ctl.tick = Some(Box::new(move |ctl| t.borrow_mut().tick(ctl)));
        }
        let mut br = b.borrow_mut();
        if first_frame {
            first_frame = false;
            if let Some(w) = ctl.waker {
                ns::set_waker(w);
            }
            if let Some((mw, mh)) = min_size {
                ctl.requests.push(rustica_ui::Request::MinSize(mw, mh));
            }
            br.write_start(ui);
            if on_start {
                br.focus_address(ui);
            }
        }
        br.frame(ui, ctl);
    });
    say("window closed");
    fin.borrow_mut().keep_session(false);
    if let Some(a) = app {
        let (w, h) = fin.borrow().win;
        a.keep_size(w, h);
        a.running(false);
        say(&format!("app: the window's size {w}x{h} kept"));
    }
    ns::finish();
    if let Err(e) = r {
        eprintln!("browser: {e}");
        std::process::exit(1);
    }
}

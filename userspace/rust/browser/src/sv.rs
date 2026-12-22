// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by the GNU General Public License,
// version 2 (NetSurf's), found in userspace/ports/netsurf/src/COPYING.
// Servo itself is under the Mozilla Public License 2.0.

//! Servo as the browser's engine (2026-12-07, W4e; docs/BROWSER.md): the
//! same interface as ns.rs (NetSurf), so the window around the pages does
//! not care which engine draws them (engine.rs chooses). Servo runs in this
//! process (its threads, no content processes); WebRender draws with SWGL,
//! its software OpenGL, into memory, which the window copies
//! (swgl_context.rs). What NetSurf's core keeps (the addresses visited,
//! the downloads) is kept here; find in page, the right-click menu's
//! questions and the scroll bar's numbers are asked of the page in
//! JavaScript.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_long, c_void, CString};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dpi::PhysicalSize;
use euclid::Scale;
use servo::{
    ClipboardAction, ClipboardDelegate, Code, CreateNewWebViewRequest, Cursor, DevicePoint, EmbedderControl,
    EventLoopWaker, InputEvent, JSValue, Key, KeyState, KeyboardEvent, LoadStatus, Location, Modifiers,
    MouseButton, MouseButtonAction, MouseButtonEvent, MouseMoveEvent, NamedKey, NavigationRequest,
    Scroll, SelectElement, SelectElementOptionOrOptgroup, Servo, ServoBuilder, SimpleDialog, StringRequest, Theme,
    WebView, WebViewBuilder, WebViewDelegate, WebViewPoint, WheelDelta, WheelEvent, WheelMode,
};

use crate::netsurf::{key, Download, Features, State, Visit, PAGE_INSECURE, PAGE_INTERNAL, PAGE_LOCAL, PAGE_SECURE};
use crate::store;
use crate::swgl_context::SwglRenderingContext;

// ---- what Servo tells us, kept until poll() takes it ----

enum Ev {
    Frame(WebView),
    Load(WebView, LoadStatus),
    Cursor(WebView, Cursor),
    New(WebView, Rc<SwglRenderingContext>),
    Closed(WebView),
    Crashed(WebView, String),
    Control(WebView, EmbedderControl),
    Download(String),
    Go(WebView, url::Url),
    Metrics(u32, [i32; 4]),
    Found(u32, i32),
    /// An address outside a web app's Scope (webapp.rs): for the user's
    /// web browser
    External(WebView, String),
    /// Its media playing or not (the tab's speaker, G2)
    Playing(WebView, bool),
}

struct Delegate {
    /// The page area's size, for the context of a web view a page opens
    size: Cell<(usize, usize)>,
    events: RefCell<Vec<Ev>>,
    clip_out: RefCell<Option<String>>,
    clip_in: RefCell<String>,
}

impl Delegate {
    fn push(&self, e: Ev) {
        self.events.borrow_mut().push(e);
    }
}

/// A webview's number for the blocker's counts
fn wv_key(wv: &WebView) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    wv.id().hash(&mut h);
    h.finish()
}

impl WebViewDelegate for Delegate {
    /// Every request of a page: one to an ad or tracking host fails
    /// (block.rs); the rest go on as Servo would
    fn load_web_resource(&self, webview: WebView, load: servo::WebResourceLoad) {
        if load.request.is_for_main_frame {
            return;
        }
        let page = webview.url();
        if crate::block::blocked(wv_key(&webview), load.request.url.as_url(), page.as_ref()) {
            let url = load.request.url.as_url().clone();
            load.intercept(servo::WebResourceResponse::new(url)).cancel();
        }
    }
    fn notify_new_frame_ready(&self, webview: WebView) {
        self.push(Ev::Frame(webview));
    }
    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        self.push(Ev::Load(webview, status));
    }
    fn notify_cursor_changed(&self, webview: WebView, cursor: Cursor) {
        self.push(Ev::Cursor(webview, cursor));
    }
    fn notify_closed(&self, webview: WebView) {
        self.push(Ev::Closed(webview));
    }
    fn notify_media_session_event(&self, webview: WebView, event: servo::MediaSessionEvent) {
        if let servo::MediaSessionEvent::PlaybackStateChange(st) = event {
            self.push(Ev::Playing(webview, matches!(st, servo::MediaSessionPlaybackState::Playing)));
        }
    }
    fn notify_crashed(&self, webview: WebView, reason: String, _backtrace: Option<String>) {
        self.push(Ev::Crashed(webview, reason));
    }
    fn request_create_new(&self, parent: WebView, request: CreateNewWebViewRequest) {
        let (w, h) = self.size.get();
        let ctx = Rc::new(SwglRenderingContext::new(PhysicalSize::new(w as u32, h as u32)));
        let wv = request
            .builder(ctx.clone())
            .delegate(parent.delegate())
            .clipboard_delegate(parent.clipboard_delegate())
            .hidpi_scale_factor(parent.hidpi_scale_factor())
            .build();
        self.push(Ev::New(wv, ctx));
    }
    fn request_navigation(&self, _webview: WebView, request: NavigationRequest) {
        let url = request.url.clone();
        match url.scheme() {
            "http" | "https" | "file" | "data" | "about" | "blob" => {}
            _ => {
                request.deny();
                return;
            }
        }
        if let Some(app) = crate::webapp::app() {
            // An app window (WEBAPPS.md): another site goes to the web
            // browser, the page stays
            if !app.route(url.as_str()) {
                request.deny();
                self.push(Ev::External(_webview, url.to_string()));
                return;
            }
        }
        if is_download(url.path()) {
            self.push(Ev::Download(url.to_string()));
            request.deny();
        } else if let Some(to) = ddg_result(&url) {
            // A DuckDuckGo result through its redirect: straight to the
            // result (as NetSurf's change, BROWSER.md; and the search
            // engine does not learn the click)
            request.deny();
            self.push(Ev::Go(_webview, to));
        } else {
            request.allow();
        }
    }
    fn show_embedder_control(&self, webview: WebView, control: EmbedderControl) {
        self.push(Ev::Control(webview, control));
    }
    fn show_console_message(&self, webview: WebView, _level: servo::ConsoleLogLevel, message: String) {
        // (Media Source Extensions' messages: media.rs)
        if let Some(reply) = crate::media::mse_message(&message) {
            if !reply.is_empty() {
                webview.evaluate_javascript(reply, |_| {});
            }
            return;
        }
        // (saved passwords: passwords.rs; the site from the page's address)
        let page = webview.url();
        if let Some(reply) = crate::passwords::message(&message, page.as_ref(), PRIVATE.with(|p| p.get())) {
            if !reply.is_empty() {
                webview.evaluate_javascript(reply, |_| {});
            }
            return;
        }
        // (pages' errors with their stacks: errors.js)
        if let Some(json) = message.strip_prefix("\u{1}rxerr ") {
            let f = |k| crate::passwords::json_field(json, k).unwrap_or_default();
            crate::store::page_error_stack(page.as_ref().and_then(|u| u.host_str()).unwrap_or("?"), &f("k"), &f("m"), &f("w"), &f("s"));
            return;
        }
        if std::env::var_os("BROWSER_CONSOLE").is_some() {
            crate::say(&format!("console {message}"));
        }
        // Pages' errors (uncaught exceptions, console.error), kept for a
        // FoxLabs browser report (2026-12-17: Gmail stopped after a click
        // and the report could not say why)
        if matches!(_level, servo::ConsoleLogLevel::Error) {
            crate::store::page_error(page.as_ref().and_then(|u| u.host_str()).unwrap_or("?"), &message);
        }
    }
}

impl ClipboardDelegate for Delegate {
    fn clear(&self, _webview: WebView) {
        *self.clip_out.borrow_mut() = Some(String::new());
    }
    fn get_text(&self, _webview: WebView, request: StringRequest) {
        request.success(self.clip_in.borrow().clone());
    }
    fn set_text(&self, _webview: WebView, text: String) {
        *self.clip_out.borrow_mut() = Some(text);
    }
}

/// The result a DuckDuckGo redirect link (duckduckgo.com/l/?uddg=URL)
/// stands for
fn ddg_result(u: &url::Url) -> Option<url::Url> {
    let host = u.host_str()?;
    if !(host == "duckduckgo.com" || host.ends_with(".duckduckgo.com")) || u.path() != "/l/" {
        return None;
    }
    let (_, to) = u.query_pairs().find(|(k, _)| k == "uddg")?;
    let to = url::Url::parse(&to).ok()?;
    matches!(to.scheme(), "http" | "https").then_some(to)
}

/// An address, or a file's path (/...) as a file: URL
fn parse(s: &str) -> Option<url::Url> {
    if s.starts_with('/') {
        return url::Url::from_file_path(s).ok();
    }
    url::Url::parse(s).ok()
}

/// Files that are downloaded rather than shown (Servo shows only pages
/// and pictures)
fn is_download(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    const EXT: [&str; 22] = [
        ".zip", ".gz", ".tgz", ".xz", ".bz2", ".zst", ".tar", ".iso", ".img", ".exe", ".msi", ".deb", ".rpm", ".rpg",
        ".dmg", ".7z", ".rar", ".apk", ".bin", ".efi", ".pdf", ".mp3",
    ];
    EXT.iter().any(|e| p.ends_with(e))
}

// ---- waking the window's loop from Servo's threads ----

static WAKER: Mutex<Option<rustica_ui::rustica_window::Waker>> = Mutex::new(None);
static WOKEN: AtomicBool = AtomicBool::new(false);

#[derive(Clone)]
struct Waker;
impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(Waker)
    }
    fn wake(&self) {
        // (once until the loop has run: Servo wakes often)
        if !WOKEN.swap(true, Ordering::AcqRel) {
            if let Some(w) = *WAKER.lock().unwrap() {
                w.wake();
            }
        }
    }
}

pub fn set_waker(w: rustica_ui::rustica_window::Waker) {
    *WAKER.lock().unwrap() = Some(w);
}

// ---- the engine's state ----

struct TabData {
    id: u32,
    wv: WebView,
    /// Its own rendering context: each tab is drawn apart (one context
    /// for all showed a page under the next one's, 2026-12-07)
    ctx: Rc<SwglRenderingContext>,
    loading: bool,
    pointer: i32,
    /// scrollX, scrollY, the page's width and height (device pixels)
    metrics: [i32; 4],
    metrics_at: Option<Instant>,
    /// The page may have moved or changed size since they were asked
    metrics_due: bool,
    found: i32,
    /// Where the last visit was recorded (once per address)
    recorded: String,
    /// Its only page was a file downloaded
    download_only: bool,
    /// The last address outside an app window's Scope it was sent away
    /// from (once per address, whatever loads report it)
    sent_out: String,
    /// Its sound off (the tab's menu, G2): asked of every page it loads
    muted: bool,
    /// Its media playing, as its pages' media session says
    playing: bool,
}

enum Pending {
    Select(SelectElement, Vec<usize>),
    Dialog(SimpleDialog),
}

struct Sv {
    delegate: Rc<Delegate>,
    scale: f32,
    tabs: Vec<TabData>,
    active: u32,
    next: u32,
    opened: VecDeque<u32>,
    frame: Vec<u32>,
    size: (usize, usize),
    paint: bool,
    /// Paint again until then: a tab just shown (Servo changes its scene
    /// a moment later)
    repaint_until: Option<Instant>,
    changed: bool,
    private: bool,
    history: Vec<Visit>,
    history_dirty: bool,
    messages: VecDeque<String>,
    pending: Option<Pending>,
    menu: Option<(i32, i32, Vec<String>)>,
    /// The page let a right click through (its contextmenu event not
    /// cancelled): the browser's menu shows (B1, 2026-12-21)
    context_asked: bool,
    /// Addresses for the user's web browser (an app window's pages going
    /// outside its Scope), with the tab that went
    external: VecDeque<(u32, String)>,
}

thread_local! {
    static SERVO: RefCell<Option<Servo>> = const { RefCell::new(None) };
    static SV: RefCell<Option<Sv>> = const { RefCell::new(None) };
    static PRIVATE: Cell<bool> = const { Cell::new(false) };
    static INTERSECTION_OBSERVER: Cell<bool> = const { Cell::new(true) };
    static INDEXEDDB: Cell<bool> = const { Cell::new(true) };
}

fn with<R>(f: impl FnOnce(&mut Sv) -> R) -> R {
    SV.with(|s| f(s.borrow_mut().as_mut().expect("Servo is not started")))
}

fn spin() {
    WOKEN.store(false, Ordering::Release);
    if let Some(s) = servo_handle() {
        s.spin_event_loop();
    }
}

/// Servo (a handle: no borrow is held while it runs)
fn servo_handle() -> Option<Servo> {
    SERVO.with(|s| s.borrow().clone())
}

fn webview(id: u32) -> Option<WebView> {
    with(|s| s.tabs.iter().find(|t| t.id == id).map(|t| t.wv.clone()))
}

fn history_file() -> std::path::PathBuf {
    store::data_dir().join("servo-history")
}

pub fn set_private(on: bool) {
    PRIVATE.with(|p| p.set(on));
}

/// IntersectionObserver on or off (browser.conf's intersection_observer;
/// before init)
pub fn set_intersection_observer(on: bool) {
    INTERSECTION_OBSERVER.with(|p| p.set(on));
}

/// IndexedDB on or off (browser.conf's indexeddb; before init)
pub fn set_indexeddb(on: bool) {
    INDEXEDDB.with(|p| p.set(on));
}

pub fn init(width: i32, height: i32, scale: f32) -> Result<(), ()> {
    let private = PRIVATE.with(|p| p.get());
    let mut prefs = servo::Preferences::default();
    prefs.network_http_proxy_uri = String::new();
    prefs.network_https_proxy_uri = String::new();
    // (no GPU: WebGL would need far more of OpenGL than SWGL gives)
    prefs.dom_webgl2_enabled = false;
    // Typing in contenteditable (B1, 2026-12-17): rich editors (rustux.com's
    // reply box, Gmail's compose, every Froala/ProseMirror/Quill page) are
    // editing hosts, and Servo types into them through its execCommand
    // implementation, which is behind this preference (off by default)
    prefs.dom_exec_command_enabled = true;
    // Container queries (B1c): Google's results lay their columns out only
    // in @container rules; a container is taken as the viewport's size
    // (ports/servo/patch.py: Servo's layout does not measure containers)
    prefs.layout_css_container_queries_enabled = true;
    // IntersectionObserver (YT1, 2026-12-19): YouTube's pages throw without
    // it ("if (window.IntersectionObserver) ...; throw new TypeError") as
    // each lazy part is attached, so its thumbnails, the watch page's
    // related videos and its comments never came. Servo has it, off by
    // default (experimental): on, unless browser.conf turns it off
    let io = INTERSECTION_OBSERVER.with(|p| p.get());
    prefs.dom_intersection_observer_enabled = io;
    crate::say(&format!("IntersectionObserver {}", if io { "on" } else { "off (browser.conf)" }));
    // IndexedDB (B6, 2026-12-22): Rumble's video page calls indexedDB.open
    // before its player starts, and without it rejects a promise and shows
    // none. Off by Servo's default (experimental); its databases are
    // SQLite in the storage folder (none on disk in a private window)
    let idb = INDEXEDDB.with(|p| p.get());
    prefs.dom_indexeddb_enabled = idb;
    if !idb {
        crate::say("IndexedDB off (browser.conf)");
    }
    // An app window's user agent: the browser's, with the web app's words
    // at the end (WEBAPPS.md: a sign-in provider sees the same browser as
    // in a tab)
    if let Some(a) = crate::webapp::app().and_then(|a| a.ua_append.as_ref()) {
        prefs.user_agent = format!("{} {a}", prefs.user_agent);
        crate::say(&format!("user agent {}", prefs.user_agent));
    }
    let mut opts = servo::Opts::default();
    opts.certificate_path = Some("/etc/ssl/certs/ca-certificates.crt".into());
    if !private {
        let d = store::data_dir().join("servo");
        let _ = std::fs::create_dir_all(&d);
        if storage_in_use(&d) {
            crate::say("storage: another browser has the sites' storage; this one keeps none on disk");
        } else {
            stale_locks(&d);
            opts.config_dir = Some(d);
        }
    }
    // CSS masks parsed, drawn as backgrounds (ports/servo: stylo)
    stylo_static_prefs::set_pref!("layout.css.masking.enabled", true);
    // Video and audio: Rustux's media backend, Servo's own then unused
    crate::media::install();
    let servo = ServoBuilder::default().opts(opts).preferences(prefs).event_loop_waker(Box::new(Waker)).build();
    SERVO.with(|s| *s.borrow_mut() = Some(servo));
    let delegate = Rc::new(Delegate {
        size: Cell::new((width.max(1) as usize, height.max(1) as usize)),
        events: RefCell::new(Vec::new()),
        clip_out: RefCell::new(None),
        clip_in: RefCell::new(String::new()),
    });
    let history = if private { Vec::new() } else { load_history() };
    SV.with(|s| {
        *s.borrow_mut() = Some(Sv {
            delegate,
            scale,
            tabs: Vec::new(),
            active: 0,
            next: 1,
            opened: VecDeque::new(),
            frame: vec![0xFFFFFF; (width.max(1) * height.max(1)) as usize],
            size: (width.max(1) as usize, height.max(1) as usize),
            paint: false,
            repaint_until: None,
            changed: true,
            private,
            history,
            history_dirty: false,
            messages: VecDeque::new(),
            pending: None,
            menu: None,
            context_asked: false,
            external: VecDeque::new(),
        })
    });
    Ok(())
}

/// The dot-file locks the browser's SQLite used before 2026-12-10 (DG2):
/// a "NAME.lock" directory beside a database, left by a browser that
/// crashed or was killed, after which every use of that database waited
/// 5 s and failed. The browser now uses the usual locks, so any left are
/// stale: removed (empty directories only).
fn stale_locks(dir: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if !e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        if p.extension().map(|x| x == "lock").unwrap_or(false) {
            if std::fs::remove_dir(&p).is_ok() {
                crate::say(&format!("storage: removed a stale lock, {}", p.display()));
            }
            continue;
        }
        stale_locks(&p);
    }
}

/// Whether another browser has this storage (its "in-use" file touched in
/// the last 30 s); if not, this one takes it and touches the file every
/// 10 s. Two browsers writing the same databases would damage them: the
/// usual locks are not shared between processes yet (fcntl's are
/// accepted, not kept), so the second keeps no storage on disk.
fn storage_in_use(dir: &std::path::Path) -> bool {
    let f = dir.join("in-use");
    let me = std::process::id().to_string();
    // (2026-12-22, B8) A browser that is closing says so ("PID closing",
    // finish()): wait for it to let the storage go, up to 30 s, rather
    // than keep nothing on disk (a browser closed and opened again at once
    // had lost its cookies, the sign-ins with them)
    let closing = || std::fs::read_to_string(&f).map(|s| s.trim().ends_with(" closing")).unwrap_or(false);
    if closing() {
        crate::say("storage: the last browser is closing; waiting for it");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        // (its mark is written again every 3 s while it lives: one 8 s old
        // was left by a browser that ended)
        let old = || std::fs::metadata(&f).and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).map(|e| e.as_secs() >= 8).unwrap_or(true);
        while closing() && !old() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
    // (2026-12-17) Another browser's mark: alive if it is written again
    // (every 3 s); stale once 8 s old. A browser killed and started again
    // at once had kept none of its storage, cookies included, for 30 s.
    let theirs = std::fs::read_to_string(&f).map(|s| s.split_whitespace().next() != Some(me.as_str())).unwrap_or(false);
    if theirs {
        let modified = || std::fs::metadata(&f).and_then(|m| m.modified()).ok();
        if let Some(m0) = modified() {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(9);
            loop {
                if m0.elapsed().map(|e| e.as_secs() >= 8).unwrap_or(true) {
                    break;
                }
                if modified() != Some(m0) {
                    return true;
                }
                if std::time::Instant::now() >= until {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            crate::say("storage: the last browser's mark is stale (it ended without closing); taken over");
        }
    }
    let _ = std::fs::write(&f, &me);
    let _ = std::thread::Builder::new().name("storage-in-use".into()).spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(3));
        // (closing: finish() keeps the mark, then removes it)
        if STORAGE_CLOSING.load(std::sync::atomic::Ordering::SeqCst) {
            if std::fs::read_to_string(&f).map(|s| s.split_whitespace().next() == Some(me.as_str())).unwrap_or(false) {
                let _ = std::fs::write(&f, format!("{me} closing"));
            }
            continue;
        }
        let _ = std::fs::write(&f, &me);
    });
    false
}

/// The browser is shutting down: the storage's mark says "closing" until
/// it is let go (storage_in_use)
static STORAGE_CLOSING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Servo shut down as it should be: the cookies and the sites' storage
/// written to the profile (its Drop does it, once nothing else holds it)
pub fn finish() {
    let mark = store::data_dir().join("servo").join("in-use");
    let mine = |f: &std::path::Path| std::fs::read_to_string(f).map(|s| s.split_whitespace().next() == Some(std::process::id().to_string().as_str())).unwrap_or(false);
    if mine(&mark) {
        STORAGE_CLOSING.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = std::fs::write(&mark, format!("{} closing", std::process::id()));
    }
    save_history();
    let tabs: Vec<TabData> = with(|s| s.tabs.drain(..).collect());
    drop(tabs);
    let events = with(|s| std::mem::take(&mut *s.delegate.events.borrow_mut()));
    drop(events);
    for _ in 0..10 {
        spin();
        std::thread::sleep(Duration::from_millis(5));
    }
    // (the user content manager holds Servo too: let it go first, or
    // Servo is never dropped and its cookies never written)
    UCM.with(|u| u.borrow_mut().take());
    let servo = SERVO.with(|s| s.borrow_mut().take());
    let t = Instant::now();
    crate::say("shutting Servo down");
    drop(servo);
    crate::say(&format!("Servo shut down ({} ms)", t.elapsed().as_millis()));
    // (the storage free for the next browser: storage_in_use)
    if mine(&mark) {
        let _ = std::fs::remove_file(&mark);
    }
}

/// Run what is due: milliseconds until more is
pub fn poll() -> Option<u64> {
    spin();
    let events: Vec<Ev> = with(|s| std::mem::take(&mut *s.delegate.events.borrow_mut()));
    for e in events {
        handle(e);
    }
    // The scroll bar's numbers: asked of the page now and then
    let ask = with(|s| {
        let a = s.active;
        s.tabs
            .iter_mut()
            .find(|t| t.id == a)
            .filter(|t| t.metrics_due && t.metrics_at.is_none_or(|at| at.elapsed() > Duration::from_millis(if t.loading { 400 } else { 150 })))
            .map(|t| {
                t.metrics_at = Some(Instant::now());
                t.metrics_due = t.loading;
                (t.id, t.wv.clone())
            })
    });
    if let Some((id, wv)) = ask {
        let d = with(|s| s.delegate.clone());
        let dppx = wv.device_pixels_per_css_pixel().get() as f64;
        wv.evaluate_javascript(
            "(()=>{const e=document.scrollingElement||document.documentElement;if(!e)return[0,0,0,0];const w=e.scrollWidth,h=e.scrollHeight;return[scrollX,scrollY,w>innerWidth+1?w:0,h>innerHeight+1?h:0]})()",
            move |r| {
                if let Ok(JSValue::Array(v)) = r {
                    let n = |i: usize| match v.get(i) {
                        Some(JSValue::Number(x)) => (x * dppx).round() as i32,
                        _ => 0,
                    };
                    d.push(Ev::Metrics(id, [n(0), n(1), n(2), n(3)]));
                }
            },
        );
    }
    with(|s| {
        if s.history_dirty && !s.private {
            s.history_dirty = false;
            save_history_of(&s.history);
        }
        if s.repaint_until.is_some_and(|t| Instant::now() < t) {
            s.paint = true;
        } else {
            s.repaint_until = None;
        }
        let busy = s.repaint_until.is_some() || s.tabs.iter().any(|t| t.loading) || s.tabs.iter().any(|t| t.id == s.active && t.wv.animating());
        Some(if busy { 30 } else { 250 })
    })
}

fn tab_of(s: &Sv, wv: &WebView) -> Option<u32> {
    s.tabs.iter().find(|t| t.wv.id() == wv.id()).map(|t| t.id)
}

fn handle(e: Ev) {
    match e {
        Ev::Frame(wv) => with(|s| {
            if let Some(id) = tab_of(s, &wv) {
                if id == s.active {
                    s.paint = true;
                }
                if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id) {
                    t.metrics_due = true;
                }
            }
        }),
        Ev::Load(wv, st) => with(|s| {
            let Some(id) = tab_of(s, &wv) else { return };
            // An app window's page that ended up outside the Scope (a
            // redirect): to the web browser, and the window back where it was
            if let Some(app) = crate::webapp::app() {
                let url = wv.url().map(|u| u.to_string()).unwrap_or_default();
                let t = s.tabs.iter_mut().find(|t| t.id == id).unwrap();
                if !app.route(&url) && t.sent_out != url {
                    t.sent_out = url.clone();
                    s.external.push_back((id, url));
                    if wv.can_go_back() {
                        wv.go_back(1);
                    } else if let Some(u) = parse(&app.start) {
                        wv.load(u);
                    }
                    return;
                }
            }
            let done = matches!(st, LoadStatus::Complete);
            // (a muted tab's new page muted too, as soon as it can run
            // script; mute.js mutes what starts later)
            if !matches!(st, LoadStatus::Started) && s.tabs.iter().any(|t| t.id == id && t.muted) {
                wv.evaluate_javascript("window.__rxSetMute && window.__rxSetMute(true)", |_| {});
            }
            if matches!(st, LoadStatus::Started) {
                if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id) {
                    t.playing = false;
                }
            }
            // (the focus again once the page is there: given before, it went
            // to no document, and the pointer's shape followed only a click)
            if id == s.active && !matches!(st, LoadStatus::Started) {
                wv.set_focused(true);
            }
            let t = s.tabs.iter_mut().find(|t| t.id == id).unwrap();
            t.loading = !done;
            t.metrics_due = true;
            if matches!(st, LoadStatus::Started) {
                t.found = -1;
            }
            if done && !s.private {
                let url = wv.url().map(|u| u.to_string()).unwrap_or_default();
                if url.starts_with("http") && t.recorded != url {
                    t.recorded = url.clone();
                    let title = wv.page_title().unwrap_or_default();
                    record(&mut s.history, &url, &title);
                    s.history_dirty = true;
                }
            }
        }),
        Ev::Cursor(wv, c) => with(|s| {
            // (a frame, so the window takes the shape now)
            s.changed = true;
            let Some(id) = tab_of(s, &wv) else { return };
            let p = match c {
                Cursor::Pointer => 1,
                Cursor::Text | Cursor::VerticalText => 2,
                Cursor::Wait | Cursor::Progress => 3,
                Cursor::Move | Cursor::AllScroll | Cursor::Grab | Cursor::Grabbing => 4,
                Cursor::EResize | Cursor::WResize | Cursor::EwResize | Cursor::ColResize => 5,
                Cursor::NResize | Cursor::SResize | Cursor::NsResize | Cursor::RowResize => 6,
                Cursor::NwResize | Cursor::SeResize | Cursor::NwseResize => 7,
                Cursor::NeResize | Cursor::SwResize | Cursor::NeswResize => 8,
                _ => 0,
            };
            if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id) {
                t.pointer = p;
            }
        }),
        Ev::New(wv, ctx) => with(|s| {
            let id = s.next;
            s.next += 1;
            wv.resize(PhysicalSize::new(s.size.0 as u32, s.size.1 as u32));
            wv.hide();
            s.tabs.push(TabData { id, wv, ctx, loading: true, pointer: 0, metrics: [0; 4], metrics_at: None, metrics_due: true, found: -1, recorded: String::new(), download_only: false, sent_out: String::new(), muted: false, playing: false });
            s.opened.push_back(id);
        }),
        Ev::Crashed(wv, why) => {
            crate::say(&format!("servo: a page crashed: {}", why.lines().next().unwrap_or("")));
            handle(Ev::Closed(wv));
        }
        Ev::Playing(wv, on) => with(|s| {
            let Some(id) = tab_of(s, &wv) else { return };
            if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id) {
                if t.playing != on {
                    t.playing = on;
                    crate::say(&format!("tab {}: {}", id, if on { "playing" } else { "not playing" }));
                }
            }
            s.paint = true;
        }),
        Ev::Closed(wv) => {
            let crashed = with(|s| {
                let id = tab_of(s, &wv);
                if let Some(t) = id.and_then(|id| s.tabs.iter_mut().find(|t| t.id == id)) {
                    t.loading = false;
                }
                id
            });
            if let Some(id) = crashed {
                with(|s| s.messages.push_back("A page stopped working: reload it to try again".into()));
                crate::say(&format!("servo: tab {id} closed or crashed"));
            }
        }
        Ev::Control(wv, c) => control(wv, c),
        Ev::Go(wv, url) => wv.load(url),
        Ev::External(wv, url) => with(|s| {
            if let Some(id) = tab_of(s, &wv) {
                s.external.push_back((id, url));
            }
        }),
        Ev::Download(url) => {
            let _ = start_download(&url);
        }
        Ev::Metrics(id, m) => with(|s| {
            if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id) {
                t.metrics = m;
            }
        }),
        Ev::Found(id, n) => with(|s| {
            if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id) {
                t.found = if n > 0 { 1 } else { 0 };
            }
        }),
    }
}

/// What a page asks of the browser: a <select>'s list and confirm() as a
/// menu (menu() and choose()), the file chooser for a file field
fn control(wv: WebView, c: EmbedderControl) {
    match c {
        EmbedderControl::SelectElement(sel) => {
            let mut labels = Vec::new();
            let mut ids = Vec::new();
            let selected = sel.selected_options();
            let push = |labels: &mut Vec<String>, ids: &mut Vec<usize>, o: &servo::SelectElementOption, indent: bool| {
                let mark = if selected.contains(&o.id) { "\u{2713} " } else { "" };
                labels.push(format!("{}{mark}{}", if indent { "    " } else { "" }, o.label));
                ids.push(if o.is_disabled { usize::MAX } else { o.id });
            };
            for o in sel.options() {
                match o {
                    SelectElementOptionOrOptgroup::Option(o) => push(&mut labels, &mut ids, o, false),
                    SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                        labels.push(label.clone());
                        ids.push(usize::MAX);
                        for o in options {
                            push(&mut labels, &mut ids, o, true);
                        }
                    }
                }
            }
            let r = sel.position();
            let dppx = 1.0;
            let (x, y) = ((r.min.x as f32 * dppx) as i32, (r.max.y as f32 * dppx) as i32);
            with(|s| {
                s.menu = Some((x, y, labels));
                s.pending = Some(Pending::Select(sel, ids));
            });
        }
        EmbedderControl::SimpleDialog(d) => match d {
            SimpleDialog::Alert(_) => {
                let m = d.message().to_string();
                with(|s| s.messages.push_back(format!("The page says: {}", m.chars().take(200).collect::<String>())));
                d.confirm();
            }
            SimpleDialog::Confirm(_) => {
                let m: String = d.message().chars().take(80).collect();
                let size = webview_size(&wv);
                with(|s| {
                    s.menu = Some((size.0 / 3, size.1 / 4, vec![format!("The page asks: {m}"), "OK".into(), "Cancel".into()]));
                    s.pending = Some(Pending::Dialog(d));
                });
            }
            SimpleDialog::Prompt(_) => {
                with(|s| s.messages.push_back("The page asked a question this browser cannot show yet".into()));
                d.dismiss();
            }
        },
        EmbedderControl::FilePicker(mut fp) => {
            let patterns: Vec<String> = fp.filter_patterns().iter().map(|p| format!("*{}", p.0.trim_start_matches('*'))).collect();
            match crate::netsurf::portal_open("Choose a file to send", &patterns.join(";")) {
                Ok((name, data)) => {
                    let d = store::data_dir().join("uploads");
                    let _ = std::fs::create_dir_all(&d);
                    let base = name.rsplit('/').next().unwrap_or("file").to_string();
                    let p = d.join(if base.is_empty() { "file".into() } else { base });
                    if std::fs::write(&p, data).is_ok() {
                        crate::say(&format!("upload: {}", p.file_name().unwrap_or_default().to_string_lossy()));
                        fp.select(&[p]);
                        fp.submit();
                    } else {
                        fp.dismiss();
                    }
                }
                Err(_) => fp.dismiss(),
            }
        }
        // (Servo's own items are Back, Forward, Reload; the browser's menu
        // has those and more, main.rs's context_menu)
        EmbedderControl::ContextMenu(m) => {
            with(|s| s.context_asked = true);
            m.dismiss();
        }
        _ => {}
    }
}

fn webview_size(wv: &WebView) -> (i32, i32) {
    let s = wv.size();
    (s.width as i32, s.height as i32)
}

/// A list the page asked for (a <select>, confirm()): where (in the
/// page), the lines; each once
pub fn menu() -> Option<(i32, i32, Vec<String>)> {
    with(|s| s.menu.take())
}

/// The line picked of menu()'s (None: none)
pub fn choose(i: Option<usize>) {
    let p = with(|s| s.pending.take());
    match p {
        Some(Pending::Select(mut sel, ids)) => {
            if let Some(id) = i.and_then(|i| ids.get(i).copied()).filter(|&id| id != usize::MAX) {
                sel.select(vec![id]);
            }
            sel.submit();
        }
        Some(Pending::Dialog(d)) => {
            if i == Some(1) {
                d.confirm()
            } else {
                d.dismiss()
            }
        }
        None => {}
    }
}

/// Whether the page let a right click through since the last call (its
/// contextmenu event not cancelled)
pub fn context_asked() -> bool {
    with(|s| std::mem::take(&mut s.context_asked))
}

/// Whether a list asked for is waiting for its answer
pub fn menu_waiting() -> bool {
    with(|s| s.pending.is_some())
}

pub fn resize(width: i32, height: i32) {
    let (w, h) = (width.max(1) as usize, height.max(1) as usize);
    with(|s| {
        if s.size == (w, h) {
            return;
        }
        s.size = (w, h);
        s.delegate.size.set((w, h));
        s.frame = vec![0xFFFFFF; w * h];
        // (Servo resizes the rendering context; it does nothing when the
        // context is that size already, so it is not resized here first)
        for t in &s.tabs {
            t.wv.resize(PhysicalSize::new(w as u32, h as u32));
        }
        s.paint = true;
    });
}

/// The content area's pixels (0x00RRGGBB), its width, height and stride,
/// and whether they changed
pub fn pixels<'a>() -> (&'a [u32], usize, usize, usize, bool) {
    let wv = with(|s| if s.paint { s.tabs.iter().find(|t| t.id == s.active).map(|t| (t.wv.clone(), t.ctx.clone())) } else { None });
    if let Some((wv, ctx)) = wv {
        wv.paint();
        with(|s| {
            s.paint = false;
            let w = s.size.0;
            ctx.copy_frame(&mut s.frame, w);
            s.changed = true;
        });
    }
    with(|s| {
        let changed = std::mem::replace(&mut s.changed, false);
        let (w, h) = s.size;
        let p = unsafe { std::slice::from_raw_parts(s.frame.as_ptr(), s.frame.len()) };
        (p, w, h, w, changed)
    })
}

pub fn clipboard_offer(t: &str) {
    with(|s| *s.delegate.clip_in.borrow_mut() = t.to_string());
}

pub fn clipboard_take() -> Option<String> {
    with(|s| s.delegate.clip_out.borrow_mut().take())
}

/// An address an app window's page went to outside its Scope, and the
/// tab (webapp.rs), each once
pub fn external() -> Option<(Tab, String)> {
    with(|s| s.external.pop_front()).map(|(id, u)| (Tab(id), u))
}

pub fn message() -> Option<String> {
    with(|s| s.messages.pop_front())
}

// ---- the addresses visited ----

fn load_history() -> Vec<Visit> {
    let mut v = Vec::new();
    if let Ok(text) = std::fs::read_to_string(history_file()) {
        for l in text.lines() {
            let mut f = l.splitn(4, '\t');
            let (Some(t), Some(n), Some(u), title) = (f.next(), f.next(), f.next(), f.next()) else { continue };
            v.push(Visit { url: u.into(), title: title.unwrap_or("").into(), time: t.parse().unwrap_or(0), visits: n.parse().unwrap_or(1) });
        }
    }
    v
}

fn save_history_of(h: &[Visit]) {
    let mut text = String::new();
    for v in h.iter().take(5000) {
        text.push_str(&format!("{}\t{}\t{}\t{}\n", v.time, v.visits, v.url.replace(['\t', '\n'], " "), v.title.replace(['\t', '\n'], " ")));
    }
    let _ = std::fs::create_dir_all(store::data_dir());
    let _ = std::fs::write(history_file(), text);
}

fn save_history() {
    SV.with(|s| {
        if let Some(s) = s.borrow().as_ref() {
            if !s.private {
                save_history_of(&s.history);
            }
        }
    });
}

fn record(h: &mut Vec<Visit>, url: &str, title: &str) {
    let visits = match h.iter().position(|v| v.url == url) {
        Some(i) => h.remove(i).visits + 1,
        None => 1,
    };
    h.insert(0, Visit { url: url.into(), title: title.into(), time: store::now(), visits });
}

/// The pages visited, newest first
pub fn history() -> Vec<Visit> {
    with(|s| s.history.clone())
}

pub fn history_forget(url: &str) {
    with(|s| {
        s.history.retain(|v| v.url != url);
        s.history_dirty = true;
    });
}

pub fn history_clear() {
    with(|s| {
        s.history.clear();
        s.history_dirty = true;
    });
    let _ = std::fs::remove_file(history_file());
}

/// Addresses visited that start with prefix (after the scheme and www.),
/// most visited first
pub fn complete(prefix: &str, max: usize) -> Vec<String> {
    let p = prefix.to_ascii_lowercase();
    // (as NetSurf's: the host without its port, then the path)
    let bare = |u: &str| {
        let u = u.split_once("://").map(|x| x.1).unwrap_or(u);
        let u = u.strip_prefix("www.").unwrap_or(u).to_ascii_lowercase();
        let (host, rest) = u.split_once('/').map(|(h, r)| (h.to_string(), format!("/{r}"))).unwrap_or((u.clone(), String::new()));
        let host = host.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map(|(h, _)| h.to_string()).unwrap_or(host);
        format!("{host}{rest}")
    };
    let mut v: Vec<(i32, String)> = with(|s| {
        s.history.iter().filter(|v| bare(&v.url).starts_with(&bare(&p)) || v.url.to_ascii_lowercase().starts_with(&p)).map(|v| (v.visits, v.url.clone())).collect()
    });
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().map(|x| x.1).take(max).collect()
}

// ---- the site's data ----

pub fn cookies(host: Option<&str>, _since: i64, remove: bool) -> usize {
    {
        let Some(servo) = servo_handle() else { return 0 };
        let m = servo.site_data_manager();
        let sites: Vec<String> = m.site_data(servo::StorageType::Cookies).iter().map(|d| d.name()).collect();
        let mine: Vec<&String> = sites
            .iter()
            .filter(|n| host.is_none_or(|h| h == n.as_str() || h.ends_with(&format!(".{n}")) || n.ends_with(&format!(".{h}"))))
            .collect();
        let count = mine
            .iter()
            .map(|n| url::Url::parse(&format!("https://{n}/")).map(|u| m.cookies_for_url(u, servo::CookieSource::HTTP).len()).unwrap_or(0))
            .sum::<usize>()
            .max(mine.len());
        if remove {
            if host.is_none() {
                m.clear_cookies(None);
            } else {
                let names: Vec<&str> = mine.iter().map(|s| s.as_str()).collect();
                m.clear_site_data(&names, servo::StorageType::Cookies);
            }
        }
        count
    }
}

pub fn cache_clear() {
    if let Some(s) = servo_handle() {
        s.network_manager().clear_cache();
    }
}

// ---- downloads (libcurl, which NetSurf's part brings, on a thread each) ----

struct Dl {
    name: String,
    path: String,
    url: String,
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    /// 0 running, 1 done, 2 failed, 3 cancelled, 4 paused
    state: Arc<AtomicI32>,
    cancel: Arc<AtomicBool>,
    /// Pause asked (2026-12-09): the transfer stops, the part kept
    pause: Arc<AtomicBool>,
    error: Arc<Mutex<String>>,
}

static DOWNLOADS: Mutex<Vec<Dl>> = Mutex::new(Vec::new());

extern "C" {
    fn curl_easy_init() -> *mut c_void;
    fn curl_easy_setopt(h: *mut c_void, opt: c_int, ...) -> c_int;
    fn curl_easy_perform(h: *mut c_void) -> c_int;
    fn curl_easy_cleanup(h: *mut c_void);
    fn curl_easy_strerror(code: c_int) -> *const c_char;
}

const CURLOPT_WRITEDATA: c_int = 10001;
const CURLOPT_URL: c_int = 10002;
const CURLOPT_USERAGENT: c_int = 10018;
const CURLOPT_FAILONERROR: c_int = 45;
const CURLOPT_NOPROGRESS: c_int = 43;
const CURLOPT_FOLLOWLOCATION: c_int = 52;
const CURLOPT_WRITEFUNCTION: c_int = 20011;
const CURLOPT_XFERINFOFUNCTION: c_int = 20219;
const CURLOPT_XFERINFODATA: c_int = 10057;
const CURLOPT_RESUME_FROM_LARGE: c_int = 30116;
/// The server did not send the range asked for (it starts from the
/// beginning): the download starts again
const CURLE_RANGE_ERROR: c_int = 33;

struct Job {
    file: std::fs::File,
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
    /// Where it resumed (the total is this plus what the server says)
    from: u64,
}

extern "C" fn write_cb(p: *const u8, size: usize, n: usize, job: *mut Job) -> usize {
    use std::io::Write;
    let job = unsafe { &mut *job };
    let data = unsafe { std::slice::from_raw_parts(p, size * n) };
    if job.cancel.load(Ordering::Relaxed) || job.pause.load(Ordering::Relaxed) || job.file.write_all(data).is_err() {
        return 0;
    }
    job.done.fetch_add(data.len() as u64, Ordering::Relaxed);
    size * n
}

extern "C" fn progress_cb(job: *mut Job, dltotal: i64, _dlnow: i64, _ultotal: i64, _ulnow: i64) -> c_int {
    let job = unsafe { &*job };
    if dltotal > 0 {
        job.total.store(job.from + dltotal as u64, Ordering::Relaxed);
    }
    (job.cancel.load(Ordering::Relaxed) || job.pause.load(Ordering::Relaxed)) as c_int
}

fn downloads_dir() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    std::path::PathBuf::from(home).join("Downloads")
}

/// Download url into ~/Downloads (a name of its own there)
pub fn start_download(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    let mut base = u.path_segments().and_then(|s| s.last()).filter(|s| !s.is_empty()).unwrap_or("index.html").to_string();
    base = percent_decode(&base).replace('/', "_");
    let dir = downloads_dir();
    let _ = std::fs::create_dir_all(&dir);
    let (stem, ext) = match base.rfind('.') {
        Some(i) if i > 0 => (base[..i].to_string(), base[i..].to_string()),
        _ => (base.clone(), String::new()),
    };
    let mut path = dir.join(&base);
    let mut k = 1;
    while path.exists() {
        path = dir.join(format!("{stem} ({k}){ext}"));
        k += 1;
    }
    if std::fs::File::create(&path).is_err() {
        return false;
    }
    let d = Dl {
        name: path.file_name().unwrap().to_string_lossy().into_owned(),
        path: path.to_string_lossy().into_owned(),
        url: url.to_string(),
        done: Arc::new(AtomicU64::new(0)),
        total: Arc::new(AtomicU64::new(0)),
        state: Arc::new(AtomicI32::new(0)),
        cancel: Arc::new(AtomicBool::new(false)),
        pause: Arc::new(AtomicBool::new(false)),
        error: Arc::new(Mutex::new(String::new())),
    };
    crate::say(&format!("download {} to {}", url, d.path));
    run_download(&d, 0);
    DOWNLOADS.lock().unwrap().push(d);
    true
}

/// The transfer of d on a thread of its own, from byte `from` of the file
/// (0: the whole of it; more: resumed, with a range)
fn run_download(d: &Dl, from: u64) {
    let file = match std::fs::OpenOptions::new().write(true).open(&d.path) {
        Ok(mut f) => {
            use std::io::Seek;
            let _ = f.set_len(from);
            let _ = f.seek(std::io::SeekFrom::Start(from));
            f
        }
        Err(e) => {
            *d.error.lock().unwrap() = e.to_string();
            d.state.store(2, Ordering::Relaxed);
            return;
        }
    };
    d.done.store(from, Ordering::Relaxed);
    d.state.store(0, Ordering::Relaxed);
    let mut job = Box::new(Job { file, done: d.done.clone(), total: d.total.clone(), cancel: d.cancel.clone(), pause: d.pause.clone(), from });
    let (state, error, cancel, pause, path_s, url) = (d.state.clone(), d.error.clone(), d.cancel.clone(), d.pause.clone(), d.path.clone(), d.url.clone());
    let url_c = CString::new(url.as_str()).unwrap();
    std::thread::spawn(move || {
        let ua = CString::new("Mozilla/5.0 (X11; Linux x86_64) Rustica").unwrap();
        let perform = |job: &mut Job, from: u64| unsafe {
            let h = curl_easy_init();
            if h.is_null() {
                -1
            } else {
                curl_easy_setopt(h, CURLOPT_URL, url_c.as_ptr());
                curl_easy_setopt(h, CURLOPT_USERAGENT, ua.as_ptr());
                curl_easy_setopt(h, CURLOPT_FOLLOWLOCATION, 1 as c_long);
                curl_easy_setopt(h, CURLOPT_FAILONERROR, 1 as c_long);
                curl_easy_setopt(h, CURLOPT_WRITEFUNCTION, write_cb as *const c_void);
                curl_easy_setopt(h, CURLOPT_WRITEDATA, job as *mut Job);
                curl_easy_setopt(h, CURLOPT_NOPROGRESS, 0 as c_long);
                curl_easy_setopt(h, CURLOPT_XFERINFOFUNCTION, progress_cb as *const c_void);
                curl_easy_setopt(h, CURLOPT_XFERINFODATA, job as *mut Job);
                if from > 0 {
                    curl_easy_setopt(h, CURLOPT_RESUME_FROM_LARGE, from as i64);
                }
                let r = curl_easy_perform(h);
                curl_easy_cleanup(h);
                r
            }
        };
        let mut r = perform(&mut job, from);
        if r == CURLE_RANGE_ERROR && from > 0 {
            // The server sends the whole file: from the beginning again
            use std::io::Seek;
            crate::say(&format!("download {url}: no range from the server, starting again"));
            let _ = job.file.set_len(0);
            let _ = job.file.seek(std::io::SeekFrom::Start(0));
            job.from = 0;
            job.done.store(0, Ordering::Relaxed);
            r = perform(&mut job, 0);
        }
        drop(job);
        let name = path_s.rsplit('/').next().unwrap_or("").to_string();
        if cancel.load(Ordering::Relaxed) {
            let _ = std::fs::remove_file(&path_s);
            state.store(3, Ordering::Relaxed);
        } else if pause.swap(false, Ordering::Relaxed) {
            state.store(4, Ordering::Relaxed);
            let size = std::fs::metadata(&path_s).map(|m| m.len()).unwrap_or(0);
            crate::say(&format!("download paused {name} {size}"));
        } else if r == 0 {
            state.store(1, Ordering::Relaxed);
        } else {
            let msg = if r < 0 {
                "could not start".to_string()
            } else {
                unsafe { std::ffi::CStr::from_ptr(curl_easy_strerror(r)) }.to_string_lossy().into_owned()
            };
            *error.lock().unwrap() = msg;
            state.store(2, Ordering::Relaxed);
        }
        let st = state.load(Ordering::Relaxed);
        if st != 4 {
            let size = std::fs::metadata(&path_s).map(|m| m.len()).unwrap_or(0);
            crate::say(&format!("downloaded {name} {size} {}", if st == 1 { "ok" } else { "failed" }));
        }
        if let Some(w) = *WAKER.lock().unwrap() {
            w.wake();
        }
    });
}

/// Pause download i (running): its part is kept for Resume
pub fn download_pause(i: usize) -> bool {
    match DOWNLOADS.lock().unwrap().get(i) {
        Some(d) if d.state.load(Ordering::Relaxed) == 0 => {
            d.pause.store(true, Ordering::Relaxed);
            true
        }
        _ => false,
    }
}

/// Resume download i (paused, or failed: a dropped connection) from where
/// it stopped
pub fn download_resume(i: usize) -> bool {
    let list = DOWNLOADS.lock().unwrap();
    match list.get(i) {
        Some(d) if matches!(d.state.load(Ordering::Relaxed), 2 | 4) => {
            let from = std::fs::metadata(&d.path).map(|m| m.len()).unwrap_or(0);
            crate::say(&format!("download resumed {} from {from}", d.name));
            d.pause.store(false, Ordering::Relaxed);
            *d.error.lock().unwrap() = String::new();
            run_download(d, from);
            true
        }
        _ => false,
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                o.push(v);
                i += 3;
                continue;
            }
        }
        o.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&o).into_owned()
}

pub fn downloads() -> Vec<Download> {
    DOWNLOADS
        .lock()
        .unwrap()
        .iter()
        .map(|d| Download {
            name: d.name.clone(),
            path: d.path.clone(),
            done: d.done.load(Ordering::Relaxed),
            total: d.total.load(Ordering::Relaxed),
            state: d.state.load(Ordering::Relaxed),
            error: d.error.lock().unwrap().clone(),
        })
        .collect()
}

pub fn download_cancel(i: usize) -> bool {
    match DOWNLOADS.lock().unwrap().get(i) {
        Some(d) if d.state.load(Ordering::Relaxed) == 0 => {
            d.cancel.store(true, Ordering::Relaxed);
            true
        }
        // Paused: nothing runs, its part goes now
        Some(d) if d.state.load(Ordering::Relaxed) == 4 => {
            let _ = std::fs::remove_file(&d.path);
            d.state.store(3, Ordering::Relaxed);
            true
        }
        _ => false,
    }
}

// ---- JavaScript asked and waited for (a few frames at most) ----

fn eval_wait(wv: &WebView, script: &str, limit: Duration) -> Option<JSValue> {
    let out: Rc<RefCell<Option<Option<JSValue>>>> = Rc::new(RefCell::new(None));
    let o = out.clone();
    wv.evaluate_javascript(script, move |r| *o.borrow_mut() = Some(r.ok()));
    let t = Instant::now();
    while out.borrow().is_none() && t.elapsed() < limit {
        spin();
        std::thread::sleep(Duration::from_millis(1));
    }
    let r = out.borrow_mut().take().flatten();
    r
}

/// Files dropped on a page (B7, 2026-12-22): Servo 0.8 has no drag and
/// drop from the system, so the page is given them as a browser would: a
/// file field under the pointer gets them (its change event), anything
/// else the dragenter, dragover and drop events with a DataTransfer of
/// Files (what upload scripts read). "input", "drop", or "ignored" when
/// nothing on the page took them.
const DROP_JS: &str = r#"(function (x, y, files) {
  var list = files.map(function (f) {
    var bin = atob(f[2]), u = new Uint8Array(bin.length);
    for (var i = 0; i < bin.length; i++) u[i] = bin.charCodeAt(i);
    return new File([u], f[0], { type: f[1], lastModified: Date.now() });
  });
  var dt = null;
  try { dt = new DataTransfer(); list.forEach(function (f) { dt.items.add(f); }); } catch (e) { dt = null; }
  var el = document.elementFromPoint(x, y) || document.body || document.documentElement;
  if (el && el.tagName === 'INPUT' && el.type === 'file' && dt) {
    try { el.files = dt.files; } catch (e) { return 'ignored'; }
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    return 'input';
  }
  var data = dt || { files: list, types: ['Files'], items: [], getData: function () { return ''; }, setData: function () {}, dropEffect: 'copy', effectAllowed: 'all' };
  function fire(t) {
    var e = new MouseEvent(t, { bubbles: true, cancelable: true, clientX: x, clientY: y });
    try { Object.defineProperty(e, 'dataTransfer', { value: data }); } catch (err) {}
    el.dispatchEvent(e);
    return e.defaultPrevented;
  }
  fire('dragenter');
  fire('dragover');
  return fire('drop') ? 'drop' : 'ignored';
})"#;

/// Reader view (2026-12-22): the element with the most paragraph text (an
/// article, the page's main part, or the div that holds most <p>s), kept
/// alone in a page of the browser's own style: no scripts' parts, ads,
/// menus or forms; pictures kept. "on", "none" (no article found) or
/// "off" (the page loaded again, as it was).
const READER_JS: &str = r#"(function () {
  var root = document.documentElement;
  if (root.getAttribute('data-rx-reader')) { location.reload(); return 'off'; }
  function text(p) { return (p.textContent || '').replace(/\s+/g, ' ').trim().length; }
  function score(el) {
    var t = 0;
    for (var i = 0; i < el.children.length; i++) {
      var c = el.children[i];
      if (c.tagName === 'P' || c.tagName === 'PRE' || c.tagName === 'BLOCKQUOTE') t += text(c);
      else if (c.tagName === 'DIV' || c.tagName === 'SECTION') {
        for (var j = 0; j < c.children.length; j++) if (c.children[j].tagName === 'P') t += text(c.children[j]) * 0.7;
      }
    }
    return t;
  }
  var best = null, bs = 0, all = document.querySelectorAll('article, main, [role=main], div, section, td');
  for (var i = 0; i < all.length; i++) {
    var s = score(all[i]);
    if (all[i].tagName === 'ARTICLE' || all[i].getAttribute('role') === 'main') s *= 1.3;
    if (/comment|sidebar|footer|related|promo|share|newsletter/i.test((all[i].className || '') + ' ' + (all[i].id || ''))) s *= 0.3;
    if (s > bs) { bs = s; best = all[i]; }
  }
  if (!best || bs < 400) return 'none';
  var h1 = document.querySelector('h1');
  var title = (h1 && h1.textContent.trim()) || document.title || '';
  var keep = best.cloneNode(true);
  var drop = keep.querySelectorAll('script, style, link, iframe, form, nav, aside, footer, header, button, input, select, textarea, noscript, svg, object, embed, [aria-hidden=true], [hidden]');
  for (var i = 0; i < drop.length; i++) drop[i].parentNode && drop[i].parentNode.removeChild(drop[i]);
  var imgs = keep.querySelectorAll('img');
  for (var i = 0; i < imgs.length; i++) {
    var src = imgs[i].getAttribute('data-src') || imgs[i].getAttribute('src') || '';
    try { imgs[i].setAttribute('src', new URL(src, location.href).href); } catch (e) {}
    imgs[i].removeAttribute('srcset');
  }
  var links = keep.querySelectorAll('a[href]');
  for (var i = 0; i < links.length; i++) { try { links[i].setAttribute('href', new URL(links[i].getAttribute('href'), location.href).href); } catch (e) {} }
  var els = keep.querySelectorAll('*');
  for (var i = 0; i < els.length; i++) { els[i].removeAttribute('style'); els[i].removeAttribute('class'); els[i].removeAttribute('width'); els[i].removeAttribute('height'); }
  var heads = keep.querySelectorAll('h1');
  if (heads.length && heads[0].textContent.trim() === title) heads[0].parentNode.removeChild(heads[0]);
  var style = 'body{margin:0;background:#f7f4ee;color:#222}' +
    'article{max-width:40em;margin:0 auto;padding:2em 1.5em 4em;font:19px/1.65 serif}' +
    'h1{font:bold 1.7em/1.25 sans-serif;margin:0 0 .3em}.rx-site{font:14px sans-serif;color:#777;margin:0 0 2em}' +
    'img{max-width:100%;height:auto}pre{white-space:pre-wrap;font-size:15px}a{color:#2a5db0}' +
    '@media (prefers-color-scheme: dark){body{background:#1c1c1c;color:#ddd}a{color:#8ab4f8}}';
  var esc = function (s) { return s.replace(/&/g, '&amp;').replace(/</g, '&lt;'); };
  root.innerHTML = '<head><meta charset="utf-8"><title>' + esc(document.title) + '</title><style>' + style + '</style></head>' +
    '<body><article><h1>' + esc(title) + '</h1><p class="rx-site">' + esc(location.hostname) + '</p>' + keep.innerHTML + '</article></body>';
  root.setAttribute('data-rx-reader', '1');
  scrollTo(0, 0);
  return 'on';
})()"#;

/// A file's type for the page, from its name
fn mime_of(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "txt" | "md" | "log" => "text/plain",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "json" => "application/json",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        o.push(T[(n >> 18) as usize & 63] as char);
        o.push(T[(n >> 12) as usize & 63] as char);
        o.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        o.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    o
}

fn js_string(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '<' => o.push_str("\\u003c"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

// Find in page: the text's matches marked by the selection, one at a time
const FIND_JS: &str = r#"(function(t, cs, back) {
  const f = window.__rxFind || (window.__rxFind = {t: null, i: -1});
  const sel = getSelection();
  if (!t) { f.t = null; f.i = -1; sel.removeAllRanges(); return 0; }
  const norm = s => cs ? s : s.toLowerCase();
  const q = norm(t);
  const hits = [];
  const w = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT, {
    acceptNode: n => { const p = n.parentElement; return p && !/^(SCRIPT|STYLE|NOSCRIPT)$/.test(p.tagName) ? 1 : 2; }
  });
  for (let n = w.nextNode(); n; n = w.nextNode()) {
    const s = norm(n.data);
    for (let i = s.indexOf(q); i >= 0; i = s.indexOf(q, i + Math.max(q.length, 1))) hits.push([n, i]);
  }
  if (!hits.length) { f.t = t; f.i = -1; sel.removeAllRanges(); return 0; }
  if (f.t !== t || f.i < 0) { f.t = t; f.i = back ? hits.length - 1 : 0; }
  else f.i = (f.i + (back ? hits.length - 1 : 1)) % hits.length;
  const [n, i] = hits[f.i];
  const r = document.createRange();
  r.setStart(n, i); r.setEnd(n, i + t.length);
  sel.removeAllRanges(); sel.addRange(r);
  const b = r.getBoundingClientRect();
  if (b.top < 0 || b.bottom > innerHeight) scrollBy(0, b.top - innerHeight / 3);
  if (b.left < 0 || b.right > innerWidth) scrollBy(b.left - innerWidth / 3, 0);
  return hits.length;
})"#;

// What is under the pointer (CSS pixels): a link, its text, a picture,
// whether it is a field to type in, whether text is selected
const FEATURES_JS: &str = r#"(function(x, y) {
  // (LB7: into web components' shadow roots, as YouTube's thumbnails and
  // links are, and up through them: a link inside one was not found)
  let e = document.elementFromPoint(x, y);
  for (let i = 0; e && e.shadowRoot && i < 20; i++) {
    const inner = e.shadowRoot.elementFromPoint(x, y);
    if (!inner || inner === e) break;
    e = inner;
  }
  const up = (n, sel) => {
    for (let i = 0; n && i < 200; i++) {
      if (n.matches && n.matches(sel)) return n;
      n = n.parentElement || (n.getRootNode && n.getRootNode() !== n && n.getRootNode().host) || null;
    }
    return null;
  };
  const a = e && up(e, 'a[href]');
  const img = e && up(e, 'img');
  let vid = e && up(e, 'video');
  // a video under an overlay (a player's controls): the one at the point
  if (!vid) for (const v of document.querySelectorAll('video')) {
    const r = v.getBoundingClientRect();
    if (x >= r.left && x < r.right && y >= r.top && y < r.bottom && r.width > 0) { vid = v; break; }
  }
  const vsrc = vid ? (vid.currentSrc || vid.src || '') : '';
  const ed = !!e && (e.isContentEditable || e.tagName === 'TEXTAREA' ||
    (e.tagName === 'INPUT' && !/^(button|submit|reset|checkbox|radio|file|image|color|range|hidden)$/i.test(e.type)));
  // The focused field, through web components' shadow roots (YouTube's
  // search box): text selected in it is not the document's selection
  let f = document.activeElement;
  while (f && f.shadowRoot && f.shadowRoot.activeElement) f = f.shadowRoot.activeElement;
  const fed = !!f && (f.tagName === 'TEXTAREA' || f.isContentEditable ||
    (f.tagName === 'INPUT' && !/^(button|submit|reset|checkbox|radio|file|image|color|range|hidden)$/i.test(f.type)));
  const near = fed && !!e && (e === f || e.contains(f) || f.contains(e));
  const fsel = fed && typeof f.selectionStart === 'number' && f.selectionEnd > f.selectionStart && f.type !== 'password';
  const sel = String(getSelection() || '');
  return [a ? a.href : '', a ? a.textContent : '', img ? (img.currentSrc || img.src) : '', ed || near, sel.length > 0 || (near && fsel),
    /^https?:/.test(vsrc) ? vsrc : '', !!vid, vid ? vid.currentTime : 0];
})"#;

// ---- tabs ----

/// A Servo web view: a tab
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tab(u32);

impl Tab {
    pub fn new(url: Option<&str>, _parent: Option<Tab>) -> Option<Tab> {
        let mut u = parse(url.unwrap_or("about:blank")).or_else(|| parse("about:blank"))?;
        // A file to download (a link opened in a tab): the tab stays empty
        // and says so (the window closes it)
        let download = u.scheme().starts_with("http") && is_download(u.path());
        if download {
            start_download(u.as_str());
            u = parse("about:blank")?;
        }
        let (d, scale, size) = with(|s| (s.delegate.clone(), s.scale, s.size));
        let ctx = Rc::new(SwglRenderingContext::new(PhysicalSize::new(size.0 as u32, size.1 as u32)));
        let servo = servo_handle()?;
        let wv = WebViewBuilder::new(&servo, ctx.clone())
            .user_content_manager(user_content(&servo))
            .delegate(d.clone())
            .clipboard_delegate(d.clone())
            .hidpi_scale_factor(Scale::new(scale))
            .url(u)
            .build();
        wv.resize(PhysicalSize::new(size.0 as u32, size.1 as u32));
        wv.hide();
        let id = with(|s| {
            let id = s.next;
            s.next += 1;
            s.tabs.push(TabData { id, wv, ctx, loading: !download, pointer: 0, metrics: [0; 4], metrics_at: None, metrics_due: true, found: -1, recorded: String::new(), download_only: download, sent_out: String::new(), muted: false, playing: false });
            id
        });
        Some(Tab(id))
    }
    /// A tab the page opened (a link to a new window), each once
    pub fn opened() -> Option<Tab> {
        with(|s| s.opened.pop_front()).map(Tab)
    }
    pub fn close(self) {
        with(|s| {
            s.tabs.retain(|t| t.id != self.0);
        });
    }
    pub fn activate(self) {
        with(|s| {
            s.active = self.0;
            for t in &s.tabs {
                if t.id == self.0 {
                    t.wv.show();
                    t.wv.set_focused(true);
                } else {
                    t.wv.hide();
                }
            }
            s.paint = true;
            s.repaint_until = Some(Instant::now() + Duration::from_millis(800));
        });
    }
    fn wv(self) -> Option<WebView> {
        webview(self.0)
    }
    /// Reader view on or off (READER_JS)
    pub fn reader(self) {
        let Some(wv) = self.wv() else { return };
        wv.evaluate_javascript(READER_JS, move |r| {
            let how = match r {
                Ok(JSValue::String(s)) => s,
                Ok(_) => "none".into(),
                Err(e) => format!("failed ({e:?})"),
            };
            crate::say(&format!("reader view {how}"));
            if how != "on" && how != "off" {
                with(|s| s.messages.push_back("Reader view: no article found on this page".into()));
            }
        });
    }
    /// Its sound off or on again (mute.js in each page and frame)
    pub fn set_muted(self, on: bool) {
        let Some(wv) = self.wv() else { return };
        with(|s| {
            if let Some(t) = s.tabs.iter_mut().find(|t| t.id == self.0) {
                t.muted = on;
            }
        });
        wv.evaluate_javascript(format!("window.__rxSetMute ? window.__rxSetMute({on}) : 'no script'"), |r| {
            let how = match r {
                Ok(JSValue::String(s)) => s,
                Ok(_) => "?".into(),
                Err(e) => format!("failed ({e:?})"),
            };
            crate::say(&format!("tab sound: {how}"));
        });
    }
    pub fn muted(self) -> bool {
        with(|s| s.tabs.iter().find(|t| t.id == self.0).is_some_and(|t| t.muted))
    }
    pub fn playing(self) -> bool {
        with(|s| s.tabs.iter().find(|t| t.id == self.0).is_some_and(|t| t.playing))
    }
    /// Ads and trackers blocked on the page now (block.rs)
    pub fn blocked(self) -> usize {
        let Some(wv) = self.wv() else { return 0 };
        let url = wv.url().map(|u| u.as_str().to_string()).unwrap_or_default();
        crate::block::count(wv_key(&wv), &url)
    }
    pub fn navigate(self, url: &str) -> bool {
        let Some(wv) = self.wv() else { return false };
        match parse(url).ok_or(()) {
            Ok(u) => {
                if is_download(u.path()) && u.scheme().starts_with("http") {
                    return start_download(url);
                }
                wv.load(u);
                with(|s| {
                    if let Some(t) = s.tabs.iter_mut().find(|t| t.id == self.0) {
                        t.loading = true;
                        t.found = -1;
                    }
                });
                true
            }
            Err(_) => false,
        }
    }
    pub fn back(self) {
        if let Some(wv) = self.wv() {
            if wv.can_go_back() {
                wv.go_back(1);
            }
        }
    }
    pub fn forward(self) {
        if let Some(wv) = self.wv() {
            if wv.can_go_forward() {
                wv.go_forward(1);
            }
        }
    }
    pub fn reload(self, _all: bool) {
        if let Some(wv) = self.wv() {
            wv.reload();
        }
    }
    pub fn stop(self) {
        if let Some(wv) = self.wv() {
            wv.evaluate_javascript("window.stop()", |_| {});
        }
        with(|s| {
            if let Some(t) = s.tabs.iter_mut().find(|t| t.id == self.0) {
                t.loading = false;
            }
        });
    }
    pub fn title(self) -> String {
        self.wv().map(|w| w.page_title().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| w.url().map(|u| u.to_string()).unwrap_or_default())).unwrap_or_default()
    }
    pub fn url(self) -> String {
        self.wv().and_then(|w| w.url()).map(|u| u.to_string()).unwrap_or_default()
    }
    pub fn status(self) -> String {
        self.wv().and_then(|w| w.status_text()).unwrap_or_default()
    }
    pub fn state(self) -> State {
        let Some(wv) = self.wv() else { return State::default() };
        let scale = with(|s| s.scale);
        with(|s| {
            let Some(t) = s.tabs.iter().find(|t| t.id == self.0) else { return State::default() };
            State {
                loading: t.loading as c_int,
                can_back: wv.can_go_back() as c_int,
                can_forward: wv.can_go_forward() as c_int,
                pointer: t.pointer,
                found: t.found,
                width: t.metrics[2],
                height: t.metrics[3],
                scroll_x: t.metrics[0],
                scroll_y: t.metrics[1],
                zoom: wv.page_zoom() * scale,
                download_only: t.download_only as c_int,
            }
        })
    }
    /// The zoom: v (the window's scale times the page's zoom), or by v
    pub fn zoom(self, v: f32, absolute: bool) {
        let Some(wv) = self.wv() else { return };
        let scale = with(|s| s.scale);
        let z = if absolute { v / scale } else { wv.page_zoom() * v };
        wv.set_page_zoom(z.clamp(0.25, 5.0));
        with(|s| {
            if let Some(t) = s.tabs.iter_mut().find(|t| t.id == self.0) {
                t.metrics_due = true;
            }
        });
    }
    /// kind 0 move, 1 press, 2 release; button 1 left, 2 right
    pub fn mouse(self, kind: i32, button: i32, x: i32, y: i32, _mods: i32) {
        let Some(wv) = self.wv() else { return };
        let point = WebViewPoint::Device(DevicePoint::new(x as f32, y as f32));
        let ev = match kind {
            0 => InputEvent::MouseMove(MouseMoveEvent::new(point)),
            _ => {
                // (the right button goes to the page first: its contextmenu
                // event, and the browser's menu if the page lets it)
                let b = match button {
                    1 => MouseButton::Primary,
                    2 => MouseButton::Secondary,
                    _ => return,
                };
                let action = if kind == 1 { MouseButtonAction::Down } else { MouseButtonAction::Up };
                InputEvent::MouseButton(MouseButtonEvent::new(action, b, point))
            }
        };
        wv.notify_input_event(ev);
    }
    /// The wheel: dx, dy pixels (down and right positive)
    pub fn wheel(self, x: i32, y: i32, dx: i32, dy: i32) {
        let Some(wv) = self.wv() else { return };
        let point = WebViewPoint::Device(DevicePoint::new(x as f32, y as f32));
        let delta = WheelDelta { x: -dx as f64, y: -dy as f64, z: 0.0, mode: WheelMode::DeltaPixel };
        wv.notify_input_event(InputEvent::Wheel(WheelEvent::new(delta, point)));
        with(|s| {
            if let Some(t) = s.tabs.iter_mut().find(|t| t.id == self.0) {
                t.metrics_due = true;
            }
        });
    }
    /// A character or a key::*: whether the page used it (Servo scrolls
    /// itself when the page does not)
    pub fn key(self, k: u32) -> bool {
        let Some(wv) = self.wv() else { return false };
        let ctrl = Modifiers::CONTROL;
        let named = |n: NamedKey| Key::Named(n);
        let (key, mods) = match k {
            key::COPY => {
                wv.notify_input_event(InputEvent::EditingAction(ClipboardAction::Copy));
                return true;
            }
            key::CUT => {
                wv.notify_input_event(InputEvent::EditingAction(ClipboardAction::Cut));
                return true;
            }
            key::PASTE => {
                wv.notify_input_event(InputEvent::EditingAction(ClipboardAction::Paste));
                return true;
            }
            key::SELECT_ALL => (Key::Character("a".into()), ctrl),
            key::DELETE_LEFT => (named(NamedKey::Backspace), Modifiers::empty()),
            key::TAB => (named(NamedKey::Tab), Modifiers::empty()),
            key::SHIFT_TAB => (named(NamedKey::Tab), Modifiers::SHIFT),
            key::CR => (named(NamedKey::Enter), Modifiers::empty()),
            key::ESCAPE => (named(NamedKey::Escape), Modifiers::empty()),
            key::LEFT => (named(NamedKey::ArrowLeft), Modifiers::empty()),
            key::RIGHT => (named(NamedKey::ArrowRight), Modifiers::empty()),
            key::UP => (named(NamedKey::ArrowUp), Modifiers::empty()),
            key::DOWN => (named(NamedKey::ArrowDown), Modifiers::empty()),
            key::DELETE_RIGHT => (named(NamedKey::Delete), Modifiers::empty()),
            key::LINE_START => (named(NamedKey::Home), Modifiers::empty()),
            key::LINE_END => (named(NamedKey::End), Modifiers::empty()),
            key::TEXT_START => (named(NamedKey::Home), ctrl),
            key::TEXT_END => (named(NamedKey::End), ctrl),
            key::WORD_LEFT => (named(NamedKey::ArrowLeft), ctrl),
            key::WORD_RIGHT => (named(NamedKey::ArrowRight), ctrl),
            key::PAGE_UP => (named(NamedKey::PageUp), Modifiers::empty()),
            key::PAGE_DOWN => (named(NamedKey::PageDown), Modifiers::empty()),
            key::UNDO => (Key::Character("z".into()), ctrl),
            key::REDO => (Key::Character("z".into()), ctrl | Modifiers::SHIFT),
            c => match char::from_u32(c) {
                Some(ch) if !ch.is_control() => (Key::Character(ch.to_string()), Modifiers::empty()),
                _ => return false,
            },
        };
        let code = match &key {
            Key::Named(NamedKey::Enter) => Code::Enter,
            Key::Named(NamedKey::Backspace) => Code::Backspace,
            Key::Named(NamedKey::Tab) => Code::Tab,
            Key::Named(NamedKey::Escape) => Code::Escape,
            Key::Character(c) if c == " " => Code::Space,
            _ => Code::Unidentified,
        };
        for state in [KeyState::Down, KeyState::Up] {
            let ev = KeyboardEvent::new_without_event(state, key.clone(), code, Location::Standard, mods, false, false);
            wv.notify_input_event(InputEvent::Keyboard(ev));
        }
        with(|s| {
            if let Some(t) = s.tabs.iter_mut().find(|t| t.id == self.0) {
                t.metrics_due = true;
            }
        });
        true
    }
    /// Files dropped at x, y (device pixels): given to the page (DROP_JS);
    /// what it did said in the log, and a note when it took nothing
    pub fn drop_files(self, x: i32, y: i32, files: &[(String, Vec<u8>)]) {
        let Some(wv) = self.wv() else { return };
        let dppx = wv.device_pixels_per_css_pixel().get();
        let list: Vec<String> = files.iter().map(|(n, d)| format!("[{}, {}, \"{}\"]", js_string(n), js_string(mime_of(n)), base64(d))).collect();
        let js = format!("{DROP_JS}({}, {}, [{}])", x as f32 / dppx, y as f32 / dppx, list.join(","));
        let names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
        wv.evaluate_javascript(js, move |r| {
            let how = match r {
                Ok(JSValue::String(s)) => s,
                Ok(_) => "ignored".into(),
                Err(e) => format!("failed ({e:?})"),
            };
            crate::say(&format!("dropped on the page: {} ({how})", names.join(", ")));
            if how != "input" && how != "drop" {
                with(|s| s.messages.push_back("This page does not take dropped files: use its upload button".into()));
            }
        });
    }
    /// Scroll by x, y device pixels, or to them
    pub fn scroll(self, x: i32, y: i32, absolute: bool) {
        let Some(wv) = self.wv() else { return };
        if absolute {
            let dppx = wv.device_pixels_per_css_pixel().get();
            wv.evaluate_javascript(format!("scrollTo({}, {})", x as f32 / dppx, y as f32 / dppx), |_| {});
        } else {
            let (w, h) = webview_size(&wv);
            wv.notify_scroll_event(
                Scroll::Delta(servo::DeviceVector2D::new(x as f32, y as f32).into()),
                WebViewPoint::Device(DevicePoint::new(w as f32 / 2.0, h as f32 / 2.0)),
            );
        }
        with(|s| {
            if let Some(t) = s.tabs.iter_mut().find(|t| t.id == self.0) {
                t.metrics_due = true;
            }
        });
    }
    /// What is at x, y of the page
    pub fn features(self, x: i32, y: i32) -> Features {
        let Some(wv) = self.wv() else { return Features::default() };
        let dppx = wv.device_pixels_per_css_pixel().get();
        let js = format!("{FEATURES_JS}({}, {})", x as f32 / dppx, y as f32 / dppx);
        // (LB7: 400 ms was too little on a busy page, YouTube's: no menu items)
        let Some(JSValue::Array(v)) = eval_wait(&wv, &js, Duration::from_millis(1500)) else { return Features::default() };
        let s = |i: usize| match v.get(i) {
            Some(JSValue::String(s)) if !s.is_empty() => Some(s.clone()),
            _ => None,
        };
        let b = |i: usize| matches!(v.get(i), Some(JSValue::Boolean(true)));
        let editable = b(3);
        let selected = b(4);
        Features {
            link: s(0),
            link_title: s(1).unwrap_or_default(),
            image: s(2),
            editable,
            can_copy: selected,
            can_cut: selected && editable,
            can_paste: editable,
            video: s(5),
            is_video: b(6),
            video_time: match v.get(7) {
                Some(JSValue::Number(n)) => *n,
                _ => 0.0,
            },
        }
    }
    /// Download url into ~/Downloads
    pub fn save(self, url: &str) -> bool {
        start_download(url)
    }
    /// The page's source (as it is now) into path
    pub fn source(self, path: &str) -> bool {
        let Some(wv) = self.wv() else { return false };
        match eval_wait(&wv, "'<!DOCTYPE html>\\n' + document.documentElement.outerHTML", Duration::from_secs(3)) {
            Some(JSValue::String(s)) => std::fs::write(path, s).is_ok(),
            _ => false,
        }
    }
    /// How the page came: PAGE_*
    pub fn page_state(self) -> i32 {
        let u = self.url();
        if u.starts_with("https:") {
            PAGE_SECURE
        } else if u.starts_with("http:") {
            PAGE_INSECURE
        } else if u.starts_with("file:") {
            PAGE_LOCAL
        } else {
            PAGE_INTERNAL
        }
    }
    /// Find text (empty: stop)
    pub fn find(self, t: &str, flags: i32) {
        let Some(wv) = self.wv() else { return };
        let js = format!(
            "{FIND_JS}({}, {}, {})",
            if t.is_empty() { "null".to_string() } else { js_string(t) },
            flags & crate::netsurf::FIND_CASE != 0,
            flags & crate::netsurf::FIND_BACK != 0
        );
        let (d, id) = (with(|s| s.delegate.clone()), self.0);
        wv.evaluate_javascript(js, move |r| {
            let n = match r {
                Ok(JSValue::Number(n)) => n as i32,
                _ => 0,
            };
            d.push(Ev::Found(id, n));
        });
        if t.is_empty() {
            with(|s| {
                if let Some(t) = s.tabs.iter_mut().find(|t| t.id == self.0) {
                    t.found = -1;
                }
            });
        }
    }
}

/// Whether the desktop's theme is a dark one (its background)
pub fn theme_dark() -> bool {
    let c = rustica_ui::current_theme().background;
    let lum = ((c >> 16) & 0xff) * 3 + ((c >> 8) & 0xff) * 6 + (c & 0xff);
    lum < 1280
}

/// The desktop's light or dark appearance, for pages that follow it
/// (prefers-color-scheme). Not passed on yet: Servo 0.8 then draws a
/// page's unstyled text pale, unreadable on the many pages that set a
/// white background and no colours (2026-12-07)
pub fn set_dark(dark: bool) {
    const FOLLOW_THEME: bool = false;
    if !FOLLOW_THEME {
        return;
    }
    let wvs: Vec<WebView> = with(|s| s.tabs.iter().map(|t| t.wv.clone()).collect());
    for w in wvs {
        w.notify_theme_change(if dark { Theme::Dark } else { Theme::Light });
    }
}

/// The text's size: NetSurf's font_size (tenths of a point; 128 is
/// Servo's 16 pixels)
pub fn set_font_size(tenths: i32) {
    let px = (tenths as i64 * 16 + 64) / 128;
    if let Some(s) = servo_handle() {
        s.set_preference("fonts_default_size", servo::PrefValue::Int(px.clamp(8, 48)));
    }
}

// What goes into every page: Media Source Extensions (media.rs), saved
// passwords (passwords.rs), pages' errors with stacks (errors.js), popovers (B1)
thread_local!(static UCM: RefCell<Option<Rc<servo::UserContentManager>>> = const { RefCell::new(None) });

fn user_content(servo: &Servo) -> Rc<servo::UserContentManager> {
    UCM.with(|u| {
        u.borrow_mut()
            .get_or_insert_with(|| {
                let m = Rc::new(servo::UserContentManager::new(servo));
                // An app window's: its bridge on its own pages (webapp.rs)
                if let Some(app) = crate::webapp::app() {
                    m.add_script(Rc::new(servo::UserScript::new(app.script(), None)));
                }
                m.add_script(Rc::new(servo::UserScript::new(crate::media::MSE_SHIM.to_string(), None)));
                m.add_script(Rc::new(servo::UserScript::new(crate::passwords::SCRIPT.to_string(), None)));
                // a tab's sound off (G2)
                m.add_script(Rc::new(servo::UserScript::new(include_str!("mute.js").to_string(), None)));
                // pages' errors with their stacks (G1)
                m.add_script(Rc::new(servo::UserScript::new(include_str!("errors.js").to_string(), None)));
                // popovers (B1): Servo has neither the API nor the rule
                // that hides a closed one
                m.add_script(Rc::new(servo::UserScript::new(include_str!("popover.js").to_string(), None)));
                if let Ok(u) = url::Url::parse("rustica://browser/popover.css") {
                    m.add_stylesheet(Rc::new(embedder_traits::user_contents::UserStyleSheet::new(include_str!("popover.css").to_string(), u)));
                }
                m
            })
            .clone()
    })
}

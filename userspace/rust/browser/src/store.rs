// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by the GNU General Public License,
// version 2 (NetSurf's), found in userspace/ports/netsurf/src/COPYING.

//! What the browser keeps: its settings (browser.conf in the app's config
//! folder), the bookmarks (bookmarks.tsv in its data folder) and the start
//! page made from them (start.html there); what is typed into the address
//! bar made a URL or a search.

use std::path::PathBuf;

/// The app's folders (appctl gives XDG_CONFIG_HOME and XDG_DATA_HOME in
/// its sandbox)
fn folder(var: &str, fallback: &str) -> PathBuf {
    let p = std::env::var(var).map(PathBuf::from).unwrap_or_else(|_| {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        PathBuf::from(home).join(fallback)
    });
    let _ = std::fs::create_dir_all(&p);
    p
}

pub fn config_dir() -> PathBuf {
    folder("XDG_CONFIG_HOME", ".config/netsurf")
}

pub fn data_dir() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share/netsurf")
}

/// Search engines: name, the address the words are added to
/// (2026-12-04: Google and Bing were left out, their results needing
/// JavaScript far beyond NetSurf's; back 2026-12-07 with Servo, W4f. With
/// NetSurf as the engine they show only a page asking for JavaScript.)
pub const ENGINES: [(&str, &str); 5] = [
    ("DuckDuckGo", "https://html.duckduckgo.com/html/?q="),
    ("Google", "https://www.google.com/search?q="),
    ("Bing", "https://www.bing.com/search?q="),
    ("Mojeek", "https://www.mojeek.com/search?q="),
    ("Wikipedia", "https://en.wikipedia.org/wiki/Special:Search?search="),
];

pub struct Settings {
    /// "start" (the start page), "blank" or an address
    pub home: String,
    /// One of ENGINES
    pub engine: String,
    pub bookmarks_bar: bool,
    // WF3
    /// What a start opens: "home" or "last" (the tabs from last time)
    pub startup: String,
    pub javascript: bool,
    pub images: bool,
    /// "keep", or "session" (cleared when the browser closes)
    pub cookies: String,
    pub do_not_track: bool,
    pub referer: bool,
    /// Pages' zoom unless a site has its own (percent)
    pub zoom: i32,
    /// The text's size: NetSurf's font_size (tenths of a point)
    pub font_size: i32,
    /// The engine that draws the pages (2026-12-07, W4e): "servo", or
    /// "netsurf" (lighter, older)
    pub renderer: String,
    /// Servo's IntersectionObserver (2026-12-19, YT1; docs/BROWSER.md): on
    /// unless browser.conf says intersection_observer=0. Experimental in
    /// Servo (off by its default); YouTube's lazy parts need it. No switch
    /// in the settings' page: a way back without a new build.
    pub intersection_observer: bool,
    /// Servo's IndexedDB (B6, 2026-12-22): on unless browser.conf says
    /// indexeddb=0. Experimental in Servo (off by its default); Rumble's
    /// player waits on it ("indexedDB is not defined")
    pub indexeddb: bool,
    /// The ad and tracker blocker (block.rs): on unless turned off
    pub block_ads: bool,
    /// Offer to save passwords (passwords.rs; 0.3.0): off unless turned
    /// on, since they are kept unencrypted. Those saved still fill in.
    pub save_passwords: bool,
}

pub const ZOOMS: [i32; 13] = [30, 50, 67, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300];
pub const FONT_SIZES: [(&str, i32); 5] = [("Small", 100), ("Medium", 128), ("Large", 150), ("Larger", 180), ("Largest", 220)];

impl Settings {
    pub fn load() -> Settings {
        let mut s = Settings {
            home: "start".into(),
            engine: ENGINES[0].0.into(),
            bookmarks_bar: true,
            startup: "home".into(),
            javascript: true,
            images: true,
            cookies: "keep".into(),
            do_not_track: false,
            referer: true,
            zoom: 100,
            font_size: 128,
            renderer: "servo".into(),
            intersection_observer: true,
            indexeddb: true,
            block_ads: true,
            save_passwords: false,
        };
        if let Ok(text) = std::fs::read_to_string(config_dir().join("browser.conf")) {
            for l in text.lines() {
                let Some((k, v)) = l.split_once('=') else { continue };
                let v = v.trim();
                let on = v == "1" || v == "true";
                match k.trim() {
                    "home" if !v.is_empty() => s.home = v.into(),
                    "search" if ENGINES.iter().any(|e| e.0 == v) => s.engine = v.into(),
                    "bookmarks_bar" => s.bookmarks_bar = on,
                    "startup" if v == "home" || v == "last" => s.startup = v.into(),
                    "javascript" => s.javascript = on,
                    "images" => s.images = on,
                    "cookies" if v == "keep" || v == "session" => s.cookies = v.into(),
                    "do_not_track" => s.do_not_track = on,
                    "referer" => s.referer = on,
                    "zoom" => s.zoom = v.parse().ok().filter(|z| ZOOMS.contains(z)).unwrap_or(100),
                    "font_size" => s.font_size = v.parse().ok().filter(|z| (60..=400).contains(z)).unwrap_or(128),
                    "renderer" if v == "servo" || v == "netsurf" => s.renderer = v.into(),
                    "intersection_observer" => s.intersection_observer = on,
                    "indexeddb" => s.indexeddb = on,
                    "block_ads" => s.block_ads = on,
                    "save_passwords" => s.save_passwords = on,
                    _ => {}
                }
            }
        }
        s
    }

    pub fn save(&self) {
        let text = format!(
            "# The web browser's settings\nhome={}\nsearch={}\nbookmarks_bar={}\nstartup={}\njavascript={}\nimages={}\ncookies={}\ndo_not_track={}\nreferer={}\nzoom={}\nfont_size={}\nrenderer={}\nintersection_observer={}\nindexeddb={}\nblock_ads={}\nsave_passwords={}\n",
            self.home,
            self.engine,
            self.bookmarks_bar as u8,
            self.startup,
            self.javascript as u8,
            self.images as u8,
            self.cookies,
            self.do_not_track as u8,
            self.referer as u8,
            self.zoom,
            self.font_size,
            self.renderer,
            self.intersection_observer as u8,
            self.indexeddb as u8,
            self.block_ads as u8,
            self.save_passwords as u8
        );
        let _ = std::fs::write(config_dir().join("browser.conf"), text);
    }

    pub fn search_url(&self, words: &str) -> String {
        let base = ENGINES.iter().find(|e| e.0 == self.engine).unwrap_or(&ENGINES[0]).1;
        format!("{base}{}", encode(words))
    }
}

/// Seconds since 1970
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// A page's site, for its zoom and cookies: the host without "www."
/// (None for pages that have none: files, about:)
pub fn site(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let host = host.split(':').next()?.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(host.strip_prefix("www.").unwrap_or(&host).to_string())
}

/// Zoom kept per site (zoom.tsv: site TAB percent)
pub fn load_site_zoom() -> Vec<(String, i32)> {
    let text = std::fs::read_to_string(data_dir().join("zoom.tsv")).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let (h, z) = l.split_once('\t')?;
            Some((h.to_string(), z.trim().parse().ok().filter(|z| ZOOMS.contains(z))?))
        })
        .collect()
}

pub fn save_site_zoom(z: &[(String, i32)]) {
    let text: String = z.iter().map(|(h, p)| format!("{h}\t{p}\n")).collect();
    let _ = std::fs::write(data_dir().join("zoom.tsv"), text);
}

/// A page's error (page-errors.txt, for FoxLabs' browser report): TIME
/// SITE: MESSAGE, a query string and fragment left out of addresses; the
/// same line again counted, not repeated; the newest 64 KB kept. Said in
/// the browser's log too ("page error SITE: MESSAGE", B3 2026-12-22), so
/// FoxLabs' site suite and `logs` show why a site stops
pub fn page_error(site: &str, message: &str) {
    let m = cut(&no_queries(message), 400);
    record(site, &m, &m);
}

/// An uncaught error or unhandled rejection with its stack, from
/// errors.js (G1, 2026-12-22: Servo's own line has no stack, and 400
/// characters held less than one of Google's script addresses). Each
/// script's address is written once at the end and the stack refers to
/// it by number, so the stack fits: the log gets the first frames, the
/// file all of them
pub fn page_error_stack(site: &str, kind: &str, message: &str, at: &str, stack: &str) {
    let mut scripts: Vec<String> = Vec::new();
    let at = cut(&numbered(&no_queries(at), &mut scripts), 300);
    let frames: Vec<String> = stack.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).map(|l| cut(&numbered(&no_queries(l), &mut scripts), 200)).collect();
    let message = cut(&no_queries(message), 400);
    let head = format!("{kind}: {message}{}", if at.is_empty() { String::new() } else { format!(" at {at}") });
    let list = |n: usize| {
        let mut t = head.clone();
        if !frames.is_empty() {
            t.push_str(" | stack: ");
            t.push_str(&frames.iter().take(n).cloned().collect::<Vec<_>>().join(" < "));
            if frames.len() > n {
                t.push_str(&format!(" < ({} more)", frames.len() - n));
            }
        }
        // only the scripts the frames shown refer to
        let used: Vec<String> = scripts.iter().enumerate().filter(|(i, _)| t.contains(&format!("[{}]", i + 1))).map(|(i, u)| format!("[{}] {u}", i + 1)).collect();
        if !used.is_empty() {
            t.push_str(" | scripts: ");
            t.push_str(&used.join(" "));
        }
        t
    };
    record(site, &cut(&list(4), 1500), &cut(&list(40), 6000));
}

/// Addresses without their query string and fragment
fn no_queries(message: &str) -> String {
    message
        .split_whitespace()
        .map(|w| match w.find(|c| c == '?' || c == '#') {
            Some(i) if w.contains("://") => &w[..i],
            _ => w,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Each address in TEXT (up to its ":LINE:COLUMN") replaced by "[N]",
/// N its place in SCRIPTS (added there the first time)
fn numbered(text: &str, scripts: &mut Vec<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        // the scheme's start: the letters before "://"
        let b = rest[..i].rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')).map(|k| k + 1).unwrap_or(0);
        if b == i {
            out.push_str(&rest[..i + 3]);
            rest = &rest[i + 3..];
            continue;
        }
        let e = rest[i..].find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '(' | ')' | '<' | '>' | ',')).map(|k| i + k).unwrap_or(rest.len());
        let mut url = &rest[b..e];
        let mut pos = "";
        // ":LINE:COLUMN" or ":LINE" after the path is the position
        let mut tail = url.len();
        for _ in 0..2 {
            if let Some(k) = url[..tail].rfind(':') {
                if k > i - b + 3 && k + 1 < tail && url[k + 1..tail].bytes().all(|c| c.is_ascii_digit()) {
                    tail = k;
                    continue;
                }
            }
            break;
        }
        if tail < url.len() {
            pos = &url[tail..];
            url = &url[..tail];
        }
        let n = match scripts.iter().position(|s| s == url) {
            Some(n) => n,
            None => {
                scripts.push(url.to_string());
                scripts.len() - 1
            }
        };
        out.push_str(&rest[..b]);
        out.push_str(&format!("[{}]{pos}", n + 1));
        rest = &rest[e..];
    }
    out.push_str(rest);
    out
}

/// TEXT cut to at most MAX bytes (at a character), "..." added
fn cut(text: &str, max: usize) -> String {
    let mut m = text.to_string();
    if m.len() > max {
        let mut i = max;
        while !m.is_char_boundary(i) {
            i -= 1;
        }
        m.truncate(i);
        m.push_str("...");
    }
    m
}

/// One page error: SHORT to the log (and the repeat count), FULL to
/// page-errors.txt
fn record(site: &str, short: &str, full: &str) {
    use std::io::Write;
    use std::sync::Mutex;
    static LAST: Mutex<(String, u32)> = Mutex::new((String::new(), 0));
    let key = format!("{site}: {short}");
    let mut last = LAST.lock().unwrap();
    if last.0 == key {
        last.1 += 1;
        if !last.1.is_power_of_two() {
            return;
        }
    } else {
        *last = (key.clone(), 1);
    }
    let times = if last.1 > 1 { format!(" (x{})", last.1) } else { String::new() };
    crate::say(&format!("page error {key}{times}"));
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let p = data_dir().join("page-errors.txt");
    if std::fs::metadata(&p).map(|md| md.len() > 65536).unwrap_or(false) {
        if let Ok(t) = std::fs::read_to_string(&p) {
            let mut cut = t.len() / 2;
            while !t.is_char_boundary(cut) {
                cut += 1;
            }
            let rest = &t[cut..];
            let rest = rest.split_once('\n').map(|x| x.1).unwrap_or("");
            let _ = std::fs::write(&p, rest);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(f, "{} {site}: {full}{times}", crate::store::clock_text(secs));
    }
}

/// UTC "YYYY-MM-DD HH:MM:SS" of seconds since 1970
pub fn clock_text(secs: u64) -> String {
    let (d, s) = (secs / 86400, secs % 86400);
    // days to a civil date (Howard Hinnant's)
    let z = d as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

/// The open tabs, kept while the browser runs (session.tsv): the first
/// line "running BOOT" until it ends ("ended"), so a start after a crash
/// knows, BOOT when this boot started (2026-12-21: a crash found in a
/// later boot is the system going down with the browser open, not the
/// browser's); then the current tab's number, then an address a line
pub struct Session {
    pub crashed: bool,
    /// It was running when the system went down (another boot)
    pub restarted: bool,
    pub cur: usize,
    pub urls: Vec<String>,
}

/// When this boot started, in seconds since 1970: the time less the
/// monotonic clock's (which starts at boot)
pub fn boot_started() -> u64 {
    #[repr(C)]
    struct Ts {
        s: i64,
        ns: i64,
    }
    extern "C" {
        fn clock_gettime(clock: i32, t: *mut Ts) -> i32;
    }
    let mut t = Ts { s: 0, ns: 0 };
    // (CLOCK_MONOTONIC)
    if unsafe { clock_gettime(1, &mut t) } != 0 {
        return 0;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    now.saturating_sub(t.s.max(0) as u64)
}

pub fn load_session() -> Option<Session> {
    let text = std::fs::read_to_string(data_dir().join("session.tsv")).ok()?;
    let mut l = text.lines();
    let mut first = l.next()?.split_whitespace();
    let crashed = first.next() == Some("running");
    // (another boot: more than 30 s apart, the clock's corrections aside;
    // a file from before 0.2.58 says no boot, and counts as a crash)
    let restarted = crashed && first.next().and_then(|b| b.parse::<u64>().ok()).is_some_and(|b| b.abs_diff(boot_started()) > 30);
    let cur = l.next()?.trim().parse().unwrap_or(0);
    let urls: Vec<String> = l.filter(|u| !u.trim().is_empty()).map(String::from).collect();
    if urls.is_empty() {
        return None;
    }
    Some(Session { crashed, restarted, cur, urls })
}

/// Whether another browser (of this data folder) was running when this
/// one started: its mark in the storage's "in-use" file, written again
/// every 3 s (sv.rs, storage_in_use). Such a second browser neither
/// restores nor saves the session: the session is the first one's, and
/// its "running" was taken for a crash (G6, 2026-12-22: a second window
/// opened from a web app's sign-in counted a crash FoxLabs reported, and
/// brought back the first's tabs). Decided once: either the other's mark
/// is there (and this browser keeps none of its own), or this one's is
pub fn another_browser() -> bool {
    static SEEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SEEN.get_or_init(|| {
        let f = data_dir().join("servo").join("in-use");
        let me = std::process::id().to_string();
        let theirs = std::fs::read_to_string(&f).map(|s| s.split_whitespace().next().is_some_and(|p| p != me)).unwrap_or(false);
        let fresh = std::fs::metadata(&f).and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|e| e.as_secs() < 8);
        let closing = std::fs::read_to_string(&f).map(|s| s.trim().ends_with(" closing")).unwrap_or(false);
        let other = theirs && fresh && !closing;
        if other {
            crate::say("session: another browser is open; this one keeps no session");
        }
        other
    })
}

pub fn save_session(running: bool, cur: usize, urls: &[String]) {
    if another_browser() {
        return;
    }
    let mut text = if running { format!("running {}\n{cur}\n", boot_started()) } else { format!("ended\n{cur}\n") };
    for u in urls {
        text.push_str(u);
        text.push('\n');
    }
    let p = data_dir().join("session.tsv");
    let tmp = data_dir().join("session.tsv.new");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(tmp, p);
    }
}

/// Words for a URL's query: %XX for all but letters, digits and -_.~,
/// spaces as +
pub fn encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            b' ' => o.push('+'),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

/// What was typed into the address bar: an address to load, or None to
/// search for it
pub fn as_address(input: &str) -> Option<String> {
    let t = input.trim();
    if t.is_empty() || t.contains(char::is_whitespace) {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    for scheme in ["http://", "https://", "file:", "about:", "data:", "resource:", "javascript:"] {
        if lower.starts_with(scheme) {
            return Some(t.to_string());
        }
    }
    if t.starts_with('/') {
        return Some(t.to_string());
    }
    // host[:port][/path]: a dot in the host, localhost, or an IP address
    let host = t.split(['/', '?', '#']).next().unwrap_or("");
    let name = host.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map(|(h, _)| h).unwrap_or(host);
    let looks = name == "localhost"
        || name.starts_with('[')
        || (name.contains('.') && !name.starts_with('.') && !name.ends_with('.') && name.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-'));
    if looks {
        let plain = name.chars().all(|c| c.is_ascii_digit() || c == '.') || name == "localhost";
        Some(format!("{}{t}", if plain { "http://" } else { "https://" }))
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
    /// Its folder ("": the bookmarks bar's own; WF2)
    pub folder: String,
}

pub fn load_bookmarks() -> Vec<Bookmark> {
    let path = data_dir().join("bookmarks.tsv");
    match std::fs::read_to_string(&path) {
        Ok(text) => text
            .lines()
            .filter_map(|l| {
                let mut f = l.split('\t');
                let (t, u, d) = (f.next()?, f.next()?, f.next().unwrap_or(""));
                (!u.is_empty()).then(|| Bookmark { title: t.into(), url: u.into(), folder: d.into() })
            })
            .collect(),
        // The first time: a few to start with
        Err(_) => vec![
            Bookmark { title: "Rustux".into(), url: "https://rustux.com/".into(), folder: String::new() },
            Bookmark { title: "Wikipedia".into(), url: "https://en.wikipedia.org/".into(), folder: String::new() },
            Bookmark { title: "NetSurf".into(), url: "https://www.netsurf-browser.org/".into(), folder: String::new() },
        ],
    }
}

pub fn save_bookmarks(b: &[Bookmark]) {
    let mut text = String::new();
    for m in b {
        let clean = |t: &str| t.replace(['\t', '\n'], " ");
        if m.folder.is_empty() {
            text.push_str(&format!("{}\t{}\n", clean(&m.title), m.url));
        } else {
            text.push_str(&format!("{}\t{}\t{}\n", clean(&m.title), m.url, clean(&m.folder)));
        }
    }
    let _ = std::fs::write(data_dir().join("bookmarks.tsv"), text);
}

/// The folders, in the order they first appear
pub fn folders(b: &[Bookmark]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in b {
        if !m.folder.is_empty() && !out.contains(&m.folder) {
            out.push(m.folder.clone());
        }
    }
    out
}

/// Bookmarks in the HTML format every browser imports (Netscape's):
/// folders as H3 headings with their own lists
pub fn export_html(b: &[Bookmark]) -> String {
    let mut o = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n",
    );
    for m in b.iter().filter(|m| m.folder.is_empty()) {
        o.push_str(&format!("    <DT><A HREF=\"{}\">{}</A>\n", html(&m.url), html(&m.title)));
    }
    for f in folders(b) {
        o.push_str(&format!("    <DT><H3>{}</H3>\n    <DL><p>\n", html(&f)));
        for m in b.iter().filter(|m| m.folder == f) {
            o.push_str(&format!("        <DT><A HREF=\"{}\">{}</A>\n", html(&m.url), html(&m.title)));
        }
        o.push_str("    </DL><p>\n");
    }
    o.push_str("</DL><p>\n");
    o
}

fn unhtml(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

/// Bookmarks from that format (other browsers' exports): the links, each
/// in the folder of the innermost H3 around it (nested folders joined
/// with " / ")
pub fn import_html(text: &str) -> Vec<Bookmark> {
    let mut out = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    let lower = text.to_ascii_lowercase();
    let mut i = 0;
    while let Some(off) = lower[i..].find('<') {
        let at = i + off;
        let end = match lower[at..].find('>') {
            Some(e) => at + e,
            None => break,
        };
        let tag = &lower[at + 1..end];
        if tag.starts_with("h3") {
            let close = lower[end..].find("</h3>").map(|c| end + c).unwrap_or(end);
            pending = Some(unhtml(text[end + 1..close].trim()));
            i = close.max(end + 1);
            continue;
        } else if tag.starts_with("dl") {
            stack.push(pending.take().unwrap_or_default());
        } else if tag.starts_with("/dl") {
            stack.pop();
        } else if tag.starts_with("a ") || tag == "a" {
            let attrs = &text[at + 1..end];
            let href = attrs
                .to_ascii_lowercase()
                .find("href=")
                .and_then(|h| {
                    let rest = &attrs[h + 5..];
                    let q = rest.chars().next()?;
                    if q == '"' || q == '\'' {
                        rest[1..].find(q).map(|e| rest[1..1 + e].to_string())
                    } else {
                        Some(rest.split_whitespace().next().unwrap_or("").to_string())
                    }
                })
                .unwrap_or_default();
            let close = lower[end..].find("</a>").map(|c| end + c).unwrap_or(end);
            let title = unhtml(text[end + 1..close].trim());
            let folder = stack.iter().filter(|f| !f.is_empty()).cloned().collect::<Vec<_>>().join(" / ");
            if !href.is_empty() && !href.starts_with("javascript:") && !href.starts_with("place:") {
                out.push(Bookmark { title: if title.is_empty() { href.clone() } else { title }, url: unhtml(&href), folder });
            }
            i = close.max(end + 1);
            continue;
        }
        i = end + 1;
    }
    out
}

fn html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn hex(c: u32) -> String {
    format!("#{:06x}", c & 0xFFFFFF)
}

/// The start page, made from the bookmarks in the theme's colours: its
/// file
pub fn write_start_page(b: &[Bookmark], th: &rustica_ui::Theme, engine: &str) -> PathBuf {
    let (action, field) = match ENGINES.iter().find(|e| e.0 == engine).unwrap_or(&ENGINES[0]).1.split_once('?') {
        Some((a, q)) => (a.to_string(), q.trim_end_matches('=').to_string()),
        None => (ENGINES[0].1.to_string(), "q".to_string()),
    };
    let mut tiles = String::new();
    let mut sections: Vec<(String, Vec<&Bookmark>)> = vec![(String::new(), b.iter().filter(|m| m.folder.is_empty()).collect())];
    for f in folders(b) {
        sections.push((f.clone(), b.iter().filter(|m| m.folder == f).collect()));
    }
    for (name, marks) in sections {
    if !name.is_empty() {
        tiles.push_str(&format!("<h2>{}</h2>\n", html(&name)));
    }
    for m in marks {
        let host = m.url.split("://").nth(1).unwrap_or(&m.url).split('/').next().unwrap_or("").trim_start_matches("www.");
        let letter = m.title.chars().next().unwrap_or('?').to_uppercase().to_string();
        tiles.push_str(&format!(
            "<a class=\"tile\" href=\"{}\"><span class=\"letter\">{}</span><span class=\"name\">{}</span><span class=\"host\">{}</span></a>\n",
            html(&m.url),
            html(&letter),
            html(&m.title),
            html(host)
        ));
    }
    }
    let page = format!(
        r#"<!DOCTYPE html>
<html><head><meta charset="utf-8"><title>New tab</title>
<style>
html, body {{ background: {bg}; color: {text}; margin: 0; font-family: sans-serif; }}
/* (2026-12-07: sized for both engines; four tiles a row) */
.wrap {{ width: 46em; margin: 0 auto; padding-top: 5em; text-align: center; }}
h1 {{ font-weight: normal; font-size: 2em; margin: 0 0 1em 0; color: {text}; }}
h1 span {{ color: {accent}; }}
form {{ margin: 0 0 2.5em 0; }}
input.q {{ width: 26em; height: 2.4em; box-sizing: border-box; padding: 0 0.5em; margin: 0; font-size: 1.1em; border: 1px solid {border}; background: {surface}; color: {text}; vertical-align: middle; }}
input.go {{ height: 2.4em; box-sizing: border-box; padding: 0 1em; margin: 0 0 0 0.3em; font-size: 1.1em; border: 1px solid {accent}; background: {accent}; color: {accent_text}; vertical-align: middle; }}
.tiles {{ text-align: center; }}
a.tile {{ display: inline-block; box-sizing: border-box; width: 10em; margin: 0.4em; padding: 0.8em 0.4em; background: {surface}; border: 1px solid {border}; text-decoration: none; color: {text}; vertical-align: top; }}
a.tile:hover {{ border-color: {accent}; }}
.letter {{ display: block; width: 1.8em; height: 1.8em; line-height: 1.8em; margin: 0 auto 0.4em auto; background: {accent}; color: {accent_text}; font-size: 1.3em; font-weight: bold; }}
.name {{ display: block; font-weight: bold; overflow: hidden; white-space: nowrap; }}
.host {{ display: block; color: {dim}; font-size: 0.85em; overflow: hidden; white-space: nowrap; }}
h2 {{ font-size: 1em; font-weight: bold; color: {dim}; margin: 1.5em 0 0.3em 0; }}
p.hint {{ color: {dim}; font-size: 0.85em; margin-top: 2.5em; }}
</style></head>
<body><div class="wrap">
<h1>Rustica <span>Web</span></h1>
<form action="{action}" method="get"><input class="q" type="text" name="{field}" placeholder="Search with {engine}"> <input class="go" type="submit" value="Search"></form>
<div class="tiles">
{tiles}</div>
<p class="hint">Bookmarks: the star in the address bar (Ctrl+D) adds this page's; right-click one in the bookmarks bar to remove it.</p>
</div></body></html>
"#,
        bg = hex(th.background),
        text = hex(th.text),
        dim = hex(th.dim),
        accent = hex(th.accent),
        accent_text = hex(th.accent_text),
        surface = hex(th.surface),
        border = hex(th.border),
        action = html(&action),
        field = html(&field),
        engine = html(engine),
    );
    let path = data_dir().join("start.html");
    let _ = std::fs::write(&path, page);
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stacks_number_their_scripts() {
        let mut v = Vec::new();
        let g = "https://drive.google.com/_/drive_fe/_/js/k=drive_fe.main.en.x/d=1/m=b";
        assert_eq!(numbered(&format!("PEb@{g}:1795:22 Qx@{g}:12:3 f@https://a.org/x.js:5"), &mut v), "PEb@[1]:1795:22 Qx@[1]:12:3 f@[2]:5");
        assert_eq!(v, vec![g.to_string(), "https://a.org/x.js".to_string()]);
        let mut v = Vec::new();
        assert_eq!(numbered("see https://a.org:8443/p/q.js:2:4, then", &mut v), "see [1]:2:4, then");
        assert_eq!(v, vec!["https://a.org:8443/p/q.js".to_string()]);
        assert_eq!(numbered("no address :// here", &mut Vec::new()), "no address :// here");
        assert_eq!(no_queries("x https://a.org/s.js?k=1#f y"), "x https://a.org/s.js y");
        assert_eq!(cut("abcdef", 3), "abc...");
    }
    #[test]
    fn sites() {
        assert_eq!(site("https://www.Example.com:8080/a?b"), Some("example.com".into()));
        assert_eq!(site("http://user@host.org/"), Some("host.org".into()));
        assert_eq!(site("file:///home/a.html"), None);
        assert_eq!(site("about:blank"), None);
    }

    #[test]
    fn addresses() {
        assert_eq!(as_address("rustux.com"), Some("https://rustux.com".into()));
        assert_eq!(as_address("10.0.2.2:8080/x"), Some("http://10.0.2.2:8080/x".into()));
        assert_eq!(as_address("localhost"), Some("http://localhost".into()));
        assert_eq!(as_address("rust programming"), None);
        assert_eq!(as_address("rust"), None);
        assert_eq!(as_address("about:credits"), Some("about:credits".into()));
    }
    #[test]
    fn bookmarks_html() {
        let b = vec![
            Bookmark { title: "A & B".into(), url: "https://a.example/?x=1&y=2".into(), folder: String::new() },
            Bookmark { title: "C".into(), url: "https://c.example/".into(), folder: "Work".into() },
        ];
        let back = import_html(&export_html(&b));
        assert_eq!(back, b);
        let ff = "<DL><p><DT><H3 ADD_DATE=\"1\">Toolbar</H3><DL><p><DT><A HREF=\"https://x.example/\" ADD_DATE=\"2\">X</A><DT><H3>Sub</H3><DL><p><DT><A HREF='https://y.example/'>Y</A></DL><p></DL><p><DT><A HREF=\"https://z.example/\">Z</A></DL>";
        let got = import_html(ff);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].folder, "Toolbar");
        assert_eq!(got[1].folder, "Toolbar / Sub");
        assert_eq!(got[2].folder, "");
    }
}

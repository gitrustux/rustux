// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by the GNU General Public License,
// version 2 (NetSurf's), found in userspace/ports/netsurf/src/COPYING.

//! The library (W2 step WF2, 2026-12-04): History, Downloads and
//! Bookmarks, shown over the page's area. History lists the pages visited
//! by day, searchable, each removable, all clearable; Downloads the files
//! of this run with their progress, opened or shown in Files through
//! appctl, cancelled, removed from the list; Bookmarks by folder, edited,
//! moved, removed, imported and exported (the HTML format other browsers
//! use).

use crate::store::{self, Bookmark};
use crate::{glyph, ns, say, Act, Browser, Glyph};
use rustica_ui::gfx::Rect;
use rustica_ui::{Control, Ui};
use std::ffi::{c_char, c_int, c_long};
use std::time::Instant;

pub const HISTORY: usize = 0;
pub const DOWNLOADS: usize = 1;
pub const BOOKMARKS: usize = 2;
pub const PASSWORDS: usize = 3;

pub struct Lib {
    pub tab: usize,
    filter: String,
    hist: Vec<ns::Visit>,
    /// The history read again (it changes as pages load)
    read_at: Option<Instant>,
    edit: Option<Edit>,
    confirm_clear: bool,
    /// Passwords shown in clear (their sites and names)
    shown_pw: Vec<(String, String)>,
}

struct Edit {
    /// The bookmark edited (None: a new one)
    idx: Option<usize>,
    title: String,
    url: String,
    folder: String,
}

impl Lib {
    pub fn new(tab: usize) -> Lib {
        Lib { tab, filter: String::new(), hist: Vec::new(), read_at: None, edit: None, confirm_clear: false, shown_pw: Vec::new() }
    }
}

#[repr(C)]
struct Tm {
    sec: c_int,
    min: c_int,
    hour: c_int,
    mday: c_int,
    mon: c_int,
    year: c_int,
    wday: c_int,
    yday: c_int,
    isdst: c_int,
    gmtoff: c_long,
    zone: *const c_char,
}

extern "C" {
    fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
}

fn local(t: i64) -> Tm {
    let mut tm = Tm { sec: 0, min: 0, hour: 0, mday: 0, mon: 0, year: 0, wday: 0, yday: 0, isdst: 0, gmtoff: 0, zone: std::ptr::null() };
    unsafe { localtime_r(&t, &mut tm) };
    tm
}

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// The day a time falls on, as a heading: Today, Yesterday, or the date
fn day_name(t: i64, now: i64) -> String {
    let (a, b) = (local(t), local(now));
    let key = |m: &Tm| (m.year, m.yday);
    if key(&a) == key(&b) {
        return "Today".into();
    }
    let y = local(now - 86400);
    if key(&a) == key(&y) {
        return "Yesterday".into();
    }
    let mut s = format!("{}, {} {}", DAYS[a.wday.clamp(0, 6) as usize], MONTHS[a.mon.clamp(0, 11) as usize], a.mday);
    if a.year != b.year {
        s.push_str(&format!(", {}", a.year + 1900));
    }
    s
}

fn bytes(n: u64) -> String {
    if n >= 1 << 30 {
        format!("{:.1} GB", n as f64 / (1u64 << 30) as f64)
    } else if n >= 1 << 20 {
        format!("{:.1} MB", n as f64 / (1u64 << 20) as f64)
    } else if n >= 1024 {
        format!("{:.0} KB", n as f64 / 1024.0)
    } else {
        format!("{n} bytes")
    }
}

fn host(u: &str) -> &str {
    u.split("://").nth(1).unwrap_or(u).split('/').next().unwrap_or("")
}

/// A small flat button with a label, in rectangle r: clicked
fn small_button(ui: &mut Ui, name: &str, label: &str, r: Rect) -> bool {
    let th = ui.theme;
    let b = ui.place(r, |ui| ui.tool_button(name, r.w, r.h, true));
    ui.canvas.stroke_rounded(b.rect, ui.u(6.0), 1.0, th.border);
    let tw = ui.small_text_width(label);
    ui.small_text_at(b.rect.x + (b.rect.w - tw) / 2.0, b.rect.y + (b.rect.h - ui.line_h() * 0.85) / 2.0, label, th.text);
    b.clicked
}

/// Buttons right to left from x (their labels): which was clicked, and
/// the x left of them
pub(crate) fn buttons_left_of(ui: &mut Ui, id: &str, labels: &[&str], right: f32, y: f32, h: f32) -> (Option<usize>, f32) {
    let mut x = right;
    let mut hit = None;
    for (i, l) in labels.iter().enumerate().rev() {
        let w = ui.small_text_width(l) + ui.u(20.0);
        x -= w;
        if small_button(ui, &format!("{id}-{i}"), l, Rect::new(x, y, w, h)) {
            hit = Some(i);
        }
        x -= ui.u(6.0);
    }
    (hit, x)
}

impl Browser {
    pub(crate) fn open_library(&mut self, tab: usize, ui: &mut Ui) {
        let keep = self.library.as_ref().map(|l| l.tab == tab).unwrap_or(false);
        if keep {
            return;
        }
        self.library = Some(Lib::new(tab));
        ui.clear_focus();
        ui.set_focus("lib-filter");
        self.content_focus = false;
        say(&format!("library {}", ["history", "downloads", "bookmarks", "passwords"][tab]));
    }

    pub(crate) fn close_library(&mut self, ui: &mut Ui) {
        self.library = None;
        ui.clear_focus();
        self.content_focus = true;
    }

    /// The library, in the page's area r
    pub(crate) fn library(&mut self, ui: &mut Ui, ctl: &mut Control, r: Rect) {
        let th = ui.theme;
        ui.canvas.fill_rect(r, th.background);
        let pad = ui.u(16.0);
        let b = ui.row_h();
        let mut lib = self.library.take().unwrap();
        // The tabs and the close button
        let mut tab = lib.tab;
        ui.place(Rect::new(r.x + pad, r.y + ui.u(10.0), ui.u(540.0), b), |ui| {
            ui.tabs("lib-tabs", &["History", "Downloads", "Bookmarks", "Passwords"], &mut tab);
        });
        if tab != lib.tab {
            lib.tab = tab;
            lib.edit = None;
            lib.filter.clear();
        }
        let mut close = false;
        ui.place(Rect::new(r.right() - pad - b, r.y + ui.u(10.0), b, b), |ui| {
            let c = ui.tool_button("lib-close", b, b, true);
            glyph(ui, Glyph::Close, c.rect, th.text);
            close = c.clicked;
        });
        // The search field and the tab's own buttons
        let y2 = r.y + ui.u(20.0) + b;
        let mut acts: Vec<Act> = Vec::new();
        let labels: &[&str] = match lib.tab {
            HISTORY => &["Clear history\u{2026}"],
            DOWNLOADS => &["Open the Downloads folder", "Clear the list"],
            PASSWORDS => &[],
            _ => &["Add\u{2026}", "Import\u{2026}", "Export\u{2026}"],
        };
        let (hit, left) = buttons_left_of(ui, "lib-act", labels, r.right() - pad, y2, b);
        let fw = (left - r.x - pad - ui.u(12.0)).min(ui.u(360.0));
        ui.place(Rect::new(r.x + pad, y2, fw, b), |ui| {
            ui.text_field("lib-filter", &mut lib.filter, fw / ui.scale);
        });
        if lib.filter.is_empty() && !ui.has_focus("lib-filter") {
            ui.text_at(r.x + pad + ui.u(8.0), y2 + ui.u(6.0), "Search", th.dim, false);
        }
        match (lib.tab, hit) {
            (HISTORY, Some(0)) => lib.confirm_clear = true,
            (DOWNLOADS, Some(0)) => {
                let d = format!("{}/Downloads", std::env::var("HOME").unwrap_or_default());
                acts.push(Act::Reveal(d));
            }
            (DOWNLOADS, Some(1)) => {
                let n = ns::downloads().len();
                for (i, d) in ns::downloads().iter().enumerate() {
                    if d.state != 0 && !self.hidden_downloads.contains(&i) {
                        self.hidden_downloads.push(i);
                    }
                }
                let _ = n;
            }
            (BOOKMARKS, Some(0)) => {
                let t = self.tab();
                lib.edit = Some(Edit { idx: None, title: t.title(), url: t.url(), folder: String::new() });
            }
            (BOOKMARKS, Some(1)) => acts.push(Act::ImportBookmarks),
            (BOOKMARKS, Some(2)) => acts.push(Act::ExportBookmarks),
            _ => {}
        }
        // The list
        let mut top = y2 + b + ui.u(12.0);
        if lib.tab == BOOKMARKS && lib.edit.is_some() {
            top = self.bookmark_editor(ui, &mut lib, Rect::new(r.x + pad, top, r.w - 2.0 * pad, 0.0));
        }
        let list = Rect::new(r.x + pad, top, r.w - 2.0 * pad, (r.bottom() - top - ui.u(8.0)).max(ui.u(40.0)));
        ui.canvas.fill_rect(Rect::new(list.x, list.y - ui.u(6.0), list.w, 1.0), th.border);
        match lib.tab {
            HISTORY => self.history_list(ui, &mut lib, list, &mut acts),
            DOWNLOADS => self.downloads_list(ui, &lib, list, &mut acts),
            PASSWORDS => Self::passwords_list(ui, &mut lib, list),
            _ => self.bookmarks_list(ui, &mut lib, list, &mut acts),
        }
        if lib.confirm_clear {
            match ui.dialog("Clear history", "Every page visited is forgotten (the cookies are kept).", &["Clear", "Cancel"]) {
                Some(0) => {
                    ns::history_clear();
                    lib.read_at = None;
                    lib.confirm_clear = false;
                    self.note = Some(("History cleared".into(), Instant::now()));
                    say("history cleared");
                }
                Some(_) => lib.confirm_clear = false,
                None => {}
            }
        }
        if !close {
            self.library = Some(lib);
        } else {
            self.close_library(ui);
        }
        for a in acts {
            self.act(a, ui, ctl);
        }
    }

    fn rows<F: FnMut(&mut Ui, usize, Rect, bool)>(ui: &mut Ui, name: &str, list: Rect, rows: usize, rh: f32, mut each: F) {
        // Rows of rh pixels in a scroll area (only those in view take the
        // mouse)
        ui.place(list, |ui| {
            ui.column(0.0, |ui| {
                ui.scroll_area(name, list.h / ui.scale, |ui| {
                    for i in 0..rows {
                        let rr = ui.alloc(0.0, rh);
                        let live = rr.y >= list.y - 1.0 && rr.bottom() <= list.bottom() + 1.0;
                        if rr.bottom() < list.y || rr.y > list.bottom() {
                            continue;
                        }
                        each(ui, i, rr, live);
                    }
                });
            });
        });
    }

    fn history_list(&mut self, ui: &mut Ui, lib: &mut Lib, list: Rect, acts: &mut Vec<Act>) {
        let th = ui.theme;
        if lib.read_at.map(|t| t.elapsed().as_secs() >= 2).unwrap_or(true) {
            lib.hist = ns::history();
            lib.read_at = Some(Instant::now());
        }
        let f = lib.filter.to_lowercase();
        let shown: Vec<&ns::Visit> =
            lib.hist.iter().filter(|v| v.url != self.start_url && (f.is_empty() || v.title.to_lowercase().contains(&f) || v.url.to_lowercase().contains(&f))).take(500).collect();
        if shown.is_empty() {
            ui.text_at(list.x, list.y + ui.u(8.0), if f.is_empty() { "No pages visited yet" } else { "Nothing found" }, th.dim, false);
            return;
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        // Rows: a heading where the day changes, then the pages
        enum Row<'a> {
            Day(String),
            Page(&'a ns::Visit),
        }
        let mut rows: Vec<Row> = Vec::new();
        let mut last = String::new();
        for v in &shown {
            let d = day_name(v.time, now);
            if d != last {
                rows.push(Row::Day(d.clone()));
                last = d;
            }
            rows.push(Row::Page(v));
        }
        let rh = ui.row_h();
        let mut open: Option<(String, bool)> = None;
        let mut forget = None;
        Self::rows(ui, "lib-hist", list, rows.len(), rh, |ui, i, rr, live| {
            let Some(row) = rows.get(i) else { return };
            match row {
                Row::Day(d) => {
                    ui.text_at(rr.x + ui.u(4.0), rr.y + ui.u(8.0), d, th.accent, true);
                }
                Row::Page(v) => {
                    let hot = live && ui.hover(rr);
                    if hot {
                        ui.canvas.fill_rounded(rr, ui.u(4.0), th.surface_hover);
                    }
                    let tm = local(v.time);
                    ui.small_text_at(rr.x + ui.u(8.0), rr.y + ui.u(7.0), &format!("{:02}:{:02}", tm.hour, tm.min), th.dim);
                    let title = if v.title.trim().is_empty() { v.url.clone() } else { v.title.clone() };
                    let tx = rr.x + ui.u(64.0);
                    let room = rr.w * 0.55;
                    let t = ui.elide(&title, room, false);
                    let w = ui.text_at(tx, rr.y + ui.u(6.0), &t, th.text, false);
                    let h = ui.elide(host(&v.url), rr.right() - tx - w - ui.u(60.0), false);
                    ui.small_text_at(tx + w + ui.u(12.0), rr.y + ui.u(7.0), &h, th.dim);
                    let xb = Rect::new(rr.right() - rh, rr.y, rh, rh);
                    if hot {
                        if ui.hover(xb) {
                            ui.canvas.fill_rounded(xb, ui.u(4.0), th.surface_hi);
                        }
                        glyph(ui, Glyph::Close, xb, th.dim);
                    }
                    if live && ui.input.pressed && ui.hover(rr) {
                        if ui.hover(xb) {
                            forget = Some(v.url.clone());
                        } else {
                            open = Some((v.url.clone(), false));
                        }
                    }
                    if live && ui.input.buttons_pressed & 4 != 0 && ui.hover(rr) {
                        open = Some((v.url.clone(), true));
                    }
                }
            }
        });
        if let Some(u) = forget {
            ns::history_forget(&u);
            lib.read_at = None;
            say(&format!("history forgot {u}"));
        }
        if let Some((u, bg)) = open {
            acts.push(if bg { Act::OpenTab(u, true) } else { Act::Open(u) });
            if !bg {
                acts.push(Act::CloseLibrary);
            }
        }
    }

    /// The saved passwords (passwords.rs): site, user name, the password
    /// hidden until Show; Remove
    fn passwords_list(ui: &mut Ui, lib: &mut Lib, list: Rect) {
        let th = ui.theme;
        let f = lib.filter.to_lowercase();
        let all: Vec<crate::passwords::Login> =
            crate::passwords::list().into_iter().filter(|l| f.is_empty() || l.site.to_lowercase().contains(&f) || l.user.to_lowercase().contains(&f)).collect();
        if all.is_empty() {
            let t = if f.is_empty() { "No saved passwords. When you sign in on a site, the browser offers to save the password." } else { "None found" };
            ui.text_at(list.x, list.y + ui.u(8.0), t, th.dim, false);
            return;
        }
        let rh = ui.row_h() * 2.0 + ui.u(8.0);
        let mut remove = None;
        let mut toggle = None;
        Self::rows(ui, "lib-pw", list, all.len(), rh, |ui, i, rr, live| {
            let Some(l) = all.get(i) else { return };
            ui.canvas.fill_rounded(Rect::new(rr.x, rr.y + ui.u(2.0), rr.w, rr.h - ui.u(4.0)), ui.u(6.0), th.surface);
            let x = rr.x + ui.u(12.0);
            let site = ui.elide(host(&l.site), rr.w * 0.4, false);
            ui.text_at(x, rr.y + ui.u(8.0), &site, th.text, true);
            let key = (l.site.clone(), l.user.clone());
            let shown = lib.shown_pw.contains(&key);
            let pw = if shown { l.pass.clone() } else { "\u{2022}".repeat(l.pass.chars().count().clamp(6, 12)) };
            let user = if l.user.is_empty() { "(no user name)".to_string() } else { l.user.clone() };
            let line = ui.elide(&format!("{user}   {pw}"), rr.w * 0.55, false);
            ui.small_text_at(x, rr.y + ui.row_h() + ui.u(8.0), &line, th.dim);
            if !live {
                return;
            }
            let bh = ui.row_h() - ui.u(4.0);
            let by = rr.y + (rr.h - bh) / 2.0;
            let (hit, _) = buttons_left_of(ui, &format!("pw{i}"), &[if shown { "Hide" } else { "Show" }, "Remove"], rr.right() - ui.u(10.0), by, bh);
            match hit {
                Some(0) => toggle = Some(key),
                Some(1) => remove = Some(key),
                _ => {}
            }
        });
        if let Some(k) = toggle {
            if let Some(p) = lib.shown_pw.iter().position(|x| *x == k) {
                lib.shown_pw.remove(p);
            } else {
                say("passwords: shown");
                lib.shown_pw.push(k);
            }
        }
        if let Some((site, user)) = remove {
            crate::passwords::remove(&site, &user);
        }
    }

    fn downloads_list(&mut self, ui: &mut Ui, _lib: &Lib, list: Rect, acts: &mut Vec<Act>) {
        let th = ui.theme;
        let all = ns::downloads();
        let shown: Vec<(usize, &ns::Download)> = all.iter().enumerate().rev().filter(|(i, _)| !self.hidden_downloads.contains(i)).collect();
        if shown.is_empty() {
            ui.text_at(list.x, list.y + ui.u(8.0), "No downloads", th.dim, false);
            return;
        }
        let rh = ui.row_h() * 2.0 + ui.u(8.0);
        let mut todo: Vec<Act> = Vec::new();
        let mut hide = Vec::new();
        Self::rows(ui, "lib-dl", list, shown.len(), rh, |ui, i, rr, live| {
            let Some(&(k, d)) = shown.get(i) else { return };
            ui.canvas.fill_rounded(Rect::new(rr.x, rr.y + ui.u(2.0), rr.w, rr.h - ui.u(4.0)), ui.u(6.0), th.surface);
            let x = rr.x + ui.u(12.0);
            let name = ui.elide(&d.name, rr.w * 0.5, false);
            ui.text_at(x, rr.y + ui.u(8.0), &name, th.text, true);
            let status = match d.state {
                0 if d.total > 0 => format!("{} of {}", bytes(d.done), bytes(d.total)),
                0 => format!("{} so far", bytes(d.done)),
                1 => format!("Done \u{2014} {}", bytes(d.done)),
                3 => "Cancelled".to_string(),
                4 if d.total > 0 => format!("Paused \u{2014} {} of {}", bytes(d.done), bytes(d.total)),
                4 => format!("Paused \u{2014} {}", bytes(d.done)),
                _ => format!("Failed: {}", d.error),
            };
            let sc = if d.state == 2 { th.danger } else { th.dim };
            ui.small_text_at(x, rr.y + ui.row_h() + ui.u(8.0), &status, sc);
            if d.state == 0 || d.state == 4 {
                let bar = Rect::new(x + ui.u(200.0), rr.y + ui.row_h() + ui.u(14.0), (rr.w * 0.3).max(ui.u(80.0)), ui.u(5.0));
                ui.canvas.fill_rounded(bar, ui.u(2.5), th.border);
                let frac = if d.total > 0 { (d.done as f32 / d.total as f32).clamp(0.0, 1.0) } else { 0.3 };
                ui.canvas.fill_rounded(Rect::new(bar.x, bar.y, (bar.w * frac).max(bar.h), bar.h), ui.u(2.5), th.accent);
            }
            if !live {
                return;
            }
            let bh = ui.row_h() - ui.u(4.0);
            let by = rr.y + (rr.h - bh) / 2.0;
            // Pause and Resume: Servo's downloads (curl's ranges)
            let pausable = ns::can_pause_downloads();
            let labels: Vec<&str> = match d.state {
                0 if pausable => vec!["Pause", "Cancel"],
                0 => vec!["Cancel"],
                1 => vec!["Open", "Show in folder", "Remove"],
                4 => vec!["Resume", "Cancel"],
                2 if pausable => vec!["Retry", "Remove"],
                _ => vec!["Remove"],
            };
            let (hit, _) = buttons_left_of(ui, &format!("dl{k}"), &labels, rr.right() - ui.u(10.0), by, bh);
            match (d.state, hit) {
                (0, Some(0)) if pausable => todo.push(Act::PauseDownload(k)),
                (0, Some(1)) if pausable => todo.push(Act::CancelDownload(k)),
                (0, Some(0)) => todo.push(Act::CancelDownload(k)),
                (4, Some(0)) => todo.push(Act::ResumeDownload(k)),
                (4, Some(1)) => todo.push(Act::CancelDownload(k)),
                (2, Some(0)) if pausable => todo.push(Act::ResumeDownload(k)),
                (1, Some(0)) => todo.push(Act::Launch(d.path.clone())),
                (1, Some(1)) => todo.push(Act::Reveal(d.path.clone())),
                (_, Some(_)) => hide.push(k),
                _ => {}
            }
        });
        self.hidden_downloads.extend(hide);
        acts.extend(todo);
    }

    fn bookmark_editor(&mut self, ui: &mut Ui, lib: &mut Lib, r: Rect) -> f32 {
        let th = ui.theme;
        let b = ui.row_h();
        let e = lib.edit.as_mut().unwrap();
        let card = Rect::new(r.x, r.y, r.w, b * 4.0 + ui.u(40.0));
        ui.canvas.fill_rounded(card, ui.u(8.0), th.surface);
        ui.canvas.stroke_rounded(card, ui.u(8.0), 1.0, th.accent);
        let lw = ui.u(90.0);
        let fw = (card.w - lw - ui.u(40.0)).min(ui.u(560.0));
        let fields: [(&str, &str, &mut String); 3] = [("Title", "bm-title", &mut e.title), ("Address", "bm-url", &mut e.url), ("Folder", "bm-folder", &mut e.folder)];
        let mut y = card.y + ui.u(12.0);
        let mut submit = false;
        for (label, name, val) in fields {
            ui.text_at(card.x + ui.u(16.0), y + ui.u(6.0), label, th.dim, false);
            ui.place(Rect::new(card.x + ui.u(16.0) + lw, y, fw, b), |ui| {
                let (_, s) = ui.text_field(name, val, fw / ui.scale);
                submit |= s;
            });
            y += b + ui.u(6.0);
        }
        let folders = store::folders(&self.bookmarks);
        if !folders.is_empty() {
            let hint = format!("Folders: {}  (empty: the bookmarks bar)", folders.join(", "));
            let hint = ui.elide(&hint, card.w - ui.u(32.0), false);
            ui.small_text_at(card.x + ui.u(16.0) + lw, y + ui.u(2.0), &hint, th.dim);
        }
        let (hit, _) = buttons_left_of(ui, "bm-edit", &["Save", "Cancel"], card.right() - ui.u(16.0), card.bottom() - b - ui.u(10.0), b);
        if hit == Some(0) || submit {
            let e = lib.edit.take().unwrap();
            let url = store::as_address(&e.url).unwrap_or(e.url.trim().to_string());
            if !url.is_empty() {
                let m = Bookmark { title: if e.title.trim().is_empty() { url.clone() } else { e.title.trim().to_string() }, url, folder: e.folder.trim().to_string() };
                match e.idx {
                    Some(i) if i < self.bookmarks.len() => self.bookmarks[i] = m,
                    _ => self.bookmarks.push(m),
                }
                say("bookmark saved");
                self.bookmarks_changed(ui);
            }
            ui.clear_focus();
        } else if hit == Some(1) {
            lib.edit = None;
            ui.clear_focus();
        }
        card.bottom() + ui.u(16.0)
    }

    fn bookmarks_list(&mut self, ui: &mut Ui, lib: &mut Lib, list: Rect, acts: &mut Vec<Act>) {
        let th = ui.theme;
        let f = lib.filter.to_lowercase();
        enum Row {
            Folder(String),
            Mark(usize),
        }
        let mut rows = Vec::new();
        let mut sections = vec![String::new()];
        sections.extend(store::folders(&self.bookmarks));
        for s in sections {
            let marks: Vec<usize> = (0..self.bookmarks.len())
                .filter(|&i| {
                    let m = &self.bookmarks[i];
                    m.folder == s && (f.is_empty() || m.title.to_lowercase().contains(&f) || m.url.to_lowercase().contains(&f))
                })
                .collect();
            if marks.is_empty() {
                continue;
            }
            rows.push(Row::Folder(if s.is_empty() { "Bookmarks bar".into() } else { s.clone() }));
            rows.extend(marks.into_iter().map(Row::Mark));
        }
        if rows.is_empty() {
            ui.text_at(list.x, list.y + ui.u(8.0), if f.is_empty() { "No bookmarks" } else { "Nothing found" }, th.dim, false);
            return;
        }
        let rh = ui.row_h() + ui.u(4.0);
        let mut todo: Vec<(usize, usize)> = Vec::new();
        let mut open: Option<(String, bool)> = None;
        let marks = self.bookmarks.clone();
        Self::rows(ui, "lib-bm", list, rows.len(), rh, |ui, i, rr, live| {
            let Some(row) = rows.get(i) else { return };
            match row {
                Row::Folder(n) => {
                    ui.text_at(rr.x + ui.u(4.0), rr.y + ui.u(8.0), n, th.accent, true);
                }
                Row::Mark(k) => {
                    let m = &marks[*k];
                    let hot = live && ui.hover(rr);
                    if hot {
                        ui.canvas.fill_rounded(rr, ui.u(4.0), th.surface_hover);
                    }
                    let tx = rr.x + ui.u(12.0);
                    let t = ui.elide(&m.title, rr.w * 0.4, false);
                    let w = ui.text_at(tx, rr.y + ui.u(8.0), &t, th.text, false);
                    let u = ui.elide(&m.url, rr.w * 0.6 - w - ui.u(200.0), false);
                    ui.small_text_at(tx + w + ui.u(12.0), rr.y + ui.u(9.0), &u, th.dim);
                    let mut over_button = false;
                    if hot {
                        let bh = rh - ui.u(8.0);
                        let bx = rr.right() - ui.u(6.0);
                        let (hit, left) = buttons_left_of(ui, &format!("bm{k}"), &["Edit", "\u{2191}", "\u{2193}", "Remove"], bx, rr.y + ui.u(4.0), bh);
                        over_button = ui.input.mouse.0 >= left;
                        if let Some(h) = hit {
                            todo.push((*k, h));
                        }
                    }
                    if live && ui.input.pressed && ui.hover(rr) && !over_button {
                        open = Some((m.url.clone(), false));
                    }
                    if live && ui.input.buttons_pressed & 4 != 0 && ui.hover(rr) {
                        open = Some((m.url.clone(), true));
                    }
                }
            }
        });
        for (k, what) in todo {
            match what {
                0 => {
                    let m = &self.bookmarks[k];
                    lib.edit = Some(Edit { idx: Some(k), title: m.title.clone(), url: m.url.clone(), folder: m.folder.clone() });
                    ui.set_focus("bm-title");
                }
                1 | 2 => {
                    // up or down among those of its folder
                    let folder = self.bookmarks[k].folder.clone();
                    let same: Vec<usize> = (0..self.bookmarks.len()).filter(|&i| self.bookmarks[i].folder == folder).collect();
                    let pos = same.iter().position(|&i| i == k).unwrap_or(0);
                    let other = if what == 1 { pos.checked_sub(1) } else { (pos + 1 < same.len()).then_some(pos + 1) };
                    if let Some(o) = other {
                        self.bookmarks.swap(k, same[o]);
                        self.bookmarks_changed(ui);
                    }
                }
                _ => acts.push(Act::RemoveBookmark(k)),
            }
        }
        if let Some((u, bg)) = open {
            acts.push(if bg { Act::OpenTab(u, true) } else { Act::Open(u) });
            if !bg {
                acts.push(Act::CloseLibrary);
            }
        }
    }

    /// Bookmarks from a file another browser exported
    pub(crate) fn import_bookmarks(&mut self, ui: &Ui) {
        match ns::portal_open("Import bookmarks", "*.html *.htm") {
            Ok((name, data)) => {
                let got = store::import_html(&String::from_utf8_lossy(&data));
                let mut added = 0;
                for m in got {
                    if !self.bookmarks.iter().any(|b| b.url == m.url && b.folder == m.folder) {
                        self.bookmarks.push(m);
                        added += 1;
                    }
                }
                self.bookmarks_changed(ui);
                self.note = Some((format!("{added} bookmarks imported from {name}"), Instant::now()));
                say(&format!("bookmarks imported {added}"));
            }
            Err(e) if e == 125 => {} // ECANCELED
            Err(e) => self.note = Some((format!("Could not import: error {e}"), Instant::now())),
        }
    }

    pub(crate) fn export_bookmarks(&mut self) {
        match ns::portal_save("Export bookmarks", "bookmarks.html", store::export_html(&self.bookmarks).as_bytes()) {
            Ok(name) => {
                self.note = Some((format!("{} bookmarks exported to {name}", self.bookmarks.len()), Instant::now()));
                say("bookmarks exported");
            }
            Err(e) if e == 125 => {}
            Err(e) => self.note = Some((format!("Could not export: error {e}"), Instant::now())),
        }
    }
}


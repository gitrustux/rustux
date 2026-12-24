// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by the GNU General Public License,
// version 2 (NetSurf's), found in userspace/ports/netsurf/src/COPYING.

//! The browser's settings (W2 step WF3, 2026-12-04), shown over the page's
//! area as the library is: General (what a start opens, the home page,
//! the search engine, downloads, the default browser), Privacy (clearing
//! browsing data by time range, cookies, JavaScript and pictures, Do Not
//! Track and the referrer, the sites' own zoom) and Appearance (the
//! default zoom, the text's size, the bookmarks bar). Kept in browser.conf
//! (store::Settings); NetSurf's own choices set through ns::option.

use crate::store::{self, FONT_SIZES, ZOOMS};
use crate::{glyph, ns, say, Act, Browser, Glyph};
use rustica_ui::gfx::Rect;
use rustica_ui::{Control, Ui};
use std::time::Instant;

pub const GENERAL: usize = 0;
pub const PRIVACY: usize = 1;
pub const LOOK: usize = 2;

/// Clearing's time ranges: name, seconds (0: all time)
const RANGES: [(&str, i64); 5] = [("Last hour", 3600), ("Last day", 86400), ("Last week", 7 * 86400), ("Last 4 weeks", 28 * 86400), ("All time", 0)];

pub struct Prefs {
    pub tab: usize,
    home_text: String,
    range: usize,
    c_history: bool,
    c_cookies: bool,
    c_cache: bool,
    c_downloads: bool,
    cleared: Option<String>,
    /// The cookies counted (counting walks them all: not every frame)
    cookies: Option<(usize, Instant)>,
}

impl Prefs {
    pub fn new(tab: usize, home: &str) -> Prefs {
        let home_text = if home == "start" || home == "blank" { String::new() } else { home.to_string() };
        Prefs { tab, home_text, range: 0, c_history: true, c_cookies: true, c_cache: true, c_downloads: false, cleared: None, cookies: None }
    }
}

/// Segmented choices: the labels as buttons, the chosen one marked; the
/// one clicked
fn choices(ui: &mut Ui, id: &str, labels: &[String], chosen: Option<usize>) -> Option<usize> {
    let mut hit = None;
    ui.row(|ui| {
        for (i, l) in labels.iter().enumerate() {
            if ui.button_ex(&format!("{id}{i}"), l, 0.0, false, chosen == Some(i)).clicked {
                hit = Some(i);
            }
        }
    });
    hit
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

impl Browser {
    pub(crate) fn open_prefs(&mut self, tab: usize, ui: &mut Ui) {
        if self.library.is_some() {
            self.library = None;
        }
        match &mut self.prefs {
            Some(p) => p.tab = tab,
            None => self.prefs = Some(Prefs::new(tab, &self.settings.home)),
        }
        ui.clear_focus();
        self.content_focus = false;
        say(&format!("settings {}", ["general", "privacy", "appearance"][tab.min(2)]));
    }

    pub(crate) fn close_prefs(&mut self, ui: &mut Ui) {
        self.prefs = None;
        ui.clear_focus();
        self.content_focus = true;
    }

    /// NetSurf's choices from the settings (at the start and on a change)
    pub(crate) fn apply_options(&self) {
        let s = &self.settings;
        ns::option("javascript", s.javascript as i32);
        ns::option("images", s.images as i32);
        ns::option("do_not_track", s.do_not_track as i32);
        ns::option("referer", s.referer as i32);
        ns::option("font_size", s.font_size);
        ns::option("font_min_size", (s.font_size * 2 / 3).max(60));
        ns::option("clear_cookies_on_exit", (s.cookies == "session") as i32);
        crate::passwords::OFFER.store(s.save_passwords, std::sync::atomic::Ordering::Relaxed);
    }

    fn settings_changed(&mut self) {
        self.settings.save();
        self.apply_options();
    }

    /// The settings, in the page's area r
    pub(crate) fn prefs(&mut self, ui: &mut Ui, ctl: &mut Control, r: Rect) {
        let th = ui.theme;
        ui.canvas.fill_rect(r, th.background);
        let pad = ui.u(16.0);
        let b = ui.row_h();
        let mut p = self.prefs.take().unwrap();
        let mut tab = p.tab;
        ui.place(Rect::new(r.x + pad, r.y + ui.u(10.0), ui.u(420.0), b), |ui| {
            ui.tabs("prefs-tabs", &["General", "Privacy", "Appearance"], &mut tab);
        });
        if tab != p.tab {
            p.tab = tab;
            p.cleared = None;
            say(&format!("settings {}", ["general", "privacy", "appearance"][tab.min(2)]));
        }
        let mut close = false;
        ui.place(Rect::new(r.right() - pad - b, r.y + ui.u(10.0), b, b), |ui| {
            let c = ui.tool_button("prefs-close", b, b, true);
            glyph(ui, Glyph::Close, c.rect, th.text);
            close = c.clicked;
        });
        let top = r.y + ui.u(20.0) + b;
        ui.canvas.fill_rect(Rect::new(r.x + pad, top - ui.u(4.0), r.w - 2.0 * pad, 1.0), th.border);
        let area = Rect::new(r.x + pad, top, (r.w - 2.0 * pad).min(ui.u(760.0)), (r.bottom() - top - ui.u(4.0)).max(ui.u(40.0)));
        let mut acts: Vec<Act> = Vec::new();
        ui.place(area, |ui| {
            ui.column(area.w, |ui| {
                ui.scroll_area(&format!("prefs{}", p.tab), area.h / ui.scale, |ui| {
                    if self.private {
                        ui.dim_label("This is a private window: the pages it shows and their cookies are not kept. Settings changed here are.");
                        ui.space(6.0);
                    }
                    match p.tab {
                        GENERAL => self.prefs_general(ui, &mut p, &mut acts),
                        PRIVACY => self.prefs_privacy(ui, &mut p, &mut acts),
                        LOOK => self.prefs_look(ui, &mut acts),
                        _ => {}
                    }
                });
            });
        });
        if close {
            self.close_prefs(ui);
        } else {
            self.prefs = Some(p);
        }
        for a in acts {
            self.act(a, ui, ctl);
        }
    }

    fn prefs_general(&mut self, ui: &mut Ui, p: &mut Prefs, acts: &mut Vec<Act>) {
        ui.heading("When the browser starts");
        let st = if self.settings.startup == "last" { 1 } else { 0 };
        if let Some(i) = choices(ui, "startup", &strs(&["Open the home page", "Open the tabs from last time"]), Some(st)) {
            self.settings.startup = ["home", "last"][i].into();
            self.settings_changed();
            say(&format!("setting startup {}", self.settings.startup));
        }
        ui.dim_label("After a crash the tabs come back either way.");
        ui.space(10.0);

        // (2026-12-07, W4e)
        ui.heading("Page engine");
        let r = if self.settings.renderer == "netsurf" { 1 } else { 0 };
        if let Some(i) = choices(ui, "renderer", &strs(&["Servo: today's web, scripts and layout", "NetSurf: lighter, for older or simpler pages"]), Some(r)) {
            self.settings.renderer = ["servo", "netsurf"][i].into();
            self.settings_changed();
            say(&format!("setting renderer {}", self.settings.renderer));
            if self.settings.renderer != if ns::is_servo() { "servo" } else { "netsurf" } {
                self.note = Some(("The page engine changes when the browser starts again".into(), Instant::now()));
            }
        }
        ui.dim_label(&format!("Pages are drawn by {} now.", ns::name()));
        ui.space(10.0);

        ui.heading("Home page");
        let h = match self.settings.home.as_str() {
            "start" => 0,
            "blank" => 1,
            _ => 2,
        };
        if let Some(i) = choices(ui, "home", &strs(&["Rustica's start page", "A blank page", "An address"]), Some(h)) {
            match i {
                0 => self.settings.home = "start".into(),
                1 => self.settings.home = "blank".into(),
                _ => {
                    if !p.home_text.is_empty() {
                        self.settings.home = p.home_text.clone();
                    } else {
                        self.settings.home = String::new();
                        ui.set_focus("home-url");
                    }
                }
            }
            if !self.settings.home.is_empty() {
                self.settings_changed();
                say(&format!("setting home {}", self.settings.home));
            }
        }
        if h == 2 || self.settings.home.is_empty() {
            let mut use_it = None;
            ui.row(|ui| {
                let (_, sub) = ui.text_field("home-url", &mut p.home_text, 380.0);
                if sub {
                    use_it = Some(p.home_text.clone());
                }
                if ui.button_ex("home-set", "Use", 0.0, true, false).clicked {
                    use_it = Some(p.home_text.clone());
                }
                if ui.button_ex("home-current", "Use the current page", 0.0, false, false).clicked {
                    let u = self.tab().url();
                    if !u.is_empty() && u != self.start_url {
                        p.home_text = u.clone();
                        use_it = Some(u);
                    }
                }
            });
            if let Some(t) = use_it {
                if let Some(u) = store::as_address(t.trim()) {
                    p.home_text = u.clone();
                    self.settings.home = u;
                    self.settings_changed();
                    say(&format!("setting home {}", self.settings.home));
                    self.note = Some(("Home page set".into(), Instant::now()));
                } else {
                    self.note = Some(("Not an address".into(), Instant::now()));
                }
            }
        }
        ui.space(10.0);

        ui.heading("Search engine");
        let names: Vec<String> = store::ENGINES.iter().map(|e| e.0.to_string()).collect();
        let cur = names.iter().position(|n| *n == self.settings.engine);
        if let Some(i) = choices(ui, "engine", &names, cur) {
            acts.push(Act::Engine(names[i].clone()));
            say(&format!("setting search {}", names[i]));
        }
        ui.dim_label("Words typed into the address bar that are not an address are searched for with it.");
        ui.dim_label("Google and Bing need JavaScript this browser does not have yet: they come with its next engine.");
        ui.space(10.0);

        ui.heading("Downloads");
        ui.dim_label("Files are saved in your Downloads folder; Ctrl+J lists them.");
        if ui.button_ex("dl-open", "Open the Downloads folder", 0.0, false, false).clicked {
            acts.push(Act::Reveal(format!("{}/Downloads", std::env::var("HOME").unwrap_or_default())));
        }
        ui.space(10.0);

        ui.heading("Default browser");
        ui.dim_label("The browser that opens web pages from other apps and the menu is chosen in Settings.");
        if ui.button_ex("default-browser", "Open Settings > Default apps", 0.0, false, false).clicked {
            acts.push(Act::DefaultBrowser);
        }
    }

    fn prefs_privacy(&mut self, ui: &mut Ui, p: &mut Prefs, acts: &mut Vec<Act>) {
        let _ = acts;
        ui.heading("Clear browsing data");
        let ranges: Vec<String> = RANGES.iter().map(|r| r.0.to_string()).collect();
        if let Some(i) = choices(ui, "range", &ranges, Some(p.range)) {
            p.range = i;
            p.cleared = None;
        }
        ui.checkbox(&mut p.c_history, "Pages visited (history)");
        ui.checkbox(&mut p.c_cookies, "Cookies (sites forget you are signed in)");
        ui.checkbox(&mut p.c_cache, "Pages and pictures kept to load faster");
        ui.checkbox(&mut p.c_downloads, "The downloads list (the files stay)");
        let mut go = false;
        ui.row(|ui| {
            go = ui.button_ex("clear-now", "Clear now", 0.0, true, false).clicked;
            if let Some(c) = &p.cleared {
                ui.dim_label(c);
            }
        });
        if go {
            let since = match RANGES[p.range].1 {
                0 => 0,
                s => store::now() - s,
            };
            let msg = self.clear_data(since, p.c_history, p.c_cookies, p.c_cache, p.c_downloads);
            p.cleared = Some(msg);
            p.cookies = None;
        }
        ui.space(10.0);

        ui.heading("Cookies");
        let c = if self.settings.cookies == "session" { 1 } else { 0 };
        if let Some(i) = choices(ui, "cookies", &strs(&["Keep cookies", "Delete cookies when the browser closes"]), Some(c)) {
            self.settings.cookies = ["keep", "session"][i].into();
            self.settings_changed();
            say(&format!("setting cookies {}", self.settings.cookies));
        }
        if p.cookies.as_ref().map_or(true, |(_, at)| at.elapsed().as_secs() >= 2) {
            p.cookies = Some((ns::cookies(None, 0, false), Instant::now()));
        }
        let n = p.cookies.as_ref().map(|c| c.0).unwrap_or(0);
        ui.dim_label(&format!("{n} cookie{} kept now. A site's own: the icon left of the address.", if n == 1 { "" } else { "s" }));
        ui.space(10.0);

        ui.heading("Ads and trackers");
        let mut ba = self.settings.block_ads;
        if ui.checkbox(&mut ba, "Block ads and trackers (requests to known ad and tracking hosts)") {
            self.settings.block_ads = ba;
            crate::block::set_on(ba);
            self.settings_changed();
            say(&format!("setting block_ads {}", ba as u8));
        }
        ui.dim_label("A site's ads can be let through in its menu, the icon left of the address. Your own hosts: blocklist.txt in the browser's settings folder.");
        ui.space(10.0);

        ui.heading("Content");
        let mut js = self.settings.javascript;
        if ui.checkbox(&mut js, "Run JavaScript") {
            self.settings.javascript = js;
            self.settings_changed();
            say(&format!("setting javascript {}", js as u8));
        }
        let mut im = self.settings.images;
        if ui.checkbox(&mut im, "Show pictures") {
            self.settings.images = im;
            self.settings_changed();
            say(&format!("setting images {}", im as u8));
        }
        ui.dim_label("Pages loaded from now on follow these; Reload a page to apply them to it.");
        ui.space(10.0);

        ui.heading("Passwords");
        let mut sp = self.settings.save_passwords;
        if ui.checkbox(&mut sp, "Offer to save passwords") {
            self.settings.save_passwords = sp;
            self.settings_changed();
            say(&format!("setting save_passwords {}", sp as u8));
        }
        ui.dim_label("Saved passwords are kept unencrypted in your files: anyone who can read them can read the passwords. Those saved already are still filled in (Library > Passwords lists and removes them).");
        ui.space(10.0);

        ui.heading("Tracking");
        let mut dnt = self.settings.do_not_track;
        if ui.checkbox(&mut dnt, "Ask sites not to track me (Do Not Track)") {
            self.settings.do_not_track = dnt;
            self.settings_changed();
        }
        let mut rf = self.settings.referer;
        if ui.checkbox(&mut rf, "Tell sites which page linked to them (the referrer)") {
            self.settings.referer = rf;
            self.settings_changed();
        }
        ui.space(10.0);

        ui.heading("Sites' own zoom");
        if self.site_zoom.is_empty() {
            ui.dim_label("No site has a zoom of its own: zooming a page keeps it for its site.");
        }
        let mut forget = None;
        for (i, (h, z)) in self.site_zoom.iter().enumerate() {
            ui.row(|ui| {
                ui.label(&format!("{h}: {z}%"));
                if ui.button_ex(&format!("sz{i}"), "Forget", 0.0, false, false).clicked {
                    forget = Some(h.clone());
                }
            });
        }
        if let Some(h) = forget {
            self.forget_site_zoom(&h);
        }
    }

    fn prefs_look(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        ui.heading("Zoom");
        let labels: Vec<String> = ZOOMS.iter().filter(|z| (50..=200).contains(*z)).map(|z| format!("{z}%")).collect();
        let vals: Vec<i32> = ZOOMS.iter().copied().filter(|z| (50..=200).contains(z)).collect();
        let cur = vals.iter().position(|z| *z == self.settings.zoom);
        if let Some(i) = choices(ui, "zoom", &labels, cur) {
            self.settings.zoom = vals[i];
            self.settings_changed();
            // every tab again, but sites with their own
            for tu in &mut self.tabs {
                tu.zsite = None;
            }
            say(&format!("setting zoom {}", self.settings.zoom));
        }
        ui.dim_label("Pages are shown at this zoom unless their site has its own (Ctrl+plus and minus).");
        ui.space(10.0);

        ui.heading("Text size");
        let names: Vec<String> = FONT_SIZES.iter().map(|f| f.0.to_string()).collect();
        let cur = FONT_SIZES.iter().position(|f| f.1 == self.settings.font_size);
        if let Some(i) = choices(ui, "font", &names, cur) {
            self.settings.font_size = FONT_SIZES[i].1;
            self.settings_changed();
            for tu in &self.tabs {
                tu.tab.reload(false);
            }
            say(&format!("setting font_size {}", self.settings.font_size));
        }
        ui.dim_label("The size of text that pages do not size themselves.");
        ui.space(10.0);

        ui.heading("Toolbar");
        let mut bar = self.settings.bookmarks_bar;
        if ui.checkbox(&mut bar, "Show the bookmarks bar (Ctrl+Shift+B)") {
            acts.push(Act::ToggleBar);
        }
        ui.dim_label("The browser's colors follow the desktop's theme (Settings > Appearance).");
    }

    /// Browsing data since (seconds since 1970; 0: all): what was cleared
    pub(crate) fn clear_data(&mut self, since: i64, history: bool, cookies: bool, cache: bool, downloads: bool) -> String {
        let mut done = Vec::new();
        if history {
            let mut n = 0;
            if since == 0 {
                n = ns::history().len();
                ns::history_clear();
                self.closed.clear();
            } else {
                for v in ns::history() {
                    if v.time >= since {
                        ns::history_forget(&v.url);
                        n += 1;
                    }
                }
            }
            done.push(format!("{n} page{}", if n == 1 { "" } else { "s" }));
        }
        if cookies {
            let n = ns::cookies(None, since, true);
            done.push(format!("{n} cookie{}", if n == 1 { "" } else { "s" }));
        }
        if cache {
            ns::cache_clear();
            done.push("the cache".into());
        }
        if downloads {
            for (i, d) in ns::downloads().iter().enumerate() {
                if d.state != 0 && !self.hidden_downloads.contains(&i) {
                    self.hidden_downloads.push(i);
                }
            }
            done.push("the downloads list".into());
        }
        let msg = if done.is_empty() { "Nothing chosen".to_string() } else { format!("Cleared {}", done.join(", ")) };
        say(&format!("cleared since {since}: {msg}"));
        self.note = Some((msg.clone(), Instant::now()));
        msg
    }

    pub(crate) fn forget_site_zoom(&mut self, site: &str) {
        self.site_zoom.retain(|(h, _)| h != site);
        if !self.private {
            store::save_site_zoom(&self.site_zoom);
        }
        for tu in &mut self.tabs {
            if tu.zsite.as_ref().is_some_and(|s| s.as_deref() == Some(site)) {
                tu.zsite = None;
            }
        }
        say(&format!("site zoom forgotten {site}"));
    }

    /// The menu under the site's icon left of the address
    pub(crate) fn site_menu(&mut self, ui: &mut Ui, at: Rect) {
        let t = self.tab();
        let url = t.url();
        let site = store::site(&url);
        let state = if url == self.start_url { ns::PAGE_INTERNAL } else { t.page_state() };
        let what = match state {
            ns::PAGE_SECURE => "Connection is secure (HTTPS)",
            ns::PAGE_MIXED => "Secure, but parts of this page are not",
            ns::PAGE_OVERRIDE => "Not secure: its certificate was let through",
            ns::PAGE_INSECURE => "Not secure: what you send can be read on the way",
            ns::PAGE_LOCAL => "A file on this computer",
            ns::PAGE_INTERNAL => "A page of the browser's own",
            _ => "Nothing loaded",
        };
        let mut items: Vec<(String, Option<Act>)> = vec![(what.into(), None)];
        if let Some(s) = &site {
            items.push((s.clone(), None));
            items.push(("-".into(), None));
            let n = ns::cookies(Some(s), 0, false);
            if n > 0 {
                items.push((format!("Delete this site's cookies ({n})"), Some(Act::ClearSiteCookies(s.clone()))));
            } else {
                items.push(("No cookies from this site".into(), None));
            }
            if crate::block::is_on() {
                if crate::block::site_allowed(s) {
                    items.push(("Ads are allowed on this site: block them".into(), Some(Act::AllowAds(s.clone(), false))));
                } else {
                    let n = t.blocked();
                    items.push((format!("{n} ad{} and tracker{} blocked: allow ads here", if n == 1 { "" } else { "s" }, if n == 1 { "" } else { "s" }), Some(Act::AllowAds(s.clone(), true))));
                }
            }
            if let Some((_, z)) = self.site_zoom.iter().find(|(h, _)| h == s) {
                items.push((format!("Forget this site's zoom ({z}%)"), Some(Act::ForgetSiteZoom(s.clone()))));
            }
        } else {
            items.push(("-".into(), None));
        }
        items.push(("Clear browsing data\u{2026}        Ctrl+Shift+Del".into(), Some(Act::Prefs(PRIVACY))));
        items.push(("Settings".into(), Some(Act::Prefs(GENERAL))));
        say(&format!("site info: {what}"));
        let labels = crate::menu_labels(&items);
        self.menu_acts = items.into_iter().map(|i| i.1).collect();
        ui.open_popup("menu", at.x, at.bottom() + ui.u(4.0), &labels);
    }
}

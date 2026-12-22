// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by the GNU General Public License,
// version 2 (NetSurf's), found in userspace/ports/netsurf/src/COPYING.

//! Web apps (docs/WEBAPPS.md): `browser --app ID` shows the site of the
//! web app /apps/ID (its `webapp` file) in an app window: no tabs, no
//! address bar, a slim toolbar tinted with its Theme-Color. appctl starts
//! it in the browser's sandbox with the web app's data folders, so the app
//! has a profile of its own (in DATA/browser: cookies, storage, cache).
//!
//! Addresses inside its Scope stay in the window, and so do its Sign-In
//! providers' (so a sign-in's cookies are the app's); any other address a
//! page goes to opens in the user's web browser (appctl's "url" request).
//! The bridge script and `navigator.standalone` are set up on the Scope's
//! pages only, before their own scripts.
//!
//! One window per app: while it is open CACHE/webapp.running is there, and
//! `appctl webapp ID` started again writes CACHE/webapp.raise, which the
//! window removes as it brings itself forward.

use std::path::PathBuf;
use std::sync::OnceLock;

pub struct WebApp {
    pub id: String,
    pub name: String,
    pub version: String,
    pub start: String,
    pub scope: Vec<String>,
    pub sign_in: Vec<String>,
    /// 0xRRGGBB
    pub theme: Option<u32>,
    pub ua_append: Option<String>,
    /// The bridge script's text
    pub bridge: Option<String>,
    pub size: (i32, i32),
    pub min_size: (i32, i32),
    /// The web app's own cache folder (appctl's XDG_CACHE_HOME), for the
    /// running and raise files
    cache: PathBuf,
    /// Its config folder, for the window's size
    config: PathBuf,
}

static APP: OnceLock<WebApp> = OnceLock::new();

/// The web app this window shows, if it is an app window
pub fn app() -> Option<&'static WebApp> {
    APP.get()
}

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|l| l.strip_prefix(key).and_then(|r| r.strip_prefix(':'))).map(str::trim).filter(|v| !v.is_empty())
}

fn size(v: Option<&str>) -> Option<(i32, i32)> {
    let (w, h) = v?.split_once('x')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

/// Read /apps/ID/webapp (rpg checked it when it installed it) and point
/// the browser's folders at the web app's: DATA/browser, CONFIG/browser,
/// CACHE/browser
pub fn init(id: &str) -> Result<&'static WebApp, String> {
    let dir = format!("/apps/{id}");
    let text = std::fs::read_to_string(format!("{dir}/webapp")).map_err(|e| format!("{dir}/webapp: {e}"))?;
    let words = |k: &str| field(&text, k).map(|v| v.split_whitespace().map(str::to_string).collect()).unwrap_or_default();
    let start = field(&text, "Start-URL").ok_or("webapp has no Start-URL")?.to_string();
    let scope: Vec<String> = words("Scope");
    if field(&text, "Id") != Some(id) || scope.is_empty() || !scope.iter().any(|p| start.starts_with(p.as_str())) {
        return Err(format!("{dir}/webapp: not a web app's (Id, Scope, Start-URL)"));
    }
    let bridge = field(&text, "Bridge").filter(|b| !b.contains("..") && !b.starts_with('/')).and_then(|b| std::fs::read_to_string(format!("{dir}/{b}")).ok());
    let env = |k: &str, fb: &str| std::env::var(k).map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())).join(fb).join(id));
    let (data, config, cache) = (env("XDG_DATA_HOME", ".local/share/apps"), env("XDG_CONFIG_HOME", ".config/apps"), env("XDG_CACHE_HOME", ".cache/apps"));
    for (k, base) in [("XDG_DATA_HOME", &data), ("XDG_CONFIG_HOME", &config), ("XDG_CACHE_HOME", &cache)] {
        let p = base.join("browser");
        let _ = std::fs::create_dir_all(&p);
        std::env::set_var(k, &p);
    }
    let mut min_size = size(field(&text, "Window-Min-Size")).unwrap_or((400, 300));
    min_size = (min_size.0.clamp(200, 8000), min_size.1.clamp(200, 8000));
    let w = WebApp {
        id: id.to_string(),
        name: field(&text, "Name").unwrap_or(id).to_string(),
        version: field(&text, "Version").unwrap_or("").to_string(),
        start,
        scope,
        sign_in: words("Sign-In"),
        theme: field(&text, "Theme-Color").and_then(|t| t.strip_prefix('#')).and_then(|h| u32::from_str_radix(h, 16).ok()),
        ua_append: field(&text, "User-Agent-Append").map(str::to_string),
        bridge,
        size: size(field(&text, "Window-Size")).unwrap_or((1100, 700)),
        min_size,
        cache,
        config,
    };
    Ok(APP.get_or_init(|| w))
}

impl WebApp {
    pub fn in_scope(&self, url: &str) -> bool {
        self.scope.iter().any(|p| url.starts_with(p.as_str()))
    }
    /// An address that stays in the app's window: its Scope, its Sign-In
    /// providers, and what is not a site (about:blank, data:, blob:, a
    /// file of the browser's own)
    pub fn stays(&self, url: &str) -> bool {
        !(url.starts_with("http://") || url.starts_with("https://")) || self.in_scope(url) || self.sign_in.iter().any(|p| url.starts_with(p.as_str()))
    }

    /// Whether a page the window is going to stays in it (G5, 2026-12-22):
    /// as `stays`, and also every address of a sign-in that began at a
    /// `Sign-In` address, until it comes back into the Scope. Google's
    /// sign-in passes through accounts.youtube.com (SetSID) on its way
    /// back; sent to the web browser, that step arrived there without what
    /// the sign-in sent with it and Google answered "400 Bad Request".
    /// A sign-in left for 10 minutes is over
    pub fn route(&self, url: &str) -> bool {
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
        static SIGNING: Mutex<Option<Instant>> = Mutex::new(None);
        let mut s = SIGNING.lock().unwrap();
        if self.in_scope(url) {
            *s = None;
            return true;
        }
        if self.sign_in.iter().any(|p| url.starts_with(p.as_str())) {
            if s.is_none() {
                crate::say("app: a sign-in began");
            }
            *s = Some(Instant::now());
            return true;
        }
        if self.stays(url) {
            return true;
        }
        if let Some(t) = *s {
            if t.elapsed() < Duration::from_secs(600) {
                crate::say(&format!("app: part of the sign-in, stays: {}", url.split(['?', '#']).next().unwrap_or(url)));
                return true;
            }
            *s = None;
        }
        false
    }

    /// The window's size: as it was last (kept between starts), else the
    /// webapp's Window-Size; never below Window-Min-Size
    pub fn window_size(&self) -> (i32, i32) {
        let kept = std::fs::read_to_string(self.config.join("window")).ok().and_then(|t| {
            let mut w = t.split_whitespace().map(|v| v.parse::<i32>().ok());
            Some((w.next()??, w.next()??))
        });
        let (w, h) = kept.unwrap_or(self.size);
        (w.clamp(self.min_size.0, 8000), h.clamp(self.min_size.1, 8000))
    }
    pub fn keep_size(&self, w: i32, h: i32) {
        if w >= self.min_size.0 && h >= self.min_size.1 {
            let _ = std::fs::write(self.config.join("window"), format!("{w} {h}\n"));
        }
    }

    /// The window is open (true) or closing
    pub fn running(&self, on: bool) {
        let p = self.cache.join("webapp.running");
        if on {
            let _ = std::fs::write(&p, format!("{}\n", std::process::id()));
            let _ = std::fs::remove_file(self.cache.join("webapp.raise"));
        } else {
            let _ = std::fs::remove_file(&p);
        }
    }
    /// appctl asked for the window (the app started again): true once,
    /// the request removed
    pub fn raise_asked(&self) -> bool {
        std::fs::remove_file(self.cache.join("webapp.raise")).is_ok()
    }

    /// The script for every page of the window, before the page's own:
    /// on the Scope's pages it says the site is an installed app
    /// (navigator.standalone, display-mode: standalone) and runs the
    /// bridge; on any other page nothing
    pub fn script(&self) -> String {
        let scope: Vec<String> = self.scope.iter().map(|p| js_string(p)).collect();
        format!(
            r#"(function () {{
  var scope = [{scope}];
  var here = String(location.href);
  if (!scope.some(function (p) {{ return here.indexOf(p) === 0; }})) return;
  try {{ Object.defineProperty(Navigator.prototype, 'standalone', {{ get: function () {{ return true; }}, configurable: true }}); }} catch (e) {{}}
  var mm = window.matchMedia;
  if (mm) {{
    window.matchMedia = function (q) {{
      var s = String(q);
      if (/^\s*\(\s*display-mode\s*:\s*standalone\s*\)\s*$/i.test(s)) {{
        return {{ matches: true, media: s, onchange: null,
          addListener: function () {{}}, removeListener: function () {{}},
          addEventListener: function () {{}}, removeEventListener: function () {{}},
          dispatchEvent: function () {{ return false; }} }};
      }}
      return mm.call(window, q);
    }};
  }}
{bridge}
}})();
"#,
            scope = scope.join(", "),
            bridge = self.bridge.as_deref().unwrap_or("")
        )
    }
}

fn js_string(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

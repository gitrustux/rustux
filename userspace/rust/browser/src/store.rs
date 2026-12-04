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
pub const ENGINES: [(&str, &str); 5] = [
    ("DuckDuckGo", "https://html.duckduckgo.com/html/?q="),
    ("Mojeek", "https://www.mojeek.com/search?q="),
    ("Wikipedia", "https://en.wikipedia.org/wiki/Special:Search?search="),
    ("Google", "https://www.google.com/search?q="),
    ("Bing", "https://www.bing.com/search?q="),
];

pub struct Settings {
    /// "start" (the start page) or an address
    pub home: String,
    /// One of ENGINES
    pub engine: String,
    pub bookmarks_bar: bool,
}

impl Settings {
    pub fn load() -> Settings {
        let mut s = Settings { home: "start".into(), engine: ENGINES[0].0.into(), bookmarks_bar: true };
        if let Ok(text) = std::fs::read_to_string(config_dir().join("browser.conf")) {
            for l in text.lines() {
                let Some((k, v)) = l.split_once('=') else { continue };
                let v = v.trim();
                match k.trim() {
                    "home" if !v.is_empty() => s.home = v.into(),
                    "search" if ENGINES.iter().any(|e| e.0 == v) => s.engine = v.into(),
                    "bookmarks_bar" => s.bookmarks_bar = v == "1" || v == "true",
                    _ => {}
                }
            }
        }
        s
    }

    pub fn save(&self) {
        let text = format!(
            "# The web browser's settings\nhome={}\nsearch={}\nbookmarks_bar={}\n",
            self.home, self.engine, self.bookmarks_bar as u8
        );
        let _ = std::fs::write(config_dir().join("browser.conf"), text);
    }

    pub fn search_url(&self, words: &str) -> String {
        let base = ENGINES.iter().find(|e| e.0 == self.engine).unwrap_or(&ENGINES[0]).1;
        format!("{base}{}", encode(words))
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
}

pub fn load_bookmarks() -> Vec<Bookmark> {
    let path = data_dir().join("bookmarks.tsv");
    match std::fs::read_to_string(&path) {
        Ok(text) => text
            .lines()
            .filter_map(|l| {
                let (t, u) = l.split_once('\t')?;
                (!u.is_empty()).then(|| Bookmark { title: t.into(), url: u.into() })
            })
            .collect(),
        // The first time: a few to start with
        Err(_) => vec![
            Bookmark { title: "Rustux".into(), url: "https://rustux.com/".into() },
            Bookmark { title: "Wikipedia".into(), url: "https://en.wikipedia.org/".into() },
            Bookmark { title: "NetSurf".into(), url: "https://www.netsurf-browser.org/".into() },
        ],
    }
}

pub fn save_bookmarks(b: &[Bookmark]) {
    let mut text = String::new();
    for m in b {
        text.push_str(&format!("{}\t{}\n", m.title.replace(['\t', '\n'], " "), m.url));
    }
    let _ = std::fs::write(data_dir().join("bookmarks.tsv"), text);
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
    for m in b {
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
    let page = format!(
        r#"<!DOCTYPE html>
<html><head><meta charset="utf-8"><title>New tab</title>
<style>
html, body {{ background: {bg}; color: {text}; margin: 0; font-family: sans-serif; }}
.wrap {{ width: 40em; margin: 0 auto; padding-top: 5em; text-align: center; }}
h1 {{ font-weight: normal; font-size: 2em; margin: 0 0 1em 0; color: {text}; }}
h1 span {{ color: {accent}; }}
form {{ margin: 0 0 2.5em 0; }}
input.q {{ width: 26em; padding: 0.5em; font-size: 1.1em; border: 1px solid {border}; background: {surface}; color: {text}; }}
input.go {{ padding: 0.5em 1em; font-size: 1.1em; border: 1px solid {accent}; background: {accent}; color: {accent_text}; }}
.tiles {{ text-align: center; }}
a.tile {{ display: inline-block; width: 8.5em; margin: 0.4em; padding: 0.8em 0.4em; background: {surface}; border: 1px solid {border}; text-decoration: none; color: {text}; vertical-align: top; }}
a.tile:hover {{ border-color: {accent}; }}
.letter {{ display: block; width: 1.8em; height: 1.8em; line-height: 1.8em; margin: 0 auto 0.4em auto; background: {accent}; color: {accent_text}; font-size: 1.3em; font-weight: bold; }}
.name {{ display: block; font-weight: bold; overflow: hidden; white-space: nowrap; }}
.host {{ display: block; color: {dim}; font-size: 0.85em; overflow: hidden; white-space: nowrap; }}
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
    fn addresses() {
        assert_eq!(as_address("rustux.com"), Some("https://rustux.com".into()));
        assert_eq!(as_address("10.0.2.2:8080/x"), Some("http://10.0.2.2:8080/x".into()));
        assert_eq!(as_address("localhost"), Some("http://localhost".into()));
        assert_eq!(as_address("rust programming"), None);
        assert_eq!(as_address("rust"), None);
        assert_eq!(as_address("about:credits"), Some("about:credits".into()));
    }
}

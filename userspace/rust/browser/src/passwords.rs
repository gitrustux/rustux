// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by the GNU General Public License,
// version 2 (NetSurf's), found in userspace/ports/netsurf/src/COPYING.

//! Saved passwords (2026-12-09): passwords.js, in every page Servo shows,
//! tells the browser when a form with a password is sent; the browser
//! offers to keep it (a bar under the page: Save, Never for this site, Not
//! now) and, on the site's pages with a password field, fills in what it
//! keeps. Library > Passwords lists them (shown, removed).
//!
//! Kept in passwords.tsv in the app's data folder (the sandbox gives the
//! browser its own; the file 0600): site, user name, password, each
//! base64, a line each; sites never to offer for in passwords-never.txt.
//! Not encrypted: whoever can read the user's files can read them, as
//! with other browsers without a main password. So nothing is offered
//! unless Settings > Privacy > "Offer to save passwords" is on (OFFER;
//! off by default, 0.3.0); those saved before still fill in. Nothing is offered or
//! filled in a private window. A message from a page names no site: the
//! site is always the address of the page that sent it (top level only),
//! and only https pages (or this computer's) are filled in.

use std::cell::RefCell;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

pub const SCRIPT: &str = include_str!("passwords.js");
const PREFIX: &str = "\u{1}rxpw ";

#[derive(Clone, Debug, PartialEq)]
pub struct Login {
    pub site: String,
    pub user: String,
    pub pass: String,
}

/// An offer to keep a login, for the bar
#[derive(Clone, Debug)]
pub struct Offer {
    pub login: Login,
    /// A password kept for this site and user already (an update)
    pub update: bool,
}

/// Whether a sent password is offered to be saved (the setting)
pub static OFFER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local!(static OFFERS: RefCell<Vec<Offer>> = const { RefCell::new(Vec::new()) });

fn file() -> PathBuf {
    crate::store::data_dir().join("passwords.tsv")
}

fn never_file() -> PathBuf {
    crate::store::data_dir().join("passwords-never.txt")
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64(d: &[u8]) -> String {
    let mut o = String::new();
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            o.push(if i <= c.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    o
}

fn unb64(s: &str) -> Option<String> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for ch in s.bytes() {
        if ch == b'=' {
            break;
        }
        let v = B64.iter().position(|&b| b == ch)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits & 0xff) as u8);
        }
    }
    String::from_utf8(out).ok()
}

pub fn list() -> Vec<Login> {
    let t = std::fs::read_to_string(file()).unwrap_or_default();
    t.lines()
        .filter_map(|l| {
            let mut w = l.split('\t');
            Some(Login { site: unb64(w.next()?)?, user: unb64(w.next()?)?, pass: unb64(w.next()?)? })
        })
        .collect()
}

fn write(all: &[Login]) {
    let mut t = String::new();
    for l in all {
        t.push_str(&format!("{}\t{}\t{}\n", b64(l.site.as_bytes()), b64(l.user.as_bytes()), b64(l.pass.as_bytes())));
    }
    let tmp = file().with_extension("tsv.new");
    let ok = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(t.as_bytes()).and_then(|_| f.sync_all()));
    if ok.is_ok() {
        let _ = std::fs::rename(&tmp, file());
    }
}

pub fn save(l: &Login) {
    let mut all: Vec<Login> = list().into_iter().filter(|x| !(x.site == l.site && x.user == l.user)).collect();
    all.push(l.clone());
    write(&all);
    crate::say(&format!("passwords: kept for {} ({})", l.site, if l.user.is_empty() { "no user name" } else { &l.user }));
}

pub fn remove(site: &str, user: &str) {
    let all: Vec<Login> = list().into_iter().filter(|x| !(x.site == site && x.user == user)).collect();
    write(&all);
    crate::say(&format!("passwords: removed for {site}"));
}

pub fn never(site: &str) {
    let mut t = std::fs::read_to_string(never_file()).unwrap_or_default();
    if !t.lines().any(|l| l == site) {
        t.push_str(site);
        t.push('\n');
        let _ = std::fs::write(never_file(), t);
    }
    crate::say(&format!("passwords: never for {site}"));
}

fn is_never(site: &str) -> bool {
    std::fs::read_to_string(never_file()).unwrap_or_default().lines().any(|l| l == site)
}

/// The site a page's address belongs to (its origin), when passwords may
/// be filled in there: https, or http on this computer
pub fn site_of(url: &url::Url) -> Option<String> {
    let host = url.host_str()?;
    let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    (url.scheme() == "https" || (url.scheme() == "http" && local)).then(|| url.origin().ascii_serialization())
}

/// A page's message (sv.rs): None if it is not one of these. Some(script)
/// to run in the page (filling in), or Some("") when there is nothing to
/// run
pub fn message(msg: &str, page: Option<&url::Url>, private: bool) -> Option<String> {
    let rest = msg.strip_prefix(PREFIX)?;
    let Some(site) = page.and_then(site_of) else { return Some(String::new()) };
    if private {
        return Some(String::new());
    }
    if rest == "ask" {
        let mine: Vec<Login> = list().into_iter().filter(|l| l.site == site).collect();
        if mine.is_empty() {
            return Some(String::new());
        }
        let items: Vec<String> = mine.iter().map(|l| format!("{{u:{},p:{}}}", js_str(&l.user), js_str(&l.pass))).collect();
        crate::say(&format!("passwords: filled in on {site}"));
        return Some(format!("window.__rxpwFill && window.__rxpwFill([{}])", items.join(",")));
    }
    if let Some(json) = rest.strip_prefix("save ") {
        let (Some(user), Some(pass)) = (json_field(json, "u"), json_field(json, "p")) else { return Some(String::new()) };
        if pass.is_empty() || is_never(&site) || !OFFER.load(std::sync::atomic::Ordering::Relaxed) {
            return Some(String::new());
        }
        let kept = list();
        if kept.iter().any(|l| l.site == site && l.user == user && l.pass == pass) {
            return Some(String::new());
        }
        let update = kept.iter().any(|l| l.site == site && l.user == user);
        let login = Login { site, user, pass };
        OFFERS.with(|o| {
            let mut o = o.borrow_mut();
            o.retain(|x| x.login.site != login.site);
            o.push(Offer { login, update });
        });
        crate::say("passwords: offered");
    }
    Some(String::new())
}

/// The next offer for the bar
pub fn take_offer() -> Option<Offer> {
    OFFERS.with(|o| {
        let mut o = o.borrow_mut();
        (!o.is_empty()).then(|| o.remove(0))
    })
}

fn js_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' || c == '<' => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// A string field of the flat JSON object passwords.js sends
pub(crate) fn json_field(json: &str, key: &str) -> Option<String> {
    let k = format!("\"{key}\":\"");
    let i = json.find(&k)? + k.len();
    let mut out = String::new();
    let mut it = json[i..].chars();
    while let Some(c) = it.next() {
        match c {
            '"' => return Some(out),
            '\\' => match it.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'u' => {
                    let h: String = it.by_ref().take(4).collect();
                    let mut cp = u32::from_str_radix(&h, 16).ok()?;
                    if (0xD800..0xDC00).contains(&cp) {
                        // a surrogate pair
                        if it.next()? != '\\' || it.next()? != 'u' {
                            return None;
                        }
                        let h2: String = it.by_ref().take(4).collect();
                        let lo = u32::from_str_radix(&h2, 16).ok()?;
                        cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                    }
                    out.push(char::from_u32(cp)?);
                }
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fields_and_strings() {
        assert_eq!(json_field(r#"{"u":"ada@x.org","p":"p\"w\\d\u00e9\ud83e\udd8a"}"#, "p").as_deref(), Some("p\"w\\d\u{e9}\u{1f98a}"));
        assert_eq!(json_field(r#"{"u":"","p":"x"}"#, "u").as_deref(), Some(""));
        assert_eq!(unb64(&b64("a\tb é".as_bytes())).as_deref(), Some("a\tb é"));
        assert_eq!(js_str("a\"</script>"), "\"a\\\"\\u003c/script>\"");
        let u = url::Url::parse("https://example.com/login").unwrap();
        assert_eq!(site_of(&u).as_deref(), Some("https://example.com"));
        assert!(site_of(&url::Url::parse("http://example.com/").unwrap()).is_none());
        assert!(site_of(&url::Url::parse("http://localhost:8080/").unwrap()).is_some());
    }
}

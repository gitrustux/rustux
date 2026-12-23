// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! FoxLabs' assistant for apps (AI4, 2026-12-22; docs/LAB.md "Questions
//! from apps"): an app with the lab permission asks a question through
//! the C library's rx_lab_app (/svc/lab-app). labd answers with no tools,
//! from the text alone, when its owner allows questions from apps.

extern "C" {
    fn rx_lab_app(req: *const u8, out: *mut u8, cap: usize, seconds: i32) -> i32;
}

/// Whether this app may ask: Some((the assistant is on, apps may ask)),
/// None when there is no /svc/lab-app here
pub fn status() -> Option<(bool, bool)> {
    let out = call("{\"op\":\"status\"}", 10).ok()?;
    let line = out.lines().find(|l| l.contains("\"event\":\"done\"") || l.contains("\"event\": \"done\""))?;
    Some((flag(line, "on"), flag(line, "apps")))
}

/// Ask; the answer's text, or labd's error in words
pub fn ask(question: &str) -> Result<String, String> {
    let req = format!("{{\"op\":\"ask\",\"text\":{}}}", quote(question));
    let out = call(&req, 180)?;
    let mut text = String::new();
    for l in out.lines() {
        if event(l) == Some("text") {
            text.push_str(&field(l, "text").unwrap_or_default());
        } else if event(l) == Some("error") {
            return Err(field(l, "error").unwrap_or_else(|| "the assistant said no".into()));
        }
    }
    if text.is_empty() { Err("no answer came".into()) } else { Ok(text) }
}

fn call(req: &str, secs: i32) -> Result<String, String> {
    let mut r = req.as_bytes().to_vec();
    r.push(0);
    let mut out = vec![0u8; 256 << 10];
    let n = unsafe { rx_lab_app(r.as_ptr(), out.as_mut_ptr(), out.len(), secs) };
    if n < 0 {
        let e = std::io::Error::last_os_error();
        return Err(match e.raw_os_error() {
            Some(2) => "this app may not ask FoxLabs' assistant (no lab permission), or labd is not running".into(),
            Some(110) => "no answer in time".into(),
            _ => format!("the assistant could not be reached ({e})"),
        });
    }
    out.truncate(n as usize);
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn event(line: &str) -> Option<&'static str> {
    for e in ["text", "error", "done"] {
        if line.contains(&format!("\"event\":\"{e}\"")) || line.contains(&format!("\"event\": \"{e}\"")) {
            return Some(e);
        }
    }
    None
}

fn flag(line: &str, key: &str) -> bool {
    line.contains(&format!("\"{key}\":true")) || line.contains(&format!("\"{key}\": true"))
}

/// A JSON string
fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// The string value of `key` in a one-line JSON object (the first one)
fn field(line: &str, key: &str) -> Option<String> {
    let k = format!("\"{key}\":");
    let i = line.find(&k)? + k.len();
    let rest = line[i..].trim_start().strip_prefix('"')?;
    let mut o = String::new();
    let mut it = rest.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => return Some(o),
            '\\' => match it.next()? {
                'n' => o.push('\n'),
                't' => o.push('\t'),
                'r' => o.push('\r'),
                'u' => {
                    let h: String = it.by_ref().take(4).collect();
                    let mut cp = u32::from_str_radix(&h, 16).ok()?;
                    // a surrogate pair
                    if (0xD800..0xDC00).contains(&cp) {
                        let lo: String = it.by_ref().skip(2).take(4).collect();
                        let lo = u32::from_str_radix(&lo, 16).ok()?;
                        cp = 0x10000 + ((cp - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF);
                    }
                    o.push(char::from_u32(cp).unwrap_or('?'));
                }
                c => o.push(c),
            },
            c => o.push(c),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings() {
        assert_eq!(quote("a \"b\"\n\\"), r#""a \"b\"\n\\""#);
        assert_eq!(field(r#"{"event": "text", "text": "x \"y\"\nz \u00e9 \ud83e\udd8a"}"#, "text").unwrap(), "x \"y\"\nz é 🦊");
        assert_eq!(event(r#"{"event":"error","error":"no"}"#), Some("error"));
        assert!(flag(r#"{"event": "done", "on": true, "apps": false}"#, "on"));
        assert!(!flag(r#"{"event": "done", "on": true, "apps": false}"#, "apps"));
    }
}

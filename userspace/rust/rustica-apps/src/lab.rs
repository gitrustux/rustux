// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The client of labd, FoxLabs' AI service (`/svc/lab`, AI3, LB9
//! 2026-12-11; docs/LAB.md): one request, answered by JSON lines (events),
//! the last one "done" or "error". FoxLabs and the `lab` command use it.

use crate::rx;
use serde_json::{json, Value};

/// Send one request; `on_event` sees every line before the last; the last
/// ("done") is returned, an "error" as Err (with the whole line, which may
/// carry what was sent before the error)
pub fn call(req: &Value, mut on_event: impl FnMut(&Value)) -> Result<Value, (String, Value)> {
    let fail = |m: String| (m, Value::Null);
    let ch = rx::connect("/svc/lab").map_err(|e| {
        fail(match e {
            -2 => "the AI service (labd) is not running: svc start labd".to_string(),
            -111 => "the AI service (labd) has stopped: svc restart labd".to_string(),
            e => format!("the AI service could not be reached ({e})"),
        })
    })?;
    let (mine, theirs) = rx::socket_create().ok_or_else(|| fail("no socket".into()))?;
    if rx::channel_write(ch, b"LAB1", &[theirs]) != rx::OK {
        rx::close(ch);
        rx::close(mine);
        return Err(fail("the AI service did not take the request".into()));
    }
    rx::close(ch);
    let body = serde_json::to_vec(req).unwrap_or_default();
    let ok = rx::socket_write_all(mine, &body);
    rx::socket_shutdown_write(mine);
    if !ok {
        rx::close(mine);
        return Err(fail("the AI service went away".into()));
    }
    let mut pending = Vec::new();
    let mut last = None;
    while let Some(line) = rx::socket_read_line(mine, &mut pending) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        match v["event"].as_str() {
            Some("done") => {
                last = Some(Ok(v));
                break;
            }
            Some("error") => {
                last = Some(Err((v["error"].as_str().unwrap_or("error").to_string(), v.clone())));
                break;
            }
            _ => on_event(&v),
        }
    }
    rx::close(mine);
    last.unwrap_or_else(|| Err(fail("the AI service ended without an answer".into())))
}

/// A request with no events wanted
pub fn simple(op: &str, extra: Value) -> Result<Value, String> {
    let mut req = json!({"op": op});
    if let (Some(o), Some(e)) = (req.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            o.insert(k.clone(), v.clone());
        }
    }
    call(&req, |_| {}).map_err(|(e, _)| e)
}

/// A packed report's text files (for attaching it to a question): its
/// name and each file's path inside it with its text
pub fn report_files(path: &str) -> Result<(String, serde_json::Map<String, Value>), String> {
    use std::io::Read;
    let f = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
    let mut a = tar::Archive::new(flate2::read::GzDecoder::new(f));
    let mut files = serde_json::Map::new();
    let name = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".tar.gz").to_string();
    for e in a.entries().map_err(|e| e.to_string())? {
        let mut e = e.map_err(|e| e.to_string())?;
        if !e.header().entry_type().is_file() {
            continue;
        }
        let p = e.path().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        let rel = p.split_once('/').map(|(_, r)| r.to_string()).unwrap_or(p);
        let mut b = Vec::new();
        e.by_ref().take(4 << 20).read_to_end(&mut b).map_err(|e| e.to_string())?;
        if b.contains(&0) {
            continue; // not text (a screenshot)
        }
        files.insert(rel, Value::String(String::from_utf8_lossy(&b).to_string()));
    }
    Ok((name, files))
}

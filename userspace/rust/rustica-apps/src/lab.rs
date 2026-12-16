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
pub fn call(req: &Value, on_event: impl FnMut(&Value)) -> Result<Value, (String, Value)> {
    call_with(req, on_event, None::<fn(&Value) -> (String, bool)>)
}

/// The same, and Development mode's project tools (AI5): labd sends a
/// "client_tool" event; `on_tool` runs it in the project and its result
/// goes back on the same socket
pub fn call_with<T: FnMut(&Value) -> (String, bool)>(req: &Value, mut on_event: impl FnMut(&Value), mut on_tool: Option<T>) -> Result<Value, (String, Value)> {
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
    // the request is one line; without project tools nothing follows it
    let mut body = serde_json::to_vec(req).unwrap_or_default();
    body.push(b'\n');
    let ok = rx::socket_write_all(mine, &body);
    if on_tool.is_none() {
        rx::socket_shutdown_write(mine);
    }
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
            Some("client_tool") if on_tool.is_some() => {
                let (result, error) = (on_tool.as_mut().unwrap())(&v);
                let mut line = serde_json::to_vec(&json!({"id": v["id"], "result": result, "error": error})).unwrap_or_default();
                line.push(b'\n');
                if !rx::socket_write_all(mine, &line) {
                    break;
                }
                on_event(&v);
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

/// Run one project tool (Development mode) in `p`; writes go through
/// `decide(change, tool, reason) -> (accepted, note)`, which asks the user
pub fn run_project_tool(p: &crate::project::Project, e: &Value, mut decide: impl FnMut(&crate::project::Change, &str, &str) -> (bool, String)) -> (String, bool) {
    let i = &e["input"];
    let st = |k: &str| i[k].as_str().unwrap_or("").to_string();
    let n = |k: &str| i[k].as_u64().map(|x| x as usize);
    let r: Result<String, String> = match e["name"].as_str().unwrap_or("") {
        "list_files" => p.list_files(&st("path")),
        "read_file" => {
            let from = n("from_line").unwrap_or(1);
            p.read_file(&st("path"), from, n("to_line").unwrap_or(from + 399))
        }
        "search_files" => p.search(&st("pattern"), &st("path")),
        "diff_base" => Ok(p.diff_base()),
        t @ ("edit_file" | "write_file") => {
            let c = if t == "edit_file" { p.propose_edit(&st("path"), &st("old_text"), &st("new_text")) } else { p.propose_write(&st("path"), &st("content")) };
            match c {
                Err(e) => Err(e),
                Ok(c) => {
                    let reason = st("reason");
                    let (yes, note) = decide(&c, t, &reason);
                    match p.decide(&c, t, &reason, yes, &note) {
                        Err(e) => Err(e),
                        Ok(k) if yes => Ok(format!("accepted by the user and made (change {k}): {}", c.path)),
                        Ok(k) => Err(format!("rejected by the user (change {k}){}", if note.is_empty() { String::new() } else { format!(": {note}") })),
                    }
                }
            }
        }
        other => Err(format!("no project tool {other}")),
    };
    match r {
        Ok(t) => (t, false),
        Err(t) => (t, true),
    }
}

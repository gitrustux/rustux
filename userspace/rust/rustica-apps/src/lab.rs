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
        "build" => match build_project(p, |_| {}) {
            Err(e) => Err(format!("the build could not run: {e}")),
            Ok((dir, r)) => {
                let log = std::fs::read_to_string(format!("{dir}/build.log")).unwrap_or_default();
                let s = build_summary(&r, &log);
                let ok = r["built"] == json!(true) && r["check"]["problems"].as_array().is_none_or(|a| a.is_empty()) && r["test"]["failed"].as_u64().unwrap_or(0) == 0;
                if ok { Ok(s) } else { Err(s) }
            }
        },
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

/// The project packed for the builder: project.toml, src/, tests/ (a .tar.gz)
pub fn pack_project(p: &crate::project::Project) -> Result<Vec<u8>, String> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut t = tar::Builder::new(gz);
    t.follow_symlinks(false);
    t.append_path_with_name(p.dir.join("project.toml"), "project.toml").map_err(|e| e.to_string())?;
    for d in ["src", "tests"] {
        if p.dir.join(d).is_dir() {
            t.append_dir_all(d, p.dir.join(d)).map_err(|e| e.to_string())?;
        }
    }
    let gz = t.into_inner().map_err(|e| e.to_string())?;
    let v = gz.finish().map_err(|e| e.to_string())?;
    if v.len() > 8 << 20 {
        return Err(format!("the project is {} MB packed; the builder takes 8 MB at most", v.len() >> 20));
    }
    Ok(v)
}

/// Build and test a project on the builder (labd sends it): the run's
/// folder (results/build-N) and its result; `on_state` sees the progress
pub fn build_project(p: &crate::project::Project, mut on_state: impl FnMut(&str)) -> Result<(String, Value), String> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let tgz = pack_project(p)?;
    on_state(&format!("sending the project ({} KB)", tgz.len() / 1024 + 1));
    let v = call(&json!({"op": "build", "project": p.name, "project_tgz": b64.encode(&tgz)}), |e| {
        if e["event"] == "build" {
            let s = match e["state"].as_str() {
                Some("queued") => format!("queued{}", e["position"].as_u64().filter(|&n| n > 1).map(|n| format!(" ({n} in line)")).unwrap_or_default()),
                Some("running") => "building and testing in QEMU".to_string(),
                Some(o) => o.to_string(),
                None => return,
            };
            on_state(&s);
        }
    })
    .map_err(|(e, _)| e)?;
    let n = (1..10000).find(|n| !p.dir.join(format!("results/build-{n}")).exists()).unwrap_or(0);
    let d = p.dir.join(format!("results/build-{n}"));
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let _ = std::fs::write(d.join("result.json"), serde_json::to_string_pretty(&v["result"]).unwrap_or_default());
    let _ = std::fs::write(d.join("build.log"), v["log"].as_str().unwrap_or(""));
    let _ = std::fs::write(d.join("test.log"), v["test_log"].as_str().unwrap_or(""));
    if let Some(c) = v["candidate"].as_str().and_then(|c| b64.decode(c).ok()) {
        let _ = std::fs::write(d.join("candidate"), c);
        let _ = std::fs::write(d.join("candidate.sig"), serde_json::to_string_pretty(&v["signature"]).unwrap_or_default());
    }
    Ok((d.display().to_string(), v["result"].clone()))
}

/// A build's result in a few lines (for the person, and for the model)
pub fn build_summary(r: &Value, log: &str) -> String {
    let mut out = String::new();
    if r["built"] != json!(true) {
        out.push_str("It did not build. The compiler's messages (the end of the log):\n");
        let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
        out.push_str(&lines[lines.len().saturating_sub(40)..].join("\n"));
        return out;
    }
    let probs: Vec<String> = r["check"]["problems"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    if !probs.is_empty() {
        return format!("It built, but failed the binary check: {}", probs.join("; "));
    }
    out.push_str(&format!("Built and checked (SDK {}). ", r["sdk"].as_str().unwrap_or("?")));
    let t = &r["test"];
    if let Some(s) = t["skipped"].as_str() {
        out.push_str(&format!("No emulated test: {s}."));
    } else if let Some(e) = t["error"].as_str() {
        out.push_str(&format!("The emulated test did not complete: {e}."));
    } else {
        out.push_str(&format!("Emulated test in QEMU: {} passed, {} failed, {} skipped; the system's driver {}.\n", t["passed"], t["failed"], t["skipped"], if t["restored"] == json!(true) { "came back" } else { "did NOT come back" }));
        for st in t["steps"].as_array().cloned().unwrap_or_default() {
            out.push_str(&format!("- {} {}: {}{}\n", st["result"].as_str().unwrap_or(""), st["id"].as_str().unwrap_or(""), st["name"].as_str().unwrap_or(""), if st["result"] == "pass" { String::new() } else { format!(" ({})", st["detail"].as_str().unwrap_or("").lines().next().unwrap_or("")) }));
        }
        if let Some(l) = t["driver_lines"].as_str() {
            let ls: Vec<&str> = l.lines().collect();
            out.push_str(&format!("The driver's last lines:\n{}\n", ls[ls.len().saturating_sub(10)..].join("\n")));
        }
    }
    out
}

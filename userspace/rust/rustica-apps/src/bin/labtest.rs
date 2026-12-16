// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! labtest: run a test profile against a candidate driver (AI6, LB11
//! 2026-12-16; docs/LAB.md "AI6"). The builder runs it in QEMU
//! (`--emulated`); AI7's hardware tests will run it in a Lab session.
//!
//!   labtest --profile FILE (--device ADDR | --find VVVV:DDDD) --candidate PATH
//!           [--emulated] [--json FILE]
//!
//! It binds the candidate to the device (devctl bind), runs the profile's
//! steps, then always puts the system's driver back (devctl restore), and
//! prints one line per step and, with --json, the results. Emulated:
//! `ask` steps and steps marked `internet = true` are skipped (no person,
//! no internet in the builder), `watch` steps last at most 60 s. Commands
//! run only from the test commands' list (rustica_apps::project), as root,
//! one at a time, with the step's time limit. Exit status: 0 all passed
//! (skipped steps aside), 1 a step failed, 2 the test could not run.

use regex_lite::Regex;
use rustica_apps::project::{check_profile, duration, PROFILE_COMMANDS};
use serde_json::{json, Value};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn arg(args: &[String], k: &str) -> Option<String> {
    args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned()
}

fn devctl(a: &[&str]) -> String {
    Command::new("/bin/devctl").args(a).output().map(|o| format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))).unwrap_or_default()
}

/// The device's state from devmgr: (driver, state, status, restarts, endings)
fn state(addr: &str) -> Option<(String, String, String, u64, u64)> {
    let v: Value = serde_json::from_str(&devctl(&["status", "--json"])).ok()?;
    let d = v.as_array()?.iter().find(|d| d["where"] == addr)?;
    Some((
        d["driver"].as_str().unwrap_or("").to_string(),
        d["state"].as_str().unwrap_or("").to_string(),
        d["status"].as_str().unwrap_or("").to_string(),
        d["restarts"].as_u64().unwrap_or(0),
        d["endings"].as_u64().unwrap_or(0),
    ))
}

/// A device's address from its IDs (lspci)
fn find(ids: &str) -> Option<String> {
    let o = Command::new("/bin/lspci").args(["--json", "-d", ids]).output().ok()?;
    let v: Value = serde_json::from_slice(&o.stdout).ok()?;
    v.as_array()?.first()?["slot"].as_str().map(|s| s.trim_start_matches("0000:").to_string())
}

/// Run one test command with a time limit: (exit code or None on time-out, output)
fn run(cmdline: &str, limit: Duration) -> Result<(Option<i32>, String), String> {
    let words: Vec<&str> = cmdline.split_whitespace().collect();
    let prog = words.first().copied().unwrap_or("");
    if !PROFILE_COMMANDS.contains(&prog) || cmdline.contains(['|', ';', '&', '>', '<', '`', '$']) {
        return Err(format!("{prog}: not one of the test commands"));
    }
    let out = format!("/tmp/labtest-{}.out", std::process::id());
    let f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
    let mut child = Command::new(format!("/bin/{prog}"))
        .args(&words[1..])
        .stdin(Stdio::null())
        .stdout(f.try_clone().map_err(|e| e.to_string())?)
        .stderr(f)
        .spawn()
        .map_err(|e| format!("{prog}: {e}"))?;
    let end = Instant::now() + limit;
    let code = loop {
        if let Ok(Some(s)) = child.try_wait() {
            break s.code();
        }
        if Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let text = std::fs::read_to_string(&out).unwrap_or_default();
    let _ = std::fs::remove_file(&out);
    Ok((code, text))
}

fn tail(s: &str, n: usize) -> String {
    let l: Vec<&str> = s.lines().collect();
    l[l.len().saturating_sub(n)..].join("\n")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (Some(profile), Some(cand)) = (arg(&args, "--profile"), arg(&args, "--candidate")) else {
        eprintln!("usage: labtest --profile FILE (--device ADDR | --find VVVV:DDDD) --candidate PATH [--emulated] [--json FILE]");
        std::process::exit(2);
    };
    let emulated = args.iter().any(|a| a == "--emulated");
    let fail = |m: String| -> ! {
        println!("labtest: cannot run: {m}");
        std::process::exit(2)
    };
    let text = std::fs::read_to_string(&profile).unwrap_or_else(|e| fail(format!("{profile}: {e}")));
    let (bad, summary) = check_profile(&text);
    if !bad.is_empty() {
        fail(format!("the profile is not valid: {}", bad.join("; ")));
    }
    let addr = match (arg(&args, "--device"), arg(&args, "--find")) {
        (Some(a), _) => a,
        (None, Some(ids)) => find(&ids).unwrap_or_else(|| fail(format!("no device {ids}"))),
        _ => fail("--device or --find".into()),
    };
    let Some((system_driver, _, _, _, _)) = state(&addr) else { fail(format!("devmgr does not know {addr}")) };
    let v: toml::Table = text.parse().unwrap_or_default();
    let steps = v.get("step").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    println!("labtest: {addr} (system driver {system_driver}), candidate {cand}, profile {summary}{}", if emulated { ", emulated" } else { "" });
    // the candidate in place of the system's driver
    let b = devctl(&["bind", &addr, &cand]);
    let t0 = Instant::now();
    let base = state(&addr).map(|s| (s.3, s.4)).unwrap_or((0, 0));
    let mut results: Vec<Value> = Vec::new();
    let (mut passed, mut failed, mut skipped) = (0, 0, 0);
    if b.contains("cannot") || b.contains("refuse") || b.contains("error") {
        println!("labtest: the candidate was not bound: {}", b.trim());
        failed += 1;
        results.push(json!({"id": "bind", "name": "The candidate is bound", "result": "fail", "detail": b.trim()}));
    } else {
        for st in &steps {
            let t = st.as_table().cloned().unwrap_or_default();
            let s = |k: &str| t.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            let (id, name, kind) = (s("id"), s("name"), s("kind"));
            let within = Duration::from_secs(duration(&s("within")).unwrap_or(30));
            let internet = t.get("internet").and_then(|x| x.as_bool()).unwrap_or(false);
            let started = Instant::now();
            let (result, detail): (&str, String) = if emulated && kind == "ask" {
                ("skipped", "needs a person (hardware tests)".into())
            } else if emulated && internet {
                ("skipped", "needs the internet (not in the builder)".into())
            } else {
                match kind.as_str() {
                    "status" | "line" => {
                        let re = Regex::new(&s("pattern")).map_err(|e| e.to_string());
                        match re {
                            Err(e) => ("fail", format!("pattern: {e}")),
                            Ok(re) => {
                                let end = Instant::now() + within;
                                loop {
                                    let hay = if kind == "status" { state(&addr).map(|x| x.2).unwrap_or_default() } else { devctl(&["lines", &addr]) };
                                    let hit = if kind == "status" { re.is_match(&hay) } else { hay.lines().any(|l| re.is_match(l)) };
                                    if hit {
                                        break ("pass", if kind == "status" { format!("status: {hay}") } else { hay.lines().find(|l| re.is_match(l)).unwrap_or("").to_string() });
                                    }
                                    if Instant::now() >= end {
                                        break ("fail", format!("not within {}s; {}", within.as_secs(), if kind == "status" { format!("status: {hay}") } else { tail(&hay, 3) }));
                                    }
                                    std::thread::sleep(Duration::from_millis(300));
                                }
                            }
                        }
                    }
                    "command" => match run(&s("run"), within) {
                        Err(e) => ("fail", e),
                        Ok((None, out)) => ("fail", format!("not done within {}s: {}", within.as_secs(), tail(&out, 3))),
                        Ok((Some(c), out)) => {
                            let ok_re = Regex::new(&s("expect")).map(|r| r.is_match(&out)).unwrap_or(false);
                            if c == 0 && ok_re {
                                ("pass", tail(&out, 2))
                            } else {
                                ("fail", format!("exit {c}{}: {}", if ok_re { "" } else { ", output did not match" }, tail(&out, 4)))
                            }
                        }
                    },
                    "ask" => ("skipped", "asking a person comes with the hardware tests (AI7)".into()),
                    "watch" => {
                        let mut d = Duration::from_secs(duration(&s("duration")).unwrap_or(60));
                        if emulated {
                            d = d.min(Duration::from_secs(60));
                        }
                        let bg = if s("run").is_empty() { None } else { Some(s("run")) };
                        let h = bg.map(|r| std::thread::spawn(move || run(&r, d + Duration::from_secs(5))));
                        let end = Instant::now() + d;
                        let mut bad = String::new();
                        while Instant::now() < end && bad.is_empty() {
                            std::thread::sleep(Duration::from_secs(2));
                            match state(&addr) {
                                Some((_, st, status, r, e)) => {
                                    if (r, e) != base {
                                        bad = format!("the driver restarted (restarts {r}, endings {e})");
                                    } else if st != "running" {
                                        bad = format!("the driver is {st}");
                                    } else if status.starts_with("error") {
                                        bad = format!("status: {status}");
                                    }
                                }
                                None => bad = "devmgr lost the device".into(),
                            }
                        }
                        let cmd = h.and_then(|h| h.join().ok());
                        match (bad.is_empty(), cmd) {
                            (false, _) => ("fail", bad),
                            (true, Some(Ok((Some(0), _)))) | (true, None) => ("pass", format!("{}s steady", d.as_secs())),
                            // (its command outlasting the watch, cut at its end: it ran throughout)
                            (true, Some(Ok((None, _)))) => ("pass", format!("{}s steady, its command running throughout", d.as_secs())),
                            (true, Some(Ok((c, out)))) => ("fail", format!("its command: exit {c:?}: {}", tail(&out, 3))),
                            (true, Some(Err(e))) => ("fail", e),
                        }
                    }
                    k => ("fail", format!("no step kind {k}")),
                }
            };
            match result {
                "pass" => passed += 1,
                "fail" => failed += 1,
                _ => skipped += 1,
            }
            println!("labtest: {} {id}: {name}{}", match result { "pass" => "ok  ", "fail" => "FAIL", _ => "skip" }, if result == "pass" { String::new() } else { format!(" ({})", detail.lines().next().unwrap_or("")) });
            results.push(json!({"id": id, "name": name, "kind": kind, "result": result, "detail": detail, "seconds": started.elapsed().as_secs()}));
        }
    }
    // what the candidate printed, then the system's driver back
    let lines = devctl(&["lines", &addr]);
    let st = state(&addr);
    devctl(&["restore", &addr]);
    std::thread::sleep(Duration::from_secs(2));
    let back = state(&addr).map(|s| s.0).unwrap_or_default();
    println!("labtest: {passed} passed, {failed} failed, {skipped} skipped; {}s; the system's driver ({}) is back: {}", t0.elapsed().as_secs(), system_driver, if back == system_driver { "yes" } else { "NO" });
    if let Some(f) = arg(&args, "--json") {
        let out = json!({"device": addr, "candidate": cand, "emulated": emulated, "profile": summary, "passed": passed, "failed": failed, "skipped": skipped,
            "steps": results, "driver_lines": lines, "final_state": st.map(|s| json!({"state": s.1, "status": s.2, "restarts": s.3, "endings": s.4})), "restored": back == system_driver});
        let _ = std::fs::write(&f, serde_json::to_string_pretty(&out).unwrap_or_default());
    }
    std::process::exit(if failed > 0 { 1 } else { 0 });
}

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
//!           [--emulated] [--json FILE] [--marker ID]
//!
//! On hardware (AI7, LB12: labtry runs it in the Lab session): `ask` steps
//! run their `before` command and ask the person at the console (y/n, five
//! minutes); after every step the watchdog looks at the driver: an ending,
//! a restart, an error status or the profile's time limit stops the test
//! there (the rest not run) and the system's driver is put back. So do
//! the profile's optional `max_interrupts_per_second` and `max_dma_kib`
//! (the kernel's counts for the driver's process, looked at every 2 s in
//! `watch` steps and between steps). --marker:
//! each step is written to the firmware variable LabRunning first (labvar),
//! so a hang of the whole machine still says where it happened.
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

/// The driver's interrupts fired and DMA pinned (bytes), from the kernel's
/// counts for its process (devctl status --json, AI7); None: not running
fn counts(addr: &str) -> Option<(u64, u64)> {
    let v: Value = serde_json::from_str(&devctl(&["status", "--json"])).ok()?;
    let d = v.as_array()?.iter().find(|d| d["where"] == addr)?;
    Some((d["irq_fired"].as_u64()?, d["dma_bytes"].as_u64()?))
}

/// The profile's limits on the driver: what is over them, if anything
/// (interrupts a second since the last look, DMA pinned now)
struct Limits {
    irq_rate: Option<u64>,
    dma_kib: Option<u64>,
    last: Option<(u64, Instant)>,
    peak_rate: u64,
    peak_dma: u64,
}

impl Limits {
    fn check(&mut self, addr: &str) -> Option<String> {
        let (fired, dma) = counts(addr)?;
        let now = Instant::now();
        self.peak_dma = self.peak_dma.max(dma);
        let mut over = None;
        if let Some((f0, t0)) = self.last {
            let secs = now.duration_since(t0).as_secs_f64();
            // (a driver restarted counts from 0 again: the watchdog stops it anyway)
            if secs >= 1.0 && fired >= f0 {
                let rate = ((fired - f0) as f64 / secs) as u64;
                self.peak_rate = self.peak_rate.max(rate);
                if let Some(m) = self.irq_rate.filter(|m| rate > *m) {
                    over = Some(format!("{rate} interrupts a second (the profile's limit {m})"));
                }
            }
        }
        // (a rate is measured over at least a second)
        if self.last.is_none_or(|(_, t)| now.duration_since(t) >= Duration::from_secs(1)) {
            self.last = Some((fired, now));
        }
        if over.is_none() {
            if let Some(m) = self.dma_kib.filter(|m| dma / 1024 > *m) {
                over = Some(format!("{} KiB of DMA pinned (the profile's limit {m} KiB)", dma / 1024));
            }
        }
        over
    }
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
    let marker = arg(&args, "--marker");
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
    // DMA the IOMMU refused for this device (AI7b): kernel log lines
    // "iommu: ADDR: blocked a DMA ..."; those before the test do not count
    let blocked = |a: &str| -> Vec<String> {
        let o = Command::new("/bin/dmesg").stdin(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        o.lines().filter(|l| l.contains(&format!("iommu: {a}: blocked"))).map(String::from).collect()
    };
    let blocked0 = blocked(&addr).len();
    let lim = |k: &str| v.get(k).and_then(|x| x.as_integer()).map(|n| n as u64);
    let mut limits = Limits { irq_rate: lim("max_interrupts_per_second"), dma_kib: lim("max_dma_kib"), last: None, peak_rate: 0, peak_dma: 0 };
    let _ = limits.check(&addr);
    let mut results: Vec<Value> = Vec::new();
    let (mut passed, mut failed, mut skipped) = (0, 0, 0);
    let limit = Duration::from_secs(duration(v.get("time_limit").and_then(|x| x.as_str()).unwrap_or("30m")).unwrap_or(1800));
    let mut stopped: Option<String> = None;
    let mut answers: Option<std::sync::mpsc::Receiver<String>> = None;
    let mark = |step: &str| {
        if let Some(id) = &marker {
            let l = devctl(&["lines", &addr]);
            let j = json!({"test": id, "device": addr, "step": step, "elapsed": t0.elapsed().as_secs(), "lines": tail(&l, 8)});
            if let Ok(mut c) = Command::new("/bin/labvar").args(["set", "LabRunning", "-"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
                use std::io::Write;
                if let Some(mut i) = c.stdin.take() {
                    let _ = i.write_all(j.to_string().as_bytes());
                }
                let _ = c.wait();
            }
        }
    };
    if b.contains("cannot") || b.contains("refuse") || b.contains("error") {
        println!("labtest: the candidate was not bound: {}", b.trim());
        failed += 1;
        results.push(json!({"id": "bind", "name": "The candidate is bound", "result": "fail", "detail": b.trim()}));
    } else {
        for st in &steps {
            let t = st.as_table().cloned().unwrap_or_default();
            let s = |k: &str| t.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            let (id, name, kind) = (s("id"), s("name"), s("kind"));
            if let Some(why) = &stopped {
                skipped += 1;
                println!("labtest: skip {id}: {name} (stopped: {why})");
                results.push(json!({"id": id, "name": name, "kind": kind, "result": "skipped", "detail": format!("not run: the test was stopped ({why})")}));
                continue;
            }
            mark(&id);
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
                    // tried again every 3 s until it passes or `within` is
                    // over: on real hardware the address, the DNS servers and
                    // the routes come seconds apart after a driver change
                    // (LB12 on the PC: names failed a moment after DHCP)
                    "command" => {
                        let mut tries = 0;
                        loop {
                            tries += 1;
                            let left = within.saturating_sub(started.elapsed()).max(Duration::from_secs(5));
                            let r = match run(&s("run"), left) {
                                Err(e) => Err(("fail", e)),
                                Ok((None, out)) => Err(("fail", format!("not done within {}s: {}", within.as_secs(), tail(&out, 3)))),
                                Ok((Some(c), out)) => {
                                    let ok_re = Regex::new(&s("expect")).map(|r| r.is_match(&out)).unwrap_or(false);
                                    if c == 0 && ok_re {
                                        Ok(tail(&out, 2))
                                    } else {
                                        Err(("fail", format!("exit {c}{}: {}", if ok_re { "" } else { ", output did not match" }, tail(&out, 4))))
                                    }
                                }
                            };
                            match r {
                                Ok(d) => break ("pass", if tries > 1 { format!("(on try {tries}) {d}") } else { d }),
                                Err((_, d)) if d.ends_with("not one of the test commands") => break ("fail", d),
                                Err((_, d)) if started.elapsed() + Duration::from_secs(3) >= within => break ("fail", if tries > 1 { format!("{tries} tries in {}s; the last: {d}", within.as_secs()) } else { d }),
                                Err(_) => std::thread::sleep(Duration::from_secs(3)),
                            }
                        }
                    }
                    "ask" => {
                        // a person at the console (the Lab session's)
                        if !s("before").is_empty() {
                            let _ = run(&s("before"), Duration::from_secs(60));
                        }
                        use std::io::{BufRead, Write};
                        print!("\n  >>> {}\n  >>> answer y (yes) or n (no), then Enter: ", s("question"));
                        let _ = std::io::stdout().flush();
                        // one reader of the console for all the questions (a
                        // question not answered in time leaves no thread behind
                        // to take the next answer); what was typed before is dropped
                        let rx = answers.get_or_insert_with(|| {
                            let (tx, rx) = std::sync::mpsc::channel();
                            std::thread::spawn(move || loop {
                                let mut l = String::new();
                                if std::io::stdin().lock().read_line(&mut l).unwrap_or(0) == 0 || tx.send(l).is_err() {
                                    break;
                                }
                            });
                            rx
                        });
                        while rx.try_recv().is_ok() {}
                        match rx.recv_timeout(Duration::from_secs(300)) {
                            Ok(l) if l.trim().eq_ignore_ascii_case("y") || l.trim().eq_ignore_ascii_case("yes") => ("pass", "the person said yes".into()),
                            Ok(l) if l.trim().eq_ignore_ascii_case("n") || l.trim().eq_ignore_ascii_case("no") => ("fail", "the person said no".into()),
                            Ok(l) => ("skipped", format!("no clear answer ({})", l.trim())),
                            Err(_) => ("skipped", "no answer within five minutes".into()),
                        }
                    }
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
                            if bad.is_empty() {
                                if let Some(o) = limits.check(&addr) {
                                    bad = o;
                                }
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
            // the watchdog, between steps: the rest is not run on a driver
            // that ended, restarted or says it is in error, nor past the limit
            match state(&addr) {
                Some((_, st, status, r, e)) => {
                    if (r, e) != base {
                        stopped = Some(format!("the candidate ended or restarted (restarts {r}, endings {e})"));
                    } else if st != "running" {
                        stopped = Some(format!("the candidate is {st}"));
                    } else if status.starts_with("error") {
                        stopped = Some(format!("its status says error: {status}"));
                    }
                }
                None => stopped = Some("devmgr lost the device".into()),
            }
            if stopped.is_none() {
                stopped = limits.check(&addr);
            }
            if stopped.is_none() {
                let b = blocked(&addr);
                if b.len() > blocked0 {
                    stopped = Some(format!("the IOMMU refused its DMA {} time(s): {}", b.len() - blocked0, b[blocked0].trim()));
                }
            }
            if stopped.is_none() && t0.elapsed() > limit {
                stopped = Some(format!("the profile's time limit ({} s)", limit.as_secs()));
            }
            if let Some(w) = &stopped {
                println!("labtest: STOPPED: {w}");
                failed += (result != "fail") as i32;
            }
        }
    }
    // what the candidate printed, then the system's driver back
    mark("restoring");
    let lines = devctl(&["lines", &addr]);
    let st = state(&addr);
    let _ = limits.check(&addr);
    let fin = counts(&addr);
    devctl(&["restore", &addr]);
    std::thread::sleep(Duration::from_secs(2));
    let back = state(&addr).map(|s| s.0).unwrap_or_default();
    println!("labtest: {passed} passed, {failed} failed, {skipped} skipped; {}s; the system's driver ({}) is back: {}", t0.elapsed().as_secs(), system_driver, if back == system_driver { "yes" } else { "NO" });
    if let Some(f) = arg(&args, "--json") {
        let out = json!({"device": addr, "candidate": cand, "emulated": emulated, "profile": summary, "passed": passed, "failed": failed, "skipped": skipped, "stopped": stopped,
            "steps": results, "driver_lines": lines, "final_state": st.map(|s| json!({"state": s.1, "status": s.2, "restarts": s.3, "endings": s.4})), "restored": back == system_driver,
            "counts": {"irq_fired": fin.map(|c| c.0), "dma_bytes": fin.map(|c| c.1), "peak_interrupts_per_second": limits.peak_rate, "peak_dma_bytes": limits.peak_dma,
                       "max_interrupts_per_second": limits.irq_rate, "max_dma_kib": limits.dma_kib}});
        let _ = std::fs::write(&f, serde_json::to_string_pretty(&out).unwrap_or_default());
    }
    std::process::exit(if failed > 0 { 1 } else { 0 });
}

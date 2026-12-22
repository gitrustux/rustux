// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! diagreport: a diagnostic report by topic (FoxLabs AI2, 2026-12-10;
//! docs/LAB.md, `man diagreport`). The command-line side of FoxLabs'
//! Reports tab: the same report, made the same way (rustica_apps::diag).
//!
//! ```text
//! diagreport [TOPIC] [--device WHERE] [--describe TEXT | --describe-file F]
//!            [--admin-stdin] [--no-redact] [--registers] [--out DIR] [--pack]
//! ```
//!
//! TOPIC is all (the default), audio, network, usb, display, storage or
//! boot. --registers adds the devices' registers (devctl dump, as root:
//! FoxLabs AI2b R1). It prints the report's folder (and, with --pack, the .tar.gz
//! made of it). Nothing is sent unless asked:
//!
//! ```text
//! diagreport --send FILE.tar.gz [--yes]    send a reviewed report to rustux.com
//! diagreport --sent                        the reports sent, their receipts
//! diagreport --crash-scan                  crashes this boot as crash reports (LB7)
//! ```

use rustica_apps::diag;

fn usage() -> ! {
    eprintln!("usage: diagreport [all|audio|network|usb|display|storage|boot|browser] [--device WHERE] [--describe TEXT | --describe-file FILE] [--admin-stdin] [--no-redact] [--registers] [--out DIR] [--pack]");
    eprintln!("       diagreport --send FILE.tar.gz [--yes]     (to rustux.com, after you reviewed it)");
    eprintln!("       diagreport --sent");
    eprintln!("       diagreport --crash-scan     (crash reports; the panel runs it)");
    std::process::exit(2);
}

/// --send FILE [--yes]: what goes where, asked, sent, the receipt kept
fn send(file: &str, yes: bool, diag_dir: &str) -> ! {
    use std::io::Write;
    let path = if file.contains('/') { file.to_string() } else { format!("{diag_dir}/{file}") };
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let url = diag::upload_url();
    let files = diag::run("/bin/tar", &["-tzf", &path]).lines().filter(|l| !l.ends_with('/')).count();
    println!("Report:  {path}");
    println!("         {} KB, {files} files (read them first: tar -xzf, or FoxLabs > Reports)", size.div_ceil(1024));
    println!("To:      {url}");
    println!("Kept there for 180 days, read only by Rustica's developers; you get a link that deletes it.");
    if !yes {
        print!("Send it? [y/N] ");
        let _ = std::io::stdout().flush();
        let mut a = String::new();
        let _ = std::io::stdin().read_line(&mut a);
        if !a.trim().eq_ignore_ascii_case("y") && !a.trim().eq_ignore_ascii_case("yes") {
            println!("Not sent.");
            std::process::exit(1);
        }
    }
    match diag::send(&path, &url) {
        Ok(r) => {
            let tm = rustica_ui::clock::local(rustica_ui::clock::now());
            let when = format!("{}-{:02}-{:02} {:02}:{:02}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min);
            diag::record_sent(diag_dir, &path, &r, &when);
            println!("Sent. Receipt: {}", r.id);
            println!("To delete it from rustux.com: {}", r.delete);
            println!("(kept in {diag_dir}/sent.tsv)");
            std::process::exit(0)
        }
        Err(e) => {
            eprintln!("diagreport: not sent: {e}");
            std::process::exit(1)
        }
    }
}

/// --crash-scan (LB7; the panel runs it every 30 s): crashes not yet
/// reported this boot become crash reports in ~/Diagnostics, packed; with
/// "Send crash reports without asking" on, sent at once. One line each:
/// "crash<TAB>FILE<TAB>PROGRAM<TAB>WHAT[<TAB>sent RECEIPT|<TAB>not sent: WHY]"
fn crash_scan(home: &str) -> ! {
    let dmesg = diag::run("/bin/dmesg", &[]);
    // (a driver that gave up is FoxLabs' Overview's, with its own report
    // offered there: not a crash report too)
    let events = String::new();
    // (only when this user may read it: root, adm; LB7's switch)
    let system = if diag::can_read_log() {
        let mut t = diag::run("/bin/logs", &["-b", "-n", "3000", "-o", "short-iso", "-g", "panicked"]);
        t += &diag::run("/bin/logs", &["-b", "-n", "3000", "-o", "short-iso", "-g", "after a crash"]);
        t
    } else {
        String::new()
    };
    let uid = diag::run("/bin/id", &["-u"]).trim().to_string();
    let new = diag::new_crashes(&uid, diag::crashes_in(&dmesg, &events, &system));
    let auto = diag::setting(home, "send_crashes").as_deref() == Some("yes");
    let tm = rustica_ui::clock::local(rustica_ui::clock::now());
    let date = format!("{}{:02}{:02}-{:02}{:02}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min);
    let when = format!("{}-{:02}-{:02} {:02}:{:02}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min);
    let version = std::fs::read_to_string("/etc/os-release")
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix("VERSION_ID=").map(|v| v.trim_matches('"').to_string()))
        .unwrap_or_default();
    let dir = format!("{home}/Diagnostics");
    for (c, n) in new {
        let r = diag::make_crash(&dir, &date, &version, &c, n, &format!("{home}/.cache/foxlabs"));
        let packed = match diag::pack(&r.dir) {
            Ok(p) => {
                let _ = std::fs::remove_dir_all(&r.dir);
                p
            }
            Err(e) => {
                eprintln!("diagreport: packing a crash report: {e}");
                continue;
            }
        };
        let mut line = format!("crash\t{packed}\t{}\t{}", c.program, c.kind);
        if auto {
            match diag::send(&packed, &diag::upload_url()) {
                Ok(rc) => {
                    diag::record_sent(&dir, &packed, &rc, &when);
                    line += &format!("\tsent {}", rc.id);
                }
                Err(e) => line += &format!("\tnot sent: {e}"),
            }
        }
        println!("{line}");
    }
    std::process::exit(0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home0 = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    if let Some(i) = args.iter().position(|a| a == "--send") {
        let f = args.get(i + 1).cloned().unwrap_or_else(|| usage());
        send(&f, args.iter().any(|a| a == "--yes"), &format!("{home0}/Diagnostics"));
    }
    if args.iter().any(|a| a == "--crash-scan") {
        crash_scan(&home0);
    }
    if args.iter().any(|a| a == "--sent") {
        let list = diag::sent_list(&format!("{home0}/Diagnostics"));
        let mut v: Vec<_> = list.into_iter().collect();
        v.sort_by(|a, b| a.1 .0.cmp(&b.1 .0));
        for (file, (when, id, del)) in v {
            println!("{when}  {file}  {id}\n    delete: {del}");
        }
        std::process::exit(0);
    }
    let mut topic = "all".to_string();
    let mut device = String::new();
    let mut describe = String::new();
    let mut admin_stdin = false;
    let mut redact = true;
    let mut pack = false;
    let mut registers = false;
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    let mut out = format!("{home}/Diagnostics");
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let mut val = || {
            i += 1;
            args.get(i).cloned().unwrap_or_else(|| usage())
        };
        match a {
            "--device" => device = val(),
            "--describe" => describe = val(),
            "--describe-file" => {
                let f = val();
                describe = std::fs::read_to_string(&f).unwrap_or_else(|e| {
                    eprintln!("diagreport: {f}: {e}");
                    std::process::exit(1)
                })
            }
            "--out" => out = val(),
            "--admin-stdin" => admin_stdin = true,
            "--no-redact" => redact = false,
            "--pack" => pack = true,
            "--registers" => registers = true,
            "-h" | "--help" => usage(),
            t if diag::TOPICS.contains(&t) => topic = t.to_string(),
            _ => {
                eprintln!("diagreport: unknown: {a}");
                usage()
            }
        }
        i += 1;
    }
    let password = if admin_stdin {
        let mut l = String::new();
        let _ = std::io::stdin().read_line(&mut l);
        Some(l.trim_end_matches(['\n', '\r']).to_string())
    } else {
        None
    };
    let tm = rustica_ui::clock::local(rustica_ui::clock::now());
    let date = format!("{}{:02}{:02}-{:02}{:02}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min);
    let version = std::fs::read_to_string("/etc/os-release")
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix("VERSION_ID=").map(|v| v.trim_matches('"').to_string()))
        .unwrap_or_default();
    let private = format!("{home}/.cache/foxlabs");
    let r = diag::make_with(&out, &date, &version, &topic, &device, &describe, redact, true, password.as_deref(), &private, registers);
    for n in &r.notes {
        eprintln!("diagreport: {n}");
    }
    eprintln!("diagreport: {} files, topic {topic}{}", r.files.len(), if redact { "" } else { ", not redacted" });
    println!("{}", r.dir);
    if pack {
        match diag::pack(&r.dir) {
            Ok(p) => println!("{p}"),
            Err(e) => {
                eprintln!("diagreport: packing: {e}");
                std::process::exit(1);
            }
        }
    }
}

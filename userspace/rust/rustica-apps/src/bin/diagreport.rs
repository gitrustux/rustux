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
//!            [--admin-stdin] [--no-redact] [--out DIR] [--pack]
//! ```
//!
//! TOPIC is all (the default), audio, network, usb, display, storage or
//! boot. It prints the report's folder (and, with --pack, the .tar.gz
//! made of it). Nothing is sent anywhere.

use rustica_apps::diag;

fn usage() -> ! {
    eprintln!("usage: diagreport [all|audio|network|usb|display|storage|boot] [--device WHERE] [--describe TEXT | --describe-file FILE] [--admin-stdin] [--no-redact] [--out DIR] [--pack]");
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut topic = "all".to_string();
    let mut device = String::new();
    let mut describe = String::new();
    let mut admin_stdin = false;
    let mut redact = true;
    let mut pack = false;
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
    let r = diag::make(&out, &date, &version, &topic, &device, &describe, redact, true, password.as_deref(), &private);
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

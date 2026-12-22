// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! diagcompare: two reports' registers and configuration spaces side by
//! side (FoxLabs AI2b, R2; docs/LAB.md "Comparing with Linux", `man
//! diagcompare`; the comparison is rustica_apps::diagcmp).
//!
//! ```text
//! diagcompare A B [--json] [--all]
//! ```
//!
//! A and B are reports (a folder or its .tar.gz) with
//! hardware/registers.json: a Linux reference capture
//! (tools/rx-refcapture.sh) and a Rustica report (diagreport --registers),
//! or two of either (before and after a change). Exit status 0 if they
//! were compared (whether or not they differ), 1 if one cannot be read.

use rustica_apps::diagcmp;

fn usage() -> ! {
    eprintln!("usage: diagcompare A B [--json] [--all]");
    eprintln!("       A, B: reports (folders or .tar.gz) with hardware/registers.json:");
    eprintln!("       tools/rx-refcapture.sh on Linux, diagreport --registers on Rustica");
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut json, mut all, mut files) = (false, false, vec![]);
    for a in &args {
        match a.as_str() {
            "--json" => json = true,
            "--all" => all = true,
            "-h" | "--help" => usage(),
            x if x.starts_with('-') => usage(),
            x => files.push(x.to_string()),
        }
    }
    if files.len() != 2 {
        usage();
    }
    let tmp = format!("{}/diagcompare-{}", std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into()), std::process::id());
    let load = |f: &str| {
        diagcmp::load(f, &tmp).unwrap_or_else(|e| {
            eprintln!("diagcompare: {e}");
            let _ = std::fs::remove_dir_all(&tmp);
            std::process::exit(1)
        })
    };
    let (a, b) = (load(&files[0]), load(&files[1]));
    let _ = std::fs::remove_dir_all(&tmp);
    let c = diagcmp::compare(&a, &b);
    if json {
        print!("{}", diagcmp::json(&a, &b, &c));
    } else {
        print!("{}", diagcmp::text(&a, &b, &c, all));
    }
}

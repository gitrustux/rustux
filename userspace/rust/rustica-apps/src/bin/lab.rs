// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! lab: FoxLabs' assistant from the command line (AI3, LB9 2026-12-11;
//! `man lab`, docs/LAB.md). It asks labd (/svc/lab), which holds the key.
//!
//!   lab [status]                    set up or not, model, what it may see, costs
//!   lab key                         read a key on stdin, check it, keep it (labd)
//!   lab forget                      forget the key
//!   lab on | off                    turn the assistant on or off
//!   lab allow KIND... | deny KIND...   hardware drivers logs source reports web project apps
//!   lab model NAME                  e.g. claude-sonnet-5-5
//!   lab budget month|project USD    the monthly budget, each project's
//!   lab usage                       costs this month, by project, the last requests
//!   lab project new NAME (--base DRIVER | --template T) [--device ADDR] [--goal TEXT]
//!   lab project list | show NAME | diff NAME | history NAME | undo NAME
//!   lab profile check FILE          a test profile checked (AI5)
//!   lab builder [set URL | forget]  the builder (AI6): its token on stdin
//!   lab build NAME                  build and test a project on the builder;
//!                                   kept in its results/build-N
//!   lab ask [-p LABEL] [-r REPORT.tar.gz]... [--sent DIR] TEXT
//!                                   one question; the tools it used, its answer,
//!                                   the cost; --sent DIR keeps every request
//!                                   and reply (NN-request.json, NN-response.json)
//!   lab ask --project NAME [--accept|--reject] TEXT
//!                                   Development mode: the model works in the
//!                                   project; each change it proposes is shown
//!                                   and asked about (--accept, --reject: all)

use rustica_apps::lab;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

fn die(m: &str) -> ! {
    eprintln!("lab: {m}");
    std::process::exit(1);
}

fn usage() -> ! {
    eprintln!("usage: lab [status] | key | forget | on | off | allow KIND... | deny KIND... | model NAME | budget month|project USD | usage | ask [-p LABEL] [-r REPORT]... [--sent DIR] [--project NAME [--accept|--reject]] TEXT | project new|list|show|diff|history|undo | profile check FILE | builder [set URL|forget] | build NAME");
    std::process::exit(2);
}

fn ok(r: Result<Value, String>) -> Value {
    r.unwrap_or_else(|e| die(&e))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("status");
    match cmd {
        "status" => {
            let v = ok(lab::simple("status", json!({})));
            if v["yours"] == json!(false) && v["admin"] != json!(true) {
                println!("{}", if v["set_up"] == json!(true) { format!("set up by {} (only they may use it)", v["owner"].as_str().unwrap_or("?")) } else { "not set up: lab key".to_string() });
                return;
            }
            println!("key:       {}", if v["key"] == json!(true) { format!("set (by {})", v["owner"].as_str().unwrap_or("?")) } else { "none".to_string() });
            println!("assistant: {}", if v["enabled"] == json!(true) { "on" } else { "off" });
            println!("provider:  {}", v["provider"].as_str().unwrap_or(""));
            println!("model:     {}", v["model"].as_str().unwrap_or(""));
            let c = &v["consents"];
            let yes: Vec<&str> = rustica_apps_kinds().iter().copied().filter(|k| c[*k] == json!(true)).collect();
            let no: Vec<&str> = rustica_apps_kinds().iter().copied().filter(|k| c[*k] != json!(true)).collect();
            println!("may see:   {}", if yes.is_empty() { "nothing yet".into() } else { yes.join(" ") });
            println!("may not:   {}", if no.is_empty() { "-".into() } else { no.join(" ") });
            println!("this month: ${:.4} of ${:.2}; each project up to ${:.2}", v["month_cost"].as_f64().unwrap_or(0.0), v["budget_month"].as_f64().unwrap_or(0.0), v["budget_project"].as_f64().unwrap_or(0.0));
        }
        "key" => {
            if atty() {
                eprint!("Your API key (it is not shown again): ");
            }
            let mut k = String::new();
            let _ = std::io::stdin().lock().read_line(&mut k);
            let v = ok(lab::simple("set_key", json!({"key": k.trim()})));
            println!("The key works and is kept by labd ({} models offered). The assistant is on; allow what it may see with lab allow.", v["models"].as_array().map(|a| a.len()).unwrap_or(0));
        }
        "forget" => {
            ok(lab::simple("forget_key", json!({})));
            println!("The key is forgotten.");
        }
        "on" | "off" => {
            ok(lab::simple("settings", json!({"enabled": cmd == "on"})));
            println!("The assistant is {cmd}.");
        }
        "allow" | "deny" => {
            if args.len() < 2 {
                usage();
            }
            let mut c = serde_json::Map::new();
            for k in &args[1..] {
                c.insert(k.clone(), json!(cmd == "allow"));
            }
            ok(lab::simple("settings", json!({"consents": c})));
            println!("{}: {}", if cmd == "allow" { "allowed" } else { "not allowed" }, args[1..].join(" "));
        }
        "model" => {
            let m = args.get(1).unwrap_or_else(|| usage());
            ok(lab::simple("settings", json!({"model": m})));
            println!("model: {m}");
        }
        "budget" => {
            let (Some(w), Some(n)) = (args.get(1), args.get(2).and_then(|x| x.trim_start_matches('$').parse::<f64>().ok())) else { usage() };
            let key = match w.as_str() {
                "month" => "budget_month",
                "project" => "budget_project",
                _ => usage(),
            };
            ok(lab::simple("settings", json!({key: n})));
            println!("{w} budget: ${n:.2}");
        }
        "usage" => {
            let v = ok(lab::simple("usage", json!({})));
            println!("{}: ${:.4} of ${:.2}", v["month"].as_str().unwrap_or(""), v["month_cost"].as_f64().unwrap_or(0.0), v["budget_month"].as_f64().unwrap_or(0.0));
            if let Some(p) = v["projects"].as_object() {
                for (k, c) in p {
                    println!("  {k}: ${:.4} (all time)", c.as_f64().unwrap_or(0.0));
                }
            }
            for r in v["recent"].as_array().cloned().unwrap_or_default() {
                println!(
                    "  {}  {}  {}  in {} out {} cache {}+{}  ${:.4}",
                    r["time"].as_i64().unwrap_or(0),
                    r["project"].as_str().unwrap_or(""),
                    r["model"].as_str().unwrap_or(""),
                    r["input"],
                    r["output"],
                    r["cache_write"],
                    r["cache_read"],
                    r["cost"].as_f64().unwrap_or(0.0)
                );
            }
        }
        "ask" => {
            let mut project = "command line".to_string();
            let mut reports = Vec::new();
            let mut sent: Option<String> = None;
            let mut proj: Option<rustica_apps::project::Project> = None;
            let mut answer: Option<bool> = None;
            let mut text = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "-p" | "--label" => {
                        i += 1;
                        project = args.get(i).cloned().unwrap_or_else(|| usage());
                    }
                    "-r" | "--report" => {
                        i += 1;
                        let p = args.get(i).cloned().unwrap_or_else(|| usage());
                        let (name, files) = lab::report_files(&p).unwrap_or_else(|e| die(&e));
                        reports.push(json!({"name": name, "files": files}));
                    }
                    "--project" => {
                        i += 1;
                        proj = Some(rustica_apps::project::Project::open(args.get(i).map(|s| s.as_str()).unwrap_or("")).unwrap_or_else(|e| die(&e)));
                    }
                    "--accept" => answer = Some(true),
                    "--reject" => answer = Some(false),
                    "--sent" => {
                        i += 1;
                        sent = Some(args.get(i).cloned().unwrap_or_else(|| usage()));
                    }
                    a => text.push(a.to_string()),
                }
                i += 1;
            }
            if text.is_empty() {
                usage();
            }
            let mut req = json!({"op": "ask", "project": project, "reports": reports, "messages": [{"role": "user", "content": text.join(" ")}]});
            if let Some(p) = &proj {
                req["project"] = json!(p.name);
                req["mode"] = json!("development");
                req["project_info"] = json!({"name": p.name, "toml": p.toml()});
            }
            let tool = proj.clone().map(|p| {
                move |e: &Value| {
                    lab::run_project_tool(&p, e, |c, t, reason| {
                        println!("[change] {t} {}: {reason}\n{}", c.path, c.diff);
                        let yes = answer.unwrap_or_else(|| {
                            eprint!("Make this change? [y/N] ");
                            let mut l = String::new();
                            let _ = std::io::stdin().lock().read_line(&mut l);
                            l.trim().eq_ignore_ascii_case("y")
                        });
                        println!("[change] {}", if yes { "accepted" } else { "rejected" });
                        (yes, if yes { String::new() } else { "not this way".into() })
                    })
                }
            });
            let r = lab::call_with(&req, |e| match e["event"].as_str() {
                Some("tool") => println!("[tool] {}({}){}", e["name"].as_str().unwrap_or(""), e["input"], if e["error"] == json!(true) { " - refused or failed" } else { "" }),
                Some("budget") => println!("[budget] the {} budget is reached: ${:.4} of ${:.2}", e["which"].as_str().unwrap_or(""), e["spent"].as_f64().unwrap_or(0.0), e["budget"].as_f64().unwrap_or(0.0)),
                Some("text") => println!("{}", e["text"].as_str().unwrap_or("")),
                _ => {}
            }, tool);
            let v = match r {
                Ok(v) => v,
                Err((e, v)) => {
                    keep_sent(&sent, &v);
                    die(&e)
                }
            };
            keep_sent(&sent, &v);
            println!(
                "[done] {} request(s), ${:.4}; this month ${:.4}, this project ${:.4}; stop: {}",
                v["exchanges"].as_array().map(|a| a.len()).unwrap_or(0),
                v["cost"].as_f64().unwrap_or(0.0),
                v["month_cost"].as_f64().unwrap_or(0.0),
                v["project_cost"].as_f64().unwrap_or(0.0),
                v["stop"].as_str().unwrap_or("")
            );
        }
        "project" => project_cmd(&args[1..]),
        "builder" => match args.get(1).map(|s| s.as_str()) {
            None => {
                let v = ok(lab::simple("status", json!({})));
                println!("builder: {}", v["builder"].as_str().unwrap_or("none (lab builder set URL)"));
            }
            Some("set") => {
                let url = args.get(2).cloned().unwrap_or_else(|| usage());
                if atty() {
                    eprint!("The builder's token (labbuildd.py token new NAME on the server): ");
                }
                let mut t = String::new();
                let _ = std::io::stdin().lock().read_line(&mut t);
                let v = ok(lab::simple("builder_set", json!({"url": url, "token": t.trim()})));
                println!("The builder answers; its SDKs: {}", v["sdks"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ")).unwrap_or_default());
            }
            Some("forget") => {
                ok(lab::simple("builder_forget", json!({})));
                println!("The builder is forgotten.");
            }
            _ => usage(),
        },
        "build" => {
            let p = rustica_apps::project::Project::open(args.get(1).map(|s| s.as_str()).unwrap_or("")).unwrap_or_else(|e| die(&e));
            match lab::build_project(&p, |s| println!("[build] {s}")) {
                Err(e) => die(&e),
                Ok((dir, r)) => {
                    let log = std::fs::read_to_string(format!("{dir}/build.log")).unwrap_or_default();
                    println!("{}", lab::build_summary(&r, &log));
                    println!("[build] kept in {dir}{}", if std::path::Path::new(&format!("{dir}/candidate.sig")).exists() { " (the candidate signed with this computer's lab key)" } else { "" });
                    if r["built"] != json!(true) || r["test"]["failed"].as_u64().unwrap_or(0) > 0 {
                        std::process::exit(1);
                    }
                }
            }
        }
        "profile" => {
            let (Some(c), Some(f)) = (args.get(1), args.get(2)) else { usage() };
            if c != "check" {
                usage();
            }
            let t = std::fs::read_to_string(f).unwrap_or_else(|e| die(&format!("{f}: {e}")));
            let (bad, summary) = rustica_apps::project::check_profile(&t);
            if bad.is_empty() {
                println!("{f}: good ({summary})");
            } else {
                for b in &bad {
                    println!("{f}: {b}");
                }
                std::process::exit(1);
            }
        }
        "--help" | "-h" | "help" => usage(),
        _ => usage(),
    }
}

fn keep_sent(dir: &Option<String>, v: &Value) {
    let Some(d) = dir else { return };
    let _ = std::fs::create_dir_all(d);
    for (k, x) in v["exchanges"].as_array().cloned().unwrap_or_default().iter().enumerate() {
        let _ = std::fs::write(format!("{d}/{:02}-request.json", k + 1), serde_json::to_string_pretty(&x["request"]).unwrap_or_default());
        let _ = std::fs::write(format!("{d}/{:02}-response.json", k + 1), serde_json::to_string_pretty(&x["response"]).unwrap_or_default());
    }
    let _ = std::io::stdout().flush();
}

fn rustica_apps_kinds() -> [&'static str; 8] {
    ["hardware", "drivers", "logs", "source", "reports", "web", "project", "apps"]
}

fn project_cmd(args: &[String]) {
    use rustica_apps::project::{self, Project};
    let sub = args.first().map(|s| s.as_str()).unwrap_or("list");
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned().unwrap_or_default();
    let open = || Project::open(args.get(1).map(|s| s.as_str()).unwrap_or("")).unwrap_or_else(|e| die(&e));
    match sub {
        "list" => {
            for n in project::list() {
                let p = Project::open(&n).ok();
                println!("{n}\t{}", p.map(|p| format!("{} {} {}", if p.base.is_empty() { &p.template } else { &p.base }, p.device, p.goal)).unwrap_or_default());
            }
        }
        "new" => {
            let name = args.get(1).cloned().unwrap_or_else(|| usage());
            let p = Project::create(&name, &opt("--base"), &opt("--template"), &opt("--device"), &opt("--goal")).unwrap_or_else(|e| die(&e));
            println!("project {} made in {} ({}, {})", p.name, p.dir.display(), if p.base.is_empty() { format!("template {}", p.template) } else { format!("from {}", p.base) }, p.language);
        }
        "show" => {
            let p = open();
            print!("{}", p.toml());
            println!("files:\n{}", p.list_files("").unwrap_or_default());
        }
        "diff" => print!("{}", open().diff_base()),
        "history" => {
            for (n, state, tool, path, reason) in open().history() {
                println!("{n:4}  {state:9} {tool:10} {path}  {reason}");
            }
        }
        "undo" => println!("{}", open().undo().unwrap_or_else(|e| die(&e))),
        _ => usage(),
    }
}

fn atty() -> bool {
    extern "C" {
        fn isatty(fd: i32) -> i32;
    }
    unsafe { isatty(0) == 1 }
}

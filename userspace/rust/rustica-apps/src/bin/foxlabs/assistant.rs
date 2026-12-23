// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! FoxLabs' Assistant tab (AI4, LB9 2026-12-11, docs/LAB.md): the
//! diagnostic assistant, read only. labd (/svc/lab) holds the key and runs
//! the model's tools; this tab sets it up (the user's own key, what it may
//! see, budgets), holds the conversation and keeps it in
//! ~/Lab/conversations/ID/ (chat.json; sent/NN-request.json and
//! NN-response.json: exactly what went to the provider and came back).

use super::{home, wrapped};
use rustica_apps::{diag, lab};
use rustica_ui::{Control, Ui};
use serde_json::{json, Value};
use rustica_apps::project::{Change, Project};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// What the Assistant asks of the rest of FoxLabs
pub enum Action {
    None,
    /// A guided start: make this topic's report (diag::TOPICS index), have
    /// it reviewed, then come back with it attached and this question
    MakeReport(usize, String),
}

pub struct Chat {
    pub dir: String,
    pub messages: Vec<Value>,
    pub reports: Vec<String>,
    pub cost: f64,
    pub sent: usize,
    pub title: String,
}

impl Chat {
    fn new() -> Chat {
        Chat { dir: String::new(), messages: Vec::new(), reports: Vec::new(), cost: 0.0, sent: 0, title: String::new() }
    }

    fn id(&self) -> String {
        self.dir.rsplit('/').next().unwrap_or("").to_string()
    }

    fn ensure_dir(&mut self, base: &str) {
        if !self.dir.is_empty() {
            return;
        }
        let tm = rustica_ui::clock::local(rustica_ui::clock::now());
        let base = base.to_string();
        let _ = std::fs::create_dir_all(&base);
        diag::set_mode(&format!("{}/Lab", home()), 0o700);
        for n in 1..1000 {
            let d = format!("{base}/{}{:02}{:02}-{:02}{:02}-{n}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min);
            if std::fs::create_dir(&d).is_ok() {
                self.dir = d;
                return;
            }
        }
    }

    fn save(&self) {
        if self.dir.is_empty() {
            return;
        }
        let v = json!({"title": self.title, "messages": self.messages, "reports": self.reports, "cost": self.cost, "sent": self.sent});
        let _ = std::fs::write(format!("{}/chat.json", self.dir), serde_json::to_string_pretty(&v).unwrap_or_default());
    }

    fn load(dir: &str) -> Option<Chat> {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/chat.json")).ok()?).ok()?;
        Some(Chat {
            dir: dir.to_string(),
            messages: v["messages"].as_array().cloned().unwrap_or_default(),
            reports: v["reports"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
            cost: v["cost"].as_f64().unwrap_or(0.0),
            sent: v["sent"].as_u64().unwrap_or(0) as usize,
            title: v["title"].as_str().unwrap_or("").to_string(),
        })
    }

    /// The conversation as Markdown (a note)
    fn markdown(&self) -> String {
        let mut out = format!("# {}\n\nA conversation with FoxLabs' assistant ({}).\n\n", if self.title.is_empty() { "FoxLabs" } else { &self.title }, self.id());
        if !self.reports.is_empty() {
            out.push_str(&format!("Reports attached: {}\n\n", self.reports.iter().map(|r| r.rsplit('/').next().unwrap_or(r)).collect::<Vec<_>>().join(", ")));
        }
        for item in transcript(&self.messages) {
            match item {
                Item::You(t) => out.push_str(&format!("## You\n\n{t}\n\n")),
                Item::Said(t) => out.push_str(&format!("{t}\n\n")),
                Item::Looked(t) => out.push_str(&format!("- *looked at {t}*\n")),
            }
        }
        out.push_str(&format!("\nCost: ${:.4}\n", self.cost));
        out
    }
}

enum Item {
    You(String),
    Said(String),
    Looked(String),
}

fn tool_label(name: &str, i: &Value) -> String {
    let s = |k: &str| i[k].as_str().unwrap_or("").to_string();
    match name {
        "hw_inventory" => "the hardware inventory".into(),
        "hw_device" => format!("the device {}", s("where")),
        "hwdb" => format!("the hardware database for “{}”", s("query")),
        "hw_events" => "the hardware events".into(),
        "driver_state" if s("where").is_empty() => "the drivers' states".into(),
        "driver_state" => format!("the driver of {}", s("where")),
        "logs" => {
            let mut t = if i["kernel"] == json!(true) { "the kernel's lines".to_string() } else { "the system log".to_string() };
            for (k, w) in [("unit", "of"), ("grep", "with"), ("since", "since")] {
                if !s(k).is_empty() {
                    t.push_str(&format!(" {w} “{}”", s(k)));
                }
            }
            t
        }
        "list_source" => "the list of source files".into(),
        "read_source" => format!("{}{}", s("path"), i["from_line"].as_i64().map(|f| format!(" from line {f}")).unwrap_or_default()),
        "search_source" => format!("the source for “{}”", s("pattern")),
        "read_report" if s("file").is_empty() => format!("the report {}", s("report")),
        "read_report" => format!("{} in the report", s("file")),
        "web_search" => format!("the web for “{}”", s("query")),
        "list_files" => "the project's files".into(),
        "read_file" => format!("{}{}", s("path"), i["from_line"].as_i64().map(|f| format!(" from line {f}")).unwrap_or_default()),
        "search_files" => format!("the project for “{}”", s("pattern")),
        "diff_base" => "the changes so far".into(),
        "edit_file" | "write_file" => format!("a change to {}", s("path")),
        "build" => "a build of the project, tested in QEMU (a few minutes)".into(),
        n => n.to_string(),
    }
}

/// Markdown made plain for the window: no ** or #, `code` kept
fn plain(t: &str) -> String {
    t.lines().map(|l| l.trim_start_matches('#').trim_start_matches(' ').replace("**", "")).collect::<Vec<_>>().join("\n")
}

fn transcript(msgs: &[Value]) -> Vec<Item> {
    let mut out = Vec::new();
    for m in msgs {
        let blocks: Vec<Value> = match &m["content"] {
            Value::String(s) => vec![json!({"type": "text", "text": s})],
            Value::Array(a) => a.clone(),
            _ => vec![],
        };
        for b in blocks {
            match (m["role"].as_str(), b["type"].as_str()) {
                (Some("user"), Some("text")) => out.push(Item::You(b["text"].as_str().unwrap_or("").to_string())),
                (Some("assistant"), Some("text")) => out.push(Item::Said(plain(b["text"].as_str().unwrap_or("")))),
                (Some("assistant"), Some("tool_use")) | (Some("assistant"), Some("server_tool_use")) => out.push(Item::Looked(tool_label(b["name"].as_str().unwrap_or(""), &b["input"]))),
                _ => {}
            }
        }
    }
    out
}

type Job = Arc<Mutex<Option<(Vec<String>, Option<Result<Value, (String, Value)>>)>>>;

/// A proposed change and the user's answer (the ask's thread waits on it)
#[derive(Default)]
struct Pending {
    change: Option<(Change, String, String)>,
    answer: Option<(bool, String)>,
    /// "Make the rest without asking", for this question
    accept_rest: bool,
}

type Review = Arc<(Mutex<Pending>, Condvar)>;

pub struct Assistant {
    status: Value,
    status_err: String,
    status_at: Option<Instant>,
    key: String,
    note: String,
    pub chat: Chat,
    pub input: String,
    job: Job,
    job_kind: &'static str,
    settings_open: bool,
    consents: Vec<(String, String, bool)>,
    model: String,
    budget_m: String,
    budget_p: String,
    confirm_forget: bool,
    pick_report: Vec<String>,
    pick_chat: Vec<String>,
    /// frames left to keep the conversation scrolled to its end
    to_end: u8,
    /// Development mode (AI5): the project worked on
    pub project: Option<Project>,
    /// a change the model proposes, waiting for the user's answer
    review: Review,
    reject_note: String,
    seen: usize,
}

pub const GUIDED: [(&str, Option<usize>, &str); 6] = [
    ("Sound", Some(1), "Diagnose my sound. What I notice: "),
    ("Network", Some(2), "Diagnose my network. What I notice: "),
    ("USB", Some(3), "Diagnose my USB devices. What I notice: "),
    ("Display", Some(4), "Diagnose my display. What I notice: "),
    ("Devices without a driver", None, "Which of my devices have no driver, or only part of one? For each: what it is, why it is not supported yet, and what supporting it would take."),
    ("A crash", None, "Explain this crash: what happened, the likely cause, and what I can do."),
];

impl Assistant {
    pub fn new() -> Assistant {
        Assistant {
            status: Value::Null,
            status_err: String::new(),
            status_at: None,
            key: String::new(),
            note: String::new(),
            chat: Chat::new(),
            input: String::new(),
            job: Arc::new(Mutex::new(None)),
            job_kind: "",
            settings_open: false,
            consents: Vec::new(),
            model: String::new(),
            budget_m: String::new(),
            budget_p: String::new(),
            confirm_forget: false,
            pick_report: Vec::new(),
            pick_chat: Vec::new(),
            to_end: 0,
            project: None,
            review: Arc::new((Mutex::new(Pending::default()), Condvar::new())),
            reject_note: String::new(),
            seen: 0,
        }
    }

    pub fn refresh(&mut self) {
        match lab::simple("status", json!({})) {
            Ok(v) => {
                self.status = v;
                self.status_err.clear();
            }
            Err(e) => {
                self.status = Value::Null;
                self.status_err = e;
            }
        }
        self.status_at = Some(Instant::now());
    }

    /// The report a conversation is added to: the last one attached to it
    /// whose folder is there, else the newest report in ~/Diagnostics
    fn report_to_add_to(&self) -> Option<String> {
        let folder = |p: &str| p.trim_end_matches(".tar.gz").trim_end_matches('/').to_string();
        for r in self.chat.reports.iter().rev() {
            let d = folder(r);
            if std::path::Path::new(&format!("{d}/manifest.json")).exists() {
                return Some(d);
            }
        }
        let base = format!("{}/Diagnostics", home());
        let mut v: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(&base)
            .ok()?
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("rustica-diag-") && e.path().join("manifest.json").exists())
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path().to_string_lossy().to_string())))
            .collect();
        v.sort();
        v.pop().map(|(_, d)| d)
    }

    pub fn attach(&mut self, path: &str) {
        if !self.chat.reports.iter().any(|r| r == path) {
            self.chat.reports.push(path.to_string());
            println!("foxlabs: assistant: {} attached", path.rsplit('/').next().unwrap_or(path));
        }
    }

    fn allowed(&self, kind: &str) -> bool {
        self.status["consents"][kind] == json!(true)
    }

    fn busy(&self) -> bool {
        self.job.lock().unwrap().is_some()
    }

    fn start(&mut self, kind: &'static str, req: Value, reports: Vec<String>) {
        let slot = self.job.clone();
        let project = if kind == "ask" { self.project.clone() } else { None };
        let review = self.review.clone();
        {
            let mut g = review.0.lock().unwrap();
            *g = Pending::default();
        }
        *slot.lock().unwrap() = Some((Vec::new(), None));
        self.job_kind = kind;
        std::thread::spawn(move || {
            let mut req = req;
            let mut atts = Vec::new();
            for r in &reports {
                match lab::report_files(r) {
                    Ok((name, files)) => atts.push(json!({"name": name, "files": files})),
                    Err(e) => {
                        slot.lock().unwrap().as_mut().unwrap().1 = Some(Err((format!("the report could not be read: {e}"), Value::Null)));
                        return;
                    }
                }
            }
            if !atts.is_empty() {
                req["reports"] = json!(atts);
            }
            let s2 = slot.clone();
            let s3 = slot.clone();
            let tool = project.map(|p| {
                move |e: &Value| {
                    lab::run_project_tool(&p, e, |c, t, reason| {
                        let (m, cv) = &*review;
                        let mut g = m.lock().unwrap();
                        if g.accept_rest {
                            return (true, String::new());
                        }
                        g.answer = None;
                        g.change = Some((c.clone(), t.to_string(), reason.to_string()));
                        if let Some(j) = s3.lock().unwrap().as_mut() {
                            j.0.push(format!("Proposed: {t} {} (waiting for you)", c.path));
                        }
                        while g.answer.is_none() {
                            g = cv.wait(g).unwrap();
                        }
                        g.change = None;
                        g.answer.take().unwrap_or((false, String::new()))
                    })
                }
            });
            let r = lab::call_with(&req, move |e| {
                let line = match e["event"].as_str() {
                    Some("request") => format!("Asking the model (request {})…", e["n"]),
                    Some("tool") => format!("Looking at {}{}", tool_label(e["name"].as_str().unwrap_or(""), &e["input"]), if e["error"] == json!(true) { " (refused or failed)" } else { "" }),
                    Some("budget") => format!("Stopped: the {} budget (${:.2}) is reached", e["which"].as_str().unwrap_or(""), e["budget"].as_f64().unwrap_or(0.0)),
                    Some("cost") => format!("  ${:.4} so far", e["total"].as_f64().unwrap_or(0.0)),
                    _ => return,
                };
                if let Some(j) = s2.lock().unwrap().as_mut() {
                    j.0.push(line);
                }
            }, tool);
            if let Some(j) = slot.lock().unwrap().as_mut() {
                j.1 = Some(r);
            }
        });
    }

    pub fn ask(&mut self) {
        let q = self.input.trim().to_string();
        if q.is_empty() || self.busy() {
            return;
        }
        let base = match &self.project {
            Some(p) => p.dir.join("conversations").display().to_string(),
            None => format!("{}/Lab/conversations", home()),
        };
        self.chat.ensure_dir(&base);
        if self.chat.title.is_empty() {
            self.chat.title = q.lines().next().unwrap_or("").chars().take(60).collect();
        }
        self.chat.messages.push(json!({"role": "user", "content": q}));
        self.chat.save();
        self.input.clear();
        self.note.clear();
        println!("foxlabs: assistant: asked ({} messages, {} reports)", self.chat.messages.len(), self.chat.reports.len());
        let mut req = json!({"op": "ask", "project": self.chat.id(), "messages": self.chat.messages});
        if let Some(p) = &self.project {
            // Development mode: the project's tools, run here; its budget the project's
            req["project"] = json!(format!("project {}", p.name));
            req["mode"] = json!("development");
            req["project_info"] = json!({"name": p.name, "toml": p.toml()});
        }
        let reports = self.chat.reports.clone();
        self.start("ask", req, reports);
    }

    /// A finished job taken in
    fn collect(&mut self) {
        let done = {
            let mut j = self.job.lock().unwrap();
            if j.as_ref().is_some_and(|x| x.1.is_some()) {
                j.take().and_then(|x| x.1)
            } else {
                None
            }
        };
        let Some(r) = done else { return };
        match (self.job_kind, r) {
            ("key", Ok(v)) => {
                self.note = format!("The key works ({} models offered) and labd keeps it. Now choose what the assistant may see.", v["models"].as_array().map(|a| a.len()).unwrap_or(0));
                println!("foxlabs: assistant: key accepted");
                self.refresh();
                self.open_settings();
            }
            ("key", Err((e, _))) => {
                self.note = format!("Not kept: {e}");
                println!("foxlabs: assistant: key refused");
            }
            (_, r) => {
                let (v, err) = match r {
                    Ok(v) => (v, None),
                    Err((e, v)) => (v, Some(e)),
                };
                let new: Vec<Value> = v["messages"].as_array().cloned().unwrap_or_default();
                if let Some(e) = &err {
                    if new.is_empty() {
                        // nothing came back: the question goes back to the field
                        if let Some(q) = self.chat.messages.pop() {
                            self.input = q["content"].as_str().unwrap_or("").to_string();
                        }
                    }
                    self.note = format!("Not answered: {e}");
                    println!("foxlabs: assistant: error: {e}");
                }
                self.chat.messages.extend(new);
                self.chat.cost += v["cost"].as_f64().unwrap_or(0.0);
                let sent = format!("{}/sent", self.chat.dir);
                let ex = v["exchanges"].as_array().cloned().unwrap_or_default();
                if !ex.is_empty() {
                    let _ = std::fs::create_dir_all(&sent);
                }
                for x in &ex {
                    self.chat.sent += 1;
                    let _ = std::fs::write(format!("{sent}/{:02}-request.json", self.chat.sent), serde_json::to_string_pretty(&x["request"]).unwrap_or_default());
                    let _ = std::fs::write(format!("{sent}/{:02}-response.json", self.chat.sent), serde_json::to_string_pretty(&x["response"]).unwrap_or_default());
                }
                self.chat.save();
                if err.is_none() {
                    let stop = v["stop"].as_str().unwrap_or("");
                    self.note = match stop {
                        "budget" => "Stopped: a budget is reached (Settings).".to_string(),
                        "rounds" => "The assistant used its tools ten times without finishing; ask it to go on, or narrow the question.".to_string(),
                        "max_tokens" => "The answer was cut at its length limit; ask it to go on.".to_string(),
                        _ => String::new(),
                    };
                    println!("foxlabs: assistant: answered ({} requests, ${:.4}, {stop})", ex.len(), v["cost"].as_f64().unwrap_or(0.0));
                }
                self.refresh();
            }
        }
    }

    fn open_settings(&mut self) {
        let s = &self.status;
        self.consents = s["kinds"]
            .as_array()
            .map(|a| a.iter().map(|k| (k["kind"].as_str().unwrap_or("").to_string(), k["label"].as_str().unwrap_or("").to_string(), s["consents"][k["kind"].as_str().unwrap_or("")] == json!(true))).collect())
            .unwrap_or_default();
        self.model = s["model"].as_str().unwrap_or("").to_string();
        self.budget_m = format!("{:.2}", s["budget_month"].as_f64().unwrap_or(5.0));
        self.budget_p = format!("{:.2}", s["budget_project"].as_f64().unwrap_or(2.0));
        self.settings_open = true;
    }

    fn save_settings(&mut self) {
        let mut c = serde_json::Map::new();
        for (k, _, on) in &self.consents {
            c.insert(k.clone(), json!(*on));
        }
        let (Ok(bm), Ok(bp)) = (self.budget_m.trim().trim_start_matches('$').parse::<f64>(), self.budget_p.trim().trim_start_matches('$').parse::<f64>()) else {
            self.note = "A budget is a number of dollars, like 5 or 2.50".into();
            return;
        };
        match lab::simple("settings", json!({"consents": c, "model": self.model.trim(), "budget_month": bm, "budget_project": bp})) {
            Ok(_) => {
                self.note = "Saved.".into();
                self.settings_open = false;
                println!("foxlabs: assistant: settings saved ({})", self.consents.iter().filter(|x| x.2).map(|x| x.0.as_str()).collect::<Vec<_>>().join(" "));
                self.refresh();
            }
            Err(e) => self.note = format!("Not saved: {e}"),
        }
    }

    // ---- the tab ----

    pub fn ui(&mut self, ui: &mut Ui, ctl: &mut Control) -> Action {
        let w = ui.available_width() - ui.u(8.0);
        self.collect();
        if self.status_at.is_none() || self.status_at.is_some_and(|t| t.elapsed() > Duration::from_secs(30)) {
            self.refresh();
        }
        if self.busy() {
            ctl.wake_after = Some(Duration::from_millis(300));
        }
        if !self.status_err.is_empty() {
            ui.heading("The assistant");
            wrapped(ui, &format!("The AI service is not available: {}.", self.status_err), w, false);
            if ui.button("Try again") {
                self.refresh();
            }
            return Action::None;
        }
        if self.status["yours"] != json!(true) && self.status["set_up"] == json!(true) {
            ui.heading("The assistant");
            wrapped(ui, &format!("The assistant on this computer is set up by {}, with their own key; only they can use it.{}", self.status["owner"].as_str().unwrap_or("another user"), if self.status["admin"] == json!(true) { " As an administrator you may forget their key (lab forget)." } else { "" }), w, true);
            return Action::None;
        }
        if self.status["key"] != json!(true) {
            self.setup(ui, w);
            return Action::None;
        }
        if self.settings_open {
            ui.scroll_page("asettings", 0.0, |ui| self.settings_ui(ui, w));
            return Action::None;
        }
        self.conversation(ui, ctl, w)
    }

    fn setup(&mut self, ui: &mut Ui, w: f32) {
        ui.heading("The assistant (off)");
        wrapped(
            ui,
            "FoxLabs' assistant explains what goes wrong with your hardware and drivers: it looks at the devices, the drivers' states and lines, the system log, Rustica's own driver source and the reports you attach, and names the evidence for what it says. It only reads; it cannot change, install or send anything.",
            w,
            false,
        );
        ui.space(4.0);
        wrapped(
            ui,
            "It uses your own account with an AI provider (Anthropic's Claude): you pay for what you ask, by the provider's prices, and you set a budget. Only labd, a service of its own, keeps your key; no app or other user can read it. What the model may see is your choice, kind by kind, and nothing is sent unless you ask a question. Create a key at console.anthropic.com (API keys).",
            w,
            true,
        );
        ui.space(8.0);
        let busy = self.busy();
        // (on two lines where the window is narrow: G4's check)
        ui.wrap_row(|ui| {
            ui.label("Your API key");
            let fw = ui.u(320.0);
            let (_, enter) = ui.password_field("labkey", &mut self.key, fw);
            if (ui.primary_button(if busy { "Checking…" } else { "Check it and turn the assistant on" }) || enter) && !busy && !self.key.trim().is_empty() {
                let k = std::mem::take(&mut self.key);
                self.note = String::new();
                println!("foxlabs: assistant: checking a key");
                self.start("key", json!({"op": "set_key", "key": k.trim()}), vec![]);
            }
        });
        if !self.note.is_empty() {
            wrapped(ui, &self.note, w, true);
        }
    }

    fn settings_ui(&mut self, ui: &mut Ui, w: f32) {
        ui.heading("What the assistant may see");
        wrapped(ui, "Each kind is sent to the provider only when the model asks for it while answering your question. What comes from the system (not the source) passes through the reports' redaction: user and host names, MAC and public IP addresses and e-mail addresses are replaced.", w, true);
        for (kind, label, on) in self.consents.iter_mut() {
            let l = match kind.as_str() {
                "hardware" => "The hardware: devices, their IDs, the hardware database".to_string(),
                "drivers" => "The drivers: their states, last lines, the hardware events".to_string(),
                "logs" => "The system log".to_string(),
                "source" => "Rustica's driver source and documentation (public)".to_string(),
                "reports" => "Diagnostic reports I attach (each reviewed first)".to_string(),
                "web" => "Web searches by the model (they cost extra: $10 per 1,000)".to_string(),
                "project" => "The files of a project I work on (Development mode; each change asked first)".to_string(),
                "apps" => "Questions from apps I allow (System Monitor's Explain): only the text they send, no tools".to_string(),
                _ => label.clone(),
            };
            ui.checkbox(on, &l);
        }
        ui.space(6.0);
        ui.heading("Model and budgets");
        let fw = ui.u(220.0);
        ui.row(|ui| {
            ui.label("Model");
            ui.text_field("amodel", &mut self.model, fw);
            ui.dim_label("claude-sonnet-5-5 (default), claude-opus-5-5, claude-haiku-5-5");
        });
        let nw = ui.u(80.0);
        ui.row(|ui| {
            ui.label("Each month, at most $");
            ui.text_field("abm", &mut self.budget_m, nw);
            ui.label("  each conversation, at most $");
            ui.text_field("abp", &mut self.budget_p, nw);
        });
        ui.dim_label(&format!("This month so far: ${:.4}. Prices are the provider's list prices per million tokens (lab usage shows each request).", self.status["month_cost"].as_f64().unwrap_or(0.0)));
        ui.space(6.0);
        ui.row(|ui| {
            if ui.primary_button("Save") {
                self.save_settings();
            }
            if ui.button("Cancel") {
                self.settings_open = false;
            }
            let on = self.status["enabled"] == json!(true);
            if ui.button(if on { "Turn the assistant off" } else { "Turn the assistant on" }) {
                match lab::simple("settings", json!({"enabled": !on})) {
                    Ok(_) => println!("foxlabs: assistant: turned {}", if on { "off" } else { "on" }),
                    Err(e) => self.note = e,
                }
                self.refresh();
            }
            if ui.button("Forget the key…") {
                self.confirm_forget = true;
            }
        });
        if !self.note.is_empty() {
            wrapped(ui, &self.note, w, true);
        }
        if self.confirm_forget {
            match ui.dialog("Forget the key?", "labd deletes your key. The assistant is off until a key is entered again;\nyour conversations stay in ~/Lab.", &["Forget it", "Cancel"]) {
                Some(0) => {
                    self.confirm_forget = false;
                    match lab::simple("forget_key", json!({})) {
                        Ok(_) => {
                            self.note = "The key is forgotten.".into();
                            println!("foxlabs: assistant: key forgotten");
                            self.settings_open = false;
                        }
                        Err(e) => self.note = e,
                    }
                    self.refresh();
                }
                Some(_) => self.confirm_forget = false,
                None => {}
            }
        }
    }

    /// Development mode on a project (from the Projects tab), or back to Diagnostic
    pub fn set_project(&mut self, p: Option<Project>) {
        if self.busy() {
            return;
        }
        if p.as_ref().map(|x| &x.name) != self.project.as_ref().map(|x| &x.name) {
            self.chat = Chat::new();
        }
        println!("foxlabs: assistant: {}", p.as_ref().map(|x| format!("development mode on {}", x.name)).unwrap_or_else(|| "diagnostic mode".into()));
        if let Some(x) = &p {
            if self.input.is_empty() && !x.goal.is_empty() {
                self.input = format!("Our goal: {}.\nLook at the device and the driver, tell me what you think is wrong,\nthen propose the first change.", x.goal);
            }
        }
        self.project = p;
    }

    /// The change waiting for an answer: the diff, the reason, the buttons
    fn review_ui(&mut self, ui: &mut Ui, w: f32, h: f32) -> bool {
        let pending = {
            let g = self.review.0.lock().unwrap();
            g.change.as_ref().map(|(c, t, r)| (c.clone(), t.clone(), r.clone()))
        };
        let Some((c, t, reason)) = pending else { return false };
        ui.heading(&format!("The assistant proposes a change to {}", c.path));
        wrapped(ui, &format!("Why: {reason}"), w, false);
        let lines: Vec<String> = c.diff.lines().map(String::from).collect();
        let dw = w - ui.u(16.0);
        ui.scroll_area("adiff", h.max(ui.u(100.0)), |ui| {
            for l in &lines {
                ui.diff_line(l, dw);
            }
        });
        let nw = w - ui.u(480.0);
        let mut answer: Option<(bool, String, bool)> = None;
        ui.row(|ui| {
            if ui.primary_button("Make this change") {
                answer = Some((true, String::new(), false));
            }
            if ui.button("Make the rest without asking") {
                answer = Some((true, String::new(), true));
            }
            if ui.button("Don't") {
                answer = Some((false, self.reject_note.trim().to_string(), false));
            }
            ui.text_field("anote", &mut self.reject_note, nw.max(ui.u(120.0)));
        });
        ui.dim_label("A note for the assistant when you say no (optional): what to do instead.");
        if let Some((yes, note, rest)) = answer {
            println!("foxlabs: assistant: change to {} {} ({t})", c.path, if yes { "accepted" } else { "rejected" });
            let (m, cv) = &*self.review;
            let mut g = m.lock().unwrap();
            g.accept_rest |= rest;
            g.answer = Some((yes, if yes { String::new() } else if note.is_empty() { "the user said no".into() } else { note }));
            cv.notify_all();
            self.reject_note.clear();
        }
        true
    }

    fn conversation(&mut self, ui: &mut Ui, ctl: &mut Control, w: f32) -> Action {
        let mut action = Action::None;
        let on = self.status["enabled"] == json!(true);
        if let Some(p) = self.project.clone() {
            ui.row(|ui| {
                ui.label(&format!("Development mode: project {} ({}{})", p.name, if p.base.is_empty() { format!("template {}", p.template) } else { format!("from {}", p.base) }, if p.device.is_empty() { String::new() } else { format!(", {}", p.device) }));
                if !self.busy() && ui.button("Leave the project") {
                    self.set_project(None);
                }
            });
            if self.status["consents"]["project"] != json!(true) {
                ui.dim_label("Allow \"The files of a project I work on\" in Settings to work on it.");
            }
        }
        ui.row(|ui| {
            ui.label(&format!(
                "{}  ·  {}  ·  this month ${:.2} of ${:.2}",
                if on { "On" } else { "Off" },
                self.status["model"].as_str().unwrap_or(""),
                self.status["month_cost"].as_f64().unwrap_or(0.0),
                self.status["budget_month"].as_f64().unwrap_or(0.0)
            ));
            if ui.button("New conversation") && !self.busy() {
                self.chat = Chat::new();
                self.note.clear();
                println!("foxlabs: assistant: new conversation");
            }
            let bw = ui.icon_button_width(false, "Earlier…");
            let r = ui.button_ex("aearlier", "Earlier…", bw, false, false);
            if r.clicked {
                let base = match &self.project {
                    Some(p) => p.dir.join("conversations").display().to_string(),
                    None => format!("{}/Lab/conversations", home()),
                };
                let mut ds: Vec<String> = std::fs::read_dir(&base).map(|r| r.flatten().map(|e| e.path().display().to_string()).collect()).unwrap_or_default();
                ds.sort();
                ds.reverse();
                ds.truncate(20);
                self.pick_chat = ds.clone();
                let labels: Vec<String> = ds.iter().map(|d| Chat::load(d).map(|c| format!("{}  {}", d.rsplit('/').next().unwrap_or(""), c.title)).unwrap_or_else(|| d.clone())).collect();
                if labels.is_empty() {
                    self.note = "No earlier conversations.".into();
                } else {
                    ui.open_popup("achats", r.rect.x, r.rect.bottom() + ui.u(2.0), &labels);
                }
            }
            if ui.button("Settings") {
                self.open_settings();
            }
        });
        if let Some(i) = ui.popup("achats") {
            if let Some(c) = self.pick_chat.get(i).and_then(|d| Chat::load(d)) {
                println!("foxlabs: assistant: opened {}", c.id());
                self.chat = c;
            }
        }
        // the guided starts
        ui.row(|ui| {
            ui.dim_label("Start:");
            for (k, (label, topic, prompt)) in GUIDED.iter().enumerate() {
                let bw = ui.icon_button_width(false, label);
                if ui.button_ex(&format!("guided{k}"), label, bw, false, false).clicked && !self.busy() {
                    println!("foxlabs: assistant: guided start {label}");
                    match topic {
                        Some(t) if self.allowed("reports") => action = Action::MakeReport(*t, prompt.to_string()),
                        _ => {
                            self.input = prompt.to_string();
                            if *label == "A crash" {
                                let dir = format!("{}/Diagnostics", home());
                                if let Some(c) = diag::packed(&dir).into_iter().filter(|n| n.starts_with("rustica-diag-crash-")).max() {
                                    if self.allowed("reports") {
                                        self.attach(&format!("{dir}/{c}"));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
        // the conversation
        let reviewing = self.review.0.lock().unwrap().change.is_some();
        let h = ui.remaining_height() - ui.row_h() * 3.8 - ui.u(66.0) - if reviewing { ui.u(260.0) } else { 0.0 };
        let items = transcript(&self.chat.messages);
        let progress: Vec<String> = self.job.lock().unwrap().as_ref().map(|j| j.0.clone()).unwrap_or_default();
        let tw = w - ui.u(16.0);
        let dev_mode = self.project.is_some();
        // newer lines (an answer, the progress): scrolled to the end
        let count = items.len() + progress.len();
        if count != self.seen {
            self.seen = count;
            self.to_end = 3;
        }
        if self.to_end > 0 {
            self.to_end -= 1;
            ui.scroll_to_end("achat");
            ctl.wake_after = Some(Duration::from_millis(30));
        }
        ui.scroll_area("achat", h.max(ui.u(120.0)), |ui| {
            if items.is_empty() && progress.is_empty() && dev_mode {
                wrapped(ui, "Development mode: the assistant reads the project, the device and its driver, and proposes changes to the project's files. Each change is shown here as a diff with its reason; nothing changes until you accept it. The project's history keeps every proposal (Projects tab).", tw, true);
            } else if items.is_empty() && progress.is_empty() {
                wrapped(
                    ui,
                    "Ask about a device, a driver, a crash or something that does not work, or use a start above (the sound, network, USB and display starts make a report of that topic first, which you review before it is attached). The assistant looks at what you allowed and names its evidence.",
                    tw,
                    true,
                );
            }
            for it in &items {
                match it {
                    Item::You(t) => {
                        ui.space(6.0);
                        ui.heading("You");
                        wrapped(ui, t, tw, false);
                    }
                    Item::Said(t) => {
                        ui.space(4.0);
                        wrapped(ui, t, tw, false);
                    }
                    Item::Looked(t) => wrapped(ui, &format!("  · looked at {t}"), tw, true),
                }
            }
            for p in &progress {
                wrapped(ui, p, tw, true);
            }
        });
        // reports attached
        ui.row(|ui| {
            let names: Vec<String> = self.chat.reports.iter().map(|r| r.rsplit('/').next().unwrap_or(r).trim_end_matches(".tar.gz").to_string()).collect();
            ui.dim_label(&if names.is_empty() { "No report attached".to_string() } else { format!("Attached: {}", names.join(", ")) });
            let bw = ui.icon_button_width(false, "Attach a report…");
            let r = ui.button_ex("aattach", "Attach a report…", bw, false, false);
            if r.clicked {
                if !self.allowed("reports") {
                    self.note = "To attach reports, allow \"Diagnostic reports I attach\" in Settings.".into();
                } else {
                    let dir = format!("{}/Diagnostics", home());
                    let mut ps = diag::packed(&dir);
                    ps.sort();
                    ps.reverse();
                    ps.truncate(20);
                    self.pick_report = ps.iter().map(|p| format!("{dir}/{p}")).collect();
                    if ps.is_empty() {
                        self.note = "No saved reports: make one on the Reports tab.".into();
                    } else {
                        ui.open_popup("areports", r.rect.x, r.rect.bottom() + ui.u(2.0), &ps);
                    }
                }
            }
            if !self.chat.reports.is_empty() && ui.button("Detach") {
                self.chat.reports.clear();
            }
        });
        if let Some(i) = ui.popup("areports") {
            if let Some(p) = self.pick_report.get(i).cloned() {
                self.attach(&p);
            }
        }
        let busy = self.busy();
        if busy && self.review_ui(ui, w, ui.u(170.0)) {
            ctl.wake_after = Some(Duration::from_millis(300));
            return action;
        }
        let ah = ui.u(60.0);
        let aw = w - ui.u(110.0);
        ui.row(|ui| {
            ui.text_area("aq", &mut self.input, aw, ah);
            if ui.primary_button(if busy { "Asking…" } else { "Ask" }) && !busy && on {
                self.ask();
                ctl.wake_after = Some(Duration::from_millis(200));
            }
        });
        if !on {
            ui.dim_label("The assistant is off: turn it on in Settings.");
        }
        ui.row(|ui| {
            ui.dim_label(&format!("This conversation: ${:.4}", self.chat.cost));
            if !self.chat.dir.is_empty() && self.chat.sent > 0 && ui.button("Show what was sent") {
                let _ = std::process::Command::new("/bin/files").arg(format!("{}/sent", self.chat.dir)).spawn();
                println!("foxlabs: assistant: showing {}/sent", self.chat.dir);
            }
            if !self.chat.messages.is_empty() && ui.button("Save as a note") {
                let d = format!("{}/Lab/notes", home());
                let _ = std::fs::create_dir_all(&d);
                let p = format!("{d}/{}.md", self.chat.id());
                match std::fs::write(&p, self.chat.markdown()) {
                    Ok(()) => {
                        self.note = format!("Saved as ~/Lab/notes/{}.md", self.chat.id());
                        println!("foxlabs: assistant: note saved to {p}");
                    }
                    Err(e) => self.note = format!("Not saved: {e}"),
                }
            }
            if !self.chat.messages.is_empty() && ui.button("Add to a report") {
                match self.report_to_add_to() {
                    Some(dir) => match diag::add_file(&dir, &format!("{}/.cache/foxlabs", home()), &format!("conversations/{}.md", self.chat.id()), &self.chat.markdown()) {
                        Ok(at) => {
                            self.note = format!("Added to the report as {at}, redacted as the rest of it; review it on the Reports tab before sending.");
                            println!("foxlabs: assistant: conversation added to {at}");
                        }
                        Err(e) => self.note = format!("Not added: {e}"),
                    },
                    None => self.note = "There is no report to add it to: make one on the Reports tab first.".into(),
                }
            }
        });
        if !self.note.is_empty() {
            wrapped(ui, &self.note, w, true);
        }
        action
    }
}

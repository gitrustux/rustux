// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! FoxLabs' Projects tab (AI5, LB10 2026-12-16, docs/LAB.md "AI5"): driver
//! projects in ~/Lab/projects (rustica_apps::project): a new one from a
//! base driver or a template, each one's device, goal, changes against its
//! base, history and undo; "Work on it with the assistant" opens the
//! Assistant in Development mode on it. AI7 (LB12): "Test on this
//! computer…" shows what a hardware test is and can do, and with the
//! person's approval and password (labtry prepare) restarts into the Lab
//! session; the results come back as results/try-N.

use super::{home, wrapped};
use rustica_apps::lab;
use rustica_apps::project::{self, Project};
use rustica_ui::{Control, Ui};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// A build running: its progress, then its result (the run's folder, the result)
type Build = Arc<Mutex<Option<(String, Option<Result<(String, Value), String>>)>>>;

pub enum Action {
    None,
    Work(Project),
}

pub struct Projects {
    names: Vec<String>,
    sel: Option<usize>,
    cur: Option<Project>,
    form: bool,
    f_name: String,
    f_from: String,
    f_device: String,
    f_goal: String,
    starts: Vec<String>,
    diff: Option<String>,
    note: String,
    loaded: bool,
    // AI6 (LB11): the builder and the last build
    builder: Option<String>,
    b_form: bool,
    b_url: String,
    b_tok: String,
    build: Build,
    summary: String,
    // AI7 (LB12): a hardware test, asked for
    t_form: bool,
    t_pw: String,
}

/// The newest build of a project with a signed candidate: its run's name
fn last_candidate(p: &Project) -> Option<String> {
    let mut runs: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(p.dir.join("results"))
        .ok()?
        .flatten()
        .filter(|e| e.path().join("candidate.sig").is_file())
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.file_name().to_string_lossy().to_string())))
        .collect();
    runs.sort();
    runs.pop().map(|r| r.1)
}

/// The newest hardware test's result, in a line
fn last_try(p: &Project) -> Option<String> {
    let mut tries: Vec<(u32, std::path::PathBuf)> = std::fs::read_dir(p.dir.join("results"))
        .ok()?
        .flatten()
        .filter_map(|e| Some((e.file_name().to_string_lossy().strip_prefix("try-")?.parse().ok()?, e.path())))
        .collect();
    tries.sort();
    let (n, d) = tries.pop()?;
    let r: Value = std::fs::read_to_string(d.join("result.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    Some(if r.is_null() {
        format!("Hardware test try-{n}: prepared, not run yet (it runs in the Lab session, after a restart)")
    } else if r["finished"] == json!(true) {
        let x = &r["result"];
        if x.is_null() {
            format!("Hardware test try-{n}: did not run: {}", r["error"].as_str().unwrap_or("?"))
        } else {
            format!(
                "Hardware test try-{n}: {} passed, {} failed, {} skipped{}; the system's driver back: {}",
                x["passed"], x["failed"], x["skipped"],
                x["stopped"].as_str().map(|s| format!(" (stopped: {s})")).unwrap_or_default(),
                if x["restored"] == json!(true) { "yes" } else { "no" }
            )
        }
    } else {
        format!("Hardware test try-{n}: did NOT finish (the computer hung, crashed or was switched off) at step {}", r["last_step"].as_str().unwrap_or("?"))
    })
}

impl Projects {
    pub fn new() -> Projects {
        Projects {
            names: Vec::new(),
            sel: None,
            cur: None,
            form: false,
            f_name: String::new(),
            f_from: String::new(),
            f_device: String::new(),
            f_goal: String::new(),
            starts: Vec::new(),
            diff: None,
            note: String::new(),
            loaded: false,
            builder: None,
            b_form: false,
            b_url: "https://rustux.com/rustica/lab-builder/api.php".into(),
            b_tok: String::new(),
            build: Arc::new(Mutex::new(None)),
            summary: String::new(),
            t_form: false,
            t_pw: String::new(),
        }
    }

    fn reload(&mut self) {
        self.builder = lab::simple("status", json!({})).ok().and_then(|v| v["builder"].as_str().map(String::from));
        self.names = project::list();
        self.loaded = true;
        if let Some(c) = &self.cur {
            self.sel = self.names.iter().position(|n| *n == c.name);
        }
    }

    /// The form, filled in for a device (Hardware's "Start a driver project for it")
    pub fn new_for(&mut self, device: &str, driver: &str, name: &str) {
        self.form = true;
        self.f_device = device.to_string();
        self.f_from = if project::bases().iter().any(|b| b == driver) { format!("driver {driver}") } else { "template pci-rust".into() };
        let base: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let base = base.split('-').filter(|x| !x.is_empty()).take(3).collect::<Vec<_>>().join("-");
        self.f_name = if base.is_empty() { "driver".into() } else { base };
        self.f_goal.clear();
        self.note.clear();
    }

    pub fn ui(&mut self, ui: &mut Ui, ctl: &mut Control) -> Action {
        let w = ui.available_width() - ui.u(8.0);
        if !self.loaded {
            self.reload();
        }
        let mut act = Action::None;
        ui.row(|ui| {
            ui.heading("Driver projects");
            if ui.button("New project…") {
                self.form = true;
                self.f_name.clear();
                self.f_from = "driver hda".into();
                self.f_device.clear();
                self.f_goal.clear();
            }
            if ui.button("Refresh") {
                self.reload();
            }
        });
        wrapped(
            ui,
            "A project is a driver being changed with the assistant's help, in ~/Lab/projects: a copy of an existing driver (or a template for a new one), its device, the goal, a test profile and the history of every change. The assistant proposes changes; you accept or refuse each one. Building and testing them come with the next steps of FoxLabs.",
            w,
            true,
        );
        ui.space(4.0);
        if self.form {
            self.form_ui(ui, w);
            return act;
        }
        if self.b_form {
            self.builder_ui(ui, w);
            return act;
        }
        if self.t_form {
            if let Some(p) = self.cur.clone() {
                self.try_ui(ui, w, &p);
                return act;
            }
            self.t_form = false;
        }
        if self.names.is_empty() {
            ui.dim_label("No projects yet: New project…, or Hardware > a device > Start a driver project for it.");
            return act;
        }
        let lh = ui.u(110.0);
        if ui.list("plist", &self.names, &mut self.sel, lh) || (self.cur.is_none() && self.sel.is_some()) {
            self.cur = self.sel.and_then(|i| self.names.get(i)).and_then(|n| Project::open(n).ok());
            self.diff = None;
            self.note.clear();
        }
        let Some(p) = self.cur.clone() else { return act };
        ui.space(4.0);
        ui.heading(&p.name);
        ui.label(&format!(
            "{}  ·  {}  ·  {}  ·  made {}",
            if p.base.is_empty() { format!("template {}", p.template) } else { format!("from the {} driver", p.base) },
            p.language,
            if p.device.is_empty() { "no device chosen".to_string() } else { format!("device {}", p.device) },
            p.created
        ));
        if !p.goal.is_empty() {
            wrapped(ui, &format!("Goal: {}", p.goal), w, false);
        }
        ui.row(|ui| {
            if ui.primary_button("Work on it with the assistant") {
                println!("foxlabs: project {}: to the assistant", p.name);
                act = Action::Work(p.clone());
            }
            if ui.button(if self.diff.is_some() { "Hide the changes" } else { "Show the changes" }) {
                self.diff = if self.diff.is_some() { None } else { Some(p.diff_base()) };
            }
            if ui.button("Undo the last change") {
                self.note = match p.undo() {
                    Ok(m) => {
                        println!("foxlabs: project {}: {m}", p.name);
                        m
                    }
                    Err(e) => e,
                };
                if self.diff.is_some() {
                    self.diff = Some(p.diff_base());
                }
            }
            if ui.button("Open the folder") {
                let _ = std::process::Command::new("/bin/files").arg(p.dir.display().to_string()).spawn();
            }
        });
        // AI6: build and test on the builder
        let running = self.build.lock().unwrap().as_ref().map(|b| b.0.clone());
        let finished = {
            let mut g = self.build.lock().unwrap();
            if g.as_ref().is_some_and(|b| b.1.is_some()) { g.take().and_then(|b| b.1) } else { None }
        };
        if let Some(r) = finished {
            self.summary = match r {
                Ok((dir, res)) => {
                    let log = std::fs::read_to_string(format!("{dir}/build.log")).unwrap_or_default();
                    println!("foxlabs: project {}: build done: built {}, failed {}", p.name, res["built"], res["test"]["failed"]);
                    format!("{}\n(kept in {})", lab::build_summary(&res, &log), dir.replace(&home(), "~"))
                }
                Err(e) => format!("The build did not run: {e}"),
            };
        }
        ui.row(|ui| {
            match (&self.builder, &running) {
                (None, _) => {
                    ui.dim_label("Builds and emulated tests need a builder (yours, on a Linux server).");
                    if ui.button("Set the builder…") {
                        self.b_form = true;
                    }
                }
                (Some(_), Some(st)) => {
                    ui.label(&format!("Building: {st}…"));
                    ctl.wake_after = Some(std::time::Duration::from_millis(500));
                }
                (Some(b), None) => {
                    if ui.button("Build and test") {
                        let slot = self.build.clone();
                        *slot.lock().unwrap() = Some(("starting".into(), None));
                        self.summary.clear();
                        let pp = p.clone();
                        println!("foxlabs: project {}: build", p.name);
                        std::thread::spawn(move || {
                            let s2 = slot.clone();
                            let r = lab::build_project(&pp, |st| {
                                if let Some(b) = s2.lock().unwrap().as_mut() {
                                    b.0 = st.to_string();
                                }
                            });
                            if let Some(b) = slot.lock().unwrap().as_mut() {
                                b.1 = Some(r);
                            }
                        });
                    }
                    ui.dim_label(&format!("on {}", b.split('/').nth(2).unwrap_or(b)));
                    if ui.button("Builder…") {
                        self.b_form = true;
                    }
                    if last_candidate(&p).is_some() && !p.device.is_empty() && ui.button("Test on this computer…") {
                        self.t_form = true;
                        self.t_pw.clear();
                        self.note.clear();
                    }
                }
            }
        });
        if let Some(t) = last_try(&p) {
            ui.dim_label(&t);
        }
        if !self.summary.is_empty() {
            let lines: Vec<String> = self.summary.lines().map(String::from).collect();
            let sw = w - ui.u(16.0);
            ui.scroll_area("pbuild", ui.u(120.0), |ui| {
                for l in &lines {
                    ui.diff_line(l, sw);
                }
            });
        }
        if !self.note.is_empty() {
            wrapped(ui, &self.note, w, true);
        }
        let rest = ui.remaining_height() - ui.u(12.0);
        if let Some(d) = &self.diff {
            let lines: Vec<String> = d.lines().map(String::from).collect();
            let dw = w - ui.u(16.0);
            ui.scroll_area("pdiff", rest.max(ui.u(120.0)), |ui| {
                for l in &lines {
                    ui.diff_line(l, dw);
                }
            });
        } else {
            let hist = p.history();
            let items: Vec<String> = hist.iter().rev().map(|(n, st, t, path, reason)| format!("{n:3}  {st:9} {t:10} {path}  {reason}")).collect();
            ui.dim_label(&format!("History ({} proposals)", hist.len()));
            if !items.is_empty() {
                let tw = w - ui.u(16.0);
                ui.scroll_area("phist", rest.max(ui.u(80.0)), |ui| {
                    for l in &items {
                        ui.diff_line(&format!(" {l}"), tw);
                    }
                });
            }
        }
        act
    }

    /// The approval of a hardware test: what it is, what can happen, the password
    fn try_ui(&mut self, ui: &mut Ui, w: f32, p: &Project) {
        let run = last_candidate(p).unwrap_or_default();
        let profile = std::fs::read_to_string(p.dir.join("tests/profile.toml")).unwrap_or_default();
        let (bad, summary) = project::check_profile(&profile);
        ui.heading("Test on this computer");
        wrapped(ui, &format!("The candidate driver of {} ({run}, built and signed for this computer) is tried on the device {} in place of its driver, with the test profile: {summary}.", p.name, p.device), w, false);
        ui.space(4.0);
        wrapped(
            ui,
            "What happens: the computer restarts into the Lab session, which runs this system from memory with every disk locked against writing. The test runs on the screen; some steps ask you a question there (answer y or n). The system's driver is put back at the end and the computer restarts into your system, where the result is in the project (results/try-N).",
            w,
            false,
        );
        ui.space(4.0);
        // the kernel tells at every start whether it found an IOMMU (AI7b)
        let iommu = std::process::Command::new("/bin/dmesg").output().map(|o| {
            // (found: AMD-Vi or Intel's VT-d)
            let l = String::from_utf8_lossy(&o.stdout);
            l.contains("iommu: AMD-Vi") || l.contains("iommu: VT-d")
        }).unwrap_or(false);
        wrapped(
            ui,
            if iommu {
                "What can go wrong: a driver under test controls real hardware. This computer has an IOMMU: in the Lab session the device's DMA reaches only the memory its driver pins, and DMA anywhere else is refused and stops the test. A wrong register can still hang the device or the computer; then switch it off and on: the next start says where the test stopped. Your disks cannot be written in the Lab session. Save your work and close your applications first: the restart is immediate."
            } else {
                "What can go wrong: a driver under test controls real hardware. No IOMMU was found (turn on \"IOMMU\", \"AMD-Vi\" or \"VT-d\" in the firmware's setup if it has one), so its DMA can write to any memory: it can crash or hang the computer; then switch it off and on: the next start says where the test stopped. Your disks cannot be written in the Lab session. Save your work and close your applications first: the restart is immediate."
            },
            w,
            true,
        );
        if !bad.is_empty() {
            wrapped(ui, &format!("The test profile has problems: {}", bad.join("; ")), w, true);
        }
        ui.space(4.0);
        let fw = ui.u(300.0);
        ui.row(|ui| {
            ui.label("Your password");
            let _ = ui.password_field("tpw", &mut self.t_pw, fw);
        });
        ui.row(|ui| {
            if bad.is_empty() && ui.primary_button("Approve and restart") {
                let user = std::env::var("USER").unwrap_or_default();
                let dir = p.dir.display().to_string();
                println!("foxlabs: project {}: hardware test of {run} on {} approved", p.name, p.device);
                let pw = if self.t_pw.is_empty() { None } else { Some(self.t_pw.as_str()) };
                let r = rustica_apps::diag::run_admin(pw, "/bin/labtry", &["prepare", "--user", &user, "--project", &dir, "--run", &run, "--device", &p.device]);
                self.t_pw.clear();
                self.note = match r {
                    None => "The password was not accepted.".into(),
                    Some(o) => o.trim().to_string(),
                };
                if !self.note.contains("restarting") {
                    self.t_form = false;
                }
            }
            if ui.button("Cancel") {
                self.t_form = false;
                self.t_pw.clear();
            }
        });
        if !self.note.is_empty() {
            wrapped(ui, &self.note, w, true);
        }
    }

    fn builder_ui(&mut self, ui: &mut Ui, w: f32) {
        ui.heading("The builder");
        wrapped(ui, "Drivers are built and tested in QEMU on a Linux server of yours (the project's own builder on rustux.com, or another), never on this computer. On the server: sudo -u labbuild python3 /var/lib/labbuild/bin/labbuildd.py token new pc, then enter its address and the token here. The token is kept by labd, like the API key.", w, true);
        let fw = ui.u(460.0);
        ui.row(|ui| {
            ui.label("Address");
            ui.text_field("burl", &mut self.b_url, fw);
        });
        ui.row(|ui| {
            ui.label("Token");
            let _ = ui.password_field("btok", &mut self.b_tok, fw);
        });
        ui.row(|ui| {
            if ui.primary_button("Check it and keep it") {
                match lab::simple("builder_set", json!({"url": self.b_url.trim(), "token": self.b_tok.trim()})) {
                    Ok(v) => {
                        self.note = format!("The builder answers (SDKs: {}).", v["sdks"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default());
                        println!("foxlabs: builder set");
                        self.b_form = false;
                        self.b_tok.clear();
                        self.reload();
                    }
                    Err(e) => self.note = e,
                }
            }
            if ui.button("Cancel") {
                self.b_form = false;
            }
            if self.builder.is_some() && ui.button("Forget the builder") {
                let _ = lab::simple("builder_forget", json!({}));
                self.b_form = false;
                self.reload();
            }
        });
        if !self.note.is_empty() {
            wrapped(ui, &self.note, w, true);
        }
    }

    fn form_ui(&mut self, ui: &mut Ui, w: f32) {
        ui.heading("A new project");
        let fw = ui.u(320.0);
        ui.row(|ui| {
            ui.label("Name");
            ui.text_field("pname", &mut self.f_name, fw);
        });
        ui.row(|ui| {
            ui.label("Start from");
            let label = if self.f_from.is_empty() { "choose…".to_string() } else { self.f_from.clone() };
            let bw = ui.icon_button_width(false, &label);
            let r = ui.button_ex("pfrom", &label, bw, false, false);
            if r.clicked {
                self.starts = project::bases().into_iter().map(|b| format!("driver {b}")).chain(project::templates().into_iter().map(|t| format!("template {t}"))).collect();
                ui.open_popup("pstarts", r.rect.x, r.rect.bottom() + ui.u(2.0), &self.starts);
            }
            ui.dim_label("an existing driver to change (best), or a template for a new one");
        });
        if let Some(i) = ui.popup("pstarts") {
            if let Some(s) = self.starts.get(i) {
                self.f_from = s.clone();
            }
        }
        ui.row(|ui| {
            ui.label("Device");
            ui.text_field("pdev", &mut self.f_device, fw);
            ui.dim_label("its address, like 00:1f.3 (optional)");
        });
        ui.label("Goal: what should work that does not");
        let gw = w - ui.u(16.0);
        let gh = ui.u(60.0);
        ui.text_area("pgoal", &mut self.f_goal, gw, gh);
        ui.row(|ui| {
            if ui.primary_button("Make the project") {
                let (base, template) = match self.f_from.split_once(' ') {
                    Some(("driver", b)) => (b.to_string(), String::new()),
                    Some(("template", t)) => (String::new(), t.to_string()),
                    _ => (String::new(), String::new()),
                };
                match Project::create(self.f_name.trim(), &base, &template, self.f_device.trim(), self.f_goal.trim()) {
                    Ok(p) => {
                        println!("foxlabs: project {} made in {}", p.name, p.dir.display());
                        self.form = false;
                        self.note = format!("Made in ~/Lab/projects/{}.", p.name);
                        self.cur = Some(p);
                        self.diff = None;
                        self.reload();
                    }
                    Err(e) => self.note = e,
                }
            }
            if ui.button("Cancel") {
                self.form = false;
            }
        });
        if !self.note.is_empty() {
            wrapped(ui, &self.note, w, true);
        }
        let _ = home();
    }
}

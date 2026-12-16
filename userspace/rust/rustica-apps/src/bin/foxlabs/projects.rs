// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! FoxLabs' Projects tab (AI5, LB10 2026-12-16, docs/LAB.md "AI5"): driver
//! projects in ~/Lab/projects (rustica_apps::project): a new one from a
//! base driver or a template, each one's device, goal, changes against its
//! base, history and undo; "Work on it with the assistant" opens the
//! Assistant in Development mode on it.

use super::{home, wrapped};
use rustica_apps::project::{self, Project};
use rustica_ui::{Control, Ui};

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
        }
    }

    fn reload(&mut self) {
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
        let _ = ctl;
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

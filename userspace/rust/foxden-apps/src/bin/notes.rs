// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! notes: Rustica's Notes, an app that comes with the system (2026-12-10,
//! AP1; org.rustica.notes): quick notes, kept as they are typed, found by
//! searching. It asks for no permissions: each note is a text file in its
//! own folder, `$XDG_DATA_HOME/notes/N.txt` (its first line is its title),
//! so they can be copied out with Files later. At start it prints one line
//! ("notes: 3 notes").

use rustica_ui::{Control, Ui};
use std::time::{Duration, Instant, SystemTime};

struct Note {
    path: String,
    text: String,
    modified: SystemTime,
}

impl Note {
    fn title(&self) -> String {
        let t = self.text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("New note");
        let mut t: String = t.chars().take(48).collect();
        if t.len() < self.text.lines().next().unwrap_or("").trim().len() {
            t.push('…');
        }
        t
    }
}

fn dir() -> String {
    let base = std::env::var("XDG_DATA_HOME")
        .unwrap_or_else(|_| format!("{}/.local/share/apps/org.rustica.notes", std::env::var("HOME").unwrap_or_default()));
    let d = format!("{base}/notes");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn load() -> Vec<Note> {
    let mut v: Vec<Note> = std::fs::read_dir(dir())
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "txt"))
                .filter_map(|e| {
                    let path = e.path().to_string_lossy().to_string();
                    let text = std::fs::read_to_string(&path).ok()?;
                    let modified = e.metadata().ok()?.modified().ok()?;
                    Some(Note { path, text, modified })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.modified.cmp(&a.modified));
    v
}

/// "Today 14:05", "Yesterday", or the date
fn when(t: SystemTime) -> String {
    let secs = t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let f = rustica_ui::clock::Formats::current();
    let tm = rustica_ui::clock::local(secs);
    let today = rustica_ui::clock::local(rustica_ui::clock::now());
    if tm.year == today.year && tm.yday == today.yday {
        format!("Today {}", f.time(&tm))
    } else if tm.year == today.year && tm.yday + 1 == today.yday {
        "Yesterday".into()
    } else {
        f.short_date(&tm)
    }
}

struct App {
    notes: Vec<Note>,
    current: Option<usize>,
    search: String,
    /// Typed since it was last written, and when
    dirty: Option<Instant>,
    confirm_delete: bool,
    status: String,
}

impl App {
    fn save_current(&mut self) {
        let Some(i) = self.current else { return };
        let Some(n) = self.notes.get_mut(i) else { return };
        if self.dirty.take().is_none() {
            return;
        }
        if n.text.trim().is_empty() {
            return; // an empty note is not written (and goes when left)
        }
        let tmp = format!("{}.new", n.path);
        if std::fs::write(&tmp, &n.text).and_then(|_| std::fs::rename(&tmp, &n.path)).is_err() {
            self.status = "The note could not be saved".into();
        } else {
            n.modified = SystemTime::now();
        }
    }

    /// Leaving a note: written, or dropped if it is empty
    fn leave(&mut self) {
        self.save_current();
        if let Some(i) = self.current {
            if self.notes.get(i).is_some_and(|n| n.text.trim().is_empty()) {
                let n = self.notes.remove(i);
                let _ = std::fs::remove_file(&n.path);
                self.current = None;
            }
        }
    }

    fn new_note(&mut self, ui: &mut Ui) {
        self.leave();
        let id = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let path = format!("{}/{id}.txt", dir());
        self.notes.insert(0, Note { path, text: String::new(), modified: SystemTime::now() });
        self.current = Some(0);
        self.search.clear();
        ui.set_focus("note");
    }

    fn frame(&mut self, ui: &mut Ui, ctl: &mut Control) {
        let mut new = false;
        for k in std::mem::take(&mut ui.input.keys) {
            if k.ctrl() && k.usage == 0x14 {
                self.leave();
                ctl.quit = true;
            } else if k.ctrl() && k.usage == 0x11 {
                new = true; // Ctrl+N
            } else if k.ctrl() && k.usage == 0x09 {
                ui.set_focus("search"); // Ctrl+F
            } else {
                ui.input.keys.push(k);
            }
        }
        if new {
            self.new_note(ui);
        }
        // Written a second after the typing stops
        if self.dirty.is_some_and(|t| t.elapsed() >= Duration::from_secs(1)) {
            self.save_current();
        }
        if self.dirty.is_some() {
            ctl.wake_after = Some(Duration::from_millis(500));
        }
        let left = ui.u(230.0);
        let full_h = ui.remaining_height();
        ui.row(|ui| {
            ui.column(left, |ui| {
                ui.row(|ui| {
                    if ui.primary_button("New note") {
                        new = true;
                    }
                });
                let w = left - ui.u(8.0);
                ui.text_field("search", &mut self.search, w);
                let q = self.search.to_lowercase();
                let shown: Vec<usize> = (0..self.notes.len()).filter(|&i| q.is_empty() || self.notes[i].text.to_lowercase().contains(&q)).collect();
                let rows: Vec<String> = shown.iter().map(|&i| format!("{}  ·  {}", self.notes[i].title(), when(self.notes[i].modified))).collect();
                let mut sel = self.current.and_then(|c| shown.iter().position(|&i| i == c));
                let h = ui.remaining_height() - ui.u(4.0);
                if ui.list("list", &rows, &mut sel, h.max(ui.u(80.0))) {
                    if let Some(s) = sel.and_then(|s| shown.get(s).copied()) {
                        if Some(s) != self.current {
                            let path = self.notes[s].path.clone();
                            self.leave();
                            self.current = self.notes.iter().position(|n| n.path == path);
                        }
                    }
                }
                if self.notes.is_empty() {
                    ui.dim_label("No notes yet");
                } else if shown.is_empty() {
                    ui.dim_label("No note has those words");
                }
            });
            let w = ui.available_width();
            ui.column(w, |ui| {
                let Some(i) = self.current.filter(|&i| i < self.notes.len()) else {
                    ui.space(40.0);
                    ui.dim_label("Choose a note, or make a new one (Ctrl+N).");
                    return;
                };
                let h = (full_h - ui.row_h() - ui.u(24.0)).max(ui.u(120.0));
                if ui.text_area("note", &mut self.notes[i].text, w - ui.u(4.0), h) {
                    self.dirty = Some(Instant::now());
                }
                ui.row(|ui| {
                    if ui.button("Delete") {
                        self.confirm_delete = true;
                    }
                    if ui.button("Copy all") {
                        let t = self.notes[i].text.clone();
                        ui.clipboard_set(&t);
                        self.status = "The note is on the clipboard".into();
                    }
                    let words = self.notes[i].text.split_whitespace().count();
                    ui.dim_label(&format!("{words} words  ·  {}", if self.dirty.is_some() { "saving…".to_string() } else { format!("saved {}", when(self.notes[i].modified)) }));
                });
            });
        });
        if new {
            self.new_note(ui);
        }
        if self.confirm_delete {
            let title = self.current.and_then(|i| self.notes.get(i)).map(|n| n.title()).unwrap_or_default();
            match ui.dialog("Delete this note?", &format!("\"{title}\" will be gone for good."), &["Delete", "Cancel"]) {
                Some(0) => {
                    if let Some(i) = self.current.take() {
                        let n = self.notes.remove(i);
                        let _ = std::fs::remove_file(&n.path);
                        self.dirty = None;
                        self.status = "The note is deleted".into();
                    }
                    self.confirm_delete = false;
                }
                Some(_) => self.confirm_delete = false,
                None => {}
            }
        }
        if !self.status.is_empty() {
            let st = std::mem::take(&mut self.status);
            ctl.requests.push(rustica_ui::Request::Notify(st));
        }
    }
}

fn main() {
    let notes = load();
    println!("notes: {} note{}", notes.len(), if notes.len() == 1 { "" } else { "s" });
    let current = if notes.is_empty() { None } else { Some(0) };
    let mut app = App { notes, current, search: String::new(), dirty: None, confirm_delete: false, status: String::new() };
    let r = rustica_ui::run("Notes", 760, 500, None, |ui, ctl| app.frame(ui, ctl));
    app.leave();
    if let Err(e) = r {
        eprintln!("notes: {e}");
        std::process::exit(1);
    }
}

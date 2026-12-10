// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! welcome: Rustica's Welcome and Help, an app that comes with the system
//! (2026-12-10, AP3; org.rustica.welcome): the first steps, what the last
//! updates brought, and help on the desktop, files, apps, updates, the
//! keyboard and asking for help, from the pages in
//! `/usr/share/rustica/help` (a small Markdown: `#` headings, paragraphs,
//! `-` lists, `` `code` ``; their first heading is their title, their
//! name's number their order). It asks for no permissions. The panel
//! starts it once, at a user's first login (`--first-run`; it then writes
//! `$XDG_CONFIG_HOME/seen`).
//!
//! `welcome [--page NAME]`. At start it prints one line ("welcome: 8
//! pages").

use rustica_ui::{Control, Ui};

const DIR: &str = "/usr/share/rustica/help";

struct Page {
    name: String,
    title: String,
    text: String,
}

fn pages() -> Vec<Page> {
    let mut v: Vec<Page> = std::fs::read_dir(DIR)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
                .filter_map(|e| {
                    let text = std::fs::read_to_string(e.path()).ok()?;
                    let name = e.path().file_stem()?.to_string_lossy().to_string();
                    let title = text.lines().find_map(|l| l.strip_prefix("# ")).unwrap_or(&name).trim().to_string();
                    Some(Page { name, title, text })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// Words of a paragraph in lines no wider than w
fn wrap(ui: &mut Ui, text: &str, w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let next = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if !cur.is_empty() && ui.text_width(&next) > w {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        } else {
            cur = next;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// `code` shown plainly (the backticks dropped)
fn plain(s: &str) -> String {
    s.replace('`', "").replace("**", "")
}

fn show(ui: &mut Ui, text: &str, w: f32) {
    let mut para = String::new();
    let flush = |ui: &mut Ui, para: &mut String| {
        if !para.trim().is_empty() {
            for l in wrap(ui, &plain(para), w) {
                ui.label(&l);
            }
            ui.space(6.0);
        }
        para.clear();
    };
    for line in text.lines() {
        let t = line.trim_end();
        if let Some(h) = t.strip_prefix("# ") {
            flush(ui, &mut para);
            ui.heading(&plain(h));
            ui.space(4.0);
        } else if let Some(h) = t.strip_prefix("## ") {
            flush(ui, &mut para);
            ui.space(4.0);
            ui.heading(&plain(h));
        } else if let Some(item) = t.trim_start().strip_prefix("- ") {
            flush(ui, &mut para);
            let lines = wrap(ui, &plain(item), w - ui.u(20.0));
            for (i, l) in lines.iter().enumerate() {
                ui.row(|ui| {
                    ui.label(if i == 0 { "•" } else { " " });
                    ui.label(l);
                });
            }
        } else if t.trim().is_empty() {
            flush(ui, &mut para);
        } else {
            para.push(' ');
            para.push_str(t.trim());
        }
    }
    flush(ui, &mut para);
}

struct App {
    pages: Vec<Page>,
    at: Option<usize>,
}

impl App {
    fn frame(&mut self, ui: &mut Ui, ctl: &mut Control) {
        for k in std::mem::take(&mut ui.input.keys) {
            if k.ctrl() && k.usage == 0x14 || k.usage == rustica_ui::ui::keys::ESC {
                ctl.quit = true;
            } else {
                ui.input.keys.push(k);
            }
        }
        if self.pages.is_empty() {
            ui.heading("Welcome to Rustica");
            ui.dim_label(&format!("The help pages are missing ({DIR})."));
            return;
        }
        let left = ui.u(232.0); // "When something goes wrong" whole
        let h = ui.remaining_height();
        ui.row(|ui| {
            ui.column(left, |ui| {
                let titles: Vec<String> = self.pages.iter().map(|p| p.title.clone()).collect();
                ui.list("pages", &titles, &mut self.at, h - ui.u(8.0));
            });
            let w = ui.available_width() - ui.u(8.0);
            ui.column(w, |ui| {
                let i = self.at.unwrap_or(0).min(self.pages.len() - 1);
                let text = self.pages[i].text.clone();
                ui.scroll_area("text", h - ui.u(8.0), |ui| {
                    let w = ui.available_width() - ui.u(12.0);
                    show(ui, &text, w);
                });
            });
        });
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pages = pages();
    println!("welcome: {} pages", pages.len());
    let want = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).cloned();
    let at = want.and_then(|w| pages.iter().position(|p| p.name.contains(&w))).or(Some(0));
    if args.iter().any(|a| a == "--first-run") {
        // (the panel starts it only while this is missing)
        if let Ok(dir) = std::env::var("XDG_CONFIG_HOME") {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(format!("{dir}/seen"), "1\n");
        }
    }
    let mut app = App { pages, at };
    if let Err(e) = rustica_ui::run("Welcome to Rustica", 860, 580, None, |ui, ctl| app.frame(ui, ctl)) {
        eprintln!("welcome: {e}");
        std::process::exit(1);
    }
}

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! logviewer: Rustica's Log Viewer (2026-12-10, AP1): the system log
//! (`logs`, the services', the programs' and the kernel's lines) made
//! readable: by boot, by level, by source, searched, kept up to date,
//! and copied or saved for a bug report. A system program, not a FoxDen
//! app: the log is root's and group adm's (`/var/log/system.log`, 0640),
//! which no sandbox is given; anyone else is asked for the administrator's
//! password, which sudo remembers (until logout or the lock), as Files
//! does for protected folders.
//!
//! `logviewer [-k] [-g TEXT]`: the kernel's lines only, or a search
//! already typed. At start it prints one line ("logviewer: 812 lines").

use rustica_ui::ui::{Column, Row};
use rustica_ui::{Control, Icon, Request, Ui};
use std::io::Write;
use std::time::{Duration, Instant};

struct Line {
    ms: i64,
    prio: u32,
    unit: String,
    pid: u64,
    msg: String,
}

/// A JSON string's value at the start of s (after its opening quote):
/// the text and what follows the closing quote
fn json_str(s: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut it = s.char_indices();
    while let Some((i, c)) = it.next() {
        match c {
            '"' => return Some((out, &s[i + 1..])),
            '\\' => match it.next()?.1 {
                'u' => {
                    let hex: String = (0..4).filter_map(|_| it.next().map(|x| x.1)).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?).unwrap_or('?'));
                }
                'n' => out.push('\n'),
                't' => out.push('\t'),
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    None
}

fn field<'a>(l: &'a str, key: &str) -> Option<&'a str> {
    let k = format!("\"{key}\":");
    let i = l.find(&k)?;
    Some(&l[i + k.len()..])
}

/// Days from 1970-01-01 to y-m-d (proleptic Gregorian)
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// "2026-12-10T15:45:27.123Z" (as stored, UTC): milliseconds since 1970
fn parse_utc(t: &str) -> i64 {
    let n = |a: usize, b: usize| t.get(a..b).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    let days = days_from_civil(n(0, 4), n(5, 7), n(8, 10));
    let ms = if t.as_bytes().get(19) == Some(&b'.') { n(20, 23) } else { 0 };
    ((days * 86400 + n(11, 13) * 3600 + n(14, 16) * 60 + n(17, 19)) * 1000) + ms
}

fn parse(l: &str) -> Option<Line> {
    let (time, _) = json_str(field(l, "time")?.strip_prefix('"')?)?;
    let prio = field(l, "priority")?.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()?;
    let (unit, _) = json_str(field(l, "unit")?.strip_prefix('"')?)?;
    let pid = field(l, "pid").and_then(|p| p.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()).unwrap_or(0);
    let (msg, _) = json_str(field(l, "message")?.strip_prefix('"')?)?;
    Some(Line { ms: parse_utc(&time), prio, unit, pid, msg })
}

const LEVELS: [&str; 8] = ["emergency", "alert", "critical", "error", "warning", "notice", "info", "debug"];

fn when(ms: i64) -> String {
    let tm = rustica_ui::clock::local(ms / 1000);
    let f = rustica_ui::clock::Formats { seconds: true, ..rustica_ui::clock::Formats::current() };
    format!("{} {}", f.short_date(&tm), f.time(&tm))
}

fn plain(l: &Line) -> String {
    let src = if l.pid != 0 { format!("{}[{}]", l.unit, l.pid) } else { l.unit.clone() };
    format!("{} {} {}: {}", when(l.ms), LEVELS[l.prio.min(7) as usize], src, l.msg)
}

struct App {
    lines: Vec<Line>,
    /// 0 this boot, 1 the one before, 2 all
    boot: usize,
    /// 0 all, 1 warnings and worse, 2 errors and worse
    level: usize,
    kernel_only: bool,
    source: String,
    search: String,
    follow: bool,
    loaded_at: Option<Instant>,
    need_password: bool,
    password: String,
    keep: bool,
    use_sudo: bool,
    selected: Option<usize>,
    status: String,
}

impl App {
    fn args(&self) -> Vec<String> {
        let mut a = vec!["-o".to_string(), "json".to_string(), "-n".to_string(), "5000".to_string()];
        match self.boot {
            0 => a.push("-b".into()),
            1 => {
                a.push("-b".into());
                a.push("-1".into());
            }
            _ => {}
        }
        if self.kernel_only {
            a.push("-k".into());
        }
        a
    }

    /// The log read again: as the user, else through sudo (the password
    /// given, or remembered); false if a password is needed
    fn load(&mut self, password: Option<&str>) -> bool {
        let args = self.args();
        let out = if self.use_sudo || password.is_some() {
            let mut c = std::process::Command::new("/bin/sudo");
            c.arg("-S");
            if self.keep {
                c.arg("--remember");
            }
            c.arg("/bin/logs").args(&args);
            c.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
            c.spawn().and_then(|mut ch| {
                if let Some(mut si) = ch.stdin.take() {
                    let _ = writeln!(si, "{}", password.unwrap_or(""));
                }
                ch.wait_with_output()
            })
        } else {
            std::process::Command::new("/bin/logs").args(&args).output()
        };
        let o = match out {
            Ok(o) => o,
            Err(e) => {
                self.status = format!("logs could not run: {e}");
                return true;
            }
        };
        let err = String::from_utf8_lossy(&o.stderr).to_string();
        if !o.status.success() && (err.contains("Permission denied") || err.to_lowercase().contains("password") || err.contains("sudo")) {
            if self.use_sudo || password.is_some() {
                self.status = if password.is_some() { "That password was not accepted".into() } else { String::new() };
            }
            self.use_sudo = false;
            self.need_password = true;
            return false;
        }
        if password.is_some() {
            self.use_sudo = true;
        }
        self.need_password = false;
        self.lines = String::from_utf8_lossy(&o.stdout).lines().filter_map(parse).collect();
        self.loaded_at = Some(Instant::now());
        self.status = if self.lines.is_empty() && !err.trim().is_empty() { err.trim().to_string() } else { String::new() };
        true
    }

    fn shown(&self) -> Vec<usize> {
        let max_prio = [7, 4, 3][self.level];
        let src = self.source.to_lowercase();
        let q = self.search.to_lowercase();
        (0..self.lines.len())
            .rev()
            .filter(|&i| {
                let l = &self.lines[i];
                l.prio <= max_prio
                    && (src.is_empty() || l.unit.to_lowercase().contains(&src))
                    && (q.is_empty() || l.msg.to_lowercase().contains(&q) || l.unit.to_lowercase().contains(&q))
            })
            .collect()
    }

    fn report(&self, shown: &[usize]) -> String {
        let ver = std::fs::read_to_string("/etc/os-release")
            .unwrap_or_default()
            .lines()
            .find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string()))
            .unwrap_or_else(|| "Rustica".into());
        let mut out = format!("{ver}\n");
        for &i in shown.iter().rev() {
            out += &plain(&self.lines[i]);
            out.push('\n');
        }
        out
    }

    fn password_bar(&mut self, ui: &mut Ui) {
        ui.space(12.0);
        ui.heading("The system log needs the administrator's password");
        ui.dim_label("It is readable by administrators only. The password is remembered until you log out or lock the screen.");
        ui.row(|ui| {
            let w = ui.u(220.0);
            let (_, enter) = ui.password_field("password", &mut self.password, w);
            ui.checkbox(&mut self.keep, "Remember it");
            if ui.primary_button("Show the log") || enter {
                let p = std::mem::take(&mut self.password);
                self.load(Some(&p));
            }
        });
        if !self.status.is_empty() {
            ui.dim_label(&self.status);
        }
        ui.focus_if_none("password");
    }

    fn frame(&mut self, ui: &mut Ui, ctl: &mut Control) {
        let mut reload = false;
        for k in std::mem::take(&mut ui.input.keys) {
            if k.ctrl() && k.usage == 0x14 {
                ctl.quit = true;
            } else if k.usage == 0x3E || (k.ctrl() && k.usage == 0x15) {
                reload = true; // F5, Ctrl+R
            } else if k.ctrl() && k.usage == 0x09 {
                ui.set_focus("search"); // Ctrl+F
            } else {
                ui.input.keys.push(k);
            }
        }
        if self.need_password {
            self.password_bar(ui);
            return;
        }
        if self.follow {
            ctl.wake_after = Some(Duration::from_secs(2));
            if self.loaded_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
                reload = true;
            }
        }
        ui.row(|ui| {
            let (mut b, mut l) = (self.boot, self.level);
            ui.tabs("boot", &["This boot", "The boot before", "All"], &mut b);
            ui.tabs("level", &["Everything", "Warnings", "Errors"], &mut l);
            if b != self.boot {
                self.boot = b;
                reload = true;
            }
            self.level = l;
        });
        // (on two lines where the window is narrow: G4's check)
        ui.wrap_row(|ui| {
            ui.label("Search:");
            let w = ui.u(200.0);
            ui.text_field("search", &mut self.search, w);
            ui.label("Source:");
            let w = ui.u(120.0);
            ui.text_field("source", &mut self.source, w);
            if ui.checkbox(&mut self.kernel_only, "Kernel only") {
                reload = true;
            }
            ui.checkbox(&mut self.follow, "Keep up to date");
            if ui.button("Refresh") {
                reload = true;
            }
        });
        if reload {
            self.load(None);
            if self.need_password {
                return;
            }
        }
        let shown = self.shown();
        let rows: Vec<Row> = shown
            .iter()
            .map(|&i| {
                let l = &self.lines[i];
                let src = if l.pid != 0 { format!("{}[{}]", l.unit, l.pid) } else { l.unit.clone() };
                Row { icon: Icon::None, cells: vec![when(l.ms), LEVELS[l.prio.min(7) as usize].to_string(), src, l.msg.clone()] }
            })
            .collect();
        let cols = [
            Column { title: "Time", width: 150.0, right: false },
            Column { title: "Level", width: 70.0, right: false },
            Column { title: "Source", width: 130.0, right: false },
            Column { title: "Message", width: 0.0, right: false },
        ];
        let h = ui.remaining_height() - ui.row_h() * 2.0 - ui.u(16.0);
        let r = ui.table("log", &cols, &rows, &mut self.selected, h.max(ui.u(120.0)));
        let detail = self.selected.and_then(|s| shown.get(s)).map(|&i| plain(&self.lines[i]));
        if let Some(d) = &detail {
            let mut t = d.clone();
            if t.chars().count() > 240 {
                t = t.chars().take(240).collect::<String>() + "…";
            }
            ui.dim_label(&t);
        } else {
            ui.dim_label(&format!("{} of {} lines{}", shown.len(), self.lines.len(), if self.status.is_empty() { String::new() } else { format!("  ·  {}", self.status) }));
        }
        let copy_line = r.keys.iter().any(|k| k.ctrl() && k.usage == rustica_ui::ui::keys::C);
        ui.row(|ui| {
            if (ui.button("Copy the line") || copy_line) && detail.is_some() {
                ui.clipboard_set(detail.as_deref().unwrap_or(""));
            }
            if ui.button("Copy for a bug report") {
                // The newest lines that fit the clipboard (4000 bytes)
                let full = self.report(&shown);
                let mut tail = String::new();
                for l in full.lines().rev() {
                    if tail.len() + l.len() + 1 > 3900 {
                        break;
                    }
                    tail = format!("{l}\n{tail}");
                }
                ui.clipboard_set(&tail);
                ctl.requests.push(Request::Notify("The newest lines shown are on the clipboard".into()));
            }
            // FoxLabs' assistant (AI4, LB9): the line and the few before it
            if let Some(sel) = self.selected.filter(|_| detail.is_some()) {
                if ui.button("Explain…") {
                    let from = sel.saturating_sub(8);
                    let ctx: Vec<String> = shown[from..=sel.min(shown.len() - 1)].iter().map(|&i| plain(&self.lines[i])).collect();
                    let q = format!("Explain this line of the system log{}:\n{}\n\nThe lines before it:\n{}", if ctx.len() > 1 { " (the last one)" } else { "" }, detail.as_deref().unwrap_or(""), ctx[..ctx.len() - 1].join("\n"));
                    let _ = std::process::Command::new("/bin/foxlabs").arg("--ask").arg(q).spawn();
                }
            }
            if ui.button("Save to a file") {
                let home = std::env::var("HOME").unwrap_or_default();
                let _ = std::fs::create_dir_all(format!("{home}/Documents"));
                let tm = rustica_ui::clock::local(rustica_ui::clock::now());
                let path = format!("{home}/Documents/system-log-{}-{:02}-{:02}-{:02}{:02}.txt", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min);
                match std::fs::write(&path, self.report(&shown)) {
                    Ok(()) => ctl.requests.push(Request::Notify(format!("Saved to {}", path.strip_prefix(&format!("{home}/")).unwrap_or(&path)))),
                    Err(e) => self.status = format!("Not saved: {e}"),
                }
            }
        });
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let search = args.iter().position(|a| a == "-g").and_then(|i| args.get(i + 1)).cloned().unwrap_or_default();
    let mut app = App {
        lines: Vec::new(),
        boot: 0,
        level: 0,
        kernel_only: args.iter().any(|a| a == "-k"),
        source: String::new(),
        search,
        follow: false,
        loaded_at: None,
        need_password: false,
        password: String::new(),
        keep: true,
        use_sudo: false,
        selected: None,
        status: String::new(),
    };
    // As the user; else through sudo with nothing typed (a remembered
    // password); else the password is asked for
    if !app.load(None) {
        app.use_sudo = true;
        if !app.load(None) {
            app.status.clear();
        }
    }
    println!("logviewer: {} lines{}", app.lines.len(), if app.need_password { " (the administrator's password needed)" } else { "" });
    if let Err(e) = rustica_ui::run("Log Viewer", 900, 560, None, |ui, ctl| app.frame(ui, ctl)) {
        eprintln!("logviewer: {e}");
        std::process::exit(1);
    }
}

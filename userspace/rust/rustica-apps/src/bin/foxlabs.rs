// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! foxlabs: FoxLabs, Rustica's hardware lab (2026-12-10, `_stepLB2`;
//! docs/LAB.md, the plan in LABS.md). Without AI for now (AI3 and AI4 add
//! the assistant): what the lab can do from the system's own evidence.
//!
//! - Overview: what needs attention (drivers that gave up or keep
//!   restarting, devices with no driver or part of one)
//! - Hardware: every device (`hwinfo --json`) with its driver, state,
//!   support; a device's details and its driver's last lines; restoring
//!   or unbinding its driver (the administrator's password, as the Log
//!   Viewer asks for it)
//! - Events: devmgr's hardware events, kept up to date
//! - GPU: the GPUs found, how the screen is drawn today, what a driver
//!   needs, a GPU report to save (for the Radeon and NVIDIA work)
//! - Browser: the site-compatibility suite: a list of sites opened one
//!   after another in a private window, each timed, its warnings,
//!   errors and crashes counted, a screenshot taken, a report saved (for
//!   YouTube, Rumble, Google and the rest)
//! - Reports: a hardware report saved to ~/Diagnostics, with MAC and IP
//!   addresses, the host name and the user's name replaced
//!
//! A system program (like the Log Viewer), not a FoxDen app: it reads
//! the devices, starts the browser, and asks for the administrator's
//! password to change drivers. It sends nothing anywhere.
//!
//! `foxlabs [--tab NAME] [--run-suite] [--sites FILE] [--secs N]`: start
//! on a tab (overview, hardware, events, gpu, browser, reports); run the
//! browser suite at once, on the sites in FILE, N seconds each (the
//! tests). `foxlabs --report gpu|hardware`: save that report without a
//! window and print its path. It prints one line at start ("foxlabs: N
//! devices, M need attention").

use rustica_ui::rustica_window as rw;
use rustica_ui::ui::{Column, Row};
use rustica_ui::{Control, Icon, Ui};
use serde_json::Value;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TABS: [&str; 6] = ["Overview", "Hardware", "Events", "GPU", "Browser", "Reports"];

#[derive(Clone, Default)]
struct Dev {
    bus: String,
    place: String,
    vendor: String,
    device: String,
    class: String,
    name: String,
    family: String,
    driver: String,
    state: String,
    status: String,
    support: String,
    works: String,
    missing: String,
    note: String,
    restarts: u64,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn dev_of(v: &Value) -> Dev {
    Dev {
        bus: s(v, "bus"),
        place: s(v, "where"),
        vendor: s(v, "vendor"),
        device: s(v, "device"),
        class: s(v, "class"),
        name: s(v, "name"),
        family: s(v, "family"),
        driver: s(v, "driver"),
        state: s(v, "state"),
        status: s(v, "status"),
        support: s(v, "support"),
        works: s(v, "works"),
        missing: s(v, "missing"),
        note: s(v, "note"),
        restarts: v.get("restarts").and_then(|x| x.as_u64()).unwrap_or(0),
    }
}

/// Something about this device worth the user's attention
fn problem(d: &Dev) -> Option<String> {
    if d.state == "gave up" {
        return Some(format!("its driver {} gave up after ending five times in a row", d.driver));
    }
    if d.state == "unbound" {
        return Some(format!("its driver {} was stopped by hand", d.driver));
    }
    if d.status.starts_with("error") {
        return Some(format!("{} says: {}", d.driver, d.status));
    }
    if d.restarts >= 3 {
        return Some(format!("its driver {} was restarted {} times", d.driver, d.restarts));
    }
    if d.state == "failed" {
        return Some(if d.note.is_empty() { "the kernel could not set it up".into() } else { d.note.clone() });
    }
    let important = ["network", "wifi", "gpu", "audio", "storage", "usb", "input", "bluetooth"].contains(&d.family.as_str());
    if important && (d.support == "none" || d.support == "unknown") {
        return Some(format!("no driver: {}", if d.missing.is_empty() { "not supported yet" } else { &d.missing }));
    }
    None
}

#[derive(Clone)]
struct Ev {
    time: i64,
    place: String,
    driver: String,
    text: String,
}

fn when(secs: i64) -> String {
    let tm = rustica_ui::clock::local(secs);
    let f = rustica_ui::clock::Formats { seconds: true, ..rustica_ui::clock::Formats::current() };
    format!("{} {}", f.short_date(&tm), f.time(&tm))
}

fn stamp() -> String {
    let tm = rustica_ui::clock::local(rustica_ui::clock::now());
    format!("{}-{:02}-{:02}-{:02}{:02}{:02}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min, tm.sec)
}

fn home() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/root".into())
}

fn run(cmd: &str, args: &[&str]) -> String {
    match Command::new(cmd).args(args).stdin(Stdio::null()).output() {
        Ok(o) => {
            let mut t = String::from_utf8_lossy(&o.stdout).to_string();
            let e = String::from_utf8_lossy(&o.stderr);
            if !e.trim().is_empty() {
                t.push_str(&e);
            }
            t
        }
        Err(e) => format!("({cmd} could not run: {e})\n"),
    }
}

/// Lines of text cut to the width (words kept whole where they fit)
fn wrapped(ui: &mut Ui, text: &str, w: f32, dim: bool) {
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let next = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if ui.text_width(&next) > w && !line.is_empty() {
                if dim {
                    ui.dim_label(&line);
                } else {
                    ui.label(&line);
                }
                line = word.to_string();
            } else {
                line = next;
            }
        }
        if dim {
            ui.dim_label(&line);
        } else {
            ui.label(&line);
        }
    }
}

// ---- reports: what is replaced before anything is saved ----

struct Redactor {
    names: Vec<(String, String)>,
}

impl Redactor {
    fn new() -> Self {
        let mut names = Vec::new();
        if let Ok(h) = std::fs::read_to_string("/etc/hostname") {
            let h = h.trim().to_string();
            if h.len() > 2 && h != "rustica" {
                names.push((h, "HOSTNAME".to_string()));
            }
        }
        for v in ["USER", "LOGNAME"] {
            if let Ok(u) = std::env::var(v) {
                if u.len() > 2 && u != "root" && !names.iter().any(|(n, _)| *n == u) {
                    names.push((u, "USER1".to_string()));
                }
            }
        }
        Redactor { names }
    }

    /// MAC addresses keep their maker's half; IPv4 addresses say private
    /// or public; the host and user names are replaced
    fn apply(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let b = text.as_bytes();
        let mut i = 0;
        while i < b.len() {
            // aa:bb:cc:dd:ee:ff
            if i + 17 <= b.len() && is_mac(&b[i..i + 17]) && (i == 0 || !b[i - 1].is_ascii_hexdigit()) {
                out.push_str(&text[i..i + 8]);
                out.push_str(":xx:xx:xx");
                i += 17;
                continue;
            }
            if b[i].is_ascii_digit() && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'.')) {
                if let Some((len, ip)) = ipv4(&text[i..]) {
                    let private = ip[0] == 10 || ip[0] == 127 || (ip[0] == 192 && ip[1] == 168) || (ip[0] == 172 && (16..32).contains(&ip[1])) || (ip[0] == 169 && ip[1] == 254) || ip == [0, 0, 0, 0] || ip[0] == 255;
                    if private {
                        out.push_str(&text[i..i + len]);
                    } else {
                        out.push_str("PUBLIC-IP");
                    }
                    i += len;
                    continue;
                }
            }
            let c = text[i..].chars().next().unwrap_or(' ');
            out.push(c);
            i += c.len_utf8();
        }
        for (n, r) in &self.names {
            out = out.replace(n.as_str(), r);
        }
        out
    }
}

fn is_mac(b: &[u8]) -> bool {
    (0..17).all(|k| if k % 3 == 2 { b[k] == b':' } else { b[k].is_ascii_hexdigit() })
}

fn ipv4(t: &str) -> Option<(usize, [u8; 4])> {
    let mut ip = [0u8; 4];
    let b = t.as_bytes();
    let mut i = 0;
    for (k, part) in ip.iter_mut().enumerate() {
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() && i - start < 3 {
            i += 1;
        }
        if i == start {
            return None;
        }
        *part = t[start..i].parse::<u16>().ok().filter(|v| *v < 256)? as u8;
        if k < 3 {
            if i >= b.len() || b[i] != b'.' {
                return None;
            }
            i += 1;
        }
    }
    if i < b.len() && (b[i].is_ascii_digit() || (b[i] == b'.' && b.get(i + 1).is_some_and(|c| c.is_ascii_digit()))) {
        return None;
    }
    Some((i, ip))
}

// ---- the browser suite ----

const DEFAULT_SITES: &str = "# One address a line; # starts a comment. Opened one after another in a
# private window of Rustica's browser (nothing kept), each for its time.
https://www.youtube.com/
https://www.youtube.com/watch?v=aqz-KE-bpKQ
https://rumble.com/
https://www.google.com/search?q=rustica
https://duckduckgo.com/html/?q=rustica
https://en.wikipedia.org/wiki/Red_fox
https://github.com/
https://www.reddit.com/
https://www.bbc.com/news
https://www.amazon.com/
https://x.com/
";

fn sites_path() -> String {
    format!("{}/.config/foxlabs/sites.txt", home())
}

#[derive(Clone, Default)]
struct SiteResult {
    url: String,
    /// "loaded", "timed out", "crashed", "did not start"
    outcome: String,
    load_ms: Option<u64>,
    warnings: usize,
    errors: usize,
    panics: usize,
    media: usize,
    title: String,
    shot: String,
    log: String,
}

#[derive(Default)]
struct Suite {
    running: bool,
    stop: bool,
    current: usize,
    total: usize,
    now: String,
    results: Vec<SiteResult>,
    folder: String,
}

/// The browser's process ids now (its program is netsurf, from before Servo)
fn browser_pids() -> Vec<u32> {
    run("/bin/ps", &[])
        .lines()
        .filter(|l| l.split_whitespace().last() == Some("netsurf"))
        .filter_map(|l| l.split_whitespace().next()?.parse().ok())
        .collect()
}

fn run_site(url: &str, secs: u64, folder: &str, n: usize, stop: &dyn Fn() -> bool) -> SiteResult {
    let mut r = SiteResult { url: url.to_string(), ..Default::default() };
    let logf = format!("{folder}/{n:02}.log");
    let file = match std::fs::File::create(&logf) {
        Ok(f) => f,
        Err(e) => {
            r.outcome = format!("no log file: {e}");
            return r;
        }
    };
    let before = browser_pids();
    let t0 = Instant::now();
    let child = Command::new("/bin/appctl")
        .args(["run", "org.rustica.browser", "--private", url])
        .stdin(Stdio::null())
        .stdout(file.try_clone().map(Stdio::from).unwrap_or(Stdio::null()))
        .stderr(Stdio::from(file))
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            r.outcome = format!("did not start ({e})");
            return r;
        }
    };
    let deadline = t0 + Duration::from_secs(secs);
    let mut shot_at: Option<Instant> = None;
    let mut ended = false;
    while Instant::now() < deadline && !stop() {
        std::thread::sleep(Duration::from_millis(500));
        let text = std::fs::read_to_string(&logf).unwrap_or_default();
        if r.load_ms.is_none() {
            if let Some(l) = text.lines().find(|l| l.starts_with("browser: loaded ") && !l.contains("about:")) {
                r.load_ms = Some(t0.elapsed().as_millis() as u64);
                r.title = l.splitn(4, ' ').nth(3).unwrap_or("").trim_matches('"').to_string();
                // what the page shows after a few seconds of settling
                shot_at = Some(Instant::now() + Duration::from_secs(6));
            }
        }
        if let Some(t) = shot_at {
            if Instant::now() >= t {
                shot_at = None;
                if let Ok(Some((w, h, px))) = rw::screenshot(rw::SHOT_SCREEN, 0, Some("foxlabs")) {
                    if let Some(mut p) = rustica_ui::tiny_skia::Pixmap::new(w, h) {
                        for (d, s) in p.data_mut().chunks_exact_mut(4).zip(&px) {
                            d.copy_from_slice(&[(s >> 16) as u8, (s >> 8) as u8, *s as u8, 255]);
                        }
                        let path = format!("{folder}/{n:02}.png");
                        if p.save_png(&path).is_ok() {
                            r.shot = path;
                        }
                    }
                }
            }
        }
        if let Ok(Some(_)) = child.try_wait() {
            ended = true;
            break;
        }
        // Loaded and photographed: give it the rest of a short look (media
        // and late scripts) only if the time asked for is longer
        if r.load_ms.is_some() && shot_at.is_none() && !r.shot.is_empty() && t0.elapsed() >= Duration::from_secs(secs.min(25)) {
            break;
        }
    }
    // Close it: the browser's own processes started for this site
    if !ended {
        for pid in browser_pids() {
            if !before.contains(&pid) {
                let _ = Command::new("/bin/kill").arg(pid.to_string()).output();
            }
        }
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            if let Ok(Some(_)) = child.try_wait() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    let text = std::fs::read_to_string(&logf).unwrap_or_default();
    r.warnings = text.lines().filter(|l| l.contains("servo WARN")).count();
    r.errors = text.lines().filter(|l| l.contains("servo ERROR") || l.contains(" error:")).count();
    r.panics = text.lines().filter(|l| l.contains("panicked") || l.contains("page crashed") || l.contains("FAULT")).count();
    r.media = text.lines().filter(|l| l.contains("media:") || l.contains("media ")).count();
    r.outcome = if r.panics > 0 {
        "crashed".into()
    } else if ended && r.load_ms.is_none() {
        // appctl's word for why (the browser not installed, ...)
        let why = text.lines().find(|l| l.starts_with("appctl:")).unwrap_or("").trim_start_matches("appctl:").trim().to_string();
        if why.is_empty() { "ended early".into() } else { format!("did not start: {why}") }
    } else if r.load_ms.is_some() {
        "loaded".into()
    } else {
        "timed out".into()
    };
    r.log = logf;
    r
}

fn suite_report(st: &Suite) -> String {
    let mut out = String::new();
    out += &format!("FoxLabs browser suite, {}\n", when(rustica_ui::clock::now()));
    out += &format!("{}\n", std::fs::read_to_string("/etc/os-release").unwrap_or_default().lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).unwrap_or("Rustica").trim_matches('"'));
    let browser = run("/bin/rpg", &["list"]).lines().find(|l| l.contains("org.rustica.browser")).unwrap_or("").to_string();
    out += &format!("{}\n\n", browser.trim());
    out += &format!("{:<4} {:<11} {:>8} {:>5} {:>5} {:>5} {:>5}  {}\n", "#", "OUTCOME", "LOAD", "WARN", "ERR", "CRASH", "MEDIA", "SITE");
    for (i, r) in st.results.iter().enumerate() {
        out += &format!(
            "{:<4} {:<11} {:>8} {:>5} {:>5} {:>5} {:>5}  {}\n",
            i + 1,
            r.outcome,
            r.load_ms.map(|m| format!("{:.1} s", m as f64 / 1000.0)).unwrap_or_else(|| "-".into()),
            r.warnings,
            r.errors,
            r.panics,
            r.media,
            r.url
        );
    }
    out += "\nEach site's browser log is NN.log beside this file, its screenshot NN.png.\n";
    for (i, r) in st.results.iter().enumerate() {
        if r.errors + r.panics == 0 {
            continue;
        }
        out += &format!("\n== {} {} ==\n", i + 1, r.url);
        let text = std::fs::read_to_string(&r.log).unwrap_or_default();
        for l in text.lines().filter(|l| l.contains("ERROR") || l.contains("panicked") || l.contains("crashed") || l.contains(" error:")).take(30) {
            out += l;
            out.push('\n');
        }
    }
    out
}

// ---- the app ----

struct App {
    tab: usize,
    devs: Vec<Dev>,
    sys: Value,
    loaded: Option<Instant>,
    events: Vec<Ev>,
    events_at: Option<Instant>,
    follow: bool,
    sel: Option<usize>,
    only_problems: bool,
    detail_for: String,
    detail: String,
    // the administrator's password, for changing drivers
    password: String,
    keep: bool,
    use_sudo: bool,
    ask: Option<(String, String)>,
    status: String,
    // GPU
    gpu_saved: String,
    // Browser suite
    sites: String,
    secs: i32,
    suite: Arc<Mutex<Suite>>,
    suite_sel: Option<usize>,
    // Reports
    report_saved: String,
    /// The sites came from --sites (not saved as the user's list)
    sites_given: bool,
}

impl App {
    fn load(&mut self) {
        let text = run("/bin/hwinfo", &["--json"]);
        match serde_json::from_str::<Value>(&text) {
            Ok(v) => {
                self.devs = v.get("devices").and_then(|d| d.as_array()).map(|a| a.iter().map(dev_of).collect()).unwrap_or_default();
                self.sys = v;
            }
            Err(e) => self.status = format!("hwinfo's answer could not be read: {e}"),
        }
        self.loaded = Some(Instant::now());
    }

    fn load_events(&mut self) {
        let text = run("/bin/devctl", &["events", "--json"]);
        if let Ok(Value::Array(a)) = serde_json::from_str::<Value>(&text) {
            self.events = a
                .iter()
                .map(|e| Ev { time: e.get("time").and_then(|x| x.as_i64()).unwrap_or(0), place: s(e, "where"), driver: s(e, "driver"), text: s(e, "text") })
                .collect();
        }
        self.events_at = Some(Instant::now());
    }

    /// devctl through sudo (the password given, or remembered); the
    /// outcome in self.status
    fn devctl(&mut self, op: &str, place: &str, password: Option<&str>) {
        let mut c = Command::new("/bin/sudo");
        c.arg("-S");
        if self.keep {
            c.arg("--remember");
        }
        c.args(["/bin/devctl", op, place]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let o = c.spawn().and_then(|mut ch| {
            if let Some(mut si) = ch.stdin.take() {
                let _ = writeln!(si, "{}", password.unwrap_or(""));
            }
            ch.wait_with_output()
        });
        match o {
            Ok(o) if o.status.success() => {
                self.use_sudo = true;
                self.ask = None;
                self.status = format!("devctl {op} {place}: done");
                println!("foxlabs: devctl {op} {place}");
                std::thread::sleep(Duration::from_millis(800));
                self.load();
                self.detail_for.clear();
            }
            Ok(o) => {
                let err = String::from_utf8_lossy(&o.stderr).to_string();
                if err.to_lowercase().contains("password") || err.contains("sudo") || err.contains("not allowed") {
                    self.status = if password.is_some() { "That password was not accepted".into() } else { String::new() };
                    self.ask = Some((op.to_string(), place.to_string()));
                } else {
                    self.status = err.trim().to_string();
                    self.ask = None;
                }
            }
            Err(e) => self.status = format!("sudo could not run: {e}"),
        }
    }

    fn password_bar(&mut self, ui: &mut Ui) {
        let Some((op, place)) = self.ask.clone() else { return };
        ui.space(6.0);
        ui.label(&format!("devctl {op} {place} needs the administrator's password"));
        ui.row(|ui| {
            let w = ui.u(220.0);
            let (_, enter) = ui.password_field("password", &mut self.password, w);
            ui.checkbox(&mut self.keep, "Remember it");
            if ui.primary_button("Go on") || enter {
                let p = std::mem::take(&mut self.password);
                self.devctl(&op, &place, Some(&p));
            }
            if ui.button("Cancel") {
                self.ask = None;
            }
        });
        ui.focus_if_none("password");
    }

    // ---- tabs ----

    fn overview(&mut self, ui: &mut Ui) {
        let w = ui.available_width() - ui.u(8.0);
        let sys = &self.sys["system"];
        let cpu = sys["cpu"]["name"].as_str().unwrap_or("?").to_string();
        let mem = sys["memory"].as_u64().unwrap_or(0) >> 20;
        ui.heading("This computer");
        ui.label(&format!("{}  ·  {} CPUs  ·  {} MiB", cpu, sys["cpu"]["cpus"].as_u64().unwrap_or(0), mem));
        ui.dim_label(sys["version"].as_str().unwrap_or(""));
        let count = |lvl: &str| self.devs.iter().filter(|d| d.support == lvl).count();
        ui.label(&format!(
            "{} devices: {} fully supported, {} in part, {} without a driver{}",
            self.devs.len(),
            count("full"),
            count("partial"),
            count("none"),
            match count("unknown") + count("untested") {
                0 => String::new(),
                n => format!(", {n} not in the hardware database"),
            }
        ));
        ui.space(8.0);
        let probs: Vec<(Dev, String)> = self.devs.iter().filter_map(|d| problem(d).map(|p| (d.clone(), p))).collect();
        if probs.is_empty() {
            ui.heading("Nothing needs attention");
            ui.dim_label("Every driver is running and nothing important is without one.");
        } else {
            ui.heading(&format!("Needs attention ({})", probs.len()));
            let h = ui.remaining_height() - ui.row_h() * 4.0;
            ui.scroll_area("probs", h.max(ui.u(100.0)), |ui| {
                for (d, p) in &probs {
                    ui.label(&format!("{}  {}", d.place, d.name));
                    wrapped(ui, &format!("    {p}"), w, true);
                }
            });
        }
        ui.space(6.0);
        wrapped(
            ui,
            "FoxLabs reads the devices, their drivers and the hardware database on this computer and sends nothing anywhere. The beaker on the panel shows a dot when a driver gave up or keeps restarting. The AI assistant comes later and will be off until you turn it on with your own key.",
            w,
            true,
        );
    }

    fn hardware(&mut self, ui: &mut Ui) {
        ui.row(|ui| {
            ui.checkbox(&mut self.only_problems, "Only what is missing or failing");
            if ui.button("Refresh") {
                self.load();
                self.detail_for.clear();
            }
        });
        let shown: Vec<usize> = (0..self.devs.len()).filter(|&i| !self.only_problems || problem(&self.devs[i]).is_some() || self.devs[i].support != "full").collect();
        let rows: Vec<Row> = shown
            .iter()
            .map(|&i| {
                let d = &self.devs[i];
                let state = if d.status.is_empty() { d.state.clone() } else { format!("{} ({})", d.state, d.status) };
                Row { icon: Icon::None, cells: vec![d.place.clone(), d.support.clone(), d.name.clone(), if d.driver.is_empty() { "-".into() } else { d.driver.clone() }, state] }
            })
            .collect();
        let cols = [
            Column { title: "Where", width: 90.0, right: false },
            Column { title: "Support", width: 70.0, right: false },
            Column { title: "Device", width: 300.0, right: false },
            Column { title: "Driver", width: 110.0, right: false },
            Column { title: "State", width: 0.0, right: false },
        ];
        let h = (ui.remaining_height() * 0.5).max(ui.u(140.0));
        ui.table("devs", &cols, &rows, &mut self.sel, h);
        let Some(i) = self.sel.and_then(|s| shown.get(s)).copied() else {
            ui.dim_label("Choose a device for its details and its driver's last lines.");
            return;
        };
        let d = self.devs[i].clone();
        if self.detail_for != d.place {
            self.detail_for = d.place.clone();
            self.detail = run("/bin/hwinfo", &["--device", &d.place]);
        }
        let w = ui.available_width() - ui.u(8.0);
        let pci = d.bus == "pci" && !d.driver.starts_with("kernel") && !d.driver.is_empty();
        if pci && self.ask.is_none() {
            ui.row(|ui| {
                if ui.button("Restart its driver") {
                    self.devctl("restore", &d.place, None);
                }
                if d.state != "unbound" && ui.button("Stop its driver") {
                    self.devctl("unbind", &d.place, None);
                }
                if ui.button("Copy the details") {
                    ui.clipboard_set(&self.detail);
                }
            });
        }
        self.password_bar(ui);
        if !self.status.is_empty() {
            ui.dim_label(&self.status.clone());
        }
        let h = ui.remaining_height() - ui.u(4.0);
        let detail = self.detail.clone();
        ui.scroll_area("detail", h.max(ui.u(80.0)), |ui| {
            for l in detail.lines() {
                wrapped(ui, l, w, false);
            }
        });
    }

    fn events_tab(&mut self, ui: &mut Ui, ctl: &mut Control) {
        ui.row(|ui| {
            ui.checkbox(&mut self.follow, "Keep up to date");
            if ui.button("Refresh") {
                self.events_at = None;
            }
        });
        if self.events_at.is_none() || (self.follow && self.events_at.is_some_and(|t| t.elapsed() >= Duration::from_secs(2))) {
            self.load_events();
        }
        if self.follow {
            ctl.wake_after = Some(Duration::from_secs(2));
        }
        let rows: Vec<Row> = self
            .events
            .iter()
            .rev()
            .map(|e| Row { icon: Icon::None, cells: vec![when(e.time), e.place.clone(), if e.driver.is_empty() { "-".into() } else { e.driver.clone() }, e.text.clone()] })
            .collect();
        let cols = [
            Column { title: "Time", width: 150.0, right: false },
            Column { title: "Where", width: 100.0, right: false },
            Column { title: "Driver", width: 100.0, right: false },
            Column { title: "What happened", width: 0.0, right: false },
        ];
        let h = ui.remaining_height() - ui.row_h() - ui.u(8.0);
        let mut sel = None;
        ui.table("events", &cols, &rows, &mut sel, h.max(ui.u(120.0)));
        ui.dim_label(&format!("{} events (devmgr keeps the last 500; devctl events)", self.events.len()));
    }

    fn gpus(&self) -> Vec<Dev> {
        self.devs.iter().filter(|d| d.class.starts_with("03:") || d.place == "display" || d.family == "gpu").cloned().collect()
    }

    fn gpu_report(&self) -> String {
        let mut out = format!("FoxLabs GPU report, {}\n\n", when(rustica_ui::clock::now()));
        for d in self.gpus() {
            out += &format!("== {} {} ==\n", d.place, d.name);
            out += &run("/bin/hwinfo", &["--device", &d.place]);
            if d.bus == "pci" {
                out += &run("/bin/lspci", &["-vv", "-nn", "-s", &d.place]);
            }
            out.push('\n');
        }
        out += "== The display ==\n";
        out += &run("/bin/devctl", &["status", "display"]);
        out += &run("/bin/devctl", &["lines", "display"]);
        out += "\n== The kernel's lines about the screen ==\n";
        let dm = run("/bin/dmesg", &[]);
        for l in dm.lines().filter(|l| {
            let l = l.to_lowercase();
            l.contains("gop") || l.contains("display") || l.contains("framebuffer") || l.contains("virtio-gpu") || l.contains("vga")
        }) {
            out += l;
            out.push('\n');
        }
        out
    }

    fn gpu_tab(&mut self, ui: &mut Ui) {
        let w = ui.available_width() - ui.u(8.0);
        let gpus = self.gpus();
        let disp = self.devs.iter().find(|d| d.place == "display").cloned();
        let virtio = self.devs.iter().find(|d| d.driver == "virtio-gpu").cloned();
        ui.heading("How the screen is drawn now");
        match (&virtio, &disp) {
            (Some(v), _) => wrapped(ui, &format!("By virtio-gpu ({}, {}): the virtual machine's GPU; modes and resizing work, nothing is accelerated.", v.place, v.state), w, false),
            (None, Some(d)) => wrapped(
                ui,
                &format!(
                    "By the firmware's framebuffer (GOP), {}: the picture the firmware set up at boot, one screen at its resolution, drawn by the processor. No GPU driver runs yet, so there is no other mode, no second monitor and no acceleration.",
                    d.state
                ),
                w,
                false,
            ),
            _ => ui.dim_label("No display (a serial console)."),
        }
        ui.space(8.0);
        ui.heading("GPUs on this computer");
        let mut any = false;
        for g in gpus.iter().filter(|g| g.bus == "pci") {
            any = true;
            ui.label(&format!("{}  {}  ({}:{}, {})", g.place, g.name, g.vendor, g.device, g.support));
            if !g.works.is_empty() {
                wrapped(ui, &format!("    Works: {}", g.works), w, true);
            }
            if !g.missing.is_empty() {
                wrapped(ui, &format!("    Missing: {}", g.missing), w, true);
            }
            let plan = match g.vendor.as_str() {
                "1002" => "    The way to a driver (AMD): read the display engine's registers (DCN) through the GPU's register BAR and its firmware tables; mode setting on one output first, which also gives the second monitor; then the command processor and memory management for acceleration, and Vulkan through Mesa's RADV. Linux's amdgpu is the reference for registers (it is not copied: Linux is GPL-2).",
                "10de" => "    The way to a driver (NVIDIA): newer GPUs run their own firmware (GSP); NVIDIA's open kernel modules show how to load it and talk to it, and the display engine is driven through it. Mode setting first, then NVK (Mesa) for Vulkan.",
                "8086" => "    The way to a driver (Intel): the display engine's registers are documented in Intel's public programmer's reference manuals: mode setting on the internal panel first, then the render engine.",
                "1af4" | "1234" | "1b36" => "    A virtual machine's display: virtio-gpu has a driver; QEMU's standard VGA needs only a small mode-setting driver.",
                _ => "",
            };
            if !plan.is_empty() {
                wrapped(ui, plan, w, true);
            }
        }
        if !any {
            ui.dim_label("No PCI display controller was found.");
        }
        ui.space(8.0);
        wrapped(
            ui,
            "A GPU report puts together what is known of each GPU here: its IDs, registers (BARs) and capabilities, what the firmware gave the system at boot, and the display's driver. It is what to send when the GPU work starts, and what the assistant will read later.",
            w,
            true,
        );
        ui.row(|ui| {
            if ui.primary_button("Save a GPU report") {
                self.gpu_saved = match self.save_gpu_report() {
                    Ok(path) => format!("Saved to {}", path.replacen(&home(), "~", 1)),
                    Err(e) => format!("Not saved: {e}"),
                };
            }
            if !self.gpu_saved.is_empty() {
                ui.dim_label(&self.gpu_saved.clone());
            }
        });
    }

    fn start_suite(&mut self, ctl: &mut Control) {
        let sites: Vec<String> = self.sites.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect();
        if sites.is_empty() {
            return;
        }
        if !self.sites_given {
            let _ = std::fs::create_dir_all(format!("{}/.config/foxlabs", home()));
            let _ = std::fs::write(sites_path(), &self.sites);
        }
        let folder = format!("{}/Diagnostics/browser-suite-{}", home(), stamp());
        let _ = std::fs::create_dir_all(&folder);
        {
            let mut st = self.suite.lock().unwrap();
            *st = Suite { running: true, total: sites.len(), folder: folder.clone(), ..Default::default() };
        }
        println!("foxlabs: browser suite: {} sites into {folder}", sites.len());
        let suite = self.suite.clone();
        let waker = ctl.waker.clone();
        let secs = self.secs.max(10) as u64;
        std::thread::spawn(move || {
            for (i, url) in sites.iter().enumerate() {
                {
                    let mut st = suite.lock().unwrap();
                    if st.stop {
                        break;
                    }
                    st.current = i;
                    st.now = url.clone();
                }
                if let Some(w) = &waker {
                    w.wake();
                }
                let s2 = suite.clone();
                let r = run_site(url, secs, &folder, i + 1, &move || s2.lock().map(|s| s.stop).unwrap_or(true));
                println!("foxlabs: site {} {}: {} {} ms, {} warnings, {} errors, {} crashes", i + 1, url, r.outcome, r.load_ms.unwrap_or(0), r.warnings, r.errors, r.panics);
                suite.lock().unwrap().results.push(r);
                if let Some(w) = &waker {
                    w.wake();
                }
                std::thread::sleep(Duration::from_secs(2));
            }
            let mut st = suite.lock().unwrap();
            st.running = false;
            let report = Redactor::new().apply(&suite_report(&st));
            let path = format!("{}/report.txt", st.folder);
            let _ = std::fs::write(&path, report);
            println!("foxlabs: browser suite done: {path}");
            if let Some(w) = &waker {
                w.wake();
            }
        });
    }

    fn browser_tab(&mut self, ui: &mut Ui, ctl: &mut Control) {
        let w = ui.available_width() - ui.u(8.0);
        let (running, done, total, now, folder) = {
            let st = self.suite.lock().unwrap();
            (st.running, st.results.len(), st.total, st.now.clone(), st.folder.clone())
        };
        wrapped(
            ui,
            "The site suite opens each address below in a private window of Rustica's browser, one after another, the same way each time: how long the page took, the browser's warnings and errors, crashes, media lines, and a screenshot. The report goes to ~/Diagnostics, ready to compare between browser builds or to send.",
            w,
            true,
        );
        if running {
            ctl.wake_after = Some(Duration::from_secs(1));
            ui.row(|ui| {
                ui.label(&format!("Running: site {} of {}: {}", (done + 1).min(total), total, now));
                if ui.button("Stop") {
                    self.suite.lock().unwrap().stop = true;
                }
            });
        } else {
            ui.row(|ui| {
                ui.label("Seconds a site:");
                ui.slider("secs", &mut self.secs, 15, 120, ui.u(160.0));
                ui.label(&format!("{} s", self.secs));
                if ui.primary_button("Run the suite") {
                    self.start_suite(ctl);
                }
                if ui.button("Default sites") {
                    self.sites = DEFAULT_SITES.to_string();
                }
            });
        }
        let rows: Vec<Row> = {
            let st = self.suite.lock().unwrap();
            st.results
                .iter()
                .map(|r| {
                    Row {
                        icon: Icon::None,
                        cells: vec![
                            r.outcome.clone(),
                            r.load_ms.map(|m| format!("{:.1} s", m as f64 / 1000.0)).unwrap_or_else(|| "-".into()),
                            r.warnings.to_string(),
                            r.errors.to_string(),
                            r.panics.to_string(),
                            r.url.clone(),
                        ],
                    }
                })
                .collect()
        };
        if rows.is_empty() {
            let h = (ui.remaining_height() - ui.u(8.0)).max(ui.u(120.0));
            ui.text_area("sites", &mut self.sites, w, h);
        } else {
            let cols = [
                Column { title: "Outcome", width: 90.0, right: false },
                Column { title: "Load", width: 60.0, right: true },
                Column { title: "Warn", width: 50.0, right: true },
                Column { title: "Errors", width: 55.0, right: true },
                Column { title: "Crash", width: 50.0, right: true },
                Column { title: "Site", width: 0.0, right: false },
            ];
            let h = (ui.remaining_height() * 0.55).max(ui.u(120.0));
            ui.table("results", &cols, &rows, &mut self.suite_sel, h);
            if !running {
                ui.dim_label(&format!("Report: {}/report.txt", folder.replacen(&home(), "~", 1)));
                if ui.button("Edit the sites again") {
                    self.suite.lock().unwrap().results.clear();
                }
            }
            if let Some(i) = self.suite_sel {
                let r = self.suite.lock().unwrap().results.get(i).cloned();
                if let Some(r) = r {
                    let text = std::fs::read_to_string(&r.log).unwrap_or_default();
                    let lines: Vec<&str> = text.lines().filter(|l| l.contains("ERROR") || l.contains("panicked") || l.contains("crashed") || l.contains("loaded") || l.contains("media")).collect();
                    let h = ui.remaining_height() - ui.u(4.0);
                    let title = r.title.clone();
                    ui.scroll_area("sitelog", h.max(ui.u(60.0)), |ui| {
                        if !title.is_empty() {
                            ui.label(&title);
                        }
                        for l in lines.iter().rev().take(60).rev() {
                            wrapped(ui, l, w, true);
                        }
                    });
                }
            }
        }
    }

    fn save_gpu_report(&self) -> Result<String, String> {
        let dir = format!("{}/Diagnostics", home());
        let _ = std::fs::create_dir_all(&dir);
        let path = format!("{dir}/gpu-report-{}.txt", stamp());
        let text = Redactor::new().apply(&self.gpu_report());
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
        println!("foxlabs: GPU report saved to {path}");
        Ok(path)
    }

    fn save_hardware_report(&self) -> Result<String, String> {
        let dir = format!("{}/Diagnostics/hardware-{}", home(), stamp());
        let red = Redactor::new();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut ok = true;
        let parts: [(&str, &str, &[&str]); 8] = [
            ("hwinfo.txt", "/bin/hwinfo", &[]),
            ("hwinfo.json", "/bin/hwinfo", &["--json"]),
            ("drivers.txt", "/bin/devctl", &[]),
            ("events.txt", "/bin/devctl", &["events"]),
            ("lspci.txt", "/bin/lspci", &["-vv", "-nn", "-k"]),
            ("lsusb.txt", "/bin/lsusb", &["-t"]),
            ("dmesg.txt", "/bin/dmesg", &[]),
            ("system.txt", "/bin/uname", &["-a"]),
        ];
        for (f, cmd, args) in parts {
            let mut text = run(cmd, args);
            if f == "system.txt" {
                text += &std::fs::read_to_string("/etc/os-release").unwrap_or_default();
                text += &std::fs::read_to_string("/run/cmdline").unwrap_or_default();
            }
            ok &= std::fs::write(format!("{dir}/{f}"), red.apply(&text)).is_ok();
        }
        // each driver's last lines
        let mut lines = String::new();
        for d in self.devs.iter().filter(|d| !d.driver.is_empty() && !d.driver.starts_with("kernel")) {
            lines += &format!("== {} {} ==\n{}\n", d.place, d.driver, run("/bin/devctl", &["lines", &d.place]));
        }
        ok &= std::fs::write(format!("{dir}/driver-lines.txt"), red.apply(&lines)).is_ok();
        println!("foxlabs: hardware report saved to {dir}");
        if ok {
            Ok(dir)
        } else {
            Err(format!("some parts could not be saved in {dir}"))
        }
    }

    fn reports_tab(&mut self, ui: &mut Ui) {
        let w = ui.available_width() - ui.u(8.0);
        ui.heading("A hardware report");
        wrapped(
            ui,
            "Everything FoxLabs knows about this computer's hardware in one folder: the inventory, the drivers' states, events and last lines, the PCI and USB devices in detail, the kernel's messages. MAC addresses keep only their maker's half, public IP addresses, the computer's name and your user name are replaced. Nothing is sent: the folder is yours to look at and to attach to a message.",
            w,
            true,
        );
        if ui.primary_button("Save a hardware report") {
            self.report_saved = match self.save_hardware_report() {
                Ok(dir) => format!("Saved to {}", dir.replacen(&home(), "~", 1)),
                Err(e) => format!("Not all saved: {e}"),
            };
        }
        if !self.report_saved.is_empty() {
            ui.dim_label(&self.report_saved.clone());
        }
        ui.space(10.0);
        ui.heading("Coming next in FoxLabs");
        wrapped(
            ui,
            "Diagnostic reports by topic (audio, network, USB, display) with a review screen; then the assistant (your own Claude key, off until you turn it on, each kind of data a choice of yours) reading these reports and the drivers' source; then a workspace for drivers, built and tested in QEMU, and tried on the hardware only with your approval. The GPU and browser work will use the same tools.",
            w,
            true,
        );
    }

    fn frame(&mut self, ui: &mut Ui, ctl: &mut Control) {
        for k in std::mem::take(&mut ui.input.keys) {
            if k.ctrl() && k.usage == 0x14 {
                ctl.quit = true; // Ctrl+Q
            } else if k.usage == 0x3E {
                self.load(); // F5
                self.events_at = None;
                self.detail_for.clear();
            } else {
                ui.input.keys.push(k);
            }
        }
        // the inventory kept fresh while open (driver states change)
        if self.loaded.is_some_and(|t| t.elapsed() >= Duration::from_secs(10)) && self.ask.is_none() {
            self.load();
        }
        ctl.wake_after.get_or_insert(Duration::from_secs(10));
        let mut t = self.tab;
        ui.tabs("tabs", &TABS, &mut t);
        if t != self.tab {
            self.tab = t;
            self.status.clear();
            println!("foxlabs: tab {}", TABS[t]);
        }
        ui.space(4.0);
        match self.tab {
            0 => self.overview(ui),
            1 => self.hardware(ui),
            2 => self.events_tab(ui, ctl),
            3 => self.gpu_tab(ui),
            4 => self.browser_tab(ui, ctl),
            _ => self.reports_tab(ui),
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let tab = args
        .iter()
        .position(|a| a == "--tab")
        .and_then(|i| args.get(i + 1))
        .and_then(|n| TABS.iter().position(|t| t.eq_ignore_ascii_case(n)))
        .unwrap_or(0);
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let sites = opt("--sites")
        .and_then(|f| std::fs::read_to_string(f).ok())
        .or_else(|| std::fs::read_to_string(sites_path()).ok())
        .unwrap_or_else(|| DEFAULT_SITES.to_string());
    let mut app = App {
        tab,
        devs: Vec::new(),
        sys: Value::Null,
        loaded: None,
        events: Vec::new(),
        events_at: None,
        follow: true,
        sel: None,
        only_problems: false,
        detail_for: String::new(),
        detail: String::new(),
        password: String::new(),
        keep: true,
        use_sudo: false,
        ask: None,
        status: String::new(),
        gpu_saved: String::new(),
        sites,
        secs: opt("--secs").and_then(|n| n.parse().ok()).unwrap_or(40),
        suite: Arc::new(Mutex::new(Suite::default())),
        suite_sel: None,
        report_saved: String::new(),
        sites_given: opt("--sites").is_some(),
    };
    app.load();
    let probs = app.devs.iter().filter(|d| problem(d).is_some()).count();
    println!("foxlabs: {} devices, {} need attention", app.devs.len(), probs);
    // Without a window: a report saved, its path printed
    match opt("--report").as_deref() {
        Some("gpu") => std::process::exit(match app.save_gpu_report() {
            Ok(p) => {
                println!("{p}");
                0
            }
            Err(e) => {
                eprintln!("foxlabs: {e}");
                1
            }
        }),
        Some("hardware") => std::process::exit(match app.save_hardware_report() {
            Ok(p) => {
                println!("{p}");
                0
            }
            Err(e) => {
                eprintln!("foxlabs: {e}");
                1
            }
        }),
        Some(x) => {
            eprintln!("foxlabs: --report gpu or hardware, not {x}");
            std::process::exit(2);
        }
        None => {}
    }
    let mut auto = args.iter().any(|a| a == "--run-suite");
    if let Err(e) = rustica_ui::run("FoxLabs", 960, 640, None, |ui, ctl| {
        if auto {
            auto = false;
            app.tab = 4;
            app.start_suite(ctl);
        }
        app.frame(ui, ctl)
    }) {
        eprintln!("foxlabs: {e}");
        std::process::exit(1);
    }
}

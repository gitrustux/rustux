// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! foxlabs: FoxLabs, Rustica's hardware lab (2026-12-10, `_stepLB2`;
//! docs/LAB.md, the plan in LABS.md): what the lab can do from the
//! system's own evidence, and (AI4, LB9 2026-12-11) the assistant, which
//! reads that evidence through labd with the user's own key.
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
//! - Reports (AI2): a diagnostic report by topic (all, audio, network,
//!   USB, display, storage, boot) or for one device, with what happened
//!   in the user's words (Report a bug); MAC and IP addresses, user and
//!   host names and e-mail addresses replaced by placeholders
//!   (rustica_apps::diag, as `diagreport` makes it); then the review: every
//!   file and line, a line removed, a placeholder's value shown (from the
//!   private map, never in the report), and only then packed as a
//!   .tar.gz, or thrown away. Saved reports: Send to Rustica's developers
//!   (asked first, AI8-lite: rustux.com's inbox, a receipt and a delete link
//!   kept in ~/Diagnostics/sent.tsv); nothing is ever sent otherwise. Overview offers a report for a device whose
//!   driver gave up or keeps restarting
//!
//! - Assistant (AI4, foxlabs/assistant.rs): the diagnostic assistant: set
//!   up with the user's key (kept by labd), what it may see kind by kind,
//!   budgets; a conversation with guided starts (a topic's report made and
//!   reviewed first), reports attached, "Show what was sent", notes
//!
//! - Projects (AI5, foxlabs/projects.rs): driver projects in ~/Lab/projects;
//!   the Assistant works on one in Development mode, each change it
//!   proposes shown as a diff to accept or refuse
//!
//! A system program (like the Log Viewer), not a FoxDen app: it reads
//! the devices, starts the browser, and asks for the administrator's
//! password to change drivers. It sends nothing unless asked (a reviewed report, Send).
//!
//! `foxlabs [--tab NAME] [--run-suite] [--sites FILE] [--secs N]
//! [--make TOPIC [--describe TEXT]] [--ask TEXT [--attach REPORT]]
//! [--project NAME] [--compare LINUX REPORT]`: --make makes a report of TOPIC at
//! once (TEXT as what happened) and opens its review. Otherwise: start
//! on a tab (overview, hardware, events, gpu, browser, reports); run the
//! browser suite at once, on the sites in FILE, N seconds each (the
//! tests). `foxlabs --report gpu|hardware`: save that report without a
//! window and print its path. It prints one line at start ("foxlabs: N
//! devices, M need attention").

use rustica_apps::diag;
use rustica_apps::diagcmp;
use rustica_ui::rustica_window as rw;
use rustica_ui::ui::{Column, Row};
use rustica_ui::{Control, Icon, Ui};
use serde_json::Value;
use std::io::Write;
use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TABS: [&str; 8] = ["Overview", "Hardware", "Events", "GPU", "Browser", "Reports", "Assistant", "Projects"];
const REPORTS: usize = 5;
const ASSISTANT: usize = 6;
const PROJECTS: usize = 7;

#[path = "foxlabs/projects.rs"]
mod projects;

#[path = "foxlabs/assistant.rs"]
mod assistant;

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
    /// The page's own errors (console.error, uncaught exceptions: the
    /// browser's "page error" lines, B3)
    page_errors: usize,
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
    r.page_errors = text.lines().filter(|l| l.contains("browser: page error ")).count();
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

/// A line of a site's log worth showing: Servo's errors, the page's own,
/// crashes
/// A site's outcome as a colour (0.2.61, A4): loaded cleanly green,
/// loaded with warnings amber, errors (Servo's or the page's) or not
/// loaded red, crashed a stronger red; and the word for it
fn outcome_colour(r: &SiteResult, th: &rustica_ui::Theme) -> (u32, &'static str) {
    if r.panics > 0 {
        (0xFF1F3D, "crashed")
    } else if r.load_ms.is_none() {
        (th.danger, "not loaded")
    } else if r.errors > 0 || r.page_errors > 0 {
        (th.danger, "errors")
    } else if r.warnings > 0 {
        (th.warning, "warnings")
    } else {
        (th.good, "clean")
    }
}

fn problem_line(l: &str) -> bool {
    l.contains("ERROR") || l.contains("panicked") || l.contains("crashed") || l.contains(" error:") || l.contains("browser: page error ")
}

fn suite_report(st: &Suite) -> String {
    let mut out = String::new();
    out += &format!("FoxLabs browser suite, {}\n", when(rustica_ui::clock::now()));
    out += &format!("{}\n", std::fs::read_to_string("/etc/os-release").unwrap_or_default().lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).unwrap_or("Rustica").trim_matches('"'));
    let browser = run("/bin/rpg", &["list"]).lines().find(|l| l.contains("org.rustica.browser")).unwrap_or("").to_string();
    out += &format!("{}\n\n", browser.trim());
    out += &format!("{:<4} {:<11} {:>8} {:>5} {:>5} {:>5} {:>5} {:>5}  {}\n", "#", "OUTCOME", "LOAD", "WARN", "ERR", "PAGE", "CRASH", "MEDIA", "SITE");
    for (i, r) in st.results.iter().enumerate() {
        out += &format!(
            "{:<4} {:<11} {:>8} {:>5} {:>5} {:>5} {:>5} {:>5}  {}\n",
            i + 1,
            r.outcome,
            r.load_ms.map(|m| format!("{:.1} s", m as f64 / 1000.0)).unwrap_or_else(|| "-".into()),
            r.warnings,
            r.errors,
            r.page_errors,
            r.panics,
            r.media,
            r.url
        );
    }
    out += "\nPAGE: the page's own errors (console.error, uncaught exceptions).\n";
    out += "Each site's browser log is NN.log beside this file, its screenshot NN.png.\n";
    for (i, r) in st.results.iter().enumerate() {
        if r.errors + r.page_errors + r.panics == 0 {
            continue;
        }
        out += &format!("\n== {} {} ==\n", i + 1, r.url);
        let text = std::fs::read_to_string(&r.log).unwrap_or_default();
        for l in text.lines().filter(|l| problem_line(l)).take(40) {
            out += l;
            out.push('\n');
        }
    }
    out
}

// ---- reports (AI2) ----

const TOPIC_LABELS: [&str; 8] = ["Everything", "Audio", "Network", "USB", "Display", "Storage", "Boot", "Browser"];

/// The topic for a device, by its PCI class or where it is
fn topic_for(d: &Dev) -> usize {
    if d.place.starts_with("usb") {
        return 3;
    }
    if d.place == "display" {
        return 4;
    }
    match d.class.get(..2).unwrap_or("") {
        "04" => 1,
        "02" => 2,
        "0c" => 3,
        "03" => 4,
        "01" => 5,
        _ => 0,
    }
}

/// A report being reviewed before it is packed
struct Review {
    r: diag::Report,
    /// placeholder -> the value replaced (the private map)
    map: HashMap<String, String>,
    file: Option<usize>,
    /// the open file's lines
    lines: Vec<String>,
    lines_of: Option<usize>,
    line: Option<usize>,
    /// what the user changed, for the manifest
    changes: Vec<String>,
    date: String,
}

impl Review {
    fn files(&self) -> Vec<String> {
        let mut f: Vec<String> = self.r.files.iter().filter(|f| std::path::Path::new(&format!("{}/{f}", self.r.dir)).exists()).cloned().collect();
        f.sort();
        f.dedup();
        f
    }

    fn open(&mut self) {
        if self.lines_of == self.file {
            return;
        }
        let files = self.files();
        self.lines = self.file.and_then(|i| files.get(i)).map(|f| std::fs::read_to_string(format!("{}/{f}", self.r.dir)).unwrap_or_default().lines().map(String::from).collect()).unwrap_or_default();
        self.lines_of = self.file;
        self.line = None;
    }

    fn remove_line(&mut self) {
        let files = self.files();
        let (Some(fi), Some(li)) = (self.file, self.line) else { return };
        let Some(f) = files.get(fi) else { return };
        if li >= self.lines.len() {
            return;
        }
        self.lines.remove(li);
        let mut text = self.lines.join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        let _ = std::fs::write(format!("{}/{f}", self.r.dir), text);
        self.changes.push(format!("a line removed from {f}"));
        println!("foxlabs: review: a line removed from {f}");
        if li >= self.lines.len() {
            self.line = self.lines.len().checked_sub(1);
        }
    }

    fn remove_file(&mut self) {
        let files = self.files();
        let Some(f) = self.file.and_then(|i| files.get(i)).cloned() else { return };
        let _ = std::fs::remove_file(format!("{}/{f}", self.r.dir));
        self.r.files.retain(|x| *x != f);
        self.changes.push(format!("{f} removed"));
        println!("foxlabs: review: {f} removed");
        self.file = None;
        self.lines_of = Some(usize::MAX);
        self.lines.clear();
    }
}

// ---- the app ----

/// A comparison's rows: each device's differences, then what was read on
/// one side only, then the noise; a device on one side only
fn compare_rows(c: &diagcmp::Cmp) -> Vec<Row> {
    let mut rows = vec![];
    let row = |id: &str, kind: &str, d: &diagcmp::Diff| Row { icon: Icon::None, cells: vec![id.to_string(), kind.to_string(), d.name.clone(), d.where_.clone(), d.a.clone(), d.b.clone()] };
    for d in &c.devs {
        let n = d.regs.iter().chain(d.config.iter()).filter(|x| !x.noise).count();
        rows.push(Row { icon: Icon::None, cells: vec![d.id.clone(), if n == 0 { "the same".into() } else { format!("{n} differ") }, format!("{} same registers, {} same fields", d.regs_same, d.config_same), String::new(), d.a_driver.clone(), d.b_driver.clone()] });
        for x in d.regs.iter().chain(d.config.iter()).filter(|x| !x.noise) {
            rows.push(row("", "differs", x));
        }
        for x in &d.regs_one_side {
            rows.push(row("", "one side", x));
        }
        for x in d.regs.iter().chain(d.config.iter()).filter(|x| x.noise) {
            rows.push(row("", "noise", x));
        }
    }
    for x in &c.only_a {
        rows.push(Row { icon: Icon::None, cells: vec![String::new(), "only in A".into(), x.clone(), String::new(), String::new(), String::new()] });
    }
    for x in &c.only_b {
        rows.push(Row { icon: Icon::None, cells: vec![String::new(), "only in B".into(), x.clone(), String::new(), String::new(), String::new()] });
    }
    rows
}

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
    /// A site's details, opened from its row (A4)
    site_detail: Option<usize>,
    // Reports
    report_saved: String,
    topic: usize,
    rep_device: String,
    describe: String,
    with_log: bool,
    /// AI2b R2: the devices' registers in the report (devctl dump)
    with_regs: bool,
    /// A Linux capture chosen, and a comparison shown
    linux_sel: Option<usize>,
    compared: Option<(String, Vec<Row>)>,
    compared_sel: Option<usize>,
    cmp_status: String,
    rep_password: String,
    making: Arc<Mutex<Option<Option<diag::Report>>>>,
    review: Option<Review>,
    // Sending (AI8-lite): only when the user asks, after the review
    saved_sel: Option<usize>,
    confirm_send: Option<String>,
    /// Reports to take off this computer, asked first (2026-12-17)
    confirm_clear: Option<Vec<String>>,
    /// --confirm-clear: "Clear all" asked at once (the overflow test, G4)
    clear_at_start: bool,
    /// Deleting sent reports from rustux.com: what came of it
    clearing: Arc<Mutex<Option<Option<String>>>>,
    sending: Arc<Mutex<Option<Option<(String, Result<diag::Receipt, String>)>>>>,
    send_status: String,
    // LB7: the system log without the password (adm)
    log_pending: Option<bool>,
    log_password: String,
    log_status: String,
    /// The sites came from --sites (not saved as the user's list)
    sites_given: bool,
    // AI4 (LB9): the assistant, and the question waiting for a report's review
    assistant: assistant::Assistant,
    assist_after_report: Option<String>,
    // AI5 (LB10): driver projects
    projects: projects::Projects,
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
            let mut report_for: Option<Dev> = None;
            ui.scroll_area("probs", h.max(ui.u(100.0)), |ui| {
                for (k, (d, p)) in probs.iter().enumerate() {
                    ui.label(&format!("{}  {}", d.place, d.name));
                    wrapped(ui, &format!("    {p}"), w, true);
                    // a driver that gave up or keeps restarting: a report is offered
                    if !d.driver.is_empty() && (d.state == "gave up" || d.restarts > 0 || d.status.starts_with("error")) {
                        let bw = ui.icon_button_width(false, "Make a report about it");
                        if ui.button_ex(&format!("rep{k}"), "Make a report about it", bw, false, false).clicked {
                            report_for = Some(d.clone());
                        }
                    }
                }
            });
            if let Some(d) = report_for {
                self.topic = topic_for(&d);
                self.rep_device = d.place.clone();
                if self.describe.is_empty() {
                    self.describe = format!("The driver {} for {} ({}) {}.\n", d.driver, d.name, d.place, if d.state == "gave up" { "gave up".to_string() } else if d.status.starts_with("error") { format!("says {}", d.status) } else { "keeps restarting".to_string() });
                }
                self.tab = REPORTS;
                println!("foxlabs: a report offered for {}", d.place);
            }
        }
        if ui.button("Report a bug") {
            self.tab = REPORTS;
            self.rep_device.clear();
            println!("foxlabs: report a bug");
        }
        ui.space(6.0);
        wrapped(
            ui,
            "FoxLabs reads the devices, their drivers and the hardware database on this computer and sends nothing unless you ask: a report you reviewed, with Send on the Reports tab. The beaker on the panel shows a dot when a driver gave up or keeps restarting. The assistant (its own tab) is off until you turn it on with your own key, and sees only what you allow.",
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
        if ui.button("Start a driver project for it") {
            self.projects.new_for(&d.place, &d.driver, &d.name);
            self.tab = PROJECTS;
        }
        if ui.button("Ask the assistant about it") {
            self.assistant.input = if d.support == "full" && problem(&d).is_none() {
                format!("Tell me about {} ({}, {}): its driver {}, how it is doing, anything I should know.", d.name, d.place, format!("{}:{}", d.vendor, d.device), if d.driver.is_empty() { "-" } else { &d.driver })
            } else {
                format!("Why is {} ({}, {}) {}? What would it take to make it work fully?", d.name, d.place, format!("{}:{}", d.vendor, d.device), if d.driver.is_empty() { "without a driver".to_string() } else { format!("only {} supported (driver {}, {})", d.support, d.driver, d.state) })
            };
            self.tab = ASSISTANT;
            println!("foxlabs: assistant asked about {}", d.place);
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
                    Ok(path) => format!("Saved to {} (reports of Everything and Display have it too: the Reports tab sends them)", path.replacen(&home(), "~", 1)),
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
                println!("foxlabs: site {} {}: {} {} ms, {} warnings, {} errors, {} page errors, {} crashes", i + 1, url, r.outcome, r.load_ms.unwrap_or(0), r.warnings, r.errors, r.page_errors, r.panics);
                suite.lock().unwrap().results.push(r);
                if let Some(w) = &waker {
                    w.wake();
                }
                std::thread::sleep(Duration::from_secs(2));
            }
            let mut st = suite.lock().unwrap();
            st.running = false;
            let report = diag::Redactor::new().apply(&suite_report(&st));
            let path = format!("{}/report.txt", st.folder);
            let _ = std::fs::write(&path, report);
            println!("foxlabs: browser suite done: {path}");
            if let Some(w) = &waker {
                w.wake();
            }
        });
    }

    /// One site's details (A4): its outcome, times and counts, its
    /// screenshot and log to open, the lines that went wrong
    fn site_details(&mut self, ui: &mut Ui, i: usize) {
        let w = ui.available_width() - ui.u(8.0);
        let Some(r) = self.suite.lock().unwrap().results.get(i).cloned() else {
            self.site_detail = None;
            return;
        };
        let th = ui.theme;
        let (c, word) = outcome_colour(&r, &th);
        ui.row(|ui| {
            if ui.button("\u{2190} All sites") {
                self.site_detail = None;
            }
            ui.label(&r.url);
        });
        if !r.title.is_empty() {
            ui.heading(&r.title);
        }
        ui.row(|ui| {
            let rr = ui.alloc(ui.u(14.0), ui.row_h());
            ui.icon(Icon::Dot(c), rr.x, rr.y + (rr.h - ui.u(14.0)) / 2.0, ui.u(14.0));
            ui.label(&format!("{} ({word})", r.outcome));
            if let Some(ms) = r.load_ms {
                ui.dim_label(&format!("in {:.1} s", ms as f64 / 1000.0));
            }
        });
        ui.dim_label(&format!("{} warnings \u{b7} {} errors \u{b7} {} page errors \u{b7} {} crashes \u{b7} {} media lines", r.warnings, r.errors, r.page_errors, r.panics, r.media));
        ui.row(|ui| {
            if !r.shot.is_empty() && ui.button("Open the screenshot") {
                println!("foxlabs: open {}", r.shot);
                let _ = std::process::Command::new("/bin/appctl").args(["open", "org.rustica.imageviewer", &r.shot]).spawn();
            }
            if ui.button("Open the log") {
                println!("foxlabs: open {}", r.log);
                let _ = std::process::Command::new("/bin/appctl").args(["open", "org.rustica.texteditor", &r.log]).spawn();
            }
        });
        let text = std::fs::read_to_string(&r.log).unwrap_or_default();
        let lines: Vec<&str> = text.lines().filter(|l| problem_line(l)).collect();
        ui.label(if lines.is_empty() { "Nothing went wrong in the log." } else { "What went wrong" });
        let h = ui.remaining_height() - ui.u(4.0);
        ui.scroll_area("sitedetail", h.max(ui.u(60.0)), |ui| {
            for l in lines.iter().take(200) {
                wrapped(ui, l, w, true);
            }
        });
    }

    fn browser_tab(&mut self, ui: &mut Ui, ctl: &mut Control) {
        if let Some(i) = self.site_detail {
            return self.site_details(ui, i);
        }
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
        let th = ui.theme;
        let rows: Vec<Row> = {
            let st = self.suite.lock().unwrap();
            st.results
                .iter()
                .map(|r| {
                    Row {
                        icon: Icon::Dot(outcome_colour(r, &th).0),
                        cells: vec![
                            r.outcome.clone(),
                            r.load_ms.map(|m| format!("{:.1} s", m as f64 / 1000.0)).unwrap_or_else(|| "-".into()),
                            r.warnings.to_string(),
                            r.errors.to_string(),
                            r.page_errors.to_string(),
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
                Column { title: "Page", width: 50.0, right: true },
                Column { title: "Crash", width: 50.0, right: true },
                Column { title: "Site", width: 0.0, right: false },
            ];
            let h = (ui.remaining_height() * 0.55).max(ui.u(120.0));
            let t = ui.table("results", &cols, &rows, &mut self.suite_sel, h);
            if let Some(i) = t.activated {
                println!("foxlabs: site {} details", i + 1);
                self.site_detail = Some(i);
            }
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
                    let lines: Vec<&str> = text.lines().filter(|l| problem_line(l) || l.contains("loaded") || l.contains("media")).collect();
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
        let text = diag::Redactor::new().apply(&self.gpu_report());
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
        println!("foxlabs: GPU report saved to {path}");
        Ok(path)
    }

    fn save_hardware_report(&self) -> Result<String, String> {
        let dir = format!("{}/Diagnostics/hardware-{}", home(), stamp());
        let mut red = diag::Redactor::new();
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

    /// Collect a report in the background (the network tests take seconds)
    fn start_report(&mut self, ctl: &mut Control) {
        let topic = diag::TOPICS[self.topic].to_string();
        let device = self.rep_device.clone();
        let describe = self.describe.clone();
        let password = if (self.with_log || self.with_regs) && !self.rep_password.is_empty() { Some(std::mem::take(&mut self.rep_password)) } else { None };
        let with_log = self.with_log;
        let with_regs = self.with_regs;
        let slot = self.making.clone();
        *slot.lock().unwrap() = Some(None);
        println!("foxlabs: making a report ({topic}){}", if device.is_empty() { String::new() } else { format!(" for {device}") });
        std::thread::spawn(move || {
            let home = home();
            let tm = rustica_ui::clock::local(rustica_ui::clock::now());
            let date = format!("{}{:02}{:02}-{:02}{:02}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min);
            let version = std::fs::read_to_string("/etc/os-release").unwrap_or_default().lines().find_map(|l| l.strip_prefix("VERSION_ID=").map(|v| v.trim_matches('"').to_string())).unwrap_or_default();
            // without "Include the system log" (or a password), sudo is not tried
            let r = diag::make_with(&format!("{home}/Diagnostics"), &date, &version, &topic, &device, &describe, true, with_log, password.as_deref(), &format!("{home}/.cache/foxlabs"), with_regs);
            *slot.lock().unwrap() = Some(Some(r));
        });
        ctl.wake_after = Some(Duration::from_millis(300));
    }

    fn reports_tab(&mut self, ui: &mut Ui, ctl: &mut Control) {
        let w = ui.available_width() - ui.u(8.0);
        // a report being collected
        let done = {
            let mut m = self.making.lock().unwrap();
            match &*m {
                Some(None) => None,
                Some(Some(_)) => m.take().and_then(|x| x),
                None => None,
            }
        };
        if let Some(r) = done {
            let map = diag::read_map(&format!("{}/.cache/foxlabs", home()), &r.dir);
            println!("foxlabs: report made in {} ({} files)", r.dir, r.files.len());
            let tm = rustica_ui::clock::local(rustica_ui::clock::now());
            let date = format!("{}{:02}{:02}-{:02}{:02}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min);
            self.review = Some(Review { r, map, file: Some(0), lines: vec![], lines_of: None, line: None, changes: vec![], date });
            self.describe.clear();
        }
        if matches!(&*self.making.lock().unwrap(), Some(None)) {
            ui.heading("Collecting the report…");
            ui.dim_label("The devices, drivers, logs and the topic's own state; the network tests take a few seconds.");
            ctl.wake_after = Some(Duration::from_millis(300));
            return;
        }
        if self.review.is_some() {
            return self.review_ui(ui, w);
        }
        ui.scroll_page("repform", 0.0, |ui| self.report_form(ui, ctl, w));
    }

    fn report_form(&mut self, ui: &mut Ui, ctl: &mut Control, w: f32) {
        ui.heading("A diagnostic report");
        wrapped(
            ui,
            "One kind of problem in one folder, which you read before it goes anywhere. Private values (names, MAC and public IP addresses, e-mail) are replaced by placeholders (user1, mac1...). It is sent to Rustica's developers only if you choose Send.",
            w,
            true,
        );
        ui.space(4.0);
        ui.row(|ui| {
            for (i, t) in TOPIC_LABELS.iter().enumerate() {
                let bw = ui.icon_button_width(false, t);
                if ui.button_ex(&format!("topic{i}"), t, bw, false, self.topic == i).clicked {
                    self.topic = i;
                }
            }
        });
        if !self.rep_device.is_empty() {
            let mut clear = false;
            ui.row(|ui| {
                ui.label(&format!("For the device at {}", self.rep_device));
                clear = ui.button("Any device");
            });
            if clear {
                self.rep_device.clear();
            }
        }
        ui.space(4.0);
        ui.label("What happened? (Report a bug: what you did, what you expected, what you saw)");
        ui.text_area("describe", &mut self.describe, 0.0, 64.0);
        ui.checkbox(&mut self.with_log, "Include the system log (the services' messages: the administrator's password)");
        ui.checkbox(&mut self.with_regs, "Include the devices' registers, to compare with Linux (the administrator's password)");
        if self.with_log || self.with_regs {
            ui.row(|ui| {
                ui.label("Password");
                let pw = ui.u(220.0);
                ui.password_field("reppw", &mut self.rep_password, pw);
            });
        }
        ui.space(4.0);
        if ui.primary_button("Create the report") {
            self.start_report(ctl);
        }
        if !self.report_saved.is_empty() {
            wrapped(ui, &self.report_saved.clone(), w, true);
        }
        ui.space(8.0);
        self.saved_reports(ui, ctl, w);
        ui.space(8.0);
        self.compare_section(ui, w);
        ui.space(8.0);
        self.report_settings(ui, w);
    }

    /// AI2b R2: a Linux capture (tools/rx-refcapture.sh's .tar.gz, copied to
    /// ~/Diagnostics) compared with the saved report chosen above, as
    /// diagcompare does: what differs first, the noise apart
    fn compare_section(&mut self, ui: &mut Ui, w: f32) {
        let dir = format!("{}/Diagnostics", home());
        ui.heading("Compare with Linux");
        let caps = diagcmp::linux_captures(&dir);
        if caps.is_empty() {
            wrapped(ui, "No Linux capture in ~/Diagnostics. On Linux (a live USB), run tools/rx-refcapture.sh as root, copy its rustica-linuxref-….tar.gz here, then make a report with the devices' registers and compare the two.", w, true);
        } else {
            let rows: Vec<Row> = caps.iter().map(|n| Row { icon: Icon::None, cells: vec![n.clone()] }).collect();
            let cols = [Column { title: "Linux capture", width: 520.0, right: false }];
            if self.linux_sel.is_some_and(|i| i >= caps.len()) {
                self.linux_sel = None;
            }
            ui.table("linuxcaps", &cols, &rows, &mut self.linux_sel, 72.0);
            let saved = diag::packed(&dir);
            let report = self.saved_sel.and_then(|i| saved.get(i)).cloned();
            let linux = self.linux_sel.and_then(|i| caps.get(i)).cloned();
            ui.row(|ui| match (&linux, &report) {
                (Some(l), Some(r)) => {
                    if ui.primary_button("Compare") {
                        self.compare(&format!("{dir}/{l}"), &format!("{dir}/{r}"));
                    }
                }
                (Some(_), None) => ui.dim_label("Choose the report to compare it with, in Saved reports above."),
                _ => ui.dim_label("Choose a Linux capture."),
            });
        }
        if !self.cmp_status.is_empty() {
            wrapped(ui, &self.cmp_status.clone(), w, true);
        }
        let mut close = false;
        if let Some((title, rows)) = &self.compared {
            ui.space(4.0);
            wrapped(ui, title, w, true);
            let cols = [
                Column { title: "Device", width: 90.0, right: false },
                Column { title: "", width: 90.0, right: false },
                Column { title: "Register or field", width: 230.0, right: false },
                Column { title: "Where", width: 100.0, right: false },
                Column { title: "A (Linux)", width: 120.0, right: false },
                Column { title: "B", width: 120.0, right: false },
            ];
            ui.table("compared", &cols, rows, &mut self.compared_sel, 240.0);
            close = ui.button("Close the comparison");
        }
        if close {
            self.compared = None;
        }
    }

    /// A comparison (diagcmp, as diagcompare): shown under Compare with Linux
    fn compare(&mut self, linux: &str, report: &str) {
        let tmp = format!("{}/.cache/foxlabs/compare", home());
        let res = diagcmp::load(linux, &tmp).and_then(|a| diagcmp::load(report, &tmp).map(|b| (a, b)));
        let _ = std::fs::remove_dir_all(&tmp);
        match res {
            Ok((a, b)) => {
                let c = diagcmp::compare(&a, &b);
                println!("foxlabs: compared {} with {}: {} devices in both", a.label, b.label, c.devs.len());
                self.compared = Some((format!("A: {}  B: {}", a.label, b.label), compare_rows(&c)));
                self.compared_sel = None;
                self.cmp_status.clear();
            }
            Err(e) => {
                println!("foxlabs: compare: {e}");
                self.cmp_status = e;
            }
        }
    }

    /// LB7: crash reports sent without asking; the system log without the
    /// password (the adm group)
    fn report_settings(&mut self, ui: &mut Ui, w: f32) {
        ui.heading("Settings");
        let home = home();
        let mut auto = diag::setting(&home, "send_crashes").as_deref() == Some("yes");
        if ui.checkbox(&mut auto, "Send crash reports without asking") {
            diag::set_setting(&home, "send_crashes", if auto { "yes" } else { "no" });
            println!("foxlabs: send crash reports without asking: {}", if auto { "on" } else { "off" });
        }
        ui.dim_label("A crash report holds the crash, the program's last lines and the hardware summary, redacted, with no description: sent at once, nobody reviews it.");
        let user = std::env::var("USER").unwrap_or_default();
        let groups = diag::run("/bin/id", &["-Gn"]);
        let member = groups.split_whitespace().any(|g| g == "adm");
        let mut want = member || self.log_pending.is_some_and(|p| p);
        let label = "Let my reports include the system log without asking";
        if ui.checkbox(&mut want, label) && want != member {
            self.log_pending = Some(want);
            self.log_status.clear();
        }
        if let Some(on) = self.log_pending {
            wrapped(
                ui,
                if on {
                    "This adds you to the adm group, which may read the whole system log (other users' lines too). The administrator's password, once:"
                } else {
                    "This takes you out of the adm group. The administrator's password, once:"
                },
                w,
                true,
            );
            let mut go = false;
            let mut cancel = false;
            ui.row(|ui| {
                let pw = ui.u(220.0);
                go = ui.password_field("admpw", &mut self.log_password, pw).1;
                go |= ui.primary_button(if on { "Allow" } else { "Take me out" });
                cancel = ui.button("Cancel");
            });
            if cancel {
                self.log_pending = None;
                self.log_password.clear();
            } else if go && !self.log_password.is_empty() {
                let pw = std::mem::take(&mut self.log_password);
                let r = if on {
                    diag::run_admin(Some(&pw), "/bin/usermod", &["-a", "-G", "adm", &user])
                } else {
                    // the groups but adm
                    let keep: Vec<&str> = groups.split_whitespace().skip(1).filter(|g| *g != "adm").collect();
                    diag::run_admin(Some(&pw), "/bin/usermod", &["-G", &keep.join(","), &user])
                };
                self.log_status = match r {
                    Some(out) if !out.to_lowercase().contains("usermod:") => {
                        println!("foxlabs: system log without asking: {}", if on { "on" } else { "off" });
                        self.log_pending = None;
                        if on { "Done: from your next login (log out and in), reports include the system log." } else { "Done: from your next login, reports ask for the password again." }.into()
                    }
                    Some(out) => format!("Not changed: {}", out.trim()),
                    None => "Not changed: the password was not accepted.".into(),
                };
            }
        } else if member && !diag::can_read_log() {
            ui.dim_label("You are in the adm group: log out and in for reports to include the system log.");
        }
        if !self.log_status.is_empty() {
            wrapped(ui, &self.log_status.clone(), w, true);
        }
    }

    /// The packed reports, which were sent, and Send (asked first)
    fn saved_reports(&mut self, ui: &mut Ui, ctl: &mut Control, w: f32) {
        let dir = format!("{}/Diagnostics", home());
        // a send finished
        let done = {
            let mut m = self.sending.lock().unwrap();
            if matches!(&*m, Some(Some(_))) {
                m.take().and_then(|x| x)
            } else {
                None
            }
        };
        if let Some((file, r)) = done {
            self.send_status = match r {
                Ok(rc) => {
                    let tm = rustica_ui::clock::local(rustica_ui::clock::now());
                    let when = format!("{}-{:02}-{:02} {:02}:{:02}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min);
                    diag::record_sent(&dir, &file, &rc, &when);
                    println!("foxlabs: report sent: {} receipt {}", file, rc.id);
                    format!("Sent. Receipt {}. The link that deletes it is kept in ~/Diagnostics/sent.tsv (Copy the delete link).", rc.id)
                }
                Err(e) => {
                    println!("foxlabs: report not sent: {e}");
                    format!("Not sent: {e}")
                }
            };
        }
        // deleting from rustux.com finished (Clear)
        let cleared = {
            let mut m = self.clearing.lock().unwrap();
            if matches!(&*m, Some(Some(_))) {
                m.take().and_then(|x| x)
            } else {
                None
            }
        };
        if let Some(msg) = cleared {
            self.send_status = msg;
        }
        let busy = matches!(&*self.sending.lock().unwrap(), Some(None)) || matches!(&*self.clearing.lock().unwrap(), Some(None));
        let names = diag::packed(&dir);
        let sent = diag::sent_list(&dir);
        ui.heading("Saved reports");
        if names.is_empty() {
            ui.dim_label("None yet: a report is saved here (~/Diagnostics) after its review.");
            return;
        }
        let rows: Vec<Row> = names
            .iter()
            .map(|n| {
                let size = std::fs::metadata(format!("{dir}/{n}")).map(|m| m.len()).unwrap_or(0);
                let st = sent.get(n).map(|(when, id, _)| format!("sent {when}, receipt {id}")).unwrap_or_else(|| "not sent".into());
                Row { icon: Icon::None, cells: vec![n.clone(), format!("{} KB", size.div_ceil(1024)), st] }
            })
            .collect();
        let cols = [Column { title: "Report", width: 270.0, right: false }, Column { title: "Size", width: 60.0, right: true }, Column { title: "Sent", width: 520.0, right: false }];
        if self.saved_sel.is_some_and(|i| i >= names.len()) {
            self.saved_sel = None;
        }
        ui.table("saved", &cols, &rows, &mut self.saved_sel, 96.0);
        let chosen = self.saved_sel.and_then(|i| names.get(i)).cloned();
        let was_sent = chosen.as_ref().and_then(|n| sent.get(n)).cloned();
        let mut review_packed: Option<String> = None;
        ui.row(|ui| {
            if busy {
                ui.dim_label("Sending…");
            } else if let Some(n) = &chosen {
                if was_sent.is_none() && ui.primary_button("Send to Rustica's developers…") {
                    self.confirm_send = Some(n.clone());
                }
                if let Some((_, _, del)) = &was_sent {
                    if ui.button("Copy the delete link") {
                        ui.clipboard_set(del);
                        self.send_status = "The delete link is on the clipboard: open it in the browser to delete the report from rustux.com.".into();
                    }
                } else {
                    if ui.button("Review") {
                        review_packed = Some(n.clone());
                    }
                    if ui.button("Ask the assistant about it") {
                        self.assistant.attach(&format!("{dir}/{n}"));
                        self.assistant.input = if n.starts_with("rustica-diag-crash-") { assistant::GUIDED[5].2.to_string() } else { "What does this report show? What is wrong, and what can I do?".to_string() };
                        self.tab = ASSISTANT;
                    }
                    if n.starts_with("rustica-diag-crash-") && ui.button("Don't send") {
                        use std::io::Write;
                        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(format!("{dir}/.crashes-not-sent")) {
                            let _ = writeln!(f, "{n}");
                        }
                        self.send_status = "Not sent: it stays in ~/Diagnostics.".into();
                    }
                }
            } else {
                ui.dim_label("Choose a report to send it.");
            }
        });
        // Taking reports off this computer (2026-12-17): the one chosen, or
        // every one; asked first (clear_dialog)
        if !busy {
            ui.row(|ui| {
                if let Some(n) = &chosen {
                    if ui.button("Delete this report…") {
                        self.confirm_clear = Some(vec![n.clone()]);
                    }
                }
                if ui.button(&format!("Clear all ({})…", names.len())) || std::mem::take(&mut self.clear_at_start) {
                    self.confirm_clear = Some(names.clone());
                }
            });
        }
        if let Some(n) = review_packed {
            self.review_saved(&dir, &n);
        }
        if busy {
            ctl.wake_after = Some(Duration::from_millis(300));
        }
        if !self.send_status.is_empty() {
            wrapped(ui, &self.send_status.clone(), w, true);
        }
    }

    /// A packed report reviewed again (LB7: crash reports come packed):
    /// unpacked beside it, the review opened; Save packs it again
    fn review_saved(&mut self, dir: &str, name: &str) {
        let folder = format!("{dir}/{}", name.trim_end_matches(".tar.gz"));
        if !std::path::Path::new(&folder).is_dir() {
            let out = diag::run("/bin/tar", &["-xzf", &format!("{dir}/{name}"), "-C", dir]);
            if !std::path::Path::new(&folder).is_dir() {
                self.send_status = format!("Could not open it: {}", out.trim());
                return;
            }
        }
        let mut files = Vec::new();
        let mut stack = vec![folder.clone()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p.to_string_lossy().to_string());
                } else if let Ok(rel) = p.strip_prefix(&folder) {
                    let rel = rel.to_string_lossy().to_string();
                    if rel != "manifest.json" {
                        files.push(rel);
                    }
                }
            }
        }
        files.sort();
        let map = diag::read_map(&format!("{}/.cache/foxlabs", home()), &folder);
        let topic = if name.starts_with("rustica-diag-crash-") { "crash" } else { "all" };
        let r = diag::Report { dir: folder, topic: topic.into(), device: String::new(), files, notes: vec![], red: None };
        let tm = rustica_ui::clock::local(rustica_ui::clock::now());
        let date = format!("{}{:02}{:02}-{:02}{:02}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min);
        println!("foxlabs: reviewing {name}");
        self.review = Some(Review { r, map, file: Some(0), lines: vec![], lines_of: None, line: None, changes: vec![], date });
    }

    /// Reports taken off this computer, asked first: those sent can be
    /// deleted from rustux.com too (their delete links go with them)
    fn clear_dialog(&mut self, ui: &mut Ui, ctl: &mut Control) {
        let Some(names) = self.confirm_clear.clone() else { return };
        let dir = format!("{}/Diagnostics", home());
        let sent = diag::sent_list(&dir);
        let links: Vec<String> = names.iter().filter_map(|n| sent.get(n).map(|s| s.2.clone())).collect();
        let what = if names.len() == 1 { names[0].clone() } else { format!("{} reports", names.len()) };
        let (msg, buttons): (String, Vec<&str>) = if links.is_empty() {
            (format!("{what} will be deleted from this computer (~/Diagnostics).\nNone of them was sent."), vec!["Delete", "Cancel"])
        } else {
            (
                format!(
                    "{what} will be deleted from this computer (~/Diagnostics).\n\n{} of them {} sent to rustux.com. Delete {} there too?\nIf not, {} kept there for its 180 days, and the link that\ndeletes it is deleted here with the rest.",
                    links.len(),
                    if links.len() == 1 { "was" } else { "were" },
                    if links.len() == 1 { "it" } else { "them" },
                    if links.len() == 1 { "it is" } else { "each is" }
                ),
                vec!["Delete everywhere", "Only from this computer", "Cancel"],
            )
        };
        let answer = ui.dialog(if names.len() == 1 { "Delete this report?" } else { "Clear every report?" }, &msg, &buttons);
        let Some(a) = answer else { return };
        self.confirm_clear = None;
        let everywhere = !links.is_empty() && a == 0;
        let here = (links.is_empty() && a == 0) || (!links.is_empty() && a <= 1);
        if !here {
            println!("foxlabs: nothing deleted");
            return;
        }
        self.saved_sel = None;
        if everywhere {
            // rustux.com first: a report whose deletion failed stays here,
            // with its link, to try again
            println!("foxlabs: deleting {} sent reports from rustux.com", links.len());
            let slot = self.clearing.clone();
            *slot.lock().unwrap() = Some(None);
            let d = dir.clone();
            std::thread::spawn(move || {
                let mut failed: Vec<String> = Vec::new();
                let mut why = String::new();
                for n in &names {
                    if let Some((_, _, link)) = sent.get(n) {
                        if let Err(e) = diag::delete_sent(link) {
                            failed.push(n.clone());
                            why = e;
                        }
                    }
                }
                let gone: Vec<String> = names.iter().filter(|n| !failed.contains(n)).cloned().collect();
                let k = diag::forget_reports(&d, &gone);
                println!("foxlabs: reports deleted {k}, from rustux.com {}, failed {}", links.len() - failed.len(), failed.len());
                let msg = if failed.is_empty() {
                    format!("Deleted {k} report{} here and on rustux.com.", if k == 1 { "" } else { "s" })
                } else {
                    format!("Deleted {k} report{}; {} could not be deleted on rustux.com ({why}) and stay{} here to try again.", if k == 1 { "" } else { "s" }, failed.len(), if failed.len() == 1 { "s" } else { "" })
                };
                *slot.lock().unwrap() = Some(Some(msg));
            });
            ctl.wake_after = Some(Duration::from_millis(300));
        } else {
            let k = diag::forget_reports(&dir, &names);
            println!("foxlabs: reports deleted {k}");
            self.send_status = format!("Deleted {k} report{} from this computer.", if k == 1 { "" } else { "s" });
        }
    }

    /// Asked before anything leaves the computer (after the rest of the window)
    fn send_dialog(&mut self, ui: &mut Ui, ctl: &mut Control) {
        let Some(name) = self.confirm_send.clone() else { return };
        let dir = format!("{}/Diagnostics", home());
        let path = format!("{dir}/{name}");
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let url = diag::upload_url();
        let msg = format!(
            "{name} ({} KB), as you reviewed it, goes to\n{url}\n\nIt is kept there for 180 days, read only by Rustica's developers\nto fix drivers and bugs. You get a receipt and a link that deletes it.\nNothing else is sent.",
            size.div_ceil(1024)
        );
        match ui.dialog("Send this report?", &msg, &["Send", "Cancel"]) {
            Some(0) => {
                self.confirm_send = None;
                self.send_status.clear();
                println!("foxlabs: sending {name} to {url}");
                let slot = self.sending.clone();
                *slot.lock().unwrap() = Some(None);
                std::thread::spawn(move || {
                    let r = diag::send(&path, &url);
                    *slot.lock().unwrap() = Some(Some((path, r)));
                });
                ctl.wake_after = Some(Duration::from_millis(300));
            }
            Some(_) => {
                self.confirm_send = None;
                println!("foxlabs: not sent");
            }
            None => {}
        }
    }

    fn review_ui(&mut self, ui: &mut Ui, w: f32) {
        let rv = self.review.as_mut().unwrap();
        let name = rv.r.dir.rsplit('/').next().unwrap_or("").to_string();
        ui.heading(&format!("Review: {name}"));
        let counts = rv.r.red.as_ref().map(|r| r.counts()).unwrap_or_default();
        let red = if counts.is_empty() { "nothing needed replacing".to_string() } else { counts.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", ") };
        wrapped(ui, &format!("Replaced: {red}. {}Read what is in it; remove a line or a file you would rather keep to yourself. Nothing leaves this computer unless you choose Send after saving it.", rv.r.notes.iter().map(|n| format!("Note: {n}. ")).collect::<String>()), w, true);
        let files = rv.files();
        rv.open();
        let mut remove_line = false;
        let mut remove_file = false;
        let mut save = false;
        let mut discard = false;
        let lw = ui.u(220.0);
        let h = ui.remaining_height() - ui.row_h() * 3.5;
        ui.row(|ui| {
            ui.column(lw, |ui| {
                ui.list("repfiles", &files, &mut rv.file, h / ui.u(1.0));
            });
            ui.column(0.0, |ui| {
                let rows: Vec<Row> = rv.lines.iter().map(|l| Row { icon: Icon::None, cells: vec![l.clone()] }).collect();
                let cw = ui.available_width() / ui.u(1.0);
                let cols = [Column { title: "Line", width: cw, right: false }];
                let t = ui.table("replines", &cols, &rows, &mut rv.line, h / ui.u(1.0));
                for k in t.keys {
                    if k.usage == 0x4C {
                        remove_line = true; // Delete
                    }
                }
            });
        });
        rv.open();
        // the selected line, and its placeholders' values (from the private map, on this screen only)
        let sel = rv.line.and_then(|i| rv.lines.get(i)).cloned();
        if let Some(l) = &sel {
            let ph = diag::placeholders_in(l, &rv.map);
            if ph.is_empty() {
                ui.dim_label("Nothing was replaced in this line.");
            } else {
                let vals: Vec<String> = ph.iter().map(|p| format!("{p} = {}", rv.map[p])).collect();
                ui.dim_label(&format!("Replaced here (not in the report): {}", vals.join(", ")));
            }
        } else {
            ui.dim_label("Choose a line to see what was replaced in it.");
        }
        ui.row(|ui| {
            remove_line |= ui.button("Remove this line");
            remove_file = ui.button("Remove this file");
            save = ui.primary_button("Save the report");
            discard = ui.button("Discard");
        });
        if remove_line && sel.is_some() {
            rv.remove_line();
        }
        if remove_file {
            rv.remove_file();
        }
        if save {
            diag::write_manifest(&rv.r, &std::fs::read_to_string("/etc/os-release").unwrap_or_default().lines().find_map(|l| l.strip_prefix("VERSION_ID=").map(|v| v.trim_matches('"').to_string())).unwrap_or_default(), &rv.date, &rv.changes);
            self.report_saved.clear();
            self.send_status = match diag::pack(&rv.r.dir) {
                Ok(p) => {
                    println!("foxlabs: report saved to {p}");
                    let name = p.rsplit('/').next().unwrap_or("").to_string();
                    self.saved_sel = diag::packed(&format!("{}/Diagnostics", home())).iter().position(|n| *n == name);
                    if let Some(q) = self.assist_after_report.take() {
                        self.assistant.attach(&p);
                        self.assistant.input = q;
                        self.tab = ASSISTANT;
                    }
                    "Saved in ~/Diagnostics (the folder beside it is the same, unpacked). Nothing has been sent.".to_string()
                }
                Err(e) => format!("Could not pack it: {e}"),
            };
            self.review = None;
        } else if discard {
            let dir = rv.r.dir.clone();
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::remove_file(format!("{}/.cache/foxlabs/{}.redactions", home(), dir.rsplit('/').next().unwrap_or("")));
            println!("foxlabs: report discarded");
            if self.assist_after_report.take().is_some() {
                self.tab = ASSISTANT;
            }
            self.report_saved = "The report was thrown away.".into();
            self.review = None;
        }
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
            REPORTS => self.reports_tab(ui, ctl),
            PROJECTS => {
                if let projects::Action::Work(p) = self.projects.ui(ui, ctl) {
                    self.assistant.set_project(Some(p));
                    self.tab = ASSISTANT;
                }
            }
            _ => {
                if let assistant::Action::MakeReport(topic, prompt) = self.assistant.ui(ui, ctl) {
                    // a guided start: the topic's report, reviewed, then back here with it
                    self.assist_after_report = Some(prompt);
                    self.topic = topic;
                    self.rep_device.clear();
                    if self.describe.is_empty() {
                        self.describe = "Made for FoxLabs' assistant.".into();
                    }
                    self.tab = REPORTS;
                    self.start_report(ctl);
                }
            }
        }
        self.send_dialog(ui, ctl);
        self.clear_dialog(ui, ctl);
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
        site_detail: None,
        report_saved: String::new(),
        topic: 0,
        rep_device: String::new(),
        describe: String::new(),
        with_log: false,
        with_regs: false,
        linux_sel: None,
        compared: None,
        compared_sel: None,
        cmp_status: String::new(),
        rep_password: String::new(),
        making: Arc::new(Mutex::new(None)),
        review: None,
        saved_sel: None,
        confirm_send: None,
        confirm_clear: None,
        clear_at_start: args.iter().any(|a| a == "--confirm-clear"),
        clearing: Arc::new(Mutex::new(None)),
        sending: Arc::new(Mutex::new(None)),
        send_status: String::new(),
        log_pending: None,
        log_password: String::new(),
        log_status: String::new(),
        sites_given: opt("--sites").is_some(),
        assistant: assistant::Assistant::new(),
        assist_after_report: None,
        projects: projects::Projects::new(),
    };
    // --project NAME: the Assistant in Development mode on it (the tests)
    if let Some(n) = opt("--project") {
        match rustica_apps::project::Project::open(&n) {
            Ok(p) => {
                app.assistant.set_project(Some(p));
                app.tab = ASSISTANT;
            }
            Err(e) => eprintln!("foxlabs: {e}"),
        }
    }
    // --ask TEXT: the Assistant tab with TEXT in the question's field (the
    // Log Viewer's "Explain", the tests)
    if let Some(q) = opt("--ask") {
        app.tab = ASSISTANT;
        app.assistant.input = q;
    }
    if let Some(r) = opt("--attach") {
        app.assistant.attach(&r);
    }
    app.load();
    let probs = app.devs.iter().filter(|d| problem(d).is_some()).count();
    println!("foxlabs: {} devices, {} need attention", app.devs.len(), probs);
    // Without a window: a report saved, its path printed
    match opt("--report").as_deref() {
        // (LB7: for diagreport's Everything and Display reports)
        Some("gpu") if args.iter().any(|a| a == "--stdout") => {
            print!("{}", app.gpu_report());
            std::process::exit(0)
        }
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
    // --compare LINUX REPORT: a comparison shown at once (the overflow test)
    if let Some(i) = args.iter().position(|a| a == "--compare") {
        if let (Some(a), Some(b)) = (args.get(i + 1), args.get(i + 2)) {
            app.compare(a, b);
        }
    }
    let mut auto = args.iter().any(|a| a == "--run-suite");
    // --make TOPIC: a report made at once, the review open (the tests)
    let mut make = opt("--make").and_then(|t| diag::TOPICS.iter().position(|x| *x == t));
    // --ask-now: the question asked at once (the tests)
    let mut ask_now = args.iter().any(|a| a == "--ask-now");
    if let Err(e) = rustica_ui::run("FoxLabs", 960, 640, None, |ui, ctl| {
        if auto {
            auto = false;
            app.tab = 4;
            app.start_suite(ctl);
        }
        if ask_now {
            ask_now = false;
            app.assistant.refresh();
            app.assistant.ask();
        }
        if let Some(t) = make.take() {
            app.tab = REPORTS;
            app.topic = t;
            app.describe = opt("--describe").unwrap_or_else(|| "Made by foxlabs --make.".into());
            app.start_report(ctl);
        }
        app.frame(ui, ctl)
    }) {
        eprintln!("foxlabs: {e}");
        std::process::exit(1);
    }
}

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! sysmon: Rustica's System Monitor, an app (FoxDen step FD3, the apps
//! repository's org.rustica.sysmon), rebuilt in 0.2.61 (A3):
//!
//! - **Overview**: the processors, memory, the system disk and the
//!   network at a glance, then the processors' graph with one small graph
//!   a core, and memory's, over the last minute.
//! - **Processes**: every process (name, user, PID, CPU, memory,
//!   threads), sorted by a click on a column's title.
//! - **Storage**: each mounted filesystem, how full.
//! - **Network**: each link, its state, what it receives and sends.
//!
//! It asks for no permissions. The processors, memory and uptime come
//! from system_get_stats (0x91; since 0.2.61 with each CPU's idle time)
//! and system_get_version (0x90), which any process may call. Processes,
//! disks and network links are the snapshots sysinfod writes into
//! /run/sysinfo, which the sandbox shows only to the apps in
//! /usr/lib/sandbox/monitor (this one): it can look, never touch (no handle
//! to any process). Without them those pages say so. At start it prints
//! one line ("sysmon: 4 CPUs, ..."), and one when it first reads the
//! snapshots ("sysmon: N processes, M filesystems, K links").

use rustica_ui::gfx::Rect;
use rustica_ui::{Column, Icon, Row};
use rustica_ui::{Control, Ui};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

extern "C" {
    // The C library's system call (each architecture's in <rustux/arch.h>)
    fn __rx_syscall(n: i64, a: i64, b: i64, c: i64, d: i64, e: i64, f: i64) -> i64;
}

fn syscall(n: i64, a: i64, b: i64) -> i64 {
    unsafe { __rx_syscall(n, a, b, 0, 0, 0, 0) }
}

/// system_get_stats' fields (11), then the CPUs' count and their idle
/// times (a kernel before 0.2.61 leaves those 0)
#[derive(Default, Clone)]
struct Stats {
    total_bytes: u64,
    free_bytes: u64,
    uptime: u64,
    cpus: u64,
    idle_time: u64,
    threads: u64,
    kernel_heap: u64,
    kernel_heap_used: u64,
    core_idle: Vec<u64>,
}

fn stats() -> Option<Stats> {
    let mut f = [0u64; 12 + 64];
    if syscall(0x91, f.as_mut_ptr() as i64, std::mem::size_of_val(&f) as i64) != 0 {
        return None;
    }
    let n = (f[11] as usize).min(64);
    Some(Stats {
        total_bytes: f[0],
        free_bytes: f[1],
        uptime: f[3],
        cpus: f[4],
        idle_time: f[5],
        threads: f[6],
        kernel_heap: f[9],
        kernel_heap_used: f[10],
        core_idle: f[12..12 + n].to_vec(),
    })
}

fn version() -> String {
    let mut b = [0u8; 256];
    if syscall(0x90, b.as_mut_ptr() as i64, b.len() as i64) < 0 {
        return String::new();
    }
    let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..n]).trim().to_string()
}

fn mib(b: u64) -> String {
    if b >= 1 << 30 {
        format!("{:.1} GiB", b as f64 / (1u64 << 30) as f64)
    } else {
        format!("{} MiB", b >> 20)
    }
}

/// Bytes, any size
fn size(b: u64) -> String {
    if b >= 1 << 30 {
        mib(b)
    } else if b >= 1 << 20 {
        format!("{:.1} MiB", b as f64 / (1u64 << 20) as f64)
    } else if b >= 1 << 10 {
        format!("{} KiB", b >> 10)
    } else {
        format!("{b} B")
    }
}

fn rate(bps: f64) -> String {
    format!("{}/s", size(bps.max(0.0) as u64))
}

fn uptime(ns: u64) -> String {
    let s = ns / 1_000_000_000;
    let (d, h, m) = (s / 86400, s / 3600 % 24, s / 60 % 60);
    if d > 0 {
        format!("{d}d {h}h {m}m")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m {}s", s % 60)
    }
}

const POINTS: usize = 60;

fn push(v: &mut Vec<f32>, x: f32) {
    v.push(x);
    if v.len() > POINTS {
        v.remove(0);
    }
}

#[derive(Clone)]
struct Proc {
    pid: u64,
    user: String,
    threads: u64,
    mem: u64,
    cpu_ns: u64,
    name: String,
    /// Of the whole machine, over the last two seconds
    pct: f32,
}

#[derive(Clone)]
struct Disk {
    mount: String,
    dev: String,
    kind: String,
    total: u64,
    free: u64,
}

#[derive(Clone)]
struct Link {
    name: String,
    driver: String,
    state: String,
    rx: u64,
    tx: u64,
    rx_rate: f64,
    tx_rate: f64,
}

const TABS: [&str; 4] = ["Overview", "Processes", "Storage", "Network"];
const COLS: [&str; 6] = ["Name", "User", "PID", "CPU", "Memory", "Threads"];

struct Mon {
    last: Option<(Stats, Instant)>,
    now: Stats,
    cpu: Vec<f32>, // 0..1, a point a second
    cores: Vec<Vec<f32>>,
    mem: Vec<f32>,
    net_hist: Vec<f32>, // bytes a second, received and sent
    version: String,
    // The snapshots (None: not readable here)
    procs: Option<Vec<Proc>>,
    disks: Option<Vec<Disk>>,
    links: Option<Vec<Link>>,
    snap_at: Option<(Instant, u64)>, // when read, and the uptime then
    prev_cpu: HashMap<u64, u64>,
    prev_net: HashMap<String, (u64, u64)>,
    told: bool,
    tab: usize,
    sort: usize,
    desc: bool,
    sel: Option<usize>,
    /// FoxLabs' assistant (AI4, 2026-12-22): Some((on, apps allowed)) when
    /// this app's sandbox has /svc/lab-app (the image's
    /// /usr/lib/sandbox/lab lists it); checked in the background
    lab: Arc<Mutex<Option<(bool, bool)>>>,
    /// The question asked about a process, and its answer when it came
    explain: Arc<Mutex<Option<(String, Option<Result<String, String>>)>>>,
}

fn read_snap(name: &str) -> Option<String> {
    std::fs::read_to_string(format!("/run/sysinfo/{name}")).ok()
}

impl Mon {
    fn sample(&mut self) {
        let Some(s) = stats() else { return };
        if let Some((prev, _)) = &self.last {
            let dt = s.uptime.saturating_sub(prev.uptime) as f64;
            let wall = dt * s.cpus.max(1) as f64;
            let idle = s.idle_time.saturating_sub(prev.idle_time) as f64;
            push(&mut self.cpu, if wall > 0.0 { (1.0 - idle / wall).clamp(0.0, 1.0) as f32 } else { 0.0 });
            if self.cores.len() != s.core_idle.len() {
                self.cores = vec![Vec::new(); s.core_idle.len()];
            }
            for (k, now) in s.core_idle.iter().enumerate() {
                let was = prev.core_idle.get(k).copied().unwrap_or(*now);
                let busy = if dt > 0.0 { (1.0 - now.saturating_sub(was) as f64 / dt).clamp(0.0, 1.0) } else { 0.0 };
                push(&mut self.cores[k], busy as f32);
            }
        }
        let used = s.total_bytes.saturating_sub(s.free_bytes);
        push(&mut self.mem, if s.total_bytes > 0 { used as f32 / s.total_bytes as f32 } else { 0.0 });
        self.now = s.clone();
        self.last = Some((s, Instant::now()));
    }

    /// The snapshots, every two seconds: CPU shares and rates from the
    /// difference with the last ones
    fn read_snapshots(&mut self) {
        let up = self.now.uptime;
        let dt = self.snap_at.map(|(_, u)| up.saturating_sub(u) as f64).unwrap_or(0.0);
        let cpus = self.now.cpus.max(1) as f64;
        let prev_cpu = std::mem::take(&mut self.prev_cpu);
        let mut seen_cpu = HashMap::new();
        self.procs = read_snap("processes").map(|t| {
            let mut v = Vec::new();
            for l in t.lines() {
                let f: Vec<&str> = l.splitn(6, '\t').collect();
                if f.len() < 6 {
                    continue;
                }
                let pid = f[0].parse().unwrap_or(0);
                let cpu_ns: u64 = f[4].parse().unwrap_or(0);
                let pct = match prev_cpu.get(&pid) {
                    Some(&w) if dt > 0.0 => (cpu_ns.saturating_sub(w) as f64 / (dt * cpus) * 100.0) as f32,
                    _ => 0.0,
                };
                seen_cpu.insert(pid, cpu_ns);
                v.push(Proc { pid, user: f[1].into(), threads: f[2].parse().unwrap_or(0), mem: f[3].parse().unwrap_or(0), cpu_ns, name: f[5].into(), pct });
            }
            v
        });
        self.prev_cpu = seen_cpu;
        self.disks = read_snap("disks").map(|t| {
            t.lines()
                .filter_map(|l| {
                    let f: Vec<&str> = l.split('\t').collect();
                    (f.len() >= 5).then(|| Disk { mount: f[0].into(), dev: f[1].into(), kind: f[2].into(), total: f[3].parse().unwrap_or(0), free: f[4].parse().unwrap_or(0) })
                })
                .filter(|d| d.total > 0)
                .collect()
        });
        let secs = dt / 1e9;
        let prev_net = std::mem::take(&mut self.prev_net);
        let mut seen_net = HashMap::new();
        self.links = read_snap("net").map(|t| {
            let mut v = Vec::new();
            // NAME DRIVER MAC STATE mtu N rx F tx F RXBYTES TXBYTES
            for l in t.lines() {
                let w: Vec<&str> = l.split_whitespace().collect();
                if w.len() < 12 || w[0] == "lo" {
                    continue;
                }
                let (rx, tx): (u64, u64) = (w[10].parse().unwrap_or(0), w[11].parse().unwrap_or(0));
                let (prx, ptx) = prev_net.get(w[0]).copied().unwrap_or((rx, tx));
                let r = |a: u64, b: u64| if secs > 0.0 { a.saturating_sub(b) as f64 / secs } else { 0.0 };
                seen_net.insert(w[0].to_string(), (rx, tx));
                v.push(Link { name: w[0].into(), driver: w[1].replace('_', " "), state: w[3].into(), rx, tx, rx_rate: r(rx, prx), tx_rate: r(tx, ptx) });
            }
            v
        });
        self.prev_net = seen_net;
        if let Some(l) = &self.links {
            let total: f64 = l.iter().map(|x| x.rx_rate + x.tx_rate).sum();
            push(&mut self.net_hist, total as f32);
        }
        if !self.told {
            self.told = true;
            match (&self.procs, &self.disks, &self.links) {
                (Some(p), Some(d), Some(l)) => println!("sysmon: {} processes, {} filesystems, {} links", p.len(), d.len(), l.len()),
                _ => println!("sysmon: no /run/sysinfo here (sysinfod, /usr/lib/sandbox/monitor): processes, storage and network not shown"),
            }
        }
        self.snap_at = Some((Instant::now(), up));
    }

    /// A graph of `values` (0..1, or up to `max`), newest at the right;
    /// `h` in units
    fn graph(ui: &mut Ui, values: &[f32], max: f32, color: u32, h: f32, grid: bool) {
        let w = ui.available_width();
        let r = ui.alloc(w, ui.u(h));
        let th = ui.theme;
        ui.canvas.fill_rounded(r, ui.u(6.0), th.surface);
        let inner = r.shrink(ui.u(5.0));
        if grid {
            for q in 1..4 {
                let y = (inner.y + inner.h * q as f32 / 4.0).round();
                ui.canvas.fill_rect(Rect::new(inner.x, y, inner.w, 1.0), th.border);
            }
        }
        let step = inner.w / POINTS as f32;
        let n = values.len();
        for (i, v) in values.iter().enumerate() {
            let f = if max > 0.0 { v / max } else { 0.0 };
            let bh = (inner.h * f.clamp(0.0, 1.0)).max(1.0);
            let x0 = (inner.x + inner.w - step * (n - i) as f32).round();
            let x1 = (inner.x + inner.w - step * (n - i - 1) as f32).round();
            ui.canvas.fill_rect(Rect::new(x0, inner.y + inner.h - bh, (x1 - x0 - 1.0).max(1.0), bh), color);
        }
    }

    /// A tile of the overview: a title, a large value, a line under it
    fn tile(ui: &mut Ui, w: f32, title: &str, value: &str, sub: &str, color: u32) {
        let h = ui.u(84.0);
        let r = ui.alloc(w, h);
        let th = ui.theme;
        ui.canvas.fill_rounded(r, ui.u(10.0), th.surface);
        ui.canvas.fill_rounded(Rect::new(r.x, r.y + ui.u(12.0), ui.u(3.0), h - ui.u(24.0)), ui.u(1.5), color);
        let px = ui.font_px();
        let x = r.x + ui.u(14.0);
        let (y1, y2, y3) = (r.y + ui.u(10.0), r.y + ui.u(30.0), r.y + ui.u(58.0));
        ui.canvas.text(&mut ui.face, x, y1, title, px * 0.85, th.dim);
        ui.canvas.text(&mut ui.bold, x, y2, value, px * 1.35, th.text);
        ui.canvas.text(&mut ui.face, x, y3, sub, px * 0.8, th.dim);
    }

    fn root_disk(&self) -> Option<Disk> {
        self.disks.as_ref()?.iter().find(|d| d.mount == "/").cloned()
    }

    fn overview(&mut self, ui: &mut Ui) {
        let s = self.now.clone();
        let th = ui.theme;
        let used = s.total_bytes.saturating_sub(s.free_bytes);
        let cpu_now = self.cpu.last().map(|v| format!("{:.0}%", v * 100.0)).unwrap_or_else(|| "…".into());
        let gap = ui.u(8.0);
        let w = ui.available_width();
        let tw = ((w - 3.0 * gap) / 4.0).floor();
        let disk = self.root_disk();
        let net = self.links.as_ref().map(|l| (l.iter().map(|x| x.rx_rate).sum::<f64>(), l.iter().map(|x| x.tx_rate).sum::<f64>()));
        ui.row(|ui| {
            Self::tile(ui, tw, "Processors", &cpu_now, &format!("{} cores \u{b7} {} threads", s.cpus, s.threads), th.good);
            Self::tile(ui, tw, "Memory", &mib(used), &format!("of {}", mib(s.total_bytes)), th.accent);
            match &disk {
                Some(d) => Self::tile(
                    ui,
                    tw,
                    "System disk",
                    &format!("{:.0}% full", d.total.saturating_sub(d.free) as f64 / d.total as f64 * 100.0),
                    &format!("{} free of {}", size(d.free), size(d.total)),
                    th.warning,
                ),
                None => Self::tile(ui, tw, "System disk", "\u{2014}", "not shown here", th.warning),
            }
            match net {
                Some((rx, tx)) => Self::tile(ui, tw, "Network", &rate(rx + tx), &format!("\u{2193} {}  \u{2191} {}", rate(rx), rate(tx)), th.info),
                None => Self::tile(ui, tw, "Network", "\u{2014}", "not shown here", th.info),
            }
        });
        ui.row(|ui| {
            ui.label("Processors");
            ui.dim_label(&format!("{cpu_now} over the last minute"));
        });
        Self::graph(ui, &self.cpu, 1.0, th.good, 120.0, true);
        // A small graph a core, four to a row
        if self.cores.len() > 1 {
            let per = 4usize.min(self.cores.len());
            let cw = ((w - gap * (per as f32 - 1.0)) / per as f32).floor();
            for (row, chunk) in self.cores.chunks(per).enumerate() {
                ui.row(|ui| {
                    for (k, c) in chunk.iter().enumerate() {
                        ui.column(cw, |ui| {
                            let n = row * per + k;
                            ui.dim_label(&format!("Core {n}: {:.0}%", c.last().copied().unwrap_or(0.0) * 100.0));
                            Self::graph(ui, c, 1.0, th.good, 44.0, false);
                        });
                    }
                });
            }
        }
        ui.row(|ui| {
            ui.label("Memory");
            ui.dim_label(&format!("{} of {} \u{b7} kernel heap {} of {}", mib(used), mib(s.total_bytes), mib(s.kernel_heap_used), mib(s.kernel_heap)));
        });
        Self::graph(ui, &self.mem, 1.0, th.accent, 90.0, true);
        ui.dim_label(&format!("Up {} \u{b7} {}", uptime(s.uptime), self.version));
    }

    fn not_here(ui: &mut Ui) {
        ui.note("This page needs the system information service (sysinfod) and System Monitor listed in /usr/lib/sandbox/monitor, as they come with the system.");
    }

    fn processes(&mut self, ui: &mut Ui) {
        let Some(mut list) = self.procs.clone() else { return Self::not_here(ui) };
        let (sort, desc) = (self.sort, self.desc);
        list.sort_by(|a, b| {
            let o = match sort {
                0 => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                1 => a.user.cmp(&b.user),
                2 => a.pid.cmp(&b.pid),
                3 => a.pct.partial_cmp(&b.pct).unwrap_or(std::cmp::Ordering::Equal).then(a.cpu_ns.cmp(&b.cpu_ns)),
                4 => a.mem.cmp(&b.mem),
                _ => a.threads.cmp(&b.threads),
            };
            if desc {
                o.reverse()
            } else {
                o
            }
        });
        let total_mem: u64 = list.iter().map(|p| p.mem).sum();
        ui.dim_label(&format!(
            "{} processes \u{b7} {} in their own memory \u{b7} sorted by {} ({})",
            list.len(),
            mib(total_mem),
            COLS[sort],
            if desc { "most first" } else { "least first" }
        ));
        let rows: Vec<Row> = list
            .iter()
            .map(|p| Row { icon: Icon::None, cells: vec![p.name.clone(), p.user.clone(), p.pid.to_string(), format!("{:.1}%", p.pct), size(p.mem), p.threads.to_string()] })
            .collect();
        let mut titles: Vec<String> = COLS.iter().map(|c| c.to_string()).collect();
        titles[sort] = format!("{} {}", COLS[sort], if desc { "\u{2193}" } else { "\u{2191}" });
        let widths = [0.0, 90.0, 70.0, 70.0, 100.0, 70.0];
        let cols: Vec<Column> = titles.iter().zip(widths).enumerate().map(|(k, (t, w))| Column { title: t.as_str(), width: w, right: k >= 2 }).collect();
        // Explain (AI4): why the chosen process uses what it does, asked of
        // FoxLabs' assistant with only what this page shows
        let lab = *self.lab.lock().unwrap();
        if let (Some((on, apps)), Some(p)) = (lab, self.sel.and_then(|i| list.get(i))) {
            let busy = matches!(self.explain.lock().unwrap().as_ref(), Some((_, None)));
            ui.row(|ui| {
                if on && apps && !busy && ui.button("Explain\u{2026}") {
                    let q = format!(
                        "Why is this process using the CPU and memory it does on my Rustica computer, and is that normal? It is {} (pid {}, user {}): {:.1}% of the whole machine's CPU over the last two seconds, {} of its own memory, {} threads. The computer has {} CPUs and {} of {} memory in use. What is this program, what might it be doing, and what could I do about it?",
                        p.name, p.pid, p.user, p.pct, size(p.mem), p.threads, self.now.cpus,
                        mib(self.now.total_bytes.saturating_sub(self.now.free_bytes)), mib(self.now.total_bytes)
                    );
                    *self.explain.lock().unwrap() = Some((p.name.clone(), None));
                    let slot = self.explain.clone();
                    println!("sysmon: explain asked about {} (pid {})", p.name, p.pid);
                    std::thread::spawn(move || {
                        let a = rustica_ui::lab::ask(&q);
                        println!("sysmon: explain {}", if a.is_ok() { "answered" } else { "failed" });
                        if let Some(e) = slot.lock().unwrap().as_mut() {
                            e.1 = Some(a);
                        }
                    });
                }
                if !on {
                    ui.dim_label("FoxLabs' assistant is off (FoxLabs > Assistant)");
                } else if !apps {
                    ui.dim_label("To explain here, allow \u{201c}Questions from apps\u{201d} in FoxLabs > Assistant > Settings");
                }
            });
        }
        let shown = self.explain.lock().unwrap().clone();
        if let Some((name, answer)) = shown {
            let h = ui.u(130.0);
            ui.group("explain", &format!("About {name}"), |ui| {
                match &answer {
                    None => ui.note("Asking FoxLabs' assistant\u{2026}"),
                    Some(Ok(t)) => ui.scroll_area("explain-text", h, |ui| {
                        for para in t.split('\n') {
                            ui.note(&para.replace("**", ""));
                        }
                    }),
                    Some(Err(e)) => ui.note(&format!("Not answered: {e}")),
                }
                if answer.is_some() && ui.button("Close") {
                    *self.explain.lock().unwrap() = None;
                }
            });
        }
        let resp = ui.table("procs", &cols, &rows, &mut self.sel, 0.0);
        if let Some(k) = resp.header {
            if k == self.sort {
                self.desc = !self.desc;
            } else {
                self.sort = k;
                // Names and users A to Z; numbers the largest first
                self.desc = k >= 3;
            }
            println!("sysmon: sorted by {}", COLS[k].to_lowercase());
        }
    }

    fn storage(&mut self, ui: &mut Ui) {
        let Some(list) = self.disks.clone() else { return Self::not_here(ui) };
        let th = ui.theme;
        for (k, d) in list.iter().enumerate() {
            let used = d.total.saturating_sub(d.free);
            let f = used as f32 / d.total.max(1) as f32;
            ui.group(&format!("disk{k}"), &d.mount, |ui| {
                ui.dim_label(&format!("{} \u{b7} {}", d.dev, d.kind));
                let w = ui.available_width();
                let r = ui.alloc(w, ui.u(14.0));
                ui.canvas.fill_rounded(r, ui.u(7.0), th.surface_hover);
                let c = if f > 0.9 { th.danger } else if f > 0.75 { th.warning } else { th.accent };
                ui.canvas.fill_rounded(Rect::new(r.x, r.y, (r.w * f).max(ui.u(14.0)), r.h), ui.u(7.0), c);
                ui.dim_label(&format!("{} used of {} ({:.0}%), {} free", size(used), size(d.total), f * 100.0, size(d.free)));
            });
        }
        if list.is_empty() {
            ui.dim_label("No filesystems.");
        }
    }

    fn network(&mut self, ui: &mut Ui) {
        let Some(list) = self.links.clone() else { return Self::not_here(ui) };
        let th = ui.theme;
        let max = self.net_hist.iter().copied().fold(1024.0f32, f32::max);
        ui.row(|ui| {
            ui.label("All links");
            ui.dim_label(&format!("{} at most over the last minute", rate(max as f64)));
        });
        Self::graph(ui, &self.net_hist, max, th.info, 100.0, true);
        for (k, l) in list.iter().enumerate() {
            ui.group(&format!("link{k}"), &l.name, |ui| {
                let state = match l.state.as_str() {
                    "up" => "connected",
                    "no-carrier" => "no cable",
                    s => s,
                };
                ui.dim_label(&format!("{} \u{b7} {state}", l.driver));
                ui.label(&format!("\u{2193} {}   \u{2191} {}", rate(l.rx_rate), rate(l.tx_rate)));
                ui.dim_label(&format!("received {}, sent {} since it started", size(l.rx), size(l.tx)));
            });
        }
        if list.is_empty() {
            ui.dim_label("No network links.");
        }
    }

    fn frame(&mut self, ui: &mut Ui, ctl: &mut Control) {
        for k in std::mem::take(&mut ui.input.keys) {
            if k.usage == rustica_ui::ui::keys::ESC || (k.ctrl() && k.usage == 0x14) {
                ctl.quit = true;
            }
        }
        if self.last.as_ref().is_none_or(|(_, t)| t.elapsed() >= Duration::from_millis(950)) {
            self.sample();
        }
        if self.snap_at.is_none_or(|(t, _)| t.elapsed() >= Duration::from_millis(1950)) {
            self.read_snapshots();
        }
        ctl.wake_after = Some(Duration::from_secs(1));
        ui.heading("System Monitor");
        let before = self.tab;
        ui.tabs("pages", &TABS, &mut self.tab);
        if self.tab != before {
            println!("sysmon: page {}", TABS[self.tab].to_lowercase());
        }
        match self.tab {
            0 => ui.scroll_page("overview", 0.0, |ui| self.overview(ui)),
            1 => self.processes(ui),
            2 => ui.scroll_page("storage", 0.0, |ui| self.storage(ui)),
            _ => ui.scroll_page("network", 0.0, |ui| self.network(ui)),
        }
    }
}

fn main() {
    let Some(s) = stats() else {
        eprintln!("sysmon: system_get_stats failed");
        std::process::exit(1);
    };
    println!(
        "sysmon: {} CPUs, {} of {} memory in use, up {}",
        s.cpus,
        mib(s.total_bytes.saturating_sub(s.free_bytes)),
        mib(s.total_bytes),
        uptime(s.uptime)
    );
    let page = match std::env::args().nth(1).as_deref() {
        Some("--processes") => 1,
        Some("--storage") => 2,
        Some("--network") => 3,
        _ => 0,
    };
    let mut m = Mon {
        last: None,
        now: s,
        cpu: Vec::new(),
        cores: Vec::new(),
        mem: Vec::new(),
        net_hist: Vec::new(),
        version: version(),
        procs: None,
        disks: None,
        links: None,
        snap_at: None,
        prev_cpu: HashMap::new(),
        prev_net: HashMap::new(),
        told: false,
        tab: page,
        sort: 3,
        desc: true,
        sel: None,
        lab: Arc::new(Mutex::new(None)),
        explain: Arc::new(Mutex::new(None)),
    };
    // Whether FoxLabs' assistant may be asked from here (no /svc/lab-app:
    // None at once); asked again each minute, as its owner may turn it on
    let lab = m.lab.clone();
    std::thread::spawn(move || loop {
        let s = rustica_ui::lab::status();
        if *lab.lock().unwrap() != s {
            println!("sysmon: FoxLabs' assistant {}", match s { None => "not reachable from here", Some((true, true)) => "may be asked", Some((true, false)) => "on, apps not allowed", Some((false, _)) => "off" });
        }
        *lab.lock().unwrap() = s;
        std::thread::sleep(Duration::from_secs(60));
    });
    if let Err(e) = rustica_ui::run("System Monitor", 640, 520, None, |ui, ctl| m.frame(ui, ctl)) {
        eprintln!("sysmon: {e}");
        std::process::exit(1);
    }
}

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! clock: Rustica's Clock, an app that comes with the system (2026-12-10,
//! AP1; org.rustica.clock): the time and date, world clocks, alarms, a
//! timer and a stopwatch. Its one permission is `audio` (the alarm's and
//! the timer's sound, through /svc/sound); what it keeps (the world clocks
//! and the alarms) is in its own folder, `$XDG_CONFIG_HOME/clock.conf`.
//! Alarms ring while the Clock is open (it may be minimized), with a
//! notification; there is no service yet that wakes it.
//!
//! `clock --tab N` opens on a tab (0 Clock ... 4 Stopwatch); at start it
//! prints one line ("clock: 2 world clocks, 1 alarm").

use rustica_ui::clock::{self, Formats, Tm};
use rustica_ui::gfx::Rect;
use rustica_ui::{Control, Request, Ui};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

extern "C" {
    fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
    fn tzset();
}

#[repr(C)]
struct RxSound {
    ch: u32,
    rate: u32,
    channels: u32,
    credit: usize,
}

extern "C" {
    fn rx_sound_open(s: *mut RxSound, rate: u32, channels: u32) -> i32;
    fn rx_sound_write(s: *mut RxSound, samples: *const i16, frames: usize) -> isize;
    fn rx_sound_close(s: *mut RxSound);
}

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// The zones the C library knows: name and POSIX rule
fn zones() -> Vec<(String, String)> {
    std::fs::read_to_string("/usr/share/zoneinfo/zones")
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| l.split_once(' ').map(|(n, r)| (n.to_string(), r.trim().to_string())))
        .collect()
}

/// The time t in another zone (TZ set to its rule for the moment)
fn zone_time(rule: &str, t: i64) -> Tm {
    let old = std::env::var("TZ").ok();
    std::env::set_var("TZ", rule);
    let mut tm = Tm::default();
    unsafe {
        tzset();
        localtime_r(&t, &mut tm);
    }
    match old {
        Some(v) => std::env::set_var("TZ", v),
        None => std::env::remove_var("TZ"),
    }
    unsafe { tzset() };
    tm
}

/// Minutes between a zone's time and the local time, as "+6 h" or "same"
fn offset_text(z: &Tm, here: &Tm) -> String {
    let mins = |t: &Tm| (t.yday as i64 + t.year as i64 * 400) * 1440 + t.hour as i64 * 60 + t.min as i64;
    let d = mins(z) - mins(here);
    if d == 0 {
        return "same time".into();
    }
    let (h, m) = (d.abs() / 60, d.abs() % 60);
    let sign = if d > 0 { "+" } else { "-" };
    if m == 0 { format!("{sign}{h} h") } else { format!("{sign}{h} h {m} min") }
}

#[derive(Clone)]
struct Alarm {
    hour: u32,
    min: u32,
    /// A bit a day, Sunday first; 0: once
    days: u8,
    on: bool,
    label: String,
    /// The minute it last rang (days since 1970 * 1440 + minute), so it
    /// rings once a minute at most
    rang: i64,
}

impl Alarm {
    fn days_text(&self) -> String {
        match self.days {
            0 => "once".into(),
            0x7F => "every day".into(),
            0x3E => "weekdays".into(),
            0x41 => "weekends".into(),
            d => (0..7).filter(|i| d & 1 << i != 0).map(|i| DAYS[i]).collect::<Vec<_>>().join(" "),
        }
    }
}

/// A sound played over and over until stopped: three short beeps a second
struct Ringer {
    stop: Arc<AtomicBool>,
}

impl Ringer {
    fn start() -> Ringer {
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        std::thread::spawn(move || {
            let rate = 48000u32;
            let mut snd = RxSound { ch: 0, rate: 0, channels: 0, credit: 0 };
            if unsafe { rx_sound_open(&mut snd, rate, 1) } != 0 {
                eprintln!("clock: no sound service (the alarm is silent)");
                return;
            }
            // 1 s: three 120 ms beeps at 880 Hz, then quiet
            let mut pcm = vec![0i16; rate as usize];
            for b in 0..3 {
                let start = b * (rate as usize / 6);
                for i in 0..(rate as usize * 12 / 100) {
                    let t = i as f32 / rate as f32;
                    let env = (i as f32 / 400.0).min(1.0) * ((rate as usize * 12 / 100 - i) as f32 / 400.0).min(1.0);
                    pcm[start + i] = ((t * 880.0 * std::f32::consts::TAU).sin() * 9000.0 * env) as i16;
                }
            }
            for _ in 0..600 {
                if s2.load(Ordering::Relaxed) {
                    break;
                }
                unsafe { rx_sound_write(&mut snd, pcm.as_ptr(), pcm.len()) };
            }
            unsafe { rx_sound_close(&mut snd) };
        });
        Ringer { stop }
    }
}

impl Drop for Ringer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct App {
    tab: usize,
    all_zones: Vec<(String, String)>,
    world: Vec<String>,
    zone_filter: String,
    zone_pick: Option<usize>,
    adding_zone: bool,
    alarms: Vec<Alarm>,
    editing: Option<usize>,
    edit: Alarm,
    edit_time: String,
    alarm_pick: Option<usize>,
    /// Ringing: what for (an alarm's label or "Timer"), and its sound
    ringing: Option<(String, Ringer)>,
    snooze_until: Option<(Instant, String)>,
    timer_text: String,
    timer_total: Duration,
    timer_left: Duration,
    timer_since: Option<Instant>,
    watch_base: Duration,
    watch_since: Option<Instant>,
    laps: Vec<Duration>,
    status: String,
}

fn conf_path() -> String {
    let dir = std::env::var("XDG_CONFIG_HOME")
        .unwrap_or_else(|_| format!("{}/.config/apps/org.rustica.clock", std::env::var("HOME").unwrap_or_default()));
    let _ = std::fs::create_dir_all(&dir);
    format!("{dir}/clock.conf")
}

fn hms(d: Duration, tenths: bool) -> String {
    let s = d.as_secs();
    let (h, m, sec) = (s / 3600, s / 60 % 60, s % 60);
    let t = if h > 0 { format!("{h}:{m:02}:{sec:02}") } else { format!("{m:02}:{sec:02}") };
    if tenths { format!("{t}.{}", d.subsec_millis() / 100) } else { t }
}

/// "5", "5:30", "1:05:00": a duration (minutes, minutes:seconds, h:m:s)
fn parse_duration(t: &str) -> Option<Duration> {
    let parts: Vec<u64> = t.trim().split(':').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    let s = match parts.as_slice() {
        [m] => m * 60,
        [m, s] => m * 60 + s,
        [h, m, s] => h * 3600 + m * 60 + s,
        _ => return None,
    };
    (s > 0 && s < 100 * 3600).then(|| Duration::from_secs(s))
}

/// "7:30", "07:30", "7:30 pm": hour and minute
fn parse_time(t: &str) -> Option<(u32, u32)> {
    let t = t.trim().to_ascii_lowercase();
    let (t, pm, am) = if let Some(x) = t.strip_suffix("pm") { (x.trim().to_string(), true, false) } else if let Some(x) = t.strip_suffix("am") { (x.trim().to_string(), false, true) } else { (t, false, false) };
    let (h, m) = t.split_once(':').unwrap_or((t.as_str(), "0"));
    let (mut h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    if pm || am {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = h % 12 + if pm { 12 } else { 0 };
    }
    (h < 24 && m < 60).then_some((h, m))
}

impl App {
    fn load(&mut self) {
        let text = std::fs::read_to_string(conf_path()).unwrap_or_default();
        for l in text.lines() {
            let mut w = l.splitn(2, ' ');
            match (w.next(), w.next()) {
                (Some("zone"), Some(z)) => self.world.push(z.trim().to_string()),
                (Some("alarm"), Some(rest)) => {
                    // HH:MM DAYS on|off LABEL
                    let f: Vec<&str> = rest.splitn(4, ' ').collect();
                    if f.len() < 3 {
                        continue;
                    }
                    let Some((h, m)) = parse_time(f[0]) else { continue };
                    self.alarms.push(Alarm {
                        hour: h,
                        min: m,
                        days: f[1].parse().unwrap_or(0),
                        on: f[2] == "on",
                        label: f.get(3).unwrap_or(&"").to_string(),
                        rang: 0,
                    });
                }
                _ => {}
            }
        }
    }

    fn save(&self) {
        let mut out = String::from("# The Clock's world clocks and alarms\n");
        for z in &self.world {
            out += &format!("zone {z}\n");
        }
        for a in &self.alarms {
            out += &format!("alarm {:02}:{:02} {} {} {}\n", a.hour, a.min, a.days, if a.on { "on" } else { "off" }, a.label);
        }
        if let Err(e) = std::fs::write(conf_path(), out) {
            eprintln!("clock: cannot save: {e}");
        }
    }

    fn ring(&mut self, what: String, ctl: &mut Control) {
        println!("clock: ringing: {what}");
        ctl.requests.push(Request::Notify(format!("Clock: {what}")));
        self.ringing = Some((what, Ringer::start()));
    }

    /// Alarms due this minute, the timer's end, a snooze's end
    fn check(&mut self, ctl: &mut Control) {
        let t = clock::now();
        let tm = clock::local(t);
        let minute = t.div_euclid(60);
        let mut due = None;
        for a in self.alarms.iter_mut() {
            if !a.on || a.rang == minute || a.hour != tm.hour as u32 || a.min != tm.min as u32 {
                continue;
            }
            if a.days != 0 && a.days & 1 << tm.wday == 0 {
                continue;
            }
            a.rang = minute;
            if a.days == 0 {
                a.on = false; // a one-time alarm turns itself off
            }
            due = Some(if a.label.is_empty() { format!("Alarm {:02}:{:02}", a.hour, a.min) } else { a.label.clone() });
        }
        if let Some(w) = due {
            self.save();
            self.ring(w, ctl);
        }
        if let Some(since) = self.timer_since {
            if since.elapsed() >= self.timer_left {
                self.timer_since = None;
                self.timer_left = Duration::ZERO;
                self.ring("Timer done".into(), ctl);
            }
        }
        if let Some((until, what)) = self.snooze_until.clone() {
            if Instant::now() >= until {
                self.snooze_until = None;
                self.ring(what, ctl);
            }
        }
    }

    fn big(ui: &mut Ui, text: &str, px: f32) {
        let w = ui.available_width();
        let tw = ui.sized_text_width(text, px, true);
        let h = px * 1.3 * ui.scale;
        let r = ui.alloc(w, h);
        let c = ui.theme.text;
        ui.sized_text_at(r.x + ((w - tw) / 2.0).max(0.0), r.y, text, px, c, true);
    }

    fn centered(ui: &mut Ui, text: &str, px: f32, dim: bool) {
        let w = ui.available_width();
        let tw = ui.sized_text_width(text, px, false);
        let r = ui.alloc(w, px * 1.5 * ui.scale);
        let c = if dim { ui.theme.dim } else { ui.theme.text };
        ui.sized_text_at(r.x + ((w - tw) / 2.0).max(0.0), r.y, text, px, c, false);
    }

    fn clock_tab(&mut self, ui: &mut Ui) {
        let f = Formats::current();
        let tm = clock::local(clock::now());
        ui.space(24.0);
        Self::big(ui, &f.time(&tm), 64.0);
        Self::centered(ui, &f.date(&tm), 18.0, true);
        let zone = std::fs::read_to_string("/etc/timezone").unwrap_or_default();
        Self::centered(ui, zone.trim(), 14.0, true);
    }

    fn world_tab(&mut self, ui: &mut Ui) {
        let f = Formats::current();
        let t = clock::now();
        let here = clock::local(t);
        if self.world.is_empty() && !self.adding_zone {
            ui.dim_label("No world clocks yet: Add one to see the time elsewhere.");
        }
        let mut remove = None;
        for (i, z) in self.world.iter().enumerate() {
            let Some((_, rule)) = self.all_zones.iter().find(|(n, _)| n == z) else { continue };
            let tm = zone_time(rule, t);
            let city = z.rsplit('/').next().unwrap_or(z).replace('_', " ");
            ui.push_id(&i.to_string());
            ui.row(|ui| {
                ui.column(ui.u(170.0), |ui| {
                    ui.label(&city);
                    ui.dim_label(&offset_text(&tm, &here));
                });
                ui.column(ui.u(200.0), |ui| {
                    ui.heading(&f.time(&tm));
                    ui.dim_label(&f.short_date(&tm));
                });
                if ui.button("Remove") {
                    remove = Some(i);
                }
            });
            ui.pop_id();
            ui.separator();
        }
        if let Some(i) = remove {
            self.world.remove(i);
            self.save();
        }
        if !self.adding_zone {
            if ui.button("Add a world clock") {
                self.adding_zone = true;
                self.zone_filter.clear();
                self.zone_pick = None;
                ui.set_focus("zone-filter");
            }
            return;
        }
        ui.row(|ui| {
            ui.label("Find a city:");
            let w = ui.u(220.0);
            ui.text_field("zone-filter", &mut self.zone_filter, w);
        });
        let q = self.zone_filter.to_lowercase();
        let names: Vec<String> = self
            .all_zones
            .iter()
            .map(|(n, _)| n.clone())
            .filter(|n| n.contains('/') && !self.world.contains(n) && n.to_lowercase().contains(&q))
            .collect();
        let h = ui.remaining_height() - ui.row_h() - ui.u(12.0);
        ui.list("zones", &names, &mut self.zone_pick, h.max(ui.u(80.0)));
        ui.row(|ui| {
            let ok = self.zone_pick.is_some_and(|i| i < names.len());
            if ui.primary_button("Add") && ok {
                self.world.push(names[self.zone_pick.unwrap()].clone());
                self.adding_zone = false;
                self.save();
            }
            if ui.button("Cancel") {
                self.adding_zone = false;
            }
        });
    }

    fn alarms_tab(&mut self, ui: &mut Ui) {
        let f = Formats::current();
        if let Some(i) = self.editing {
            ui.heading(if i == usize::MAX { "New alarm" } else { "Edit the alarm" });
            ui.row(|ui| {
                ui.label("Time:");
                let w = ui.u(120.0);
                ui.text_field("alarm-time", &mut self.edit_time, w);
                ui.dim_label("as 7:30, 19:30 or 7:30 pm");
            });
            ui.row(|ui| {
                ui.label("Name:");
                let w = ui.u(260.0);
                ui.text_field("alarm-label", &mut self.edit.label, w);
            });
            ui.row(|ui| {
                ui.label("Repeat on:");
                for (d, name) in DAYS.iter().enumerate() {
                    let mut on = self.edit.days & 1 << d != 0;
                    ui.push_id(name);
                    if ui.checkbox(&mut on, name) {
                        self.edit.days ^= 1 << d;
                    }
                    ui.pop_id();
                }
            });
            ui.dim_label("No day chosen: it rings once.");
            ui.row(|ui| {
                let parsed = parse_time(&self.edit_time);
                if ui.primary_button("Save") {
                    if let Some((h, m)) = parsed {
                        self.edit.hour = h;
                        self.edit.min = m;
                        self.edit.on = true;
                        self.edit.rang = 0;
                        if i == usize::MAX {
                            self.alarms.push(self.edit.clone());
                        } else if i < self.alarms.len() {
                            self.alarms[i] = self.edit.clone();
                        }
                        self.alarms.sort_by_key(|a| (a.hour, a.min));
                        self.editing = None;
                        self.save();
                    } else {
                        self.status = "That time is not understood".into();
                    }
                }
                if ui.button("Cancel") {
                    self.editing = None;
                }
            });
            return;
        }
        if self.alarms.is_empty() {
            ui.dim_label("No alarms yet.");
        }
        let mut change = None;
        for (i, a) in self.alarms.iter_mut().enumerate() {
            let mut tm = Tm::default();
            tm.hour = a.hour as i32;
            tm.min = a.min as i32;
            let shown = Formats { seconds: false, ..f.clone() }.time(&tm);
            ui.push_id(&i.to_string());
            ui.row(|ui| {
                ui.column(ui.u(150.0), |ui| ui.heading(&shown));
                ui.column(ui.u(220.0), |ui| {
                    ui.label(if a.label.is_empty() { "Alarm" } else { &a.label });
                    ui.dim_label(&a.days_text());
                });
                if ui.checkbox(&mut a.on, "On") {
                    change = Some((i, 0));
                }
                if ui.button("Edit") {
                    change = Some((i, 1));
                }
                if ui.button("Delete") {
                    change = Some((i, 2));
                }
            });
            ui.pop_id();
            ui.separator();
        }
        match change {
            Some((_, 0)) => self.save(),
            Some((i, 1)) => {
                self.edit = self.alarms[i].clone();
                self.edit_time = format!("{}:{:02}", self.edit.hour, self.edit.min);
                self.editing = Some(i);
            }
            Some((i, 2)) => {
                self.alarms.remove(i);
                self.save();
            }
            _ => {}
        }
        if ui.button("Add an alarm") {
            self.edit = Alarm { hour: 7, min: 0, days: 0x3E, on: true, label: String::new(), rang: 0 };
            self.edit_time = "7:00".into();
            self.editing = Some(usize::MAX);
            ui.set_focus("alarm-time");
        }
        ui.space(8.0);
        ui.dim_label("Alarms ring while the Clock is open (minimized is fine).");
        let _ = self.alarm_pick;
    }

    fn timer_tab(&mut self, ui: &mut Ui) {
        let left = match self.timer_since {
            Some(s) => self.timer_left.saturating_sub(s.elapsed()),
            None => self.timer_left,
        };
        ui.space(16.0);
        if self.timer_total.is_zero() {
            ui.row(|ui| {
                ui.label("How long:");
                let w = ui.u(120.0);
                let (_, enter) = ui.text_field("timer-len", &mut self.timer_text, w);
                ui.dim_label("minutes, or m:ss, or h:mm:ss");
                if enter || ui.primary_button("Start") {
                    if let Some(d) = parse_duration(&self.timer_text) {
                        self.timer_total = d;
                        self.timer_left = d;
                        self.timer_since = Some(Instant::now());
                    } else {
                        self.status = "That length is not understood".into();
                    }
                }
            });
            ui.row(|ui| {
                for (label, mins) in [("1 min", 1), ("5 min", 5), ("10 min", 10), ("25 min", 25), ("1 hour", 60)] {
                    if ui.button(label) {
                        self.timer_text = mins.to_string();
                        self.timer_total = Duration::from_secs(mins * 60);
                        self.timer_left = self.timer_total;
                        self.timer_since = Some(Instant::now());
                    }
                }
            });
            return;
        }
        Self::big(ui, &hms(left, false), 64.0);
        // The part gone, as a bar
        let w = ui.available_width();
        let r = ui.alloc(w, ui.u(8.0));
        let th = ui.theme;
        ui.canvas.fill_rounded(r, ui.u(4.0), th.surface);
        let done = 1.0 - left.as_secs_f32() / self.timer_total.as_secs_f32().max(0.001);
        ui.canvas.fill_rounded(Rect::new(r.x, r.y, r.w * done.clamp(0.0, 1.0), r.h), ui.u(4.0), th.accent);
        ui.space(12.0);
        ui.row(|ui| {
            if self.timer_since.is_some() {
                if ui.primary_button("Pause") {
                    self.timer_left = left;
                    self.timer_since = None;
                }
            } else if !left.is_zero() && ui.primary_button("Resume") {
                self.timer_since = Some(Instant::now());
            }
            if ui.button("Reset") {
                self.timer_total = Duration::ZERO;
                self.timer_left = Duration::ZERO;
                self.timer_since = None;
            }
        });
    }

    fn stopwatch_tab(&mut self, ui: &mut Ui) {
        let now = self.watch_base + self.watch_since.map_or(Duration::ZERO, |s| s.elapsed());
        ui.space(16.0);
        Self::big(ui, &hms(now, true), 56.0);
        ui.row(|ui| {
            if self.watch_since.is_some() {
                if ui.primary_button("Stop") {
                    self.watch_base = now;
                    self.watch_since = None;
                }
                if ui.button("Lap") {
                    self.laps.push(now);
                }
            } else {
                if ui.primary_button(if now.is_zero() { "Start" } else { "Resume" }) {
                    self.watch_since = Some(Instant::now());
                }
                if !now.is_zero() && ui.button("Reset") {
                    self.watch_base = Duration::ZERO;
                    self.laps.clear();
                }
            }
        });
        let mut prev = Duration::ZERO;
        let rows: Vec<String> = self
            .laps
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let s = format!("Lap {}    {}    (+{})", i + 1, hms(*l, true), hms(*l - prev, true));
                prev = *l;
                s
            })
            .rev()
            .collect();
        if !rows.is_empty() {
            let h = ui.remaining_height() - ui.u(8.0);
            let mut sel = None;
            ui.list("laps", &rows, &mut sel, h.max(ui.u(60.0)));
        }
    }

    fn frame(&mut self, ui: &mut Ui, ctl: &mut Control) {
        for k in std::mem::take(&mut ui.input.keys) {
            if k.ctrl() && k.usage == 0x14 {
                ctl.quit = true;
            } else if k.usage == rustica_ui::ui::keys::ESC && self.ringing.is_some() {
                self.ringing = None;
            } else {
                ui.input.keys.push(k);
            }
        }
        self.check(ctl);
        // Each second (a tenth for the running stopwatch)
        ctl.wake_after = Some(if self.watch_since.is_some() && self.tab == 4 { Duration::from_millis(100) } else { Duration::from_millis(500) });
        if let Some((what, _)) = &self.ringing {
            let what = what.clone();
            ui.space(8.0);
            let w = ui.available_width();
            let r = ui.alloc(w, ui.u(64.0));
            let th = ui.theme;
            ui.canvas.fill_rounded(r, ui.u(8.0), th.accent);
            let c = th.accent_text;
            ui.sized_text_at(r.x + ui.u(16.0), r.y + ui.u(18.0), &what, 20.0, c, true);
            ui.row(|ui| {
                if ui.primary_button("Stop") {
                    self.ringing = None;
                }
                if ui.button("Snooze 5 minutes") {
                    self.snooze_until = Some((Instant::now() + Duration::from_secs(300), what.clone()));
                    self.ringing = None;
                }
            });
            ui.separator();
        }
        let mut tab = self.tab;
        ui.tabs("tabs", &["Clock", "World", "Alarms", "Timer", "Stopwatch"], &mut tab);
        if tab != self.tab {
            self.tab = tab;
            self.status.clear();
        }
        ui.space(6.0);
        match self.tab {
            0 => self.clock_tab(ui),
            1 => self.world_tab(ui),
            2 => self.alarms_tab(ui),
            3 => self.timer_tab(ui),
            _ => self.stopwatch_tab(ui),
        }
        if !self.status.is_empty() {
            ui.space(6.0);
            ui.dim_label(&self.status);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let tab = args.iter().position(|a| a == "--tab").and_then(|i| args.get(i + 1)).and_then(|t| t.parse().ok()).unwrap_or(0usize).min(4);
    let mut app = App {
        tab,
        all_zones: zones(),
        world: Vec::new(),
        zone_filter: String::new(),
        zone_pick: None,
        adding_zone: false,
        alarms: Vec::new(),
        editing: None,
        edit: Alarm { hour: 7, min: 0, days: 0, on: true, label: String::new(), rang: 0 },
        edit_time: String::new(),
        alarm_pick: None,
        ringing: None,
        snooze_until: None,
        timer_text: "5".into(),
        timer_total: Duration::ZERO,
        timer_left: Duration::ZERO,
        timer_since: None,
        watch_base: Duration::ZERO,
        watch_since: None,
        laps: Vec::new(),
        status: String::new(),
    };
    app.load();
    println!(
        "clock: {} world clock{}, {} alarm{}",
        app.world.len(),
        if app.world.len() == 1 { "" } else { "s" },
        app.alarms.len(),
        if app.alarms.len() == 1 { "" } else { "s" }
    );
    if let Err(e) = rustica_ui::run("Clock", 560, 460, None, |ui, ctl| app.frame(ui, ctl)) {
        eprintln!("clock: {e}");
        std::process::exit(1);
    }
}

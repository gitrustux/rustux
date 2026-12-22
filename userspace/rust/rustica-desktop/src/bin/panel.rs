// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! panel: the desktop's panel (DESKTOP.md steps F6 and F10), docked at an
//! edge of the screen (bottom by default; top, left or right) and made of
//! applets in three zones, start, centre and end, as Cinnamon's:
//!
//! - menu: the fox button (the launcher; the Super key alone does the same)
//! - launchers: one button per pinned app (FoxDen, Files, Terminal)
//! - windows: a button per window (click: focus it, or minimise it if it
//!   has the focus); they share what room is left, their titles shortened,
//!   and past a minimum width a "+N" button stands for the rest, so the
//!   end of the panel never leaves the screen
//! - updates: "Updates (N)" when the installer service found some (package
//!   step E6), a notification when N grows
//! - keyboard (the layout), volume (not there yet), network (Net: the
//!   interface and its address; a click opens Settings > Network), clock,
//!   lock, logout, power (the power menu: Lock, Log out, Restart, Shut
//!   down, Power settings; the far end of the panel by default)
//!
//! Its settings are in ~/.config/rustica/panel.conf (else
//! /etc/rustica/panel.conf), read again when they change: position=
//! bottom|top|left|right, size= (the thickness of a bottom or top panel),
//! width= (of a side panel), autohide=yes|no, start=, centre=, end= (the
//! applets, in order), launchers= (names of /usr/share/applications/*.app,
//! or FoxDen app IDs). Settings > Panel writes them; a right click on the
//! panel opens it. The session lasts as long as the panel: Log out ends
//! it. Apps updated in the background, and app updates that wait because
//! they ask for more, are notified (FoxDen step FD6).
//!
//! It also starts the programs in /etc/autostart (one command a line).

use rustica_ui::rustica_window::{Event, EDGE_BOTTOM, EDGE_LEFT, EDGE_RIGHT, EDGE_TOP, ROLE_PANEL};
use rustica_ui::{Control, Request, Ui};
use std::time::{Duration, Instant, SystemTime};

/// The clock in the user's formats (Settings > Date & Time): the time,
/// and the date under it (2026-11-26, as Windows' taskbar)
fn clock() -> (String, Option<String>) {
    let f = rustica_ui::clock::Formats::current();
    f.panel_lines(&rustica_ui::clock::local(rustica_ui::clock::now()))
}

/// The clock's two lines share the buttons' height: a smaller size than
/// the panel's other text, so both fit
fn clock_px(ui: &mut Ui) -> f32 {
    let px = ui.font_px();
    let ratio = ui.face.line(px).2 / px;
    ((ui.row_h() + ui.u(6.0)) / 2.0 / ratio).min(px)
}

fn clock_width(ui: &mut Ui) -> f32 {
    match clock() {
        (t, None) => ui.text_width(&t),
        (t, Some(d)) => {
            let px = clock_px(ui);
            ui.face.width(&t, px).max(ui.face.width(&d, px))
        }
    }
}

/// The time above the date, each line centred
fn clock_applet(ui: &mut Ui, vertical: bool) {
    let (t, d) = clock();
    let Some(d) = d else {
        status(ui, &t, vertical);
        return;
    };
    let th = ui.theme;
    let px = clock_px(ui);
    let lh = ui.face.line(px).2;
    let (tw, dw) = (ui.face.width(&t, px), ui.face.width(&d, px));
    let w = tw.max(dw);
    let bh = if vertical { (lh * 2.0).ceil() } else { ui.row_h() };
    let r = ui.alloc(if vertical { 0.0 } else { w }, bh);
    let top = r.y + (bh - lh * 2.0) / 2.0;
    let cx = r.x + r.w / 2.0;
    ui.canvas.text(&mut ui.face, cx - tw / 2.0, top, &t, px, th.text);
    ui.canvas.text(&mut ui.face, cx - dw / 2.0, top + lh, &d, px, th.dim);
}

#[derive(Clone)]
struct Win {
    id: i32,
    title: String,
    /// The app it belongs to (SET_APP): an app's ID or a .app file's name
    app: String,
    focused: bool,
    minimized: bool,
    /// Its workspace (V6)
    ws: u32,
}

/// The workspaces, as the window system last told them (V6): the one
/// shown, how many, a bit for each that has windows; whether windows tile
/// automatically and the overview is open
#[derive(Clone, Copy)]
struct Workspaces {
    current: u32,
    count: u32,
    occupied: u32,
    auto_tile: bool,
    overview: bool,
}

/// The dock (V5, style=topbar): a second panel at the bottom, started by
/// the first as `panel --dock`, with the pinned apps and the windows
static DOCK: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);

fn dock_stop() {
    if let Ok(mut d) = DOCK.lock() {
        if let Some(mut c) = d.take() {
            println!("panel: the dock stopped");
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn dock_start() {
    if let Ok(mut d) = DOCK.lock() {
        if let Some(c) = d.as_mut() {
            if matches!(c.try_wait(), Ok(None)) {
                return;
            }
        }
        println!("panel: the dock started");
        *d = std::process::Command::new("/bin/panel").arg("--dock").spawn().ok();
    }
}

/// Automatic tiling on or off, kept in the user's appearance settings
/// (~/.config/rustica.conf tiling=; the window system reads it again)
fn set_tiling(on: bool) {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    let p = std::path::Path::new(&home).join(".config/rustica.conf");
    let old = std::fs::read_to_string(&p).unwrap_or_default();
    let mut out: Vec<String> = old.lines().filter(|l| !l.trim_start().starts_with("tiling=")).map(str::to_string).collect();
    out.push(format!("tiling={}", if on { "auto" } else { "off" }));
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    match std::fs::write(&p, out.join("\n") + "\n") {
        Ok(()) => println!("panel: tiling {}", if on { "automatic" } else { "off" }),
        Err(e) => println!("panel: error: cannot save the tiling: {e}"),
    }
}

/// How many packages the installer service's last check found to upgrade
fn updates() -> usize {
    std::fs::read_to_string("/var/lib/rpg/updates").map(|t| t.lines().filter(|l| l.starts_with("step ")).count()).unwrap_or(0)
}

/// An installed app's name (its manifest's), or its ID
fn app_name(id: &str) -> String {
    std::fs::read_to_string(format!("/apps/{id}/manifest"))
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("Name:").map(|v| v.trim().to_string())))
        .unwrap_or_else(|| id.to_string())
}

/// The installer service's app lines (FoxDen step FD6): apps updated in
/// the background (appupdated SECONDS ID FROM TO) and updates waiting
/// because they ask for more (appwaits ID FROM TO PERMISSIONS)
fn app_news() -> (Vec<(u64, String, String)>, Vec<(String, String, String)>) {
    let t = std::fs::read_to_string("/var/lib/rpg/updates").unwrap_or_default();
    let mut done = Vec::new();
    let mut waits = Vec::new();
    for l in t.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        match w.first() {
            Some(&"appupdated") if w.len() >= 5 => done.push((w[1].parse().unwrap_or(0), w[2].to_string(), w[4].to_string())),
            Some(&"appwaits") if w.len() >= 5 => waits.push((w[1].to_string(), w[3].to_string(), w[4].replace(',', ", "))),
            _ => {}
        }
    }
    (done, waits)
}

/// The keyboard layout (/etc/keymap; Settings or localectl change it)
fn layout() -> String {
    let l = std::fs::read_to_string("/etc/keymap").map(|s| s.trim().to_string()).unwrap_or_default();
    if l.is_empty() { "us".to_string() } else { l }
}

/// The network icon's blink while connecting: on for half a second, off
/// for the next
fn blink_on() -> bool {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() / 500 % 2 == 0).unwrap_or(true)
}

/// RX_WINDOW_DESKTOP_LAUNCHER: the compositor saw the Super key alone
const LAUNCHER_KEY: u32 = 100;
/// RX_WINDOW_DESKTOP_SCREENSHOT: the compositor saw Print Screen (AP1)
const SCREENSHOT_KEY: u32 = 101;

/// The fox button and the Super key: open the menu, or close it if it is
/// open
fn toggle_launcher(launcher: &mut Option<std::process::Child>) {
    toggle(launcher, "/bin/launcher", &[], "launcher");
}

/// Start a program, or end it if it is running (a menu's button)
fn toggle(slot: &mut Option<std::process::Child>, prog: &str, args: &[&str], what: &str) {
    if let Some(mut c) = slot.take() {
        if matches!(c.try_wait(), Ok(None)) {
            println!("panel: {what} closed");
            let _ = c.kill();
            let _ = c.wait();
            return;
        }
    }
    println!("panel: {what}");
    *slot = match std::process::Command::new(prog).args(args).spawn() {
        Ok(c) => Some(c),
        Err(e) => {
            not_started(prog, &e);
            None
        }
    };
}

/// The panel's settings
#[derive(Clone, PartialEq)]
struct Config {
    edge: u32,
    size: i32,
    width: i32,
    autohide: bool,
    zones: [Vec<String>; 3],
    launchers: Vec<String>,
    /// classic (one panel) or topbar (a bar at the top, the apps and the
    /// windows in a dock at the bottom; V5)
    style: String,
    /// With style=topbar: the dock shown, its height, hidden until the
    /// pointer comes to the bottom
    dock: bool,
    dock_size: i32,
    dock_autohide: bool,
    /// The windows' titles on their buttons (off: icons only, for windows
    /// with one)
    labels: bool,
}

fn config_paths() -> Vec<std::path::PathBuf> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    vec![std::path::Path::new(&home).join(".config/rustica/panel.conf"), "/etc/rustica/panel.conf".into()]
}

fn load_config() -> Config {
    let mut c = Config {
        edge: EDGE_BOTTOM,
        size: 36,
        width: 180,
        autohide: false,
        zones: [
            // FoxLabs' beaker beside the menu (LB2, 2026-12-10)
            vec!["menu".into(), "foxlabs".into(), "launchers".into(), "windows".into()],
            vec![],
            // Lock and Log out are in the power menu (2026-11-26); they
            // can still be added as applets of their own
            vec!["workspaces".into(), "updates".into(), "keyboard".into(), "volume".into(), "network".into(), "clock".into(), "power".into()],
        ],
        launchers: vec!["foxden".into(), "files".into(), "terminal".into()],
        style: "classic".into(),
        dock: true,
        dock_size: 52,
        dock_autohide: false,
        labels: true,
    };
    let text = config_paths().iter().find_map(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let words = |v: &str| v.split(|ch: char| ch == ',' || ch.is_whitespace()).filter(|w| !w.is_empty()).map(str::to_string).collect::<Vec<_>>();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        match k.trim() {
            "position" => {
                c.edge = match v {
                    "top" => EDGE_TOP,
                    "left" => EDGE_LEFT,
                    "right" => EDGE_RIGHT,
                    _ => EDGE_BOTTOM,
                }
            }
            "size" => c.size = v.parse().unwrap_or(36).clamp(28, 96),
            "width" => c.width = v.parse().unwrap_or(180).clamp(48, 400),
            "autohide" => c.autohide = v == "yes" || v == "true" || v == "1",
            "start" => {
                c.zones[0] = words(v);
                // The default before FoxLabs (LB2): read as today's, with
                // the beaker (a list changed by the user stays as it is)
                if c.zones[0] == ["menu", "launchers", "windows"] {
                    c.zones[0].insert(1, "foxlabs".into());
                }
            }
            "centre" | "center" => c.zones[1] = words(v),
            "end" => {
                c.zones[2] = words(v);
                // Settings wrote its old default, with Lock and Log out,
                // whenever the panel was changed (fixed 2026-12-09):
                // that exact list is read as today's default
                if c.zones[2] == ["updates", "keyboard", "volume", "network", "clock", "lock", "logout", "power"] {
                    c.zones[2].retain(|w| w != "lock" && w != "logout");
                }
            }
            "launchers" => c.launchers = words(v),
            "style" => c.style = if v == "topbar" { "topbar".into() } else { "classic".into() },
            "dock" => c.dock = !(v == "no" || v == "false" || v == "0"),
            "dock_size" => c.dock_size = v.parse().unwrap_or(52).clamp(32, 96),
            "dock_autohide" => c.dock_autohide = v == "yes" || v == "true" || v == "1",
            "labels" => c.labels = !(v == "no" || v == "false" || v == "0"),
            _ => {}
        }
    }
    c
}

/// What this panel shows: the settings as they are (classic), the top
/// bar's (style=topbar: the menu, the workspaces, the clock in the middle,
/// the status icons; the start= and end= lists are for the classic panel)
/// or the dock's (`panel --dock`: the pinned apps and the windows, in the
/// middle, icons only unless labels=yes)
fn effective(mut c: Config, dock: bool) -> Config {
    if dock {
        c.edge = EDGE_BOTTOM;
        c.size = c.dock_size;
        c.autohide = c.dock_autohide;
        c.zones = [vec![], vec!["launchers".into(), "windows".into()], vec![]];
        // (labels=yes said so; by default a dock shows icons)
        let said = config_paths().iter().find_map(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        c.labels = said.lines().any(|l| matches!(l.trim(), "labels=yes" | "labels=true" | "labels=1"));
    } else if c.style == "topbar" {
        c.edge = EDGE_TOP;
        c.zones = [
            vec!["menu".into(), "workspaces".into()],
            vec!["clock".into()],
            vec!["updates".into(), "foxlabs".into(), "keyboard".into(), "volume".into(), "network".into(), "power".into()],
        ];
        if !c.dock {
            // No dock: the apps and the windows stay on the bar
            c.zones[0].extend(["launchers".into(), "windows".into()]);
        }
    }
    c
}

fn config_mtime() -> Option<SystemTime> {
    config_paths().iter().find_map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
}

/// A pinned app: its key (a .app file's name or an app's ID), its name
/// and the command that starts it
struct Launcher {
    key: String,
    name: String,
    exec: Vec<String>,
}

/// Where an app's icon is: an installed app's manifest (Icon:, in its
/// folder), or a .app file's icon= (2026-11-27), where `theme:fox` is the
/// fox in the theme's colours (FoxDen, 2026-12-02); programs without one
/// show their name
fn icon_path(key: &str) -> Option<String> {
    if key.is_empty() || key.contains('/') {
        return None;
    }
    if let Ok(t) = std::fs::read_to_string(format!("/apps/{key}/manifest")) {
        let icon = t.lines().find_map(|l| l.strip_prefix("Icon:").map(|v| v.trim().to_string()))?;
        if icon.is_empty() || icon.contains("..") {
            return None;
        }
        return Some(format!("/apps/{key}/{icon}"));
    }
    let t = std::fs::read_to_string(format!("/usr/share/applications/{key}.app")).ok()?;
    t.lines().find_map(|l| l.strip_prefix("icon=").map(|v| v.trim().to_string())).filter(|v| !v.is_empty())
}

/// Icons decoded once, then scaled to the panel's size (None: none)
#[derive(Default)]
struct Icons {
    decoded: std::collections::HashMap<String, Option<rustica_ui::gfx::Pixmap>>,
    scaled: std::collections::HashMap<(String, u32), Option<rustica_ui::gfx::Pixmap>>,
}

impl Icons {
    fn get(&mut self, key: &str, size: u32, th: &rustica_ui::Theme) -> Option<rustica_ui::gfx::Pixmap> {
        // The theme's fox: drawn for these colours (a theme change draws it again)
        if icon_path(key).as_deref() == Some("theme:fox") {
            let k = (format!("{key}#{:06X}{:06X}", th.fox, th.fox_end), size);
            if let Some(p) = self.scaled.get(&k) {
                return p.clone();
            }
            let mut c = rustica_ui::gfx::Canvas::new(size, size);
            let pad = size as f32 * 0.08;
            if let Some(path) = rustica_ui::ui::fox_path(pad, pad, size as f32 - 2.0 * pad) {
                c.fill_path_evenodd_gradient(&path, th.fox, th.fox_end);
            }
            let p = Some(c.pixmap);
            self.scaled.insert(k, p.clone());
            return p;
        }
        let k = (key.to_string(), size);
        if let Some(p) = self.scaled.get(&k) {
            return p.clone();
        }
        let img = self
            .decoded
            .entry(key.to_string())
            .or_insert_with(|| icon_path(key).and_then(|p| std::fs::read(p).ok()).and_then(|d| rustica_ui::gfx::decode_image(&d).ok()))
            .clone();
        let p = img.and_then(|i| rustica_ui::gfx::scale_square(&i, size));
        self.scaled.insert(k, p.clone());
        p
    }
}

/// The pinned apps into the user's panel settings (a right click's Pin
/// to taskbar or Unpin from taskbar): the launchers= line replaced, the
/// rest kept (the system's settings copied first if the user has none)
fn save_launchers(list: &[String]) {
    let paths = config_paths();
    let user = &paths[0];
    let old = std::fs::read_to_string(user).or_else(|_| std::fs::read_to_string(&paths[1])).unwrap_or_default();
    let mut out: Vec<String> = old.lines().filter(|l| !l.trim_start().starts_with("launchers=")).map(str::to_string).collect();
    out.push(format!("launchers={}", list.join(",")));
    if let Some(dir) = user.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = user.with_extension("conf.new");
    if std::fs::write(&tmp, out.join("\n") + "\n").is_ok() {
        let _ = std::fs::rename(&tmp, user);
    }
}

fn launcher(id: &str) -> Option<Launcher> {
    if let Ok(t) = std::fs::read_to_string(format!("/usr/share/applications/{id}.app")) {
        let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(&format!("{k}=")).map(|v| v.trim().to_string()));
        let exec = get("exec")?;
        return Some(Launcher { key: id.into(), name: get("name").unwrap_or_else(|| id.into()), exec: exec.split_whitespace().map(str::to_string).collect() });
    }
    if std::path::Path::new(&format!("/apps/{id}/manifest")).exists() {
        return Some(Launcher { key: id.into(), name: app_name(id), exec: vec!["/bin/appctl".into(), "run".into(), id.into()] });
    }
    None
}

/// Start a program (the panel's buttons, the menu's apps)
fn start(cmd: &[String]) {
    if let Some((p, a)) = cmd.split_first() {
        println!("panel: start {}", cmd.join(" "));
        if let Err(e) = std::process::Command::new(p).args(a).spawn() {
            not_started(p, &e);
        }
    }
}

/// What could not start, told on the desktop at the next frame
/// (2026-12-21: on the PC, FoxLabs was clicked six times without a word
/// when the filesystem service had ended; told through the panel's own
/// window, which needs no file)
static NOT_STARTED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn not_started(prog: &str, e: &std::io::Error) {
    println!("panel: error: cannot start {prog}: {e}");
    let name = prog.rsplit('/').next().unwrap_or(prog);
    // (EIO, EBADF: the filesystem service is gone; short, as a toast is)
    let t = if matches!(e.raw_os_error(), Some(5) | Some(9)) {
        format!("{name}: files unreadable; restart")
    } else {
        format!("{name}: {e}")
    };
    if let Ok(mut v) = NOT_STARTED.lock() {
        v.push(t);
    }
}

fn main() {
    let user = std::env::var("USER").unwrap_or_default();
    let dock = std::env::args().any(|a| a == "--dock");
    // (the dock is the windows' and the apps' only: the session's work,
    // the sounds, the desktop's keys and menu are the first panel's)
    if !dock {
        lab_watch();
    }
    // The login sound (2026-12-03), unless the startup sound began less
    // than half a minute ago (the first login after starting)
    let just_started = std::fs::metadata("/run/startup-sound")
        .and_then(|m| m.modified())
        .map(|t| t.elapsed().map_or(true, |e| e.as_secs() < 30))
        .unwrap_or(false);
    if !just_started && !dock {
        rustica_ui::sound::system_sound("login", None);
    }
    if let Some(list) = std::fs::read_to_string("/etc/autostart").ok().filter(|_| !dock) {
        for line in list.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let mut p = line.split_whitespace();
            if let Some(prog) = p.next() {
                let _ = std::process::Command::new(prog).args(p).spawn();
            }
        }
    }
    let mut wins: Vec<Win> = Vec::new();
    let mut first = true;
    let mut cfg = effective(load_config(), dock);
    if !dock && cfg.style == "topbar" && cfg.dock {
        dock_start();
    }
    let mut ws = Workspaces { current: 0, count: 4, occupied: 0, auto_tile: false, overview: false };
    let mut cfg_mtime = config_mtime();
    let mut cfg_at = Instant::now();
    let mut launchers: Vec<Launcher> = cfg.launchers.iter().filter_map(|l| launcher(l)).collect();
    // The network's state, asked again every 3 seconds
    let mut net = String::new();
    let mut link = rustica_ui::net::Link::Off;
    // The sound service's volume, asked again every 2 seconds
    let mut sound: Option<rustica_ui::sound::Status> = None;
    let mut sound_at: Option<Instant> = None;
    let mut net_at: Option<Instant> = None;
    // Welcome, once, at a user's first login (AP3): started when the app
    // is there (put in at the first start, so looked for a few minutes)
    // and has not been seen
    let welcome_seen = format!("{}/.config/apps/org.rustica.welcome/seen", std::env::var("HOME").unwrap_or_default());
    // (not with `nowelcome` on the kernel command line: the tests)
    let nowelcome = dock || std::fs::read_to_string("/run/cmdline").unwrap_or_default().split_whitespace().any(|w| w == "nowelcome");
    let mut welcome_until = if nowelcome { None } else { Some(Instant::now() + Duration::from_secs(600)) };
    let mut welcome_at: Option<Instant> = None;
    // The updates found, looked at again every 30 seconds
    let mut ups = 0usize;
    let mut ups_at: Option<Instant> = None;
    // What was said already of the apps (FoxDen step FD6): updates older
    // than the session are not news
    let (done0, waits0) = app_news();
    let mut seen_updated = done0.iter().map(|d| d.0).max().unwrap_or(0);
    let mut seen_waits: Vec<String> = waits0.iter().map(|w| format!("{} {}", w.0, w.1)).collect();
    // The "+N" button: which of the windows that did not fit comes next
    let mut more_next = 0usize;
    if dock {
        println!("panel: the dock of {user}");
    } else {
        println!("panel: session of {user}");
    }
    let mut launcher_proc: Option<std::process::Child> = None;
    let mut power_proc: Option<std::process::Child> = None;
    // A right click's menu on a button: the process, the app and whether
    // it is pinned
    let mut pin_proc: Option<(std::process::Child, Vec<MenuAct>)> = None;
    let mut icons = Icons::default();
    // The desktop's icons (step F12): started with the session, again if
    // they end with an error (at most 5 times)
    let start_desk = || std::process::Command::new("/bin/desk").spawn().ok();
    let mut desk = if dock { None } else { start_desk() };
    let mut desk_restarts = 0;
    let r = rustica_ui::run(if dock { "Dock" } else { "Panel" }, 800, 36, Some((0, 0)), |ui: &mut Ui, ctl: &mut Control| {
        if first {
            ui.padding = 3.0;
            ctl.requests.push(Request::SetRole(ROLE_PANEL));
            let size = if cfg.edge == EDGE_LEFT || cfg.edge == EDGE_RIGHT { cfg.width } else { cfg.size };
            ctl.requests.push(Request::SetPanel { edge: cfg.edge, size, autohide: cfg.autohide });
            first = false;
        }
        // What could not start (in the last frame)
        if let Ok(mut v) = NOT_STARTED.lock() {
            for t in v.drain(..) {
                ctl.requests.push(Request::Notify(t));
            }
        }
        // Every second when the clock shows seconds
        ctl.wake_after = Some(Duration::from_secs(if rustica_ui::clock::Formats::current().seconds { 1 } else { 2 }));
        if let Some(d) = desk.as_mut() {
            if let Ok(Some(st)) = d.try_wait() {
                desk = None;
                if !st.success() && desk_restarts < 5 {
                    desk_restarts += 1;
                    println!("panel: the desktop's icons ended ({st}); starting them again");
                    desk = start_desk();
                }
            }
        }
        // The menu or the power menu ended: their Log out and Lock are the
        // panel's to do
        for proc_ in [&mut launcher_proc, &mut power_proc] {
            let Some(c) = proc_.as_mut() else { continue };
            ctl.wake_after = Some(Duration::from_millis(300));
            if let Ok(Some(st)) = c.try_wait() {
                *proc_ = None;
                match st.code() {
                    Some(10) => {
                        dock_stop();
                        println!("panel: log out (menu)");
                        rustica_ui::sound::system_sound("logout", Some(std::time::Duration::from_millis(2500)));
                        ctl.quit = true;
                    }
                    Some(11) => {
                        println!("panel: lock (menu)");
                        ctl.requests.push(Request::Lock);
                    }
                    _ => {}
                }
            }
        }
        // A right click's menu ended: its item's number (1 the first)
        if let Some((c, acts)) = pin_proc.as_mut() {
            ctl.wake_after = Some(Duration::from_millis(300));
            if let Ok(Some(st)) = c.try_wait() {
                let chosen = st.code().filter(|&n| n >= 1).and_then(|n| acts.get(n as usize - 1).cloned());
                pin_proc = None;
                match chosen {
                    Some(MenuAct::Pin(key, pinned)) => {
                        let mut list = cfg.launchers.clone();
                        if pinned {
                            list.retain(|l| *l != key);
                            println!("panel: unpin {key}");
                        } else if !list.contains(&key) {
                            list.push(key.clone());
                            println!("panel: pin {key}");
                        }
                        save_launchers(&list);
                        cfg.launchers = list;
                        launchers = cfg.launchers.iter().filter_map(|l| launcher(l)).collect();
                        // Read again at the next look, without reloading
                        cfg_mtime = config_mtime();
                    }
                    Some(MenuAct::Start(cmd)) => start(&cmd),
                    Some(MenuAct::Close(ids)) => {
                        for id in ids {
                            println!("panel: close window {id}");
                            ctl.requests.push(Request::Close(id));
                        }
                    }
                    Some(MenuAct::Settings) => {
                        println!("panel: panel settings");
                        let _ = std::process::Command::new("/bin/settings").arg("panel").spawn();
                    }
                    Some(MenuAct::Tiling(on)) => set_tiling(on),
                    Some(MenuAct::Overview) => {
                        println!("panel: overview");
                        ctl.requests.push(Request::Overview(1));
                    }
                    None => {}
                }
            }
        }
        // The settings changed (Settings > Panel)
        if cfg_at.elapsed() >= Duration::from_secs(1) {
            cfg_at = Instant::now();
            let m = config_mtime();
            if m != cfg_mtime {
                cfg_mtime = m;
                let n = effective(load_config(), dock);
                if dock && (n.style != "topbar" || !n.dock) {
                    // Not wanted any more (the first panel stops it too)
                    println!("panel: the dock is not wanted");
                    ctl.quit = true;
                }
                if n != cfg {
                    if dock {
                    } else if n.style == "topbar" && n.dock {
                        dock_start();
                    } else {
                        dock_stop();
                    }
                    let size = if n.edge == EDGE_LEFT || n.edge == EDGE_RIGHT { n.width } else { n.size };
                    ctl.requests.push(Request::SetPanel { edge: n.edge, size, autohide: n.autohide });
                    println!("panel: settings changed");
                    launchers = n.launchers.iter().filter_map(|l| launcher(l)).collect();
                    cfg = n;
                }
            }
        }
        for e in ctl.events.drain(..) {
            if let Event::WindowInfo { id, title, app, focused, minimized, workspace } = e {
                if id < 0 {
                    wins.clear();
                } else {
                    wins.push(Win { id, title, app, focused, minimized, ws: workspace });
                }
            } else if let Event::Workspace { current, count, occupied, auto_tile, overview } = e {
                let n = Workspaces { current, count, occupied, auto_tile, overview };
                if n.current != ws.current {
                    println!("panel: workspace {}", n.current + 1);
                }
                ws = n;
            } else if let (Event::Desktop(_), true) = (&e, dock) {
                // The first panel's
            } else if let Event::Desktop(SCREENSHOT_KEY) = e {
                // Print Screen: the whole screen saved at once by the
                // Screenshot app (AP1)
                println!("panel: Print Screen, a screenshot");
                let _ = std::process::Command::new("/bin/appctl").args(["run", "org.rustica.screenshot", "--now"]).spawn();
            } else if let Event::Desktop(LAUNCHER_KEY) = e {
                // The Super key alone
                toggle_launcher(&mut launcher_proc);
            } else if let Event::Desktop(_) = e {
                // The desktop's menu (a right click on the wallpaper):
                // Change wallpaper and Appearance settings both open
                // Settings > Appearance
                println!("panel: desktop menu, Settings > Appearance");
                let _ = std::process::Command::new("/bin/settings").arg("appearance").spawn();
            }
        }
        // While connecting: the icon blinks (a frame each half second) and
        // the network is asked every second
        let connecting = matches!(link, rustica_ui::net::Link::Connecting(_));
        if connecting {
            ctl.wake_after = Some(ctl.wake_after.map_or(Duration::from_millis(500), |w| w.min(Duration::from_millis(500))));
        }
        if let Some(until) = welcome_until {
            if welcome_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(5)) {
                welcome_at = Some(Instant::now());
                if std::path::Path::new(&welcome_seen).exists() || Instant::now() > until {
                    welcome_until = None;
                } else if std::path::Path::new("/apps/org.rustica.welcome/manifest").exists() {
                    println!("panel: first login, Welcome");
                    let _ = std::process::Command::new("/bin/appctl").args(["run", "org.rustica.welcome", "--first-run"]).spawn();
                    welcome_until = None;
                }
            }
        }
        if net_at.map_or(true, |t| t.elapsed() >= Duration::from_secs(if connecting { 1 } else { 3 })) {
            let ifs = rustica_ui::net::interfaces();
            let s = format!("Net: {}", rustica_ui::net::summary(ifs.as_deref()));
            link = rustica_ui::net::link(ifs.as_deref());
            if s != net {
                println!("panel: {s}");
                net = s;
            }
            net_at = Some(Instant::now());
        }
        if sound_at.map_or(true, |t| t.elapsed() >= Duration::from_secs(2)) {
            sound = rustica_ui::sound::status();
            sound_at = Some(Instant::now());
        }
        if !dock && ups_at.map_or(true, |t| t.elapsed() >= Duration::from_secs(30)) {
            let n = updates();
            if n != ups {
                println!("panel: updates {n}");
                if n > ups {
                    ctl.requests.push(Request::Notify(format!(
                        "{n} update{} available: Settings > Updates",
                        if n == 1 { "" } else { "s" }
                    )));
                }
                ups = n;
            }
            let (done, waits) = app_news();
            let since = seen_updated;
            for (t, id, to) in done.iter().filter(|d| d.0 > since) {
                println!("panel: app updated {id} {to}");
                ctl.requests.push(Request::Notify(format!("{} was updated to {to}", app_name(id))));
                seen_updated = seen_updated.max(*t);
            }
            for (id, to, perms) in &waits {
                let k = format!("{id} {to}");
                if !seen_waits.contains(&k) {
                    println!("panel: app update waits {id} {to}");
                    ctl.requests.push(Request::Notify(format!("{} {to} asks for more ({perms}): FoxDen > Updates", app_name(id))));
                    seen_waits.push(k);
                }
            }
            ups_at = Some(Instant::now());
        }

        let th = ui.theme;
        let w = ui.canvas.width();
        let h = ui.canvas.height();
        let vertical = cfg.edge == EDGE_LEFT || cfg.edge == EDGE_RIGHT;
        ui.canvas.fill_rect(rustica_ui::gfx::Rect::new(0.0, 0.0, w, h), th.taskbar);
        // The line on the side that faces the desktop
        let line = match cfg.edge {
            EDGE_TOP => rustica_ui::gfx::Rect::new(0.0, h - 1.0, w, 1.0),
            EDGE_LEFT => rustica_ui::gfx::Rect::new(w - 1.0, 0.0, 1.0, h),
            EDGE_RIGHT => rustica_ui::gfx::Rect::new(0.0, 0.0, 1.0, h),
            _ => rustica_ui::gfx::Rect::new(0.0, 0.0, w, 1.0),
        };
        ui.canvas.fill_rect(line, th.border);
        let mut actions: Vec<Action> = Vec::new();
        let menu_open = launcher_proc.is_some();
        // The icons of the pinned apps and of the windows, at this size
        let isz = ui.icon_size() as u32;
        let mut shown_icons = std::collections::HashMap::new();
        for k in launchers.iter().map(|l| l.key.as_str()).chain(wins.iter().map(|w| w.app.as_str())) {
            if !shown_icons.contains_key(k) {
                if let Some(p) = icons.get(k, isz, &th) {
                    shown_icons.insert(k.to_string(), p);
                }
            }
        }
        let right_pressed = ui.input.right_pressed;
        let lab_alert = LAB_ALERT.load(std::sync::atomic::Ordering::Relaxed) != 0;
        // The window list: the windows of the workspace shown
        let here: Vec<Win> = wins.iter().filter(|w| w.ws == ws.current).cloned().collect();
        let state = State { wins: &here, launchers: &launchers, icons: &shown_icons, link, sound: sound.as_ref(), ups, vertical, menu_open, lab_alert, ws, labels: cfg.labels };
        let gap = ui.u(8.0);
        if vertical {
            // One applet under the other; the window list takes the height left
            let fixed: f32 = cfg.zones.iter().flatten().filter(|a| *a != "windows").map(|a| applet_size(ui, a, &state, true)).sum();
            let room = ui.remaining_height() - fixed;
            ui.column(0.0, |ui| {
                for (zi, zone) in cfg.zones.iter().enumerate() {
                    if zi == 2 {
                        // The end zone at the bottom
                        let rest: f32 = cfg.zones[2].iter().map(|a| if a == "windows" { 0.0 } else { applet_size(ui, a, &state, true) }).sum();
                        let left = ui.remaining_height() - rest;
                        if left > 0.0 && !cfg.zones[2].iter().any(|a| a == "windows") {
                            ui.alloc(1.0, left - gap);
                        }
                    }
                    for a in zone {
                        applet(ui, a, &state, room, &mut more_next, &mut actions);
                    }
                }
            });
        } else {
            // Side by side: the end zone right-aligned, the window list
            // taking what is left between
            let total = ui.available_width();
            let fixed: f32 = cfg.zones.iter().flatten().filter(|a| *a != "windows").map(|a| applet_size(ui, a, &state, false)).sum();
            // (two gaps kept free, so the end zone can always be pushed flush right)
            let room = total - fixed - 2.0 * gap;
            ui.row(|ui| {
                for (zi, zone) in cfg.zones.iter().enumerate() {
                    if zi > 0 {
                        // Push this zone right: the centre one to the middle
                        let this: f32 = zone.iter().map(|a| if a == "windows" { windows_width(ui, &state, room) } else { applet_size(ui, a, &state, false) }).sum();
                        let after: f32 = if zi == 1 {
                            cfg.zones[2].iter().map(|a| if a == "windows" { windows_width(ui, &state, room) } else { applet_size(ui, a, &state, false) }).sum()
                        } else {
                            0.0
                        };
                        let free = ui.available_width() - this - after;
                        let push = if zi == 1 { ((total - this) / 2.0 - (total - ui.available_width())).min(free) } else { free };
                        if push > gap {
                            ui.alloc(push - gap, 1.0);
                        }
                    }
                    for a in zone {
                        applet(ui, a, &state, room, &mut more_next, &mut actions);
                    }
                }
            });
        }
        // A right click anywhere else on the panel: its own menu
        // (2026-12-09: Panel settings, System Monitor)
        if right_pressed && !actions.iter().any(|a| matches!(a, Action::ButtonMenu { .. })) {
            let (mx, my) = ui.input.mouse;
            actions.push(Action::ButtonMenu { key: String::new(), pinned: false, wins: Vec::new(), x: mx, y: my });
        }
        for a in actions {
            match a {
                Action::ButtonMenu { key, pinned, wins: ids, x, y } => {
                    if let Some((mut c, _)) = pin_proc.take() {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                    // Its items: on a button, the app's (New window, Pin or
                    // Unpin, Close); on the panel itself, the panel's
                    let mut items: Vec<(String, MenuAct)> = Vec::new();
                    if key.is_empty() && ids.is_empty() {
                        items.push(("Panel settings...".into(), MenuAct::Settings));
                        if let Some(l) = launcher("org.rustica.sysmon") {
                            items.push(("System Monitor".into(), MenuAct::Start(l.exec)));
                        }
                        // (after those: the tests choose them by number)
                        items.push((
                            if ws.auto_tile { "Stop tiling windows" } else { "Tile windows automatically" }.into(),
                            MenuAct::Tiling(!ws.auto_tile),
                        ));
                        items.push(("Show all windows (Super+W)".into(), MenuAct::Overview));
                    } else {
                        let l = if key.is_empty() { None } else { launcher(&key) };
                        if let Some(l) = &l {
                            items.push((if ids.is_empty() { format!("Open {}", l.name) } else { "New window".into() }, MenuAct::Start(l.exec.clone())));
                            items.push((if pinned { "Unpin from taskbar" } else { "Pin to taskbar" }.into(), MenuAct::Pin(key.clone(), pinned)));
                        }
                        match ids.len() {
                            0 => {}
                            1 => items.push(("Close window".into(), MenuAct::Close(ids.clone()))),
                            n => items.push((format!("Close all {n} windows"), MenuAct::Close(ids.clone()))),
                        }
                    }
                    if items.is_empty() {
                        continue;
                    }
                    // Beside the button, on the desktop's side of the panel
                    let at = match cfg.edge {
                        EDGE_TOP => (x as i32, cfg.size + 4),
                        EDGE_LEFT => (cfg.width + 4, y as i32),
                        EDGE_RIGHT => (-2, y as i32),
                        _ => (x as i32, -2),
                    };
                    let names: Vec<String> = items.iter().map(|i| i.0.clone()).collect();
                    println!("panel: menu {} ({})", names.join(", "), if key.is_empty() { "panel" } else { key.as_str() });
                    let mut args = vec![at.0.to_string(), at.1.to_string()];
                    args.extend(names);
                    if let Ok(c) = std::process::Command::new("/bin/popmenu").args(args).spawn() {
                        pin_proc = Some((c, items.into_iter().map(|i| i.1).collect()));
                    }
                }
                Action::Menu => toggle_launcher(&mut launcher_proc),
                Action::Power => {
                    // Beside the panel's power button
                    let at = match cfg.edge {
                        EDGE_TOP => (-2, cfg.size + 40),
                        EDGE_LEFT => (cfg.width + 12, -2),
                        _ => (-2, -2),
                    };
                    toggle(&mut power_proc, "/bin/powermenu", &[&at.0.to_string(), &at.1.to_string()], "power menu");
                }
                Action::Start(cmd) => start(&cmd),
                Action::Activate(id, title) => {
                    println!("panel: activate {title}");
                    ctl.requests.push(Request::Activate(id));
                }
                Action::Settings(page) => {
                    println!("panel: {page} settings");
                    let _ = std::process::Command::new("/bin/settings").arg(page).spawn();
                }
                Action::Volume(d) => {
                    if let Some(st) = &sound {
                        if let Some(n) = rustica_ui::sound::set_volume(st.volume + d) {
                            println!("panel: volume {}", n.volume);
                            sound = Some(n);
                        }
                    }
                }
                Action::Lock => {
                    println!("panel: lock");
                    ctl.requests.push(Request::Lock);
                }
                Action::Overview => {
                    println!("panel: overview");
                    ctl.requests.push(Request::Overview(2));
                }
                Action::Workspace(n) => {
                    println!("panel: show workspace {}", n + 1);
                    ctl.requests.push(Request::Workspace(n, false));
                }
                Action::Logout => {
                    dock_stop();
                    println!("panel: log out");
                    rustica_ui::sound::system_sound("logout", Some(std::time::Duration::from_millis(2500)));
                    ctl.quit = true;
                }
            }
        }
    });
    if let Err(e) = r {
        eprintln!("panel: {e}");
        std::process::exit(1);
    }
}

struct State<'a> {
    wins: &'a [Win],
    launchers: &'a [Launcher],
    /// The apps' icons, by key, at the panel's size
    icons: &'a std::collections::HashMap<String, rustica_ui::gfx::Pixmap>,
    /// The network icon's state
    link: rustica_ui::net::Link,
    /// The volume (None: no sound service)
    sound: Option<&'a rustica_ui::sound::Status>,
    ups: usize,
    vertical: bool,
    /// The menu is open (its button shows it)
    menu_open: bool,
    /// FoxLabs' beaker shows a dot: a driver gave up, keeps restarting or
    /// says it is in error (devctl, polled; LB2)
    lab_alert: bool,
    ws: Workspaces,
    /// The windows' titles on their buttons
    labels: bool,
}

/// What the beaker's dot says, kept by a thread that asks devctl every
/// 15 s: 0 nothing, 1 something needs attention
static LAB_ALERT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Crash reports not sent and not set aside (LB7): the beaker's dot too
fn unsent_crashes() -> usize {
    let home = std::env::var("HOME").unwrap_or_default();
    let dir = format!("{home}/Diagnostics");
    let sent = std::fs::read_to_string(format!("{dir}/sent.tsv")).unwrap_or_default();
    let aside = std::fs::read_to_string(format!("{dir}/.crashes-not-sent")).unwrap_or_default();
    std::fs::read_dir(&dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.starts_with("rustica-diag-crash-") && n.ends_with(".tar.gz"))
                .filter(|n| !sent.contains(&format!("\t{n}\t")) && !aside.lines().any(|l| l == n))
                .count()
        })
        .unwrap_or(0)
}

fn notify(text: &str) -> bool {
    std::process::Command::new("/bin/notify")
        .arg(text)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn lab_watch() {
    std::thread::spawn(|| {
        let mut round = 0u32;
        loop {
            let drivers = match std::process::Command::new("/bin/devctl").args(["status", "--json"]).stdin(std::process::Stdio::null()).output() {
                Ok(o) => {
                    let t = String::from_utf8_lossy(&o.stdout);
                    let restarts = t.match_indices("\"restarts\": ").any(|(i, m)| {
                        t[i + m.len()..].split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0) >= 3
                    });
                    t.contains("\"state\": \"gave up\"") || t.contains("\"status\": \"error") || restarts
                }
                Err(_) => false,
            };
            // Crashes (LB7): every 30 s, the ones not reported yet this boot
            // become crash reports (diagreport --crash-scan); each is told
            if round % 2 == 0 {
                if let Ok(o) = std::process::Command::new("/bin/diagreport").arg("--crash-scan").stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output() {
                    for l in String::from_utf8_lossy(&o.stdout).lines() {
                        let f: Vec<&str> = l.split('\t').collect();
                        if f.len() < 4 || f[0] != "crash" {
                            continue;
                        }
                        let (prog, what) = (f[2], f[3]);
                        let text = match f.get(4) {
                            Some(x) if x.starts_with("sent ") => format!("{prog} crashed ({what}). A crash report was sent to Rustica's developers (receipt {}).", &x[5..]),
                            _ => format!("{prog} crashed ({what}). FoxLabs made a crash report: click the beaker to send it."),
                        };
                        if notify(&text) {
                            println!("panel: crash of {prog} told");
                        }
                    }
                }
            }
            round = round.wrapping_add(1);
            let crashes = unsent_crashes();
            let alert = drivers || crashes > 0;
            let was = LAB_ALERT.swap(alert as u8, std::sync::atomic::Ordering::Relaxed);
            if was != alert as u8 {
                println!("panel: FoxLabs {}", if alert { "needs attention" } else { "all well" });
                // once each time a driver's trouble turns it on (AI2)
                if alert && drivers && notify("FoxLabs: a driver gave up or keeps failing. Click the beaker to see it and make a report.") {
                    println!("panel: FoxLabs notified");
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(15));
        }
    });
}

/// The beaker (FoxLabs): a flask with liquid, in a 16x16 box at x, y
fn draw_beaker(ui: &mut Ui, x: f32, y: f32, size: f32, alert: bool) {
    let th = ui.theme;
    let s = size / 16.0;
    let p = |dx: f32, dy: f32| (x + dx * s, y + dy * s);
    let path = |pts: &[(f32, f32)]| {
        let mut pb = rustica_ui::tiny_skia::PathBuilder::new();
        pb.move_to(pts[0].0, pts[0].1);
        for q in &pts[1..] {
            pb.line_to(q.0, q.1);
        }
        pb.close();
        pb.finish()
    };
    // the liquid: the flask's lower part, in the theme's accent
    if let Some(liq) = path(&[p(4.6, 9.5), p(11.4, 9.5), p(13.6, 14.0), p(2.4, 14.0)]) {
        ui.canvas.fill_path(&liq, th.accent);
    }
    // the glass: neck and body, outlined
    if let Some(glass) = path(&[p(6.2, 1.5), p(9.8, 1.5), p(9.8, 6.0), p(14.2, 14.6), p(1.8, 14.6), p(6.2, 6.0)]) {
        ui.canvas.stroke_path(&glass, 1.3 * s, th.text);
    }
    // the rim
    ui.canvas.fill_rect(rustica_ui::gfx::Rect::new(x + 5.2 * s, y + 1.0 * s, 5.6 * s, 1.2 * s), th.text);
    if alert {
        // a dot at the top right, ringed by the panel's colour
        let d = 6.0 * s;
        ui.canvas.fill_rounded(rustica_ui::gfx::Rect::new(x + 11.0 * s - s, y - s, d + 2.0 * s, d + 2.0 * s), (d + 2.0 * s) / 2.0, th.taskbar);
        ui.canvas.fill_rounded(rustica_ui::gfx::Rect::new(x + 11.0 * s, y, d, d), d / 2.0, th.danger);
    }
}

enum Action {
    Menu,
    Power,
    Start(Vec<String>),
    Activate(i32, String),
    Settings(&'static str),
    /// The volume up or down this much (the wheel over the speaker)
    Volume(i32),
    Lock,
    Logout,
    /// The overview opened or closed (V4)
    Overview,
    /// This workspace shown (0 the first; V6)
    Workspace(u32),
    /// A right click on a button: its app ("" none), whether it is
    /// pinned, its windows, where; on the panel itself, no app and no
    /// windows
    ButtonMenu { key: String, pinned: bool, wins: Vec<i32>, x: f32, y: f32 },
}

/// What an item of a right click's menu does
#[derive(Clone)]
enum MenuAct {
    Start(Vec<String>),
    Pin(String, bool),
    Close(Vec<i32>),
    Settings,
    Tiling(bool),
    Overview,
}

/// The smallest a window's button gets before "+N" takes the rest
const WIN_MIN: f32 = 90.0;
const WIN_MAX: f32 = 220.0;

/// The room an applet takes (its width side by side, its height in a
/// column), the gap after it included; the window list's is what is left
fn applet_size(ui: &mut Ui, name: &str, s: &State, vertical: bool) -> f32 {
    let gap = ui.u(8.0);
    let bw = |ui: &mut Ui, t: &str| ui.text_width(t) + ui.u(32.0) + gap;
    let bh = ui.row_h() + gap;
    if vertical {
        return match name {
            "launchers" => s.launchers.len() as f32 * bh,
            "updates" if s.ups == 0 => 0.0,
            "keyboard" => ui.line_h() + gap,
            "workspaces" => (1 + ws_shown(s)) as f32 * bh,
            "volume" => bh,
            "clock" => ui.line_h() + gap,
            _ => bh,
        };
    }
    match name {
        "menu" => ui.row_h() * 1.4 + gap,
        "launchers" => s
            .launchers
            .iter()
            .map(|l| if s.icons.contains_key(&l.key) { ui.icon_button_width(true, "") } else { ui.icon_button_width(false, &l.name) } + gap)
            .sum(),
        "updates" => {
            if s.ups > 0 {
                bw(ui, &format!("Updates ({})", s.ups))
            } else {
                0.0
            }
        }
        "keyboard" => ui.text_width(&layout()) + gap,
        "volume" => ui.row_h() + ui.text_width("100%") + ui.u(6.0) + gap,
        "network" => ui.row_h() + gap,
        "clock" => clock_width(ui) + gap,
        "lock" => bw(ui, "Lock"),
        "logout" => bw(ui, "Log out"),
        "power" => ui.row_h() + gap,
        "foxlabs" => ui.row_h() + gap,
        "workspaces" => (1 + ws_shown(s)) as f32 * (ui.row_h() + gap),
        _ => 0.0,
    }
}

/// Status text, centred on the buttons' line (side by side) or a line of
/// its own (in a column)
fn status(ui: &mut Ui, text: &str, vertical: bool) {
    let th = ui.theme;
    let tw = ui.text_width(text);
    let bh = if vertical { ui.line_h() } else { ui.row_h() };
    let r = ui.alloc(if vertical { 0.0 } else { tw }, bh);
    let px = ui.font_px();
    let ty = r.y + (bh - ui.line_h()) / 2.0;
    let tx = if vertical { r.x + (r.w - tw) / 2.0 } else { r.x };
    ui.canvas.text(&mut ui.face, tx, ty, text, px, th.dim);
}

fn applet(ui: &mut Ui, name: &str, s: &State, room: f32, more_next: &mut usize, actions: &mut Vec<Action>) {
    let v = s.vertical;
    let full = if v { ui.available_width() } else { 0.0 };
    match name {
        "menu" => {
            // The fox (2026-11-25; FoxDen holds the apps, this is the menu)
            let side = ui.row_h();
            let r = ui.button_ex("menu", "", if v { full } else { side * 1.4 }, false, s.menu_open);
            let isz = side * 0.78;
            ui.icon(rustica_ui::Icon::Fox, r.rect.x + (r.rect.w - isz) / 2.0, r.rect.y + (r.rect.h - isz) / 2.0, isz);
            if r.clicked {
                actions.push(Action::Menu);
            }
        }
        "launchers" => {
            // A pinned app's windows are on its button (as Windows'): a
            // line under it while one is open, the accent's when focused
            for (i, l) in s.launchers.iter().enumerate() {
                let ws: Vec<&Win> = s.wins.iter().filter(|w| !w.app.is_empty() && w.app == l.key).collect();
                let focused = ws.iter().any(|w| w.focused && !w.minimized);
                let icon = s.icons.get(&l.key);
                let label = if icon.is_some() && !v { "" } else { l.name.as_str() };
                let r = ui.icon_button(&format!("launcher{i}"), icon, label, full, focused);
                if !ws.is_empty() && !focused {
                    let th = ui.theme;
                    let line = rustica_ui::gfx::Rect::new(r.rect.x + r.rect.w * 0.3, r.rect.y + r.rect.h - ui.u(3.0), r.rect.w * 0.4, ui.u(2.0));
                    ui.canvas.fill_rect(line, th.dim);
                }
                if r.clicked {
                    if ws.is_empty() {
                        actions.push(Action::Start(l.exec.clone()));
                    } else {
                        // One window: it (raised, or minimised if it has
                        // the focus); several: the one after the focused
                        let next = match ws.iter().position(|w| w.focused) {
                            Some(k) if ws.len() > 1 => ws[(k + 1) % ws.len()],
                            _ => ws[0],
                        };
                        actions.push(Action::Activate(next.id, next.title.clone()));
                    }
                }
                if r.right_clicked {
                    actions.push(Action::ButtonMenu { key: l.key.clone(), pinned: true, wins: ws.iter().map(|w| w.id).collect(), x: r.rect.x, y: r.rect.y });
                }
            }
        }
        "windows" => window_list(ui, s, room, more_next, actions),
        "workspaces" => {
            // The overview's button (four squares), then one button a
            // workspace: the one shown pressed, a line under those with
            // windows (V4, V6)
            let side = ui.row_h();
            let r = ui.button_ex("overview", "", if v { full } else { side }, false, s.ws.overview);
            let th = ui.theme;
            let q = (side * 0.22).round();
            let g = (side * 0.08).round().max(1.0);
            let x0 = (r.rect.x + (r.rect.w - 2.0 * q - g) / 2.0).round();
            let y0 = (r.rect.y + (r.rect.h - 2.0 * q - g) / 2.0).round();
            for (dx, dy) in [(0.0, 0.0), (q + g, 0.0), (0.0, q + g), (q + g, q + g)] {
                ui.canvas.fill_rect(rustica_ui::gfx::Rect::new(x0 + dx, y0 + dy, q, q), th.text);
            }
            if r.clicked {
                actions.push(Action::Overview);
            }
            for i in 0..ws_shown(s) {
                let r = ui.button_ex(&format!("ws{i}"), &format!("{}", i + 1), if v { full } else { side }, false, i == s.ws.current);
                if i != s.ws.current && s.ws.occupied & (1 << i) != 0 {
                    let th = ui.theme;
                    let line = rustica_ui::gfx::Rect::new(r.rect.x + r.rect.w * 0.3, r.rect.y + r.rect.h - ui.u(3.0), r.rect.w * 0.4, ui.u(2.0));
                    ui.canvas.fill_rect(line, th.dim);
                }
                if r.clicked {
                    actions.push(Action::Workspace(i));
                }
            }
        }
        "updates" => {
            if s.ups > 0 && ui.button_ex("updates", &format!("Updates ({})", s.ups), full, true, false).clicked {
                actions.push(Action::Settings("updates"));
            }
        }
        "keyboard" => status(ui, &layout(), v),
        "volume" => {
            // A speaker and the volume; a click opens Settings > Sound,
            // the wheel over it changes the volume
            let side = ui.row_h();
            let text = match s.sound {
                Some(st) if st.devices.is_empty() => "\u{2014}".to_string(),
                Some(st) => format!("{}%", st.volume),
                None => "\u{2014}".to_string(),
            };
            let tw = if v { 0.0 } else { ui.text_width("100%") + ui.u(6.0) };
            let r = ui.button_ex("volume", "", if v { full } else { side + tw }, false, false);
            let isz = side * 0.62;
            let (waves, muted) = match s.sound {
                Some(st) => (rustica_ui::sound::waves(st.volume), st.muted || st.devices.is_empty()),
                None => (0, true),
            };
            let ix = if v { r.rect.x + (r.rect.w - isz) / 2.0 } else { r.rect.x + (side - isz) / 2.0 + ui.u(2.0) };
            ui.icon(rustica_ui::Icon::Speaker(waves, muted), ix, r.rect.y + (r.rect.h - isz) / 2.0, isz);
            if !v {
                let px = ui.font_px();
                let th = ui.theme;
                let ty = r.rect.y + (r.rect.h - ui.line_h()) / 2.0;
                ui.canvas.text(&mut ui.face, r.rect.x + side, ty, &text, px, th.text);
            }
            if r.clicked {
                actions.push(Action::Settings("sound"));
            }
            if ui.hover(r.rect) && ui.input.wheel != 0.0 {
                actions.push(Action::Volume(if ui.input.wheel > 0.0 { 5 } else { -5 }));
                ui.input.wheel = 0.0;
            }
        }
        "network" => {
            // An icon: the cable's boxes or the Wi-Fi bars (2026-11-26);
            // the details are in Settings > Network, a click away
            let side = ui.row_h();
            let r = ui.button_ex("network", "", if v { full } else { side }, false, false);
            let isz = side * 0.62;
            let icon = match s.link {
                rustica_ui::net::Link::Wireless(n) => rustica_ui::Icon::Wireless(n),
                rustica_ui::net::Link::Wired(on) => rustica_ui::Icon::Wired(on),
                rustica_ui::net::Link::Off => rustica_ui::Icon::Wired(false),
                // Connecting: lit and gray in turn, half a second each
                rustica_ui::net::Link::Connecting(wifi) => {
                    let on = blink_on();
                    if wifi { rustica_ui::Icon::Wireless(if on { 4 } else { 0 }) } else { rustica_ui::Icon::Wired(on) }
                }
            };
            ui.icon(icon, r.rect.x + (r.rect.w - isz) / 2.0, r.rect.y + (r.rect.h - isz) / 2.0, isz);
            if r.clicked {
                actions.push(Action::Settings("network"));
            }
        }
        "clock" => clock_applet(ui, v),
        "lock" => {
            if ui.button_ex("lock", "Lock", full, false, false).clicked {
                actions.push(Action::Lock);
            }
        }
        "logout" => {
            if ui.button_ex("logout", "Log out", full, false, false).clicked {
                actions.push(Action::Logout);
            }
        }
        "foxlabs" => {
            // FoxLabs' beaker (LB2): the hardware lab; a dot when a driver
            // needs attention
            let side = ui.row_h();
            let r = ui.button_ex("foxlabs", "", if v { full } else { side }, false, false);
            let isz = side * 0.66;
            draw_beaker(ui, r.rect.x + (r.rect.w - isz) / 2.0, r.rect.y + (r.rect.h - isz) / 2.0, isz, s.lab_alert);
            if r.clicked {
                actions.push(Action::Start(vec!["/bin/foxlabs".into()]));
            }
        }
        "power" => {
            let side = ui.row_h();
            let r = ui.button_ex("power", "", if v { full } else { side }, false, false);
            let isz = side * 0.62;
            ui.icon(rustica_ui::Icon::Power, r.rect.x + (r.rect.w - isz) / 2.0, r.rect.y + (r.rect.h - isz) / 2.0, isz);
            if r.clicked {
                actions.push(Action::Power);
            }
        }
        _ => {}
    }
}

/// The workspaces' buttons (none when there is only one)
fn ws_shown(s: &State) -> u32 {
    if s.ws.count > 1 { s.ws.count.min(9) } else { 0 }
}

/// The window list's width side by side when not given all the room (in
/// the middle or at the end: the dock): its buttons as wide as they need,
/// at most `room`
fn windows_width(ui: &mut Ui, s: &State, room: f32) -> f32 {
    let gap = ui.u(8.0);
    let w: f32 = s
        .wins
        .iter()
        .filter(|w| w.app.is_empty() || !s.launchers.iter().any(|l| l.key == w.app))
        .map(|w| {
            let icon = s.icons.contains_key(&w.app);
            let t = if !s.labels && icon { "" } else { w.title.as_str() };
            ui.icon_button_width(icon, t).min(ui.u(WIN_MAX)) + gap
        })
        .sum();
    w.min(room.max(0.0))
}

/// The open windows: each button gets an equal share of `room` (at most
/// WIN_MAX, its title shortened to fit); when even WIN_MIN each does not
/// fit, the first ones that do are shown and "+N" activates the others in
/// turn
fn window_list(ui: &mut Ui, s: &State, room: f32, more_next: &mut usize, actions: &mut Vec<Action>) {
    // Windows of pinned apps are on their launchers' buttons
    let wins: Vec<&Win> = s.wins.iter().filter(|w| w.app.is_empty() || !s.launchers.iter().any(|l| l.key == w.app)).collect();
    let n = wins.len();
    if n == 0 {
        return;
    }
    let gap = ui.u(8.0);
    let v = s.vertical;
    let label = |w: &Win| {
        if !s.labels && s.icons.contains_key(&w.app) {
            String::new()
        } else if w.minimized {
            format!("({})", w.title)
        } else {
            w.title.clone()
        }
    };
    // Each button as wide as its icon and title need (2026-11-27), up
    // to WIN_MAX; when they do not all fit, the same width each, down to
    // WIN_MIN, and "+N" for the rest
    let mut widths: Vec<f32> = Vec::new();
    let shown = if v {
        let bh = ui.row_h() + gap;
        let fits = ((room / bh).floor().max(0.0)) as usize;
        let shown = if fits >= n { n } else { fits.saturating_sub(1) };
        widths = vec![ui.available_width(); shown];
        shown
    } else {
        let natural: Vec<f32> = wins.iter().map(|w| ui.icon_button_width(s.icons.contains_key(&w.app), &label(w)).min(ui.u(WIN_MAX))).collect();
        let total: f32 = natural.iter().map(|w| w + gap).sum();
        if total <= room {
            widths = natural;
            n
        } else {
            let fits = ((room / (ui.u(WIN_MIN) + gap)).floor().max(0.0)) as usize;
            let shown = if fits >= n { n } else { fits.saturating_sub(1).max(1) };
            let more_w = if shown < n { ui.text_width(&format!("+{}", n - shown)) + ui.u(32.0) + gap } else { 0.0 };
            let each = ((room - more_w) / shown as f32 - gap).clamp(ui.u(40.0), ui.u(WIN_MAX));
            for k in 0..shown {
                widths.push(each.min(natural[k]));
            }
            shown
        }
    };
    for (k, win) in wins[..shown].iter().enumerate() {
        let r = ui.icon_button(&format!("win{}", win.id), s.icons.get(&win.app), &label(win), widths[k], win.focused);
        if r.clicked {
            actions.push(Action::Activate(win.id, win.title.clone()));
        }
        if r.right_clicked {
            let key = if launcher(&win.app).is_some() { win.app.clone() } else { String::new() };
            actions.push(Action::ButtonMenu { key, pinned: false, wins: vec![win.id], x: r.rect.x, y: r.rect.y });
        }
    }
    if shown < n {
        let hidden = &wins[shown..];
        let label = format!("+{}", hidden.len());
        let each = if v { ui.available_width() } else { 0.0 };
        if ui.button_ex("more", &label, each, false, false).clicked {
            let w = hidden[*more_next % hidden.len()];
            *more_next += 1;
            actions.push(Action::Activate(w.id, w.title.clone()));
        }
    }
}

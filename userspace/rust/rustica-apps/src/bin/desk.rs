// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! desk: the desktop's icons (DESKTOP.md step F12), a window in the
//! compositor's desktop role (the work area, below every window, drawn
//! over the wallpaper). The panel starts it with the session.
//!
//! - Icons: Home, Trash (full or empty), the drives mounted under /media,
//!   then what is in ~/Desktop: folders, files and app shortcuts (`.app`
//!   files, which the menu's "Add to the desktop" makes). They fill the
//!   left side in columns; one dragged elsewhere stays there (kept in
//!   ~/.config/rustica/desktop-icons).
//! - A click chooses one, a double click (or Enter) opens it: a folder in
//!   Files, a file with its application, an app by its command. Dropped on
//!   the trash, or with Delete, a file goes to the trash.
//! - Several chosen (0.3.0): a drag on the empty desktop draws a rectangle
//!   that chooses what it touches (with Shift added to the icons chosen,
//!   with Ctrl flipped); Ctrl+click adds or takes away one, Shift+click
//!   takes those between the last one clicked and this one (down the
//!   columns); Shift+arrows the same from the keyboard, Ctrl+A all, Esc
//!   none. Open, Cut, Copy, Copy the paths, Move to the trash, Delete and
//!   a drag act on all of them. Cut and Copy share the clipboard with
//!   Files (sys::file_clip_set); Paste (Ctrl+V, the desktop's menu) puts
//!   them in ~/Desktop.
//! - A right click: on an icon, Open, Open within... (the folder it is
//!   in, in Files, the icon chosen), Rename, Copy the path, Compress (to
//!   NAME.tar.gz, or .zip: the Archive Manager), Move to the trash, Properties (Empty the trash for the
//!   trash); on the desktop, New folder, New file, Arrange icons by name,
//!   type, size or date, Auto-arrange, Open in Terminal, Change
//!   background, Desktop settings (2026-12-04: rename, arrange).
//! - Renaming: F2, the menu, or a click on the name of the icon already
//!   chosen: the name edited in place (Enter keeps it, Esc does not).
//! - Auto-arrange (desktop.conf arrange=name|type|size|date): the icons
//!   kept in that order down the columns, a drag only reorders nothing.
//! - ~/.config/rustica/desktop.conf: icons=no hides them all; home=,
//!   trash=, drives= no hide those.

use rustica_apps::sys;
use rustica_ui::gfx::Rect;
use rustica_ui::rustica_window::ROLE_DESKTOP;
use rustica_ui::ui::{keys, MOD_CTRL, MOD_SHIFT};
use rustica_ui::{Control, Icon, Request, Ui};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn say(s: &str) {
    println!("desk: {s}");
}

#[derive(Clone, PartialEq)]
enum Kind {
    Home,
    Trash,
    Drive,
    Folder,
    File,
    App,
}

#[derive(Clone)]
struct Item {
    /// What it is kept under in desktop-icons
    key: String,
    label: String,
    path: PathBuf,
    kind: Kind,
}

fn trash_dir() -> PathBuf {
    sys::home().join(".local/share/Trash")
}

fn trash_count() -> usize {
    std::fs::read_dir(trash_dir().join("files")).map(|r| r.count()).unwrap_or(0)
}

fn desktop_dir() -> PathBuf {
    sys::home().join("Desktop")
}

fn conf() -> HashMap<String, String> {
    sys::parse_kv(&std::fs::read_to_string(sys::config_dir().join("rustica/desktop.conf")).unwrap_or_default())
}

fn shown(c: &HashMap<String, String>, k: &str) -> bool {
    !matches!(c.get(k).map(String::as_str), Some("no") | Some("false") | Some("0"))
}

fn items() -> Vec<Item> {
    let c = conf();
    let mut v = Vec::new();
    if !shown(&c, "icons") {
        return v;
    }
    if shown(&c, "home") {
        v.push(Item { key: ":home".into(), label: "Home".into(), path: sys::home(), kind: Kind::Home });
    }
    if shown(&c, "trash") {
        v.push(Item { key: ":trash".into(), label: "Trash".into(), path: trash_dir().join("files"), kind: Kind::Trash });
    }
    if shown(&c, "drives") {
        if let Ok(rd) = std::fs::read_dir("/media") {
            let mut d: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
            d.sort();
            for p in d {
                let n = p.file_name().unwrap().to_string_lossy().into_owned();
                v.push(Item { key: format!(":drive:{n}"), label: n, path: p, kind: Kind::Drive });
            }
        }
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(desktop_dir()).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    files.retain(|p| !p.file_name().map_or(true, |n| n.to_string_lossy().starts_with('.')));
    files.sort_by_key(|p| (!p.is_dir(), p.file_name().map(|n| n.to_string_lossy().to_lowercase())));
    for p in files {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        let (kind, label) = if p.is_dir() {
            (Kind::Folder, name.clone())
        } else if name.ends_with(".app") {
            let t = std::fs::read_to_string(&p).unwrap_or_default();
            let n = sys::parse_kv(&t).get("name").cloned().unwrap_or_else(|| name.trim_end_matches(".app").to_string());
            (Kind::App, n)
        } else {
            (Kind::File, name.clone())
        };
        v.push(Item { key: name, label, path: p, kind });
    }
    v
}

/// The icons in an order (by name, type, size or date): the desktop's own
/// (Home, Trash, drives) first, then folders, then files
fn arranged(list: &[Item], by: &str) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..list.len()).collect();
    let rank = |it: &Item| match it.kind {
        Kind::Home => 0,
        Kind::Trash => 1,
        Kind::Drive => 2,
        Kind::Folder => 3,
        _ => 4,
    };
    let md = |it: &Item| std::fs::metadata(&it.path).ok();
    idx.sort_by(|&a, &b| {
        let (x, y) = (&list[a], &list[b]);
        rank(x).cmp(&rank(y)).then_with(|| match by {
            "type" => {
                let e = |it: &Item| it.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                e(x).cmp(&e(y)).then(x.label.to_lowercase().cmp(&y.label.to_lowercase()))
            }
            "size" => md(y).map(|m| m.len()).cmp(&md(x).map(|m| m.len())),
            "date" => {
                use std::os::unix::fs::MetadataExt;
                md(y).map(|m| m.mtime()).cmp(&md(x).map(|m| m.mtime()))
            }
            _ => x.label.to_lowercase().cmp(&y.label.to_lowercase()),
        })
    });
    idx
}

fn positions_path() -> PathBuf {
    sys::config_dir().join("rustica/desktop-icons")
}

/// Where icons were dragged: key -> cell (column, row)
fn load_positions() -> HashMap<String, (i32, i32)> {
    let mut m = HashMap::new();
    for l in std::fs::read_to_string(positions_path()).unwrap_or_default().lines() {
        let mut w = l.rsplitn(3, ' ');
        if let (Some(y), Some(x), Some(k)) = (w.next(), w.next(), w.next()) {
            if let (Ok(x), Ok(y)) = (x.parse(), y.parse()) {
                m.insert(k.to_string(), (x, y));
            }
        }
    }
    m
}

fn save_positions(m: &HashMap<String, (i32, i32)>) {
    let p = positions_path();
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    let mut out: Vec<String> = m.iter().map(|(k, (x, y))| format!("{k} {x} {y}")).collect();
    out.sort();
    let _ = std::fs::write(p, out.join("\n") + "\n");
}

fn open(it: &Item) {
    match it.kind {
        Kind::Home | Kind::Trash | Kind::Drive | Kind::Folder => {
            let _ = std::fs::create_dir_all(&it.path);
            let _ = sys::launch("/bin/files", &[&it.path.to_string_lossy()], None);
            say(&format!("open {}", it.path.display()));
        }
        Kind::App => {
            let t = std::fs::read_to_string(&it.path).unwrap_or_default();
            if let Some(exec) = sys::parse_kv(&t).get("exec") {
                let mut w = exec.split_whitespace();
                if let Some(p) = w.next() {
                    let args: Vec<&str> = w.collect();
                    let _ = sys::launch(p, &args, None);
                    say(&format!("start {exec}"));
                }
            }
        }
        Kind::File => match sys::app_for(&it.path) {
            Some(app) => {
                let _ = sys::launch(&app.exec, &[&it.path.to_string_lossy()], None);
                say(&format!("open {} with {}", it.path.display(), app.exec));
            }
            None => {
                // Files, with the file's folder
                let _ = sys::launch("/bin/files", &[&desktop_dir().to_string_lossy()], None);
                say(&format!("no application for {}", it.path.display()));
            }
        },
    }
}

/// Move a file to the trash (freedesktop.org layout, as Files does)
fn to_trash(p: &Path) -> bool {
    let t = trash_dir();
    let _ = std::fs::create_dir_all(t.join("files"));
    let _ = std::fs::create_dir_all(t.join("info"));
    let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut to = t.join("files").join(&name);
    let mut n = 1;
    while std::fs::symlink_metadata(&to).is_ok() {
        to = t.join("files").join(format!("{name} ({n})"));
        n += 1;
    }
    if std::fs::rename(p, &to).is_err() {
        return false;
    }
    let tm = sys::local(sys::now());
    let info = format!(
        "[Trash Info]\nPath={}\nDeletionDate={:04}-{:02}-{:02}T{:02}:{:02}:{:02}\n",
        p.display(),
        tm.year + 1900,
        tm.mon + 1,
        tm.mday,
        tm.hour,
        tm.min,
        tm.sec
    );
    let tname = to.file_name().unwrap().to_string_lossy().into_owned();
    let _ = std::fs::write(t.join("info").join(format!("{tname}.trashinfo")), info);
    say(&format!("trash {}", p.display()));
    true
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    let md = std::fs::symlink_metadata(from)?;
    if md.is_dir() {
        std::fs::create_dir(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else if md.file_type().is_symlink() {
        std::os::unix::fs::symlink(std::fs::read_link(from)?, to)
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// What a drop does: Ctrl held copies, Ctrl+Shift makes a link (as
/// Windows; 2026-12-21, D4), else it moves
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Move,
    Copy,
    Link,
}

impl Mode {
    fn of(ctrl: bool, shift: bool) -> Mode {
        match (ctrl, shift) {
            (true, true) => Mode::Link,
            (true, false) => Mode::Copy,
            _ => Mode::Move,
        }
    }
}

/// Into a folder as the drop says: moved, copied or linked; the new path
fn put_into(p: &Path, dir: &Path, mode: Mode) -> std::io::Result<PathBuf> {
    if mode == Mode::Move {
        return move_into(p, dir);
    }
    let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut to = dir.join(&name);
    let mut n = 2;
    while std::fs::symlink_metadata(&to).is_ok() {
        to = dir.join(format!("{name} ({n})"));
        n += 1;
    }
    if mode == Mode::Copy {
        copy_tree(p, &to)?;
        say(&format!("copied {} -> {}", p.display(), to.display()));
    } else {
        std::os::unix::fs::symlink(p, &to)?;
        say(&format!("linked {} -> {}", to.display(), p.display()));
    }
    Ok(to)
}

/// Move into a folder (on another filesystem: copy, then remove); the new path
fn move_into(p: &Path, dir: &Path) -> std::io::Result<PathBuf> {
    let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut to = dir.join(&name);
    let mut n = 2;
    while std::fs::symlink_metadata(&to).is_ok() {
        to = dir.join(format!("{name} ({n})"));
        n += 1;
    }
    if std::fs::rename(p, &to).is_err() {
        copy_tree(p, &to)?;
        let md = std::fs::symlink_metadata(p)?;
        if md.is_dir() {
            std::fs::remove_dir_all(p)?;
        } else {
            std::fs::remove_file(p)?;
        }
    }
    say(&format!("moved {} -> {}", p.display(), to.display()));
    Ok(to)
}

fn empty_trash() {
    for sub in ["files", "info"] {
        if let Ok(rd) = std::fs::read_dir(trash_dir().join(sub)) {
            for e in rd.flatten() {
                let p = e.path();
                let _ = if p.is_dir() && !p.is_symlink() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
            }
        }
    }
    say("trash emptied");
}

/// A menu the desktop draws itself, at the pointer
struct Menu {
    x: f32,
    y: f32,
    /// The icon it is for (None: the desktop)
    item: Option<usize>,
    entries: Vec<String>,
}

/// A name that does not exist in dir yet
fn free_in(dir: &Path, name: &str) -> PathBuf {
    let mut p = dir.join(name);
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let mut n = 2;
    while std::fs::symlink_metadata(&p).is_ok() {
        p = dir.join(format!("{stem} {n}{ext}"));
        n += 1;
    }
    p
}

const CELL_W: f32 = 96.0;
const CELL_H: f32 = 92.0;
const ICON: f32 = 44.0;

/// Files, folders and shortcuts: what can be moved, copied and trashed
fn movable(k: &Kind) -> bool {
    matches!(k, Kind::File | Kind::Folder | Kind::App)
}

/// The icons from a to b, both in, in the order they stand down the
/// columns (order)
fn range(order: &[usize], a: usize, b: usize) -> BTreeSet<usize> {
    let (Some(pa), Some(pb)) = (order.iter().position(|&x| x == a), order.iter().position(|&x| x == b)) else {
        return [b].into();
    };
    order[pa.min(pb)..=pa.max(pb)].iter().copied().collect()
}

/// The chosen icons' keys, to choose them again once the list is read again
fn keys_of(list: &[Item], sel: &BTreeSet<usize>) -> Vec<String> {
    sel.iter().filter_map(|&i| list.get(i)).map(|it| it.key.clone()).collect()
}

fn select_keys(list: &[Item], keys: &[String]) -> BTreeSet<usize> {
    list.iter().enumerate().filter(|(_, it)| keys.contains(&it.key)).map(|(i, _)| i).collect()
}

/// The icons a drag of icon d takes: the chosen files, folders and
/// shortcuts when d is one of them, else d alone
fn group_of(list: &[Item], sel: &BTreeSet<usize>, d: usize) -> Vec<usize> {
    if sel.contains(&d) && movable(&list[d].kind) {
        sel.iter().copied().filter(|&i| i < list.len() && movable(&list[i].kind)).collect()
    } else {
        vec![d]
    }
}

/// The files on the clipboard into ~/Desktop: copied, or moved if they
/// were cut (cut and pasted where they are: nothing); the new icons' keys
fn paste(clip: &(Vec<PathBuf>, bool)) -> Vec<String> {
    let (paths, cut) = clip;
    let d = desktop_dir();
    let mut out = Vec::new();
    for p in paths {
        let r = if *cut {
            if p.parent() == Some(d.as_path()) {
                Ok(p.clone())
            } else {
                move_into(p, &d)
            }
        } else {
            put_into(p, &d, Mode::Copy)
        };
        match r {
            Ok(to) => out.push(to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            Err(e) => say(&format!("paste {}: {e}", p.display())),
        }
    }
    if *cut {
        sys::file_clip_clear();
    }
    say(&format!("pasted {}", out.len()));
    out
}

fn main() {
    let _ = std::fs::create_dir_all(desktop_dir());
    let mut list = items();
    let mut pos = load_positions();
    // The icons chosen; the one the keyboard is on; where Shift's range
    // starts
    let mut sel: BTreeSet<usize> = BTreeSet::new();
    let mut focus: Option<usize> = None;
    let mut anchor: Option<usize> = None;
    // The selection rectangle being drawn: where it started, the icons
    // chosen before it (kept with Shift, flipped with Ctrl), whether Ctrl
    let mut marquee: Option<((f32, f32), BTreeSet<usize>, bool)> = None;
    // A press on a chosen icon, acted on when it is let go without a drag:
    // (icon, true) Ctrl+click takes it away, (icon, false) it alone chosen
    let mut pending: Option<(usize, bool)> = None;
    let mut first = true;
    let mut menu: Option<Menu> = None;
    let mut last_click: Option<(usize, Instant)> = None;
    // A drag: the icon, where the pointer went down, whether it moved
    let mut drag: Option<(usize, (f32, f32), bool)> = None;
    // The icons handed to the compositor as a drag between windows: the
    // one held, and all of them
    let mut dnd_from: Option<(usize, Vec<usize>)> = None;
    let mut scanned = Instant::now();
    let mut trash_n = trash_count();
    // Renaming in place: the icon, its name as typed, the selection to set
    let mut renaming: Option<(usize, String, bool)> = None;
    // A click on the chosen icon's name: renamed unless a second click comes
    let mut rename_click: Option<(usize, Instant)> = None;
    // A new item to rename at once, by its key, once it is listed
    let mut rename_new: Option<String> = None;
    let r = rustica_ui::run("Desktop", 800, 600, Some((0, 0)), |ui: &mut Ui, ctl: &mut Control| {
        if first {
            ui.transparent = true;
            ctl.requests.push(Request::SetRole(ROLE_DESKTOP));
            first = false;
            say(&format!("{} icons", list.len()));
        }
        ctl.wake_after = Some(Duration::from_secs(2));
        if scanned.elapsed() >= Duration::from_secs(2) {
            let n = items();
            let keys_now: Vec<&String> = n.iter().map(|i| &i.key).collect();
            let keys_old: Vec<&String> = list.iter().map(|i| &i.key).collect();
            if keys_now != keys_old || n.iter().zip(&list).any(|(a, b)| a.label != b.label) {
                let keep = keys_of(&list, &sel);
                let fk = focus.and_then(|i| list.get(i)).map(|it| it.key.clone());
                list = n;
                sel = select_keys(&list, &keep);
                focus = fk.and_then(|k| list.iter().position(|it| it.key == k));
                anchor = focus;
                pending = None;
                marquee = None;
                say(&format!("{} icons", list.len()));
            }
            trash_n = trash_count();
            scanned = Instant::now();
        }
        let s = ui.scale;
        let (cw, ch) = (CELL_W * s, CELL_H * s);
        let rows = ((ui.canvas.height() - 8.0 * s) / ch).floor().max(1.0) as i32;
        // Each icon's cell: where it was dragged, else the next free one
        // down the columns
        let mut cells: Vec<(i32, i32)> = Vec::new();
        let auto = conf().get("arrange").cloned().filter(|a| ["name", "type", "size", "date"].contains(&a.as_str()));
        if let Some(by) = &auto {
            // Auto-arrange: in order down the columns, wherever dragged
            cells = vec![(0, 0); list.len()];
            for (k, i) in arranged(&list, by).into_iter().enumerate() {
                cells[i] = (k as i32 / rows, k as i32 % rows);
            }
        } else {
            let mut taken: Vec<(i32, i32)> = list.iter().filter_map(|it| pos.get(&it.key).copied()).collect();
            let mut next = 0i32;
            for it in &list {
                if let Some(&c) = pos.get(&it.key) {
                    cells.push(c);
                    continue;
                }
                loop {
                    let c = (next / rows, next % rows);
                    next += 1;
                    if !taken.contains(&c) {
                        taken.push(c);
                        cells.push(c);
                        break;
                    }
                }
            }
        }
        // The icons in the order they stand down the columns (Shift's
        // ranges, the arrows)
        let mut order: Vec<usize> = (0..list.len()).collect();
        order.sort_by_key(|&i| cells[i]);
        if let Some(k) = rename_new.clone() {
            if let Some(i) = list.iter().position(|it| it.key == k) {
                sel = [i].into();
                focus = Some(i);
                anchor = Some(i);
                renaming = Some((i, list[i].key.clone(), true));
                rename_new = None;
            }
        }
        let rect = |c: (i32, i32)| Rect::new(8.0 * s + c.0 as f32 * cw, 8.0 * s + c.1 as f32 * ch, cw - 4.0 * s, ch - 4.0 * s);
        let (mx, my) = ui.input.mouse;
        let under = (0..list.len()).find(|&i| {
            let r = rect(cells[i]);
            mx >= r.x && mx < r.x + r.w && my >= r.y && my < r.y + r.h
        });

        // The icons
        let th = ui.theme;
        let px = ui.font_px();
        let dragged: Vec<usize> = match drag {
            Some((d, _, true)) if d < list.len() => group_of(&list, &sel, d),
            _ => Vec::new(),
        };
        for (i, it) in list.iter().enumerate() {
            let mut r = rect(cells[i]);
            if let Some((_, start, true)) = drag {
                if dragged.contains(&i) {
                    r.x += mx - start.0;
                    r.y += my - start.1;
                }
            }
            let on = sel.contains(&i);
            if on || (under == Some(i) && menu.is_none()) {
                let c = if on { th.selection } else { th.surface };
                ui.canvas.fill_rounded(r, 8.0 * s, c);
            }
            let icon = match it.kind {
                Kind::Home => Icon::Home,
                Kind::Trash => {
                    if trash_n > 0 {
                        Icon::TrashFull
                    } else {
                        Icon::Trash
                    }
                }
                Kind::Drive => Icon::Drive,
                Kind::Folder => Icon::Folder,
                Kind::App => Icon::Program,
                Kind::File => {
                    let ext = it.path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
                    if ["png", "jpg", "jpeg", "qoi"].contains(&ext.as_str()) {
                        Icon::Image
                    } else {
                        Icon::File
                    }
                }
            };
            let isz = ICON * s;
            ui.icon(icon, r.x + (r.w - isz) / 2.0, r.y + 6.0 * s, isz);
            if renaming.as_ref().is_some_and(|r| r.0 == i) {
                continue;
            }
            // The name on a dark pill, so it reads on any wallpaper
            let label = ui.elide(&it.label, r.w - 12.0 * s, false);
            let tw = ui.text_width(&label);
            let ty = r.y + 6.0 * s + isz + 6.0 * s;
            let pill = Rect::new(r.x + (r.w - tw) / 2.0 - 6.0 * s, ty - 2.0 * s, tw + 12.0 * s, ui.line_h() + 4.0 * s);
            ui.canvas.fill_rounded(pill, 5.0 * s, if on { th.accent } else { th.background });
            ui.canvas.text(&mut ui.face, pill.x + 6.0 * s, ty, &label, px, if on { th.accent_text } else { th.text });
        }
        if let Some((a, _, _)) = &marquee {
            if (a.0 - mx).abs() > 3.0 * s || (a.1 - my).abs() > 3.0 * s {
                ui.draw_marquee(*a, (mx, my));
            }
        }

        // The name being edited, in place of the icon's label
        let mut rename_done: Option<(usize, String)> = None;
        if let Some((i, text, select)) = renaming.as_mut() {
            let i = *i;
            if i >= list.len() {
                renaming = None;
            } else {
                let r = rect(cells[i]);
                let fw = (r.w + 60.0 * s).max(160.0 * s);
                let fx = (r.x + (r.w - fw) / 2.0).max(2.0);
                let fy = r.y + 6.0 * s + ICON * s + 2.0 * s;
                let (_, enter) = ui.place(Rect::new(fx, fy, fw, ui.row_h()), |ui| ui.text_field("desk-rename", text, fw / s));
                if !ui.has_focus("desk-rename") {
                    ui.set_focus("desk-rename");
                }
                if *select {
                    *select = false;
                    let n = text.chars().count();
                    let stem = match text.rfind('.') {
                        Some(k) if k > 0 && list[i].kind == Kind::File => text[..k].chars().count(),
                        _ => n,
                    };
                    ui.select_range("desk-rename", 0, stem);
                }
                let esc = ui.input.keys.iter().any(|k| k.usage == keys::ESC);
                let away = ui.input.pressed && {
                    let (x, y) = ui.input.mouse;
                    !(x >= fx && x < fx + fw && y >= fy && y < fy + ui.row_h())
                };
                if esc {
                    renaming = None;
                    ui.clear_focus();
                } else if enter || away {
                    rename_done = Some((i, text.clone()));
                    renaming = None;
                    ui.clear_focus();
                }
            }
        }
        if let Some((i, name)) = rename_done {
            let name = name.trim().to_string();
            let it = list[i].clone();
            if !name.is_empty() && !name.contains('/') && name != it.key && name != "." && name != ".." {
                let to = it.path.parent().unwrap_or(Path::new("/")).join(&name);
                if std::fs::symlink_metadata(&to).is_ok() {
                    say(&format!("rename: {name} already exists"));
                } else if std::fs::rename(&it.path, &to).is_ok() {
                    say(&format!("rename {} -> {}", it.path.display(), to.display()));
                    // its place kept under the new name
                    if let Some(c) = pos.remove(&it.key) {
                        pos.insert(name.clone(), c);
                        save_positions(&pos);
                    }
                    list = items();
                    sel = select_keys(&list, &[name.clone()]);
                    focus = sel.iter().next().copied();
                    anchor = focus;
                }
            }
        }

        // The menu takes the pointer while it is open
        let mut menu_choice: Option<(Option<usize>, String)> = None;
        let mut menu_close = false;
        if let Some(m) = &menu {
            let th = ui.theme;
            let rh = ui.row_h();
            let mw = m.entries.iter().map(|e| ui.text_width(e.as_str())).fold(0.0, f32::max) + 40.0 * s;
            let mh = rh * m.entries.len() as f32 + 8.0 * s;
            let x = m.x.min(ui.canvas.width() - mw - 2.0);
            let y = m.y.min(ui.canvas.height() - mh - 2.0);
            let box_ = Rect::new(x, y, mw, mh);
            ui.canvas.fill_rounded(box_, 6.0 * s, th.border);
            ui.canvas.fill_rounded(Rect::new(x + 1.0, y + 1.0, mw - 2.0, mh - 2.0), 6.0 * s, th.surface);
            let px = ui.font_px();
            let lh = ui.line_h();
            for (i, e) in m.entries.iter().enumerate() {
                let r = Rect::new(x + 4.0 * s, y + 4.0 * s + i as f32 * rh, mw - 8.0 * s, rh);
                let hot = mx >= r.x && mx < r.x + r.w && my >= r.y && my < r.y + r.h;
                if hot {
                    ui.canvas.fill_rounded(r, 4.0 * s, th.selection);
                    if (ui.input.released || ui.input.pressed) && e != "-" {
                        menu_choice = Some((m.item, e.clone()));
                    }
                }
                if e == "-" {
                    ui.canvas.fill_rect(Rect::new(r.x + 6.0 * s, r.y + rh / 2.0, r.w - 12.0 * s, 1.0), th.border);
                } else {
                    ui.canvas.text(&mut ui.face, r.x + 12.0 * s, r.y + (rh - lh) / 2.0, e, px, th.text);
                }
            }
            let inside = mx >= box_.x && mx < box_.x + box_.w && my >= box_.y && my < box_.y + box_.h;
            if (ui.input.pressed || ui.input.right_pressed) && !inside {
                menu_close = true;
            }
            if ui.input.keys.iter().any(|k| k.usage == keys::ESC) {
                menu_close = true;
            }
        }

        // Something dropped on the desktop (step F12): on the trash, on a
        // folder, or anywhere else (into ~/Desktop, at that place)
        let drops: Vec<(bool, Mode, String)> = ctl
            .events
            .iter()
            .filter_map(|e| match e {
                rustica_ui::rustica_window::Event::Drop { same, ctrl, shift, text, .. } => Some((*same, Mode::of(*ctrl, *shift), text.clone())),
                _ => None,
            })
            .collect();
        for (same, mode, text) in drops {
            let from = if same { dnd_from.take() } else { None };
            let group: Vec<usize> = from.as_ref().map(|f| f.1.clone()).unwrap_or_default();
            let paths: Vec<PathBuf> = text.lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).collect();
            let cell = (((mx - 8.0 * s) / cw).floor().max(0.0) as i32, ((my - 8.0 * s) / ch).floor().clamp(0.0, rows as f32 - 1.0) as i32);
            let keep = keys_of(&list, &sel);
            match under.filter(|j| !group.contains(j)).map(|j| list[j].clone()) {
                Some(t) if t.kind == Kind::Trash => {
                    for p in &paths {
                        to_trash(p);
                    }
                }
                Some(t) if matches!(t.kind, Kind::Folder | Kind::Home | Kind::Drive) => {
                    for p in &paths {
                        if !t.path.starts_with(p) {
                            let _ = put_into(p, &t.path, mode);
                        }
                    }
                }
                _ => {
                    if let (Some((i, _)), Mode::Move) = (&from, mode) {
                        // Icons moved on the desktop: each by as much as the
                        // one held, where its cell is free
                        let (dc, dr) = (cell.0 - cells[*i].0, cell.1 - cells[*i].1);
                        let mut placed: Vec<(i32, i32)> = Vec::new();
                        for &j in &group {
                            let c = (cells[j].0 + dc, cells[j].1 + dr);
                            if c.0 < 0 || c.1 < 0 || c.1 >= rows || placed.contains(&c) || cells.iter().enumerate().any(|(k, &cc)| !group.contains(&k) && cc == c) {
                                continue;
                            }
                            placed.push(c);
                            pos.insert(list[j].key.clone(), c);
                            say(&format!("moved {} to {} {}", list[j].key, c.0, c.1));
                        }
                        if !placed.is_empty() {
                            save_positions(&pos);
                        }
                    } else {
                        for (k, p) in paths.iter().enumerate() {
                            // (moved to where it is: nothing; a copy or a link of it: beside it)
                            if mode == Mode::Move && p.parent() == Some(desktop_dir().as_path()) {
                                continue;
                            }
                            if let Ok(to) = put_into(p, &desktop_dir(), mode) {
                                if k == 0 && !cells.contains(&cell) {
                                    let key = to.file_name().unwrap().to_string_lossy().into_owned();
                                    pos.insert(key, cell);
                                    save_positions(&pos);
                                }
                            }
                        }
                    }
                }
            }
            list = items();
            trash_n = trash_count();
            sel = select_keys(&list, &keep);
            focus = focus.filter(|&f| f < list.len());
            dnd_from = None;
        }

        // The pointer, when no menu is open
        if menu.is_none() && !menu_close && renaming.is_none() {
            let ctrl = ui.input.mods & MOD_CTRL != 0;
            let shift = ui.input.mods & MOD_SHIFT != 0;
            if ui.input.pressed {
                // a click on the name of the icon already chosen (alone):
                // renamed unless the second click of a double click follows
                rename_click = match under {
                    Some(i) if !ctrl && !shift && sel.len() == 1 && sel.contains(&i) && movable(&list[i].kind) => Some((i, Instant::now())),
                    _ => None,
                };
                dnd_from = None;
                pending = None;
                match under {
                    Some(i) if ctrl => {
                        // added now, taken away when let go (a Ctrl+drag of
                        // the chosen ones copies them)
                        if sel.insert(i) {
                            say(&format!("chosen {} ({})", list[i].key, sel.len()));
                        } else {
                            pending = Some((i, true));
                        }
                        focus = Some(i);
                        anchor = Some(i);
                        drag = Some((i, (mx, my), false));
                        last_click = None;
                    }
                    Some(i) if shift => {
                        sel = range(&order, anchor.filter(|&a| a < list.len()).unwrap_or(i), i);
                        focus = Some(i);
                        drag = Some((i, (mx, my), false));
                        last_click = None;
                        say(&format!("chosen {} ({})", list[i].key, sel.len()));
                    }
                    Some(i) => {
                        if !sel.contains(&i) {
                            sel = [i].into();
                        } else if sel.len() > 1 {
                            pending = Some((i, false));
                        }
                        focus = Some(i);
                        anchor = Some(i);
                        drag = Some((i, (mx, my), false));
                        let now = Instant::now();
                        if let Some((j, t)) = last_click {
                            if j == i && t.elapsed() < Duration::from_millis(450) {
                                open(&list[i]);
                                last_click = None;
                                drag = None;
                                rename_click = None;
                                pending = None;
                            } else {
                                last_click = Some((i, now));
                            }
                        } else {
                            last_click = Some((i, now));
                        }
                    }
                    None => {
                        // the empty desktop: a selection rectangle
                        marquee = Some(((mx, my), if ctrl || shift { sel.clone() } else { BTreeSet::new() }, ctrl));
                        if !ctrl && !shift {
                            sel.clear();
                        }
                        last_click = None;
                    }
                }
            }
            if let Some((a, base, flip)) = &marquee {
                let (x0, y0, x1, y1) = (a.0.min(mx), a.1.min(my), a.0.max(mx), a.1.max(my));
                if x1 - x0 > 3.0 * s || y1 - y0 > 3.0 * s {
                    let hit: BTreeSet<usize> = (0..list.len())
                        .filter(|&i| {
                            let r = rect(cells[i]);
                            r.x < x1 && r.x + r.w > x0 && r.y < y1 && r.y + r.h > y0
                        })
                        .collect();
                    sel = if *flip { base.symmetric_difference(&hit).copied().collect() } else { base.union(&hit).copied().collect() };
                    if let Some(&f) = hit.iter().next() {
                        focus = Some(f);
                        anchor = Some(f);
                    }
                }
            }
            if let Some((i, start, moved)) = drag.as_mut() {
                if !*moved && ((mx - start.0).abs() > 6.0 * s || (my - start.1).abs() > 6.0 * s) {
                    *moved = true;
                    rename_click = None;
                    pending = None;
                    // Files, folders and shortcuts go through the compositor,
                    // so they can be dropped on other windows too: all the
                    // chosen ones when the one held is among them
                    if movable(&list[*i].kind) {
                        let group = group_of(&list, &sel, *i);
                        let text: Vec<String> = group.iter().map(|&j| list[j].path.display().to_string()).collect();
                        ctl.requests.push(Request::StartDrag(text.join("\n")));
                        say(&format!("drag {}", text.join(" ")));
                        dnd_from = Some((*i, group));
                    }
                }
            }
            if ui.input.released {
                if let Some((i, take_away)) = pending.take() {
                    if take_away {
                        sel.remove(&i);
                    } else {
                        sel = [i].into();
                    }
                }
                if marquee.take().is_some() {
                    say(&format!("rectangle: {} chosen", sel.len()));
                }
                if dnd_from.is_some() {
                    // The drop comes as an event
                    drag = None;
                }
                if let Some((i, _, true)) = drag {
                    // Home, the trash or a drive dropped: on a cell of its own
                    if auto.is_none() {
                        let c = (((mx - 8.0 * s) / cw).floor().max(0.0) as i32, ((my - 8.0 * s) / ch).floor().clamp(0.0, rows as f32 - 1.0) as i32);
                        if !cells.iter().enumerate().any(|(j, &cc)| j != i && cc == c) {
                            pos.insert(list[i].key.clone(), c);
                            save_positions(&pos);
                            say(&format!("moved {} to {} {}", list[i].key, c.0, c.1));
                        }
                    }
                }
                drag = None;
            }
            if ui.input.right_pressed {
                // On a chosen icon the choice stays (the menu is for all)
                if !under.is_some_and(|i| sel.contains(&i)) {
                    sel = under.into_iter().collect();
                }
                if under.is_some() {
                    focus = under;
                    anchor = under;
                }
                let many = under.is_some() && sel.len() > 1;
                let ar = conf().get("arrange").cloned().unwrap_or_default();
                let mark = |on: bool, l: &str| format!("{}{l}", if on { "\u{2713} " } else { "" });
                let entries: Vec<String> = match under.map(|i| &list[i].kind) {
                    _ if many => {
                        let mut v: Vec<String> = vec![format!("Open {} items", sel.len()), "-".into()];
                        if sel.iter().any(|&i| movable(&list[i].kind)) {
                            v.extend(["Cut".into(), "Copy".into()]);
                        }
                        v.push("Copy the paths".into());
                        if sel.iter().any(|&i| movable(&list[i].kind)) {
                            v.extend(["-".into(), "Move to the trash".into()]);
                        }
                        v
                    }
                    Some(Kind::Trash) => vec!["Open".into(), "Empty the trash".into()],
                    Some(Kind::Home) | Some(Kind::Drive) => vec!["Open".into(), "Copy the path".into(), "Properties".into()],
                    Some(k) => {
                        let mut v: Vec<String> = vec!["Open".into(), "Open within...".into(), "-".into(), "Cut".into(), "Copy".into(), "Rename...".into(), "Copy the path".into()];
                        // (2026-12-21, D3: tar.gz the default, zip beside it)
                        if matches!(k, Kind::File | Kind::Folder) {
                            let name = list[under.unwrap()].path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            v.push(format!("Compress to {name}.tar.gz"));
                            v.push(format!("Compress to {name}.zip"));
                        }
                        v.extend(["Move to the trash".into(), "-".into(), "Properties".into()]);
                        v
                    }
                    None => {
                        let mut v: Vec<String> = vec!["New folder".into(), "New file".into()];
                        if sys::file_clip_get(&ui.clipboard_get()).is_some() {
                            v.push("Paste".into());
                        }
                        v.extend([
                            "Select all".into(),
                            "-".into(),
                            mark(ar == "name", "Arrange by name"),
                            mark(ar == "type", "Arrange by type"),
                            mark(ar == "size", "Arrange by size"),
                            mark(ar == "date", "Arrange by date"),
                            mark(!ar.is_empty(), "Keep arranged (auto-arrange)"),
                            "-".into(),
                            "Open in Terminal".into(),
                            "Change background...".into(),
                            "Display settings...".into(),
                            "Desktop settings...".into(),
                        ]);
                        v
                    }
                };
                menu = Some(Menu { x: mx, y: my, item: under, entries });
                say(if many {
                    "icons menu"
                } else if under.is_some() {
                    "icon menu"
                } else {
                    "desktop menu"
                });
            }
            // The keyboard: Enter opens, Delete trashes, arrows choose (with
            // Shift a range), Ctrl+A all, Ctrl+C, Ctrl+X, Ctrl+V, Esc none
            for k in ui.input.keys.clone() {
                let chosen: Vec<usize> = sel.iter().copied().filter(|&i| i < list.len()).collect();
                match k.usage {
                    keys::ENTER | keys::KP_ENTER => {
                        for &i in &chosen {
                            open(&list[i]);
                        }
                    }
                    keys::DELETE => {
                        let mut n = 0;
                        for &i in chosen.iter().filter(|&&i| movable(&list[i].kind)) {
                            if to_trash(&list[i].path) {
                                n += 1;
                            }
                        }
                        if n > 0 {
                            trash_n = trash_count();
                            list = items();
                            sel.clear();
                            focus = None;
                        }
                    }
                    0x3B => {
                        // F2: rename (one icon)
                        if let [i] = chosen[..] {
                            if movable(&list[i].kind) {
                                renaming = Some((i, list[i].key.clone(), true));
                            }
                        }
                    }
                    keys::A if k.ctrl() => {
                        sel = (0..list.len()).collect();
                        say(&format!("all chosen ({})", sel.len()));
                    }
                    keys::C | keys::X if k.ctrl() => {
                        let paths: Vec<PathBuf> = chosen.iter().filter(|&&i| movable(&list[i].kind)).map(|&i| list[i].path.clone()).collect();
                        if !paths.is_empty() {
                            let cut = k.usage == keys::X;
                            let t = sys::file_clip_set(&paths, cut);
                            ui.clipboard_set(&t);
                            say(&format!("{} {}", if cut { "cut" } else { "copied" }, paths.len()));
                        }
                    }
                    keys::V if k.ctrl() => {
                        if let Some(c) = sys::file_clip_get(&ui.clipboard_get()) {
                            let new = paste(&c);
                            list = items();
                            sel = select_keys(&list, &new);
                            trash_n = trash_count();
                        }
                    }
                    keys::ESC => {
                        sel.clear();
                    }
                    keys::DOWN | keys::RIGHT | keys::UP | keys::LEFT if !list.is_empty() => {
                        let at = focus.and_then(|f| order.iter().position(|&x| x == f));
                        let next = match (at, k.usage) {
                            (None, _) => 0,
                            (Some(p), keys::DOWN | keys::RIGHT) => (p + 1).min(order.len() - 1),
                            (Some(p), _) => p.saturating_sub(1),
                        };
                        let n = order[next];
                        if k.shift() {
                            sel = range(&order, anchor.filter(|&a| a < list.len()).unwrap_or(n), n);
                        } else {
                            sel = [n].into();
                            anchor = Some(n);
                        }
                        focus = Some(n);
                    }
                    _ => {}
                }
            }
        }
        if menu_close {
            menu = None;
        }
        if let Some((item, choice)) = menu_choice {
            menu = None;
            say(&format!("menu: {choice}"));
            let choice = choice.trim_start_matches("\u{2713} ").to_string();
            let set_arrange = |v: &str| {
                let p = sys::config_dir().join("rustica/desktop.conf");
                let _ = std::fs::create_dir_all(p.parent().unwrap());
                let _ = sys::write_kv(&p, "arrange", v);
            };
            let arrange_now = |by: &str, list: &[Item], pos: &mut HashMap<String, (i32, i32)>| {
                pos.clear();
                for (k, i) in arranged(list, by).into_iter().enumerate() {
                    pos.insert(list[i].key.clone(), (k as i32 / rows, k as i32 % rows));
                }
                save_positions(pos);
                say(&format!("arranged by {by}"));
            };
            // What it acts on: all the chosen icons when it was opened on one
            // of them
            let targets: Vec<usize> = match item {
                Some(i) if sel.contains(&i) => sel.iter().copied().filter(|&j| j < list.len()).collect(),
                Some(i) if i < list.len() => vec![i],
                _ => Vec::new(),
            };
            match choice.as_str() {
                c if c == "Open" || (c.starts_with("Open ") && c.ends_with(" items")) => {
                    for &i in &targets {
                        open(&list[i]);
                    }
                }
                "Cut" | "Copy" => {
                    let paths: Vec<PathBuf> = targets.iter().filter(|&&i| movable(&list[i].kind)).map(|&i| list[i].path.clone()).collect();
                    if !paths.is_empty() {
                        let t = sys::file_clip_set(&paths, choice == "Cut");
                        ui.clipboard_set(&t);
                        say(&format!("{} {}", if choice == "Cut" { "cut" } else { "copied" }, paths.len()));
                    }
                }
                "Copy the paths" => {
                    let t: Vec<String> = targets.iter().map(|&i| list[i].path.display().to_string()).collect();
                    ui.clipboard_set(&t.join("\n"));
                }
                "Paste" => {
                    if let Some(c) = sys::file_clip_get(&ui.clipboard_get()) {
                        let new = paste(&c);
                        list = items();
                        sel = select_keys(&list, &new);
                    }
                }
                "Select all" => {
                    sel = (0..list.len()).collect();
                    say(&format!("all chosen ({})", sel.len()));
                }
                "Rename..." => {
                    if let Some(i) = item {
                        renaming = Some((i, list[i].key.clone(), true));
                    }
                }
                "Open within..." => {
                    if let Some(i) = item {
                        let dir = list[i].path.parent().map(|d| d.display().to_string()).unwrap_or_default();
                        let name = list[i].path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let _ = sys::launch("/bin/files", &[&dir, "--select", &name], None);
                    }
                }
                c if c.starts_with("Compress to ") => {
                    // In the background (a big folder takes a while); the
                    // archive appears at the next look at the folder
                    if let Some(i) = item {
                        let src = list[i].path.clone();
                        let zip = c.ends_with(".zip");
                        let base = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let out = free_in(&desktop_dir(), &format!("{base}.{}", if zip { "zip" } else { "tar.gz" }));
                        say(&format!("compress {} -> {}", src.display(), out.display()));
                        std::thread::spawn(move || {
                            match std::process::Command::new("/bin/archives").arg("--compress").arg(&out).arg(&src).output() {
                                Ok(o) if o.status.success() => say(&format!("made {}", out.display())),
                                Ok(o) => say(&format!("compress failed: {}", String::from_utf8_lossy(&o.stderr).trim())),
                                Err(e) => say(&format!("compress failed: archives: {e}")),
                            }
                        });
                    }
                }
                "Copy the path" => {
                    if let Some(i) = item {
                        ui.clipboard_set(&list[i].path.display().to_string());
                    }
                }
                "Properties" => {
                    if let Some(i) = item {
                        let _ = sys::launch("/bin/files", &["--properties", &list[i].path.display().to_string()], None);
                    }
                }
                "New file" => {
                    let p = free_in(&desktop_dir(), "New file.txt");
                    if std::fs::write(&p, b"").is_ok() {
                        say(&format!("new file {}", p.display()));
                        list = items();
                        rename_new = p.file_name().map(|n| n.to_string_lossy().into_owned());
                    }
                }
                "Arrange by name" | "Arrange by type" | "Arrange by size" | "Arrange by date" => {
                    let by = choice.rsplit(' ').next().unwrap_or("name").to_string();
                    if conf().get("arrange").is_some_and(|a| !a.is_empty()) {
                        set_arrange(&by);
                        say(&format!("auto-arrange by {by}"));
                    } else {
                        arrange_now(&by, &list, &mut pos);
                    }
                }
                "Keep arranged (auto-arrange)" => {
                    if conf().get("arrange").is_some_and(|a| !a.is_empty()) {
                        // off: the icons stay where they are now
                        pos.clear();
                        for (i, it) in list.iter().enumerate() {
                            pos.insert(it.key.clone(), cells[i]);
                        }
                        save_positions(&pos);
                        set_arrange("");
                        say("auto-arrange off");
                    } else {
                        set_arrange("name");
                        say("auto-arrange by name");
                    }
                }
                "Move to the trash" => {
                    let mut n = 0;
                    for &i in targets.iter().filter(|&&i| movable(&list[i].kind)) {
                        if to_trash(&list[i].path) {
                            n += 1;
                        }
                    }
                    if n > 0 {
                        list = items();
                        sel.clear();
                        focus = None;
                    }
                }
                "Empty the trash" => {
                    empty_trash();
                }
                "New folder" => {
                    let d = desktop_dir();
                    let mut p = d.join("New folder");
                    let mut n = 2;
                    while p.exists() {
                        p = d.join(format!("New folder {n}"));
                        n += 1;
                    }
                    let _ = std::fs::create_dir_all(&p);
                    say(&format!("new folder {}", p.display()));
                    list = items();
                    rename_new = p.file_name().map(|n| n.to_string_lossy().into_owned());
                }
                "Open in Terminal" => {
                    let d = desktop_dir();
                    let _ = std::fs::create_dir_all(&d);
                    let _ = sys::launch("/bin/terminal", &[], Some(&d));
                }
                "Change background..." => {
                    let _ = sys::launch("/bin/settings", &["appearance"], None);
                }
                "Display settings..." => {
                    let _ = sys::launch("/bin/settings", &["display"], None);
                }
                "Desktop settings..." => {
                    let _ = sys::launch("/bin/settings", &["desktop"], None);
                }
                _ => {}
            }
            trash_n = trash_count();
        }
        if let Some((i, at)) = rename_click {
            if !(sel.len() == 1 && sel.contains(&i)) || drag.map_or(false, |d| d.2) || renaming.is_some() {
                rename_click = None;
            } else if at.elapsed() >= Duration::from_millis(600) {
                rename_click = None;
                if i < list.len() {
                    renaming = Some((i, list[i].key.clone(), true));
                    say(&format!("rename asked {}", list[i].key));
                }
            } else {
                ctl.wake_after = Some(Duration::from_millis(650) - at.elapsed());
            }
        }
        if menu.is_some() || drag.map_or(false, |d| d.2) || renaming.is_some() || marquee.is_some() {
            ctl.wake_after = Some(Duration::from_millis(50));
        }
    });
    if let Err(e) = r {
        eprintln!("desk: {e}");
        std::process::exit(1);
    }
}

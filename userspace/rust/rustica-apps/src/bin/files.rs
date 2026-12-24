// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! files: Rustica's file manager (DESKTOP.md step F7). Browse folders;
//! copy, cut and paste, rename, move to the trash (or delete for good),
//! new folders; open a file with the application for its type
//! (/usr/share/applications, `types=`) or a folder in Terminal;
//! properties (size, times, owner, permissions); the trash (restore,
//! empty); USB sticks and other disks: mount them under /media and eject
//! them (mount and umount, step 14).
//!
//!   files [FOLDER]
//!
//! Keys: Enter opens, Backspace or Alt+Up goes up, Alt+Left back, F2
//! renames, Delete moves to the trash (Shift+Delete deletes), Ctrl+C,
//! Ctrl+X, Ctrl+V, Ctrl+Shift+N new folder, Ctrl+H hidden files, F5
//! reloads, Alt+Enter properties. Prints what it does ("files: ...") for
//! the tests.
//!
//! 2026-12-04: a right-click menu on a file or folder (open, open with,
//! cut, copy, paste into, copy the path, rename, duplicate, make a link,
//! compress, extract, trash, delete, send to the desktop, set as wallpaper,
//! properties) and on the folder's empty part (new folder, new file,
//! paste, sort, hidden files, Terminal, properties); a click on the name
//! of the file already chosen renames it (F2 too), its name without the
//! extension selected. A change in a folder the user may not change (one
//! of root's) asks for the administrator's password and is done as root
//! through sudo (cp, mv, rm, mkdir, touch: that change only), remembered,
//! if asked, until logout or the screen locks.
//!
//!   files [FOLDER] [--select NAME] | files --open FILE | files --properties PATH

use rustica_apps::sys;
use rustica_ui::{Column, Control, Icon, Row, Ui};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MOD_ALT: u32 = 0x44;

fn say(s: &str) {
    println!("files: {s}");
    let _ = std::io::stdout().flush();
}

#[derive(Clone)]
struct Entry {
    name: String,
    path: PathBuf,
    dir: bool,
    link: bool,
    size: u64,
    mtime: i64,
    mode: u32,
}

#[derive(Clone)]
struct Drive {
    dev: String,
    label: String,
    fstype: String,
    size: u64,
    removable: bool,
    mount: Option<PathBuf>,
}

enum Prompt {
    Rename(PathBuf),
    NewFolder,
    NewFile,
}

/// What the right-click menu does
#[derive(Clone)]
enum Ctx {
    Open,
    OpenWith(String, String),
    ChooseApp,
    OpenTerminal,
    Cut,
    Copy,
    Paste,
    PasteInto(PathBuf),
    CopyPath,
    Rename,
    Duplicate,
    MakeLink,
    Compress,
    /// Compress to a .zip (2026-12-10, AP2: through the Archive Manager)
    CompressZip,
    Extract,
    Trash,
    Delete,
    Restore,
    EmptyTrash,
    ToDesktop,
    Wallpaper,
    Properties(PathBuf),
    NewFolder,
    NewFile,
    Sort(u8),
    /// Ascending (false) or descending (true)
    Order(bool),
    Hidden,
    // The places' menu (2026-12-09)
    Go(PathBuf),
    TerminalAt(PathBuf),
    AddPlace(PathBuf),
    RemovePlace(PathBuf),
    Mount(String),
    Eject(String),
}

/// The folders the user added to Places (2026-12-09): a path a line
fn places_file() -> PathBuf {
    sys::home().join(".config/rustica/places")
}

fn user_places() -> Vec<PathBuf> {
    std::fs::read_to_string(places_file())
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with('/'))
        .map(PathBuf::from)
        .collect()
}

fn save_user_places(list: &[PathBuf]) {
    let f = places_file();
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let text: String = list.iter().map(|p| format!("{}\n", p.display())).collect();
    let _ = std::fs::write(f, text);
}

/// A change done as root, after the administrator's password
#[derive(Clone, Debug)]
enum AdminOp {
    Copy(PathBuf, PathBuf),
    Move(PathBuf, PathBuf),
    Delete(Vec<PathBuf>),
    Mkdir(PathBuf),
    Touch(PathBuf),
}

impl AdminOp {
    fn argv(&self) -> Vec<String> {
        let s = |p: &PathBuf| p.display().to_string();
        match self {
            AdminOp::Copy(a, b) => vec!["/bin/cp".into(), "-a".into(), "--".into(), s(a), s(b)],
            AdminOp::Move(a, b) => vec!["/bin/mv".into(), "--".into(), s(a), s(b)],
            AdminOp::Delete(ps) => {
                let mut v = vec!["/bin/rm".to_string(), "-rf".into(), "--".into()];
                v.extend(ps.iter().map(s));
                v
            }
            AdminOp::Mkdir(p) => vec!["/bin/mkdir".into(), "--".into(), s(p)],
            AdminOp::Touch(p) => vec!["/bin/touch".into(), "--".into(), s(p)],
        }
    }
    /// The folder it changes
    fn dir(&self) -> PathBuf {
        let parent = |p: &PathBuf| p.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("/"));
        match self {
            AdminOp::Copy(_, b) | AdminOp::Move(_, b) => parent(b),
            AdminOp::Delete(ps) => ps.first().map(parent).unwrap_or_default(),
            AdminOp::Mkdir(p) | AdminOp::Touch(p) => parent(p),
        }
    }
}

fn denied(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(1)
}

enum Dialog {
    Delete(Vec<PathBuf>),
    EmptyTrash,
    Info(String, String),
    Properties(PathBuf),
    /// "Choose another app…": the file, every app that opens files, the row chosen
    ChooseApp(PathBuf, Vec<sys::App>, usize),
}

struct Files {
    cwd: PathBuf,
    back: Vec<PathBuf>,
    entries: Vec<Entry>,
    rows: Vec<Row>,
    selected: Option<usize>,
    hidden: bool,
    /// The files on the clipboard (paths, cut): shared with the desktop
    /// (sys::file_clip_get, read again at each click or key), and the
    /// paths' text for the clipboard once copied
    clip: Option<(Vec<PathBuf>, bool)>,
    clip_out: Option<String>,
    status: String,
    prompt: Option<(Prompt, String)>,
    dialog: Option<Dialog>,
    path_text: String,
    places: Vec<(String, PathBuf, Icon)>,
    place_sel: Option<usize>,
    drives: Vec<Drive>,
    scanned: Option<Instant>,
    scanner: std::sync::Arc<std::sync::Mutex<Option<Vec<Drive>>>>,
    scanning: bool,
    users: std::collections::HashMap<u32, String>,
    groups: std::collections::HashMap<u32, String>,
    /// A button went down on a row (which, where): a drag once it moves
    press: Option<(usize, (f32, f32))>,
    dragging: bool,
    // 2026-12-04
    /// The right-click menu's choices
    ctx: Vec<Option<Ctx>>,
    /// Sorted by: 0 name, 1 size, 2 modified; reversed
    sort: u8,
    reverse: bool,
    /// A click on the chosen row's name: renamed unless a second click comes
    rename_click: Option<(usize, Instant)>,
    /// Changes waiting for the administrator's password
    admin: Vec<AdminOp>,
    admin_pw: String,
    admin_keep: bool,
    /// sudo remembers the password (until logout or the lock)
    admin_kept: bool,
    /// The rename field's selection to set (the name without its extension)
    select_stem: bool,
    /// The rows chosen (several with Ctrl+ and Shift+click; 2026-12-09)
    chosen: Vec<usize>,
}

fn trash_dir() -> PathBuf {
    sys::home().join(".local/share/Trash")
}

fn is_trash(p: &Path) -> bool {
    p == trash_dir().join("files")
}

fn icon_for(e: &Entry) -> Icon {
    if e.dir {
        return Icon::Folder;
    }
    let ext = e.path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" => Icon::Image,
        _ if e.mode & 0o111 != 0 => Icon::Program,
        _ => Icon::File,
    }
}

/// A name that does not exist in dir yet: "a.txt", "a (copy).txt", "a (copy 2).txt"
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if std::fs::symlink_metadata(&p).is_err() {
        return p;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    for n in 1.. {
        let cand = if n == 1 { format!("{stem} (copy){ext}") } else { format!("{stem} (copy {n}){ext}") };
        let p = dir.join(cand);
        if std::fs::symlink_metadata(&p).is_err() {
            return p;
        }
    }
    unreachable!()
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    let md = std::fs::symlink_metadata(from)?;
    if md.is_dir() {
        if to.starts_with(from) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "a folder cannot be copied into itself"));
        }
        std::fs::create_dir(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        let _ = std::fs::set_permissions(to, md.permissions());
    } else if md.file_type().is_symlink() {
        let target = std::fs::read_link(from)?;
        std::os::unix::fs::symlink(target, to)?;
    } else {
        std::fs::copy(from, to)?;
    }
    Ok(())
}

fn remove_tree(p: &Path) -> std::io::Result<()> {
    let md = std::fs::symlink_metadata(p)?;
    if md.is_dir() {
        std::fs::remove_dir_all(p)
    } else {
        std::fs::remove_file(p)
    }
}

fn move_path(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) => {
            // Another filesystem: copy, then remove
            copy_tree(from, to)?;
            remove_tree(from)
        }
    }
}

/// The size of a file, or of everything in a folder
fn total_size(p: &Path) -> (u64, u64) {
    let Ok(md) = std::fs::symlink_metadata(p) else { return (0, 0) };
    if !md.is_dir() {
        return (md.len(), 1);
    }
    let (mut size, mut n) = (0, 0);
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let (s, k) = total_size(&e.path());
            size += s;
            n += k;
        }
    }
    (size, n)
}

/// lsblk -J: the block devices (flat; a disk's partitions are listed
/// after it)
fn scan_drives() -> Vec<Drive> {
    let Ok(out) = sys::run("/bin/lsblk", &["-J", "-b", "-o", "NAME,RM,SIZE,TYPE,FSTYPE,LABEL,MOUNTPOINTS,DRIVER"]) else { return Vec::new() };
    let mut drives = Vec::new();
    // Each object holds "key": value pairs; children are objects too
    for obj in out.split('{').skip(1) {
        let obj = obj.split('}').next().unwrap_or("");
        let get = |k: &str| -> String {
            let pat = format!("\"{k}\":");
            let Some(i) = obj.find(&pat) else { return String::new() };
            let v = obj[i + pat.len()..].trim_start();
            if let Some(v) = v.strip_prefix('"') {
                v.split('"').next().unwrap_or("").to_string()
            } else if let Some(v) = v.strip_prefix('[') {
                v.split(']').next().unwrap_or("").replace('"', "").split(',').next().unwrap_or("").trim().to_string()
            } else {
                v.split([',', '\n', ']']).next().unwrap_or("").trim().to_string()
            }
        };
        let name = get("name");
        let fstype = get("fstype");
        if name.is_empty() || fstype.is_empty() || fstype == "null" {
            continue;
        }
        let mp = get("mountpoints");
        let rm = get("rm");
        drives.push(Drive {
            dev: name,
            label: { let l = get("label"); if l == "null" { String::new() } else { l } },
            fstype,
            size: get("size").parse().unwrap_or(0),
            // USB sticks do not all say they are removable: their driver does
            removable: rm == "true" || rm == "1" || get("driver") == "usb-storage",
            mount: if mp.is_empty() || mp == "null" { None } else { Some(PathBuf::from(mp)) },
        });
    }
    drives
}

impl Files {
    fn new(start: PathBuf) -> Files {
        let mut f = Files {
            cwd: start,
            back: Vec::new(),
            entries: Vec::new(),
            rows: Vec::new(),
            selected: None,
            hidden: false,
            clip: None,
            clip_out: None,
            status: String::new(),
            prompt: None,
            dialog: None,
            path_text: String::new(),
            places: Vec::new(),
            place_sel: None,
            drives: Vec::new(),
            scanned: None,
            scanner: Default::default(),
            scanning: false,
            users: sys::id_names("/etc/passwd"),
            groups: sys::id_names("/etc/group"),
            press: None,
            dragging: false,
            ctx: Vec::new(),
            sort: 0,
            reverse: false,
            rename_click: None,
            admin: Vec::new(),
            admin_pw: String::new(),
            admin_keep: false,
            admin_kept: false,
            select_stem: false,
            chosen: Vec::new(),
        };
        f.load();
        f
    }

    fn load(&mut self) {
        let keep = self.selected.and_then(|i| self.entries.get(i)).map(|e| e.name.clone());
        self.entries.clear();
        match std::fs::read_dir(&self.cwd) {
            Ok(rd) => {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if !self.hidden && name.starts_with('.') {
                        continue;
                    }
                    let path = e.path();
                    let lmd = std::fs::symlink_metadata(&path).ok();
                    let md = std::fs::metadata(&path).ok().or(lmd.clone());
                    let Some(md) = md else { continue };
                    self.entries.push(Entry {
                        name,
                        path,
                        dir: md.is_dir(),
                        link: lmd.map(|m| m.file_type().is_symlink()).unwrap_or(false),
                        size: md.len(),
                        mtime: md.mtime(),
                        mode: md.mode(),
                    });
                }
            }
            Err(e) => self.status = format!("{}: {e}", self.cwd.display()),
        }
        let (sort, rev) = (self.sort, self.reverse);
        self.entries.sort_by(|a, b| {
            let o = match sort {
                1 => a.size.cmp(&b.size).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                2 => a.mtime.cmp(&b.mtime),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            };
            b.dir.cmp(&a.dir).then(if rev { o.reverse() } else { o })
        });
        self.rows = self
            .entries
            .iter()
            .map(|e| Row {
                icon: icon_for(e),
                cells: vec![
                    if e.link { format!("{} →", e.name) } else { e.name.clone() },
                    if e.dir { "—".to_string() } else { sys::human_size(e.size) },
                    sys::format_time(e.mtime),
                ],
            })
            .collect();
        self.selected = keep.and_then(|n| self.entries.iter().position(|e| e.name == n));
        self.path_text = self.cwd.display().to_string();
    }

    fn go(&mut self, p: PathBuf) {
        let p = if p.is_relative() { self.cwd.join(p) } else { p };
        // The user's own places (the trash, Desktop, Documents, ...) are
        // made when first opened, not an error
        let h = sys::home();
        if p == trash_dir().join("files") || ["Desktop", "Documents", "Downloads", "Pictures"].iter().any(|d| p == h.join(d)) {
            let _ = std::fs::create_dir_all(&p);
        }
        match std::fs::read_dir(&p) {
            Ok(_) => {
                if p != self.cwd {
                    self.back.push(std::mem::replace(&mut self.cwd, p));
                }
                self.selected = None;
                self.status.clear();
                self.load();
                say(&format!("folder {}", self.cwd.display()));
            }
            Err(e) => {
                self.status = format!("{}: {e}", p.display());
                self.path_text = self.cwd.display().to_string();
            }
        }
    }

    fn up(&mut self) {
        if let Some(parent) = self.cwd.parent().map(|p| p.to_path_buf()) {
            let child = self.cwd.file_name().map(|s| s.to_string_lossy().into_owned());
            self.go(parent);
            self.selected = child.and_then(|n| self.entries.iter().position(|e| e.name == n));
        }
    }

    fn sel(&self) -> Option<&Entry> {
        self.selected.and_then(|i| self.entries.get(i))
    }

    /// The entries chosen: all the rows chosen, else the selected one
    fn chosen(&self) -> Vec<Entry> {
        let v: Vec<Entry> = self.chosen.iter().filter_map(|&i| self.entries.get(i).cloned()).collect();
        if v.len() > 1 {
            v
        } else {
            self.sel().cloned().into_iter().collect()
        }
    }

    fn chosen_paths(&self) -> Vec<PathBuf> {
        self.chosen().into_iter().map(|e| e.path).collect()
    }

    /// "a.txt" or "3 items"
    fn what(es: &[Entry]) -> String {
        if es.len() == 1 { es[0].name.clone() } else { format!("{} items", es.len()) }
    }

    fn open(&mut self, i: usize) {
        let Some(e) = self.entries.get(i).cloned() else { return };
        if e.dir {
            return self.go(e.path);
        }
        match sys::app_for(&e.path) {
            Some(app) => {
                let p = e.path.display().to_string();
                match sys::launch(&app.exec, &[&p], Some(&self.cwd)) {
                    Ok(()) => {
                        self.status = format!("Opened {} with {}", e.name, app.name);
                        say(&format!("open {} with {}", e.path.display(), app.exec));
                    }
                    Err(err) => self.status = format!("{}: {err}", app.exec),
                }
            }
            None => self.status = format!("No application opens {}", e.name),
        }
    }

    fn open_terminal(&mut self) {
        let dir = match self.sel() {
            Some(e) if e.dir => e.path.clone(),
            _ => self.cwd.clone(),
        };
        match sys::launch("/bin/terminal", &[], Some(&dir)) {
            Ok(()) => say(&format!("terminal in {}", dir.display())),
            Err(e) => self.status = format!("terminal: {e}"),
        }
    }

    fn copy(&mut self, cut: bool) {
        let es = self.chosen();
        if es.is_empty() {
            return;
        }
        self.status = format!("{} {}", if cut { "Cut" } else { "Copied" }, Self::what(&es));
        for e in &es {
            say(&format!("{} {}", if cut { "cut" } else { "copy" }, e.path.display()));
        }
        let paths: Vec<PathBuf> = es.into_iter().map(|e| e.path).collect();
        self.clip_out = Some(sys::file_clip_set(&paths, cut));
        self.clip = Some((paths, cut));
    }

    /// Paths dropped on this window: moved into `target` (the trash: put
    /// in the trash), on another filesystem copied
    /// Paths dropped here: moved (how 0), copied (1, Ctrl held) or linked
    /// (2, Ctrl+Shift)
    fn drop_paths(&mut self, text: &str, target: &Path, same: bool, _in_trash: bool, how: u8) {
        let mut n = 0;
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let p = PathBuf::from(line);
            // where it is already (a copy or a link goes beside it), or into itself
            if (how == 0 && p.parent() == Some(target)) || p == target || target.starts_with(&p) {
                continue;
            }
            if is_trash(target) {
                self.trash(p);
                n += 1;
                continue;
            }
            let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let to = free_name(target, &name);
            let r = match how {
                1 => copy_tree(&p, &to),
                2 => std::os::unix::fs::symlink(&p, &to),
                _ => move_path(&p, &to),
            };
            match r {
                Ok(()) => {
                    say(&format!("dropped {} -> {} ({})", p.display(), to.display(), ["moved", "copied", "linked"][how as usize]));
                    n += 1;
                }
                Err(e) if how == 0 && denied(&e) => self.admin.push(AdminOp::Move(p.clone(), to)),
                Err(e) => {
                    let what = ["move", "copy", "link"][how as usize];
                    self.dialog = Some(Dialog::Info(format!("Could not {what}"), format!("{name}: {e}")));
                }
            }
        }
        if n > 0 {
            let verb = ["Moved", "Copied", "Linked"][how as usize];
            self.status = format!("{verb} {n} item{} here", if n == 1 { "" } else { "s" });
        }
        let _ = same;
        self.load();
    }

    fn paste(&mut self) {
        let Some((paths, cut)) = self.clip.clone() else { return };
        let mut last = None;
        for p in &paths {
            let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let r = if cut {
                let to = self.cwd.join(&name);
                if to == *p {
                    Ok(to)
                } else {
                    let to = free_name(&self.cwd, &name);
                    move_path(p, &to).map(|_| to)
                }
            } else {
                let to = free_name(&self.cwd, &name);
                copy_tree(p, &to).map(|_| to)
            };
            match r {
                Ok(to) => {
                    say(&format!("{} {} -> {}", if cut { "moved" } else { "copied" }, p.display(), to.display()));
                    last = to.file_name().map(|s| s.to_string_lossy().into_owned());
                }
                Err(e) if denied(&e) => {
                    let to = free_name(&self.cwd, &name);
                    self.admin.push(if cut { AdminOp::Move(p.clone(), to) } else { AdminOp::Copy(p.clone(), to) });
                }
                Err(e) => {
                    self.status = format!("{}: {e}", p.display());
                    self.dialog = Some(Dialog::Info("Could not paste".into(), format!("{}: {e}", name)));
                }
            }
        }
        if cut {
            self.clip = None;
            sys::file_clip_clear();
        }
        self.load();
        if let Some(n) = last {
            self.selected = self.entries.iter().position(|e| e.name == n);
            self.status = format!("Pasted {n}");
        }
    }

    /// To ~/.local/share/Trash (files/ and info/NAME.trashinfo, as
    /// freedesktop.org's trash), or deleted for good from another disk
    fn trash(&mut self, p: PathBuf) {
        let t = trash_dir();
        let _ = std::fs::create_dir_all(t.join("files"));
        let _ = std::fs::create_dir_all(t.join("info"));
        let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let to = free_name(&t.join("files"), &name);
        let tname = to.file_name().unwrap().to_string_lossy().into_owned();
        match std::fs::rename(&p, &to) {
            Ok(()) => {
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
                let _ = std::fs::write(t.join("info").join(format!("{tname}.trashinfo")), info);
                self.status = format!("Moved {name} to the trash");
                say(&format!("trash {}", p.display()));
            }
            Err(_) => {
                // Another filesystem (a USB stick): ask to delete instead
                self.dialog = Some(Dialog::Delete(vec![p]));
                return;
            }
        }
        self.load();
    }

    fn restore(&mut self, p: PathBuf) {
        let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let info = trash_dir().join("info").join(format!("{name}.trashinfo"));
        let orig = std::fs::read_to_string(&info)
            .ok()
            .and_then(|t| t.lines().find_map(|l| l.strip_prefix("Path=").map(PathBuf::from)));
        let Some(orig) = orig else {
            self.status = format!("{name}: where it came from is not known");
            return;
        };
        let dir = orig.parent().unwrap_or(Path::new("/")).to_path_buf();
        let _ = std::fs::create_dir_all(&dir);
        let to = free_name(&dir, &orig.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or(name.clone()));
        match move_path(&p, &to) {
            Ok(()) => {
                let _ = std::fs::remove_file(info);
                self.status = format!("Restored {}", to.display());
                say(&format!("restore {}", to.display()));
            }
            Err(e) => self.status = format!("{name}: {e}"),
        }
        self.load();
    }

    fn delete(&mut self, paths: &[PathBuf]) {
        for p in paths {
            match remove_tree(p) {
                Ok(()) => {
                    if p.parent() == Some(&trash_dir().join("files")) {
                        let n = p.file_name().unwrap().to_string_lossy().into_owned();
                        let _ = std::fs::remove_file(trash_dir().join("info").join(format!("{n}.trashinfo")));
                    }
                    say(&format!("delete {}", p.display()));
                    self.status = format!("Deleted {}", p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
                }
                Err(e) if denied(&e) => self.admin.push(AdminOp::Delete(vec![p.clone()])),
                Err(e) => self.status = format!("{}: {e}", p.display()),
            }
        }
        self.load();
    }

    fn empty_trash(&mut self) {
        for sub in ["files", "info"] {
            let d = trash_dir().join(sub);
            if let Ok(rd) = std::fs::read_dir(&d) {
                for e in rd.flatten() {
                    let _ = remove_tree(&e.path());
                }
            }
        }
        say("empty trash");
        self.status = "The trash is empty".into();
        self.load();
    }

    fn finish_prompt(&mut self) {
        let Some((kind, text)) = self.prompt.take() else { return };
        let name = text.trim().to_string();
        if name.is_empty() || name.contains('/') || name == "." || name == ".." {
            self.status = "Not a valid name".into();
            return;
        }
        match kind {
            Prompt::Rename(from) => {
                let to = from.parent().unwrap_or(&self.cwd).join(&name);
                if to == from {
                    return;
                }
                if to.exists() {
                    self.status = format!("{name} already exists");
                    return;
                }
                match std::fs::rename(&from, &to) {
                    Ok(()) => {
                        say(&format!("rename {} -> {}", from.display(), to.display()));
                        self.load();
                        self.selected = self.entries.iter().position(|e| e.name == name);
                        self.status = format!("Renamed to {name}");
                    }
                    Err(e) if denied(&e) => self.admin.push(AdminOp::Move(from, to)),
                    Err(e) => self.status = format!("{name}: {e}"),
                }
            }
            Prompt::NewFolder => {
                let p = self.cwd.join(&name);
                match std::fs::create_dir(&p) {
                    Ok(()) => {
                        say(&format!("new folder {}", p.display()));
                        self.load();
                        self.selected = self.entries.iter().position(|e| e.name == name);
                        self.status = format!("Made {name}");
                    }
                    Err(e) if denied(&e) => self.admin.push(AdminOp::Mkdir(p)),
                    Err(e) => self.status = format!("{name}: {e}"),
                }
            }
            Prompt::NewFile => {
                let p = self.cwd.join(&name);
                if p.exists() {
                    self.status = format!("{name} already exists");
                    return;
                }
                match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
                    Ok(_) => {
                        say(&format!("new file {}", p.display()));
                        self.load();
                        self.selected = self.entries.iter().position(|e| e.name == name);
                        self.status = format!("Made {name}");
                    }
                    Err(e) if denied(&e) => self.admin.push(AdminOp::Touch(p)),
                    Err(e) => self.status = format!("{name}: {e}"),
                }
            }
        }
    }

    // ---- disks ----

    fn rescan(&mut self) {
        self.set_drives(scan_drives());
    }

    fn set_drives(&mut self, drives: Vec<Drive>) {
        self.drives = drives;
        self.scanned = Some(Instant::now());
        let h = sys::home();
        let mut places = vec![
            ("Home".to_string(), h.clone(), Icon::Home),
            ("Desktop".to_string(), h.join("Desktop"), Icon::Folder),
            ("Documents".to_string(), h.join("Documents"), Icon::Folder),
            ("Downloads".to_string(), h.join("Downloads"), Icon::Folder),
            ("Pictures".to_string(), h.join("Pictures"), Icon::Folder),
            ("Computer".to_string(), PathBuf::from("/"), Icon::Drive),
            ("Trash".to_string(), trash_dir().join("files"), Icon::Trash),
        ];
        for p in user_places() {
            let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string());
            places.push((name, p, Icon::Folder));
        }
        for d in &self.drives {
            // The system's own disks stay out of the list (they are under /)
            if let Some(m) = &d.mount {
                if m == Path::new("/") || m.starts_with("/boot") {
                    continue;
                }
            } else if !d.removable {
                continue;
            }
            let name = if d.label.is_empty() { format!("{} ({}, {})", d.dev, sys::human_size(d.size), d.fstype) } else { d.label.clone() };
            places.push((name, d.mount.clone().unwrap_or_else(|| PathBuf::from(format!("dev:{}", d.dev))), Icon::Drive));
        }
        self.places = places;
    }

    fn drive_for(&self, p: &Path) -> Option<Drive> {
        if let Some(dev) = p.to_str().and_then(|s| s.strip_prefix("dev:")) {
            return self.drives.iter().find(|d| d.dev == dev).cloned();
        }
        self.drives.iter().find(|d| d.mount.as_deref() == Some(p)).cloned()
    }

    fn mount(&mut self, d: &Drive) {
        let base = if d.label.is_empty() { d.dev.clone() } else { d.label.replace('/', "_") };
        let dir = PathBuf::from("/media").join(&base);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.dialog = Some(Dialog::Info("Could not mount".into(), format!("{}: {e}", dir.display())));
            return;
        }
        let ds = dir.display().to_string();
        match sys::run_detached("/bin/mount", &[&d.dev, &ds]) {
            Ok(_) => {
                say(&format!("mount {} {}", d.dev, ds));
                self.status = format!("Mounted {} at {}", d.dev, ds);
                self.rescan();
                self.go(dir);
            }
            Err(e) => self.dialog = Some(Dialog::Info("Could not mount".into(), e)),
        }
    }

    fn eject(&mut self, d: &Drive) {
        let Some(m) = d.mount.clone() else { return };
        if self.cwd.starts_with(&m) {
            self.go(sys::home());
        }
        match sys::run_detached("/bin/umount", &[&m.display().to_string()]) {
            Ok(_) => {
                say(&format!("eject {}", d.dev));
                let _ = std::fs::remove_dir(&m);
                self.dialog = Some(Dialog::Info("Ejected".into(), format!("{} can be removed safely.", if d.label.is_empty() { &d.dev } else { &d.label })));
            }
            Err(e) => self.dialog = Some(Dialog::Info("Could not eject".into(), e)),
        }
        self.rescan();
    }

    fn properties(&self, p: &Path) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let Ok(md) = std::fs::symlink_metadata(p) else { return out };
        let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string());
        out.push(("Name".into(), name));
        out.push(("Where".into(), p.parent().map(|d| d.display().to_string()).unwrap_or_default()));
        let kind = if md.file_type().is_symlink() {
            format!("link to {}", std::fs::read_link(p).map(|t| t.display().to_string()).unwrap_or_default())
        } else if md.is_dir() {
            "folder".into()
        } else {
            match sys::app_for(p) {
                Some(a) => format!("file (opens with {})", a.name),
                None => "file".into(),
            }
        };
        out.push(("Kind".into(), kind));
        if md.is_dir() {
            let (s, n) = total_size(p);
            out.push(("Size".into(), format!("{} in {} files", sys::human_size(s), n)));
        } else {
            out.push(("Size".into(), format!("{} ({} bytes)", sys::human_size(md.len()), md.len())));
        }
        out.push(("Modified".into(), sys::format_time(md.mtime())));
        out.push(("Accessed".into(), sys::format_time(md.atime())));
        out.push(("Changed".into(), sys::format_time(md.ctime())));
        let user = self.users.get(&md.uid()).cloned().unwrap_or_else(|| md.uid().to_string());
        let group = self.groups.get(&md.gid()).cloned().unwrap_or_else(|| md.gid().to_string());
        out.push(("Owner".into(), format!("{user}, group {group}")));
        out.push(("Permissions".into(), format!("{} ({:o})", sys::mode_string(md.permissions().mode()), md.permissions().mode() & 0o7777)));
        out
    }

    // ---- the window ----

    fn frame(&mut self, ui: &mut Ui, ctl: &mut Control) {
        // The clipboard: what this window copied goes on it; what is on it
        // (copied here, on the desktop or in another Files) read at each
        // click or key, before they act on it
        if let Some(t) = self.clip_out.take() {
            ui.clipboard_set(&t);
        }
        if ui.input.pressed || ui.input.right_pressed || !ui.input.keys.is_empty() {
            self.clip = sys::file_clip_get(&ui.clipboard_get());
        }
        // The disks, from the thread that runs lsblk (it reads the disks:
        // slow on USB, so not in the window's thread)
        let fresh = self.scanner.lock().unwrap().take();
        if let Some(d) = fresh {
            self.set_drives(d);
        }
        if self.scanned.is_none() {
            self.rescan();
        }
        if !self.scanning {
            self.scanning = true;
            let slot = self.scanner.clone();
            let waker = ctl.waker;
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(3));
                let d = scan_drives();
                *slot.lock().unwrap() = Some(d);
                if let Some(w) = waker {
                    w.wake();
                }
            });
        }
        let in_trash = is_trash(&self.cwd);
        // The window's shortcuts work wherever the focus is, except while
        // a name or the path is typed
        if self.prompt.is_none() && self.dialog.is_none() && !ui.has_focus("path") {
            let keys = std::mem::take(&mut ui.input.keys);
            let mut rest = Vec::new();
            for k in keys {
                if Self::shortcut(&k) {
                    self.key(&k, in_trash);
                } else {
                    rest.push(k);
                }
            }
            ui.input.keys = rest;
        }
        let menus: [(&str, &[&str]); 4] = [
            ("File", &["Open", "Open in Terminal", "New folder", "Properties", "Set as wallpaper", "Close"]),
            ("Edit", &["Copy", "Cut", "Paste", "Rename", "Move to the trash", "Delete"]),
            ("View", &["Show hidden files", "Reload"]),
            ("Go", &["Back", "Up", "Home", "Trash"]),
        ];
        if let Some((m, i)) = ui.menu_bar(&menus) {
            say(&format!("menu {} > {}", menus[m].0, menus[m].1[i]));
            match (m, i) {
                (0, 0) => {
                    if let Some(s) = self.selected {
                        self.open(s)
                    }
                }
                (0, 1) => self.open_terminal(),
                (0, 2) => self.prompt = Some((Prompt::NewFolder, "New folder".into())),
                (0, 3) => {
                    let p = self.sel().map(|e| e.path.clone()).unwrap_or(self.cwd.clone());
                    self.dialog = Some(Dialog::Properties(p));
                }
                (0, 4) => {
                    // Settings makes the picture the wallpaper (and says
                    // so in a notification if it is not a picture)
                    if let Some(e) = self.sel() {
                        let p = e.path.clone();
                        say(&format!("wallpaper {}", p.display()));
                        let _ = std::process::Command::new("/bin/settings").arg("--wallpaper").arg(&p).spawn();
                    }
                }
                (0, 5) => ctl.quit = true,
                (1, 0) => self.copy(false),
                (1, 1) => self.copy(true),
                (1, 2) => self.paste(),
                (1, 3) => {
                    if let Some(i) = self.selected {
                        self.start_rename(i);
                    }
                }
                (1, 4) => {
                    if let Some(e) = self.sel() {
                        let p = e.path.clone();
                        if in_trash {
                            self.dialog = Some(Dialog::Delete(vec![p]));
                        } else {
                            self.trash(p);
                        }
                    }
                }
                (1, 5) => {
                    if let Some(e) = self.sel() {
                        self.dialog = Some(Dialog::Delete(vec![e.path.clone()]));
                    }
                }
                (2, 0) => {
                    self.hidden = !self.hidden;
                    self.load();
                }
                (2, 1) => self.load(),
                (3, 0) => {
                    if let Some(p) = self.back.pop() {
                        self.go(p);
                        self.back.pop();
                    }
                }
                (3, 1) => self.up(),
                (3, 2) => self.go(sys::home()),
                (3, 3) => self.go(trash_dir().join("files")),
                _ => {}
            }
        }
        // The tool bar: back, up, home, the path
        let path_enter = ui.row(|ui| {
            if ui.button("Back") {
                if let Some(p) = self.back.pop() {
                    self.go(p);
                    self.back.pop();
                }
            }
            if ui.button("Up") {
                self.up();
            }
            if in_trash {
                if ui.button("Restore") {
                    if let Some(e) = self.sel() {
                        let p = e.path.clone();
                        self.restore(p);
                    }
                }
                if ui.button("Empty trash") {
                    self.dialog = Some(Dialog::EmptyTrash);
                }
            } else if ui.button("New folder") {
                self.prompt = Some((Prompt::NewFolder, "New folder".into()));
            }
            if self.admin_kept && ui.button("Forget the administrator password") {
                let _ = std::process::Command::new("/bin/sudo").arg("-k").output();
                self.admin_kept = false;
                self.status = "The password is forgotten".into();
                say("admin forgotten");
            }
            ui.text_field("path", &mut self.path_text, 0.0).1
        });
        if path_enter {
            let p = PathBuf::from(self.path_text.trim());
            self.go(p);
            ui.set_focus("table");
        }
        let w = ui.available_width();
        let mut table_hover: Option<usize> = None;
        let mut table_over = false;
        let mut table_keys = Vec::new();
        let mut activated = None;
        let mut context = None;
        let mut table_marquee = false;
        let mut place_ctx = None;
        let sel_before = self.selected;
        ui.row(|ui| {
            ui.column(ui.u(180.0).min(w * 0.3), |ui| {
                let names: Vec<String> = self.places.iter().map(|p| p.0.clone()).collect();
                let cur = self.places.iter().position(|p| p.1 == self.cwd);
                self.place_sel = cur;
                let h = (ui.remaining_height() - ui.line_h() * 4.0) / ui.scale;
                let place_list = ui.list("places", &names, &mut self.place_sel, h.max(60.0));
                if let Some(i) = ui.list_context("places") {
                    place_ctx = Some(i);
                }
                if place_list {
                    if let Some(i) = self.place_sel {
                        let p = self.places[i].1.clone();
                        if let Some(d) = self.drive_for(&p).filter(|d| d.mount.is_none()) {
                            self.mount(&d);
                        } else {
                            self.go(p);
                        }
                        ui.set_focus("table");
                    }
                }
                // Eject the disk shown
                if let Some(d) = self.drives.iter().find(|d| d.mount.as_ref().map(|m| self.cwd.starts_with(m) && m != Path::new("/")).unwrap_or(false)).cloned() {
                    if ui.button("Eject") {
                        self.eject(&d);
                    }
                }
            });
            ui.column(0.0, |ui| {
                let cols = [
                    Column { title: "Name", width: 0.0, right: false },
                    Column { title: "Size", width: 90.0, right: true },
                    Column { title: "Modified", width: 150.0, right: false },
                ];
                let h = (ui.remaining_height() - ui.line_h() * 2.5) / ui.scale;
                ui.set_multi("table");
                let r = ui.table("table", &cols, &self.rows, &mut self.selected, h.max(60.0));
                self.chosen = ui.table_selection("table");
                table_keys = r.keys;
                activated = r.activated;
                table_hover = r.hover;
                table_over = r.over;
                context = r.context;
                table_marquee = r.marquee;
            });
        });
        ui.focus_if_none("table");
        if let Some(i) = activated {
            self.rename_click = None;
            self.open(i);
        }
        // The right-click menu: on a row, or on the folder's empty part
        let mouse = ui.input.mouse;
        if let Some(i) = place_ctx {
            self.open_place_ctx(ui, i, mouse);
        } else if let Some(i) = context {
            self.open_ctx(ui, Some(i), mouse, in_trash);
        } else if ui.input.right_pressed && table_over && table_hover.is_none() {
            self.selected = None;
            self.open_ctx(ui, None, mouse, in_trash);
        }
        if let Some(k) = ui.popup("ctx") {
            if let Some(Some(a)) = self.ctx.get(k).cloned() {
                self.ctx_act(a, ui, in_trash);
            }
        }
        // A click on the name of the row already chosen: renamed, unless a
        // second click (opening it) follows soon
        if ui.input.pressed && table_over && activated.is_none() && self.prompt.is_none() {
            match table_hover {
                Some(i) if sel_before == Some(i) && !in_trash && !table_marquee && self.chosen.len() <= 1 => self.rename_click = Some((i, Instant::now())),
                _ => self.rename_click = None,
            }
        }
        if let Some((i, at)) = self.rename_click {
            if self.dragging || self.selected != Some(i) {
                self.rename_click = None;
            } else if at.elapsed() >= Duration::from_millis(600) {
                self.rename_click = None;
                self.start_rename(i);
            } else {
                ctl.wake_after = Some(Duration::from_millis(650) - at.elapsed());
            }
        }
        // Dragging files out (step F12): to another folder's window, the
        // desktop, the trash
        if ui.input.pressed {
            // (beside the names or below the rows: a selection rectangle)
            self.press = if table_over && !table_marquee { table_hover.map(|i| (i, ui.input.mouse)) } else { None };
            self.dragging = false;
        }
        if ui.input.down && !self.dragging {
            if let Some((i, (x0, y0))) = self.press {
                let (x, y) = ui.input.mouse;
                if (x - x0).abs() > 8.0 * ui.scale || (y - y0).abs() > 8.0 * ui.scale {
                    // The rows chosen when it is one of them, else that row
                    let paths: Vec<PathBuf> = if self.chosen.contains(&i) {
                        self.chosen_paths()
                    } else {
                        self.entries.get(i).map(|e| vec![e.path.clone()]).unwrap_or_default()
                    };
                    if !paths.is_empty() {
                        let text: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
                        say(&format!("drag {}", text.join(" ")));
                        ctl.requests.push(rustica_ui::Request::StartDrag(text.join("\n")));
                        self.dragging = true;
                    }
                }
            }
        }
        if ui.input.released {
            self.press = None;
            self.dragging = false;
        }
        // Dropped here: into the folder under the pointer, else this one
        let drops: Vec<(bool, bool, bool, String)> = ctl
            .events
            .iter()
            .filter_map(|e| match e {
                rustica_ui::rustica_window::Event::Drop { same, ctrl, shift, text, .. } => Some((*same, *ctrl, *shift, text.clone())),
                _ => None,
            })
            .collect();
        for (same, ctrl, shift, text) in drops {
            let target = match table_hover.and_then(|i| self.entries.get(i)) {
                Some(e) if e.dir => e.path.clone(),
                _ => self.cwd.clone(),
            };
            // Ctrl held: copied; Ctrl+Shift: links (2026-12-21, D4)
            let how = if ctrl && shift { 2 } else if ctrl { 1 } else { 0 };
            self.drop_paths(&text, &target, same, in_trash, how);
        }
        for k in table_keys {
            self.key(&k, in_trash);
        }
        // The bottom line: a name being typed, or the status
        if !self.admin.is_empty() {
            self.admin_bar(ui);
        } else if self.prompt.is_some() {
            let label = match &self.prompt {
                Some((Prompt::Rename(_), _)) => "New name:",
                Some((Prompt::NewFile, _)) => "File name:",
                _ => "Folder name:",
            };
            let mut text = std::mem::take(&mut self.prompt.as_mut().unwrap().1);
            let (ok, cancel, enter) = ui.row(|ui| {
                ui.label(label);
                let (_, enter) = ui.text_field("name", &mut text, 300.0);
                (ui.primary_button("OK"), ui.button("Cancel"), enter)
            });
            if let Some(p) = self.prompt.as_mut() {
                p.1 = text.clone();
            }
            if !ui.has_focus("name") && !cancel {
                ui.set_focus("name");
            }
            if self.select_stem {
                // the name without its extension, as other file managers
                self.select_stem = false;
                let n = text.chars().count();
                let stem = match text.rfind('.') {
                    Some(i) if i > 0 => text[..i].chars().count(),
                    _ => n,
                };
                ui.select_range("name", 0, stem);
            }
            if ok || enter {
                self.finish_prompt();
                ui.set_focus("table");
            } else if cancel || ui.input.keys.iter().any(|k| k.usage == 0x29) {
                self.prompt = None;
                ui.set_focus("table");
            }
        } else {
            let st = if self.status.is_empty() {
                let n = self.entries.len();
                format!("{} {}{}", n, if n == 1 { "item" } else { "items" }, match &self.clip {
                    Some((p, cut)) => format!(" · {} {} to paste", p.len(), if *cut { "cut" } else { "copied" }),
                    None => String::new(),
                })
            } else {
                self.status.clone()
            };
            ui.dim_label(&st);
        }
        self.dialogs(ui);
    }

    // ---- the right-click menu, renaming, the administrator (2026-12-04) ----

    fn start_rename(&mut self, i: usize) {
        if let Some(e) = self.entries.get(i) {
            self.selected = Some(i);
            self.prompt = Some((Prompt::Rename(e.path.clone()), e.name.clone()));
            self.select_stem = true;
            say(&format!("rename asked {}", e.name));
        }
    }

    /// The menu for a row (i) or the folder (None), at x, y
    fn open_ctx(&mut self, ui: &mut Ui, i: Option<usize>, at: (f32, f32), in_trash: bool) {
        let mut items: Vec<(String, Option<Ctx>)> = Vec::new();
        let paste = if self.clip.is_some() { Some(Ctx::Paste) } else { None };
        let several = i.is_some() && self.chosen.len() > 1 && self.chosen.contains(&i.unwrap());
        match i.and_then(|i| self.entries.get(i).cloned()) {
            Some(_) if several => {
                let n = self.chosen.len();
                items.push((format!("{n} items chosen"), None));
                items.push(("-".into(), None));
                if in_trash {
                    items.push(("Restore".into(), Some(Ctx::Restore)));
                    items.push(("Delete for good\tShift+Del".into(), Some(Ctx::Delete)));
                } else {
                    items.push(("Cut\tCtrl+X".into(), Some(Ctx::Cut)));
                    items.push(("Copy\tCtrl+C".into(), Some(Ctx::Copy)));
                    items.push(("Copy the paths".into(), Some(Ctx::CopyPath)));
                    items.push(("-".into(), None));
                    // (tar.gz first, the default: 2026-12-21, D3)
                    items.push(("Compress to Archive.tar.gz".into(), Some(Ctx::Compress)));
                    items.push(("Compress to Archive.zip".into(), Some(Ctx::CompressZip)));
                    if self.cwd != sys::home().join("Desktop") {
                        items.push(("Send to the desktop (links)".into(), Some(Ctx::ToDesktop)));
                    }
                    items.push(("-".into(), None));
                    items.push(("Move to the trash\tDel".into(), Some(Ctx::Trash)));
                    items.push(("Delete for good\tShift+Del".into(), Some(Ctx::Delete)));
                }
            }
            Some(e) if in_trash => {
                items.push(("Restore".into(), Some(Ctx::Restore)));
                items.push(("Delete for good\tShift+Del".into(), Some(Ctx::Delete)));
                items.push(("-".into(), None));
                items.push(("Properties\tAlt+Enter".into(), Some(Ctx::Properties(e.path.clone()))));
            }
            Some(e) => {
                items.push(("Open\tEnter".into(), Some(Ctx::Open)));
                if !e.dir {
                    for (k, a) in sys::apps_for(&e.path).into_iter().enumerate() {
                        if k > 0 {
                            items.push((format!("Open with {}", a.name), Some(Ctx::OpenWith(a.exec.clone(), a.name.clone()))));
                        }
                    }
                    items.push(("Choose another app\u{2026}".into(), Some(Ctx::ChooseApp)));
                } else {
                    items.push(("Open in Terminal".into(), Some(Ctx::OpenTerminal)));
                }
                items.push(("-".into(), None));
                items.push(("Cut\tCtrl+X".into(), Some(Ctx::Cut)));
                items.push(("Copy\tCtrl+C".into(), Some(Ctx::Copy)));
                if e.dir {
                    items.push(("Paste into the folder".into(), self.clip.as_ref().map(|_| Ctx::PasteInto(e.path.clone()))));
                }
                items.push(("Copy the path".into(), Some(Ctx::CopyPath)));
                if e.dir && !user_places().contains(&e.path) {
                    items.push(("Add to Places".into(), Some(Ctx::AddPlace(e.path.clone()))));
                }
                items.push(("-".into(), None));
                items.push(("Rename\u{2026}\tF2".into(), Some(Ctx::Rename)));
                items.push(("Duplicate".into(), Some(Ctx::Duplicate)));
                items.push(("Make a link".into(), Some(Ctx::MakeLink)));
                let n = e.name.to_lowercase();
                if [".zip", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.zst", ".tzst"].iter().any(|x| n.ends_with(x)) {
                    items.push(("Extract here".into(), Some(Ctx::Extract)));
                } else {
                    items.push((format!("Compress to {}.tar.gz", e.name), Some(Ctx::Compress)));
                    items.push((format!("Compress to {}.zip", e.name), Some(Ctx::CompressZip)));
                }
                items.push(("-".into(), None));
                items.push(("Move to the trash\tDel".into(), Some(Ctx::Trash)));
                items.push(("Delete for good\tShift+Del".into(), Some(Ctx::Delete)));
                items.push(("-".into(), None));
                if self.cwd != sys::home().join("Desktop") {
                    items.push(("Send to the desktop (a link)".into(), Some(Ctx::ToDesktop)));
                }
                if ["png", "jpg", "jpeg", "qoi"].iter().any(|x| n.ends_with(&format!(".{x}"))) {
                    items.push(("Set as wallpaper".into(), Some(Ctx::Wallpaper)));
                }
                items.push(("Properties\tAlt+Enter".into(), Some(Ctx::Properties(e.path.clone()))));
            }
            None if in_trash => {
                items.push(("Empty the trash".into(), Some(Ctx::EmptyTrash)));
            }
            None => {
                items.push(("New folder\tCtrl+Shift+N".into(), Some(Ctx::NewFolder)));
                items.push(("New file".into(), Some(Ctx::NewFile)));
                items.push(("Paste\tCtrl+V".into(), paste));
                items.push(("-".into(), None));
                for (k, l) in ["Name", "Size", "Modified"].iter().enumerate() {
                    items.push((format!("{} Sort by {}", if self.sort == k as u8 { "\u{2713}" } else { "   " }, l.to_lowercase()), Some(Ctx::Sort(k as u8))));
                }
                items.push((format!("{} Ascending", if !self.reverse { "\u{2713}" } else { "   " }), Some(Ctx::Order(false))));
                items.push((format!("{} Descending", if self.reverse { "\u{2713}" } else { "   " }), Some(Ctx::Order(true))));
                items.push((format!("{} Show hidden files\tCtrl+H", if self.hidden { "\u{2713}" } else { "   " }), Some(Ctx::Hidden)));
                items.push(("-".into(), None));
                items.push(("Open in Terminal".into(), Some(Ctx::OpenTerminal)));
                if !user_places().contains(&self.cwd) && !self.places.iter().any(|p| p.1 == self.cwd) {
                    items.push(("Add this folder to Places".into(), Some(Ctx::AddPlace(self.cwd.clone()))));
                }
                items.push(("Properties".into(), Some(Ctx::Properties(self.cwd.clone()))));
            }
        }
        let labels: Vec<String> = items.iter().map(|(l, a)| if a.is_none() && l != "-" { format!("\u{2}{l}") } else { l.clone() }).collect();
        self.ctx = items.into_iter().map(|i| i.1).collect();
        ui.open_popup("ctx", at.0, at.1, &labels);
        say(if i.is_some() { "context menu item" } else { "context menu folder" });
    }

    /// The menu of place i in the list on the left (2026-12-09): a folder,
    /// a drive (mounted or not), a place the user added
    fn open_place_ctx(&mut self, ui: &mut Ui, i: usize, at: (f32, f32)) {
        let Some((_, p, _)) = self.places.get(i).cloned() else { return };
        let mut items: Vec<(String, Option<Ctx>)> = Vec::new();
        match self.drive_for(&p) {
            Some(d) if d.mount.is_none() => {
                items.push(("Mount and open".into(), Some(Ctx::Mount(d.dev.clone()))));
            }
            Some(d) => {
                items.push(("Open".into(), Some(Ctx::Go(p.clone()))));
                items.push(("Open in Terminal".into(), Some(Ctx::TerminalAt(p.clone()))));
                items.push(("-".into(), None));
                items.push(("Eject".into(), Some(Ctx::Eject(d.dev.clone()))));
                items.push(("Properties".into(), Some(Ctx::Properties(p.clone()))));
            }
            None => {
                items.push(("Open".into(), Some(Ctx::Go(p.clone()))));
                if !is_trash(&p) {
                    items.push(("Open in Terminal".into(), Some(Ctx::TerminalAt(p.clone()))));
                }
                if user_places().contains(&p) {
                    items.push(("-".into(), None));
                    items.push(("Remove from Places".into(), Some(Ctx::RemovePlace(p.clone()))));
                }
                if is_trash(&p) {
                    items.push(("-".into(), None));
                    items.push(("Empty the trash".into(), Some(Ctx::EmptyTrash)));
                } else {
                    items.push(("Properties".into(), Some(Ctx::Properties(p.clone()))));
                }
            }
        }
        let labels: Vec<String> = items.iter().map(|(l, a)| if a.is_none() && l != "-" { format!("\u{2}{l}") } else { l.clone() }).collect();
        self.ctx = items.into_iter().map(|i| i.1).collect();
        ui.open_popup("ctx", at.0, at.1, &labels);
        say(&format!("context menu place {}", p.display()));
    }

    fn ctx_act(&mut self, a: Ctx, ui: &mut Ui, in_trash: bool) {
        let sel = self.sel().cloned();
        match a {
            Ctx::Open => {
                if let Some(i) = self.selected {
                    self.open(i);
                }
            }
            Ctx::OpenWith(exec, name) => {
                if let Some(e) = sel {
                    self.open_with(&e.path, &exec, &name);
                }
            }
            Ctx::ChooseApp => {
                if let Some(e) = sel {
                    // Every app that opens files: those for this type first
                    // (the default at the top), then the others by name
                    let mut apps = sys::apps_for(&e.path);
                    for a in sys::applications() {
                        if !a.types.is_empty() && !apps.iter().any(|b| b.exec == a.exec) {
                            apps.push(a);
                        }
                    }
                    say(&format!("choose an app for {} ({} apps)", e.path.display(), apps.len()));
                    self.dialog = Some(Dialog::ChooseApp(e.path.clone(), apps, 0));
                }
            }
            Ctx::OpenTerminal => self.open_terminal(),
            Ctx::Cut => self.copy(true),
            Ctx::Copy => self.copy(false),
            Ctx::Paste => self.paste(),
            Ctx::PasteInto(dir) => {
                let here = std::mem::replace(&mut self.cwd, dir);
                self.paste();
                self.cwd = here;
                self.load();
            }
            Ctx::CopyPath => {
                let es = self.chosen();
                if !es.is_empty() {
                    let text: Vec<String> = es.iter().map(|e| e.path.display().to_string()).collect();
                    ui.clipboard_set(&text.join("\n"));
                    self.status = format!("Copied the path of {}", Self::what(&es));
                    say(&format!("copy path {}", text.join(" ")));
                }
            }
            Ctx::Rename => {
                if let Some(i) = self.selected {
                    self.start_rename(i);
                }
            }
            Ctx::Duplicate => {
                if let Some(e) = sel {
                    let to = free_name(&self.cwd, &e.name);
                    match copy_tree(&e.path, &to) {
                        Ok(()) => {
                            say(&format!("duplicate {} -> {}", e.path.display(), to.display()));
                            self.load();
                        }
                        Err(err) if denied(&err) => self.admin.push(AdminOp::Copy(e.path.clone(), to)),
                        Err(err) => self.status = format!("{}: {err}", e.name),
                    }
                }
            }
            Ctx::MakeLink => {
                if let Some(e) = sel {
                    let to = free_name(&self.cwd, &format!("{} (link)", e.name));
                    match std::os::unix::fs::symlink(&e.path, &to) {
                        Ok(()) => {
                            say(&format!("link {} -> {}", to.display(), e.path.display()));
                            self.load();
                        }
                        Err(err) => self.status = format!("{}: {err}", e.name),
                    }
                }
            }
            Ctx::ToDesktop => {
                let es = self.chosen();
                let d = sys::home().join("Desktop");
                let _ = std::fs::create_dir_all(&d);
                for e in &es {
                    let to = free_name(&d, &e.name);
                    match std::os::unix::fs::symlink(&e.path, &to) {
                        Ok(()) => {
                            self.status = format!("{} {} on the desktop", Self::what(&es), if es.len() == 1 { "is" } else { "are" });
                            say(&format!("to desktop {}", e.path.display()));
                        }
                        Err(err) => self.status = format!("{}: {err}", e.name),
                    }
                }
            }
            Ctx::Compress | Ctx::CompressZip => {
                // Through the Archive Manager's command line (AP2)
                let es = self.chosen();
                if !es.is_empty() {
                    let ext = if matches!(a, Ctx::CompressZip) { "zip" } else { "tar.gz" };
                    let base = if es.len() == 1 { es[0].name.clone() } else { "Archive".into() };
                    let out = free_name(&self.cwd, &format!("{base}.{ext}"));
                    let r = std::process::Command::new("/bin/archives").arg("--compress").arg(&out).args(es.iter().map(|e| e.path.clone())).output();
                    match r {
                        Ok(o) if o.status.success() => {
                            let names: Vec<String> = es.iter().map(|e| e.path.display().to_string()).collect();
                            say(&format!("compress {} -> {}", names.join(" "), out.display()));
                            self.status = format!("Made {}", out.file_name().unwrap().to_string_lossy());
                        }
                        Ok(o) => self.status = String::from_utf8_lossy(&o.stderr).trim().to_string(),
                        Err(err) => self.status = format!("archives: {err}"),
                    }
                    self.load();
                }
            }
            Ctx::Extract => {
                if let Some(e) = sel {
                    let r = std::process::Command::new("/bin/archives").arg("--extract").arg(&e.path).output();
                    match r {
                        Ok(o) if o.status.success() => {
                            let line = String::from_utf8_lossy(&o.stdout).trim().to_string();
                            let dir = line.rsplit_once(" into ").map(|x| x.1.to_string()).unwrap_or_default();
                            say(&format!("extract {} -> {dir}", e.path.display()));
                            self.status = format!("Extracted into {}", Path::new(&dir).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(dir.clone()));
                        }
                        Ok(o) => self.status = String::from_utf8_lossy(&o.stderr).trim().to_string(),
                        Err(err) => self.status = format!("archives: {err}"),
                    }
                    self.load();
                }
            }
            Ctx::Trash => {
                let ps = self.chosen_paths();
                if in_trash {
                    if !ps.is_empty() {
                        self.dialog = Some(Dialog::Delete(ps));
                    }
                } else {
                    for p in ps {
                        self.trash(p);
                    }
                }
            }
            Ctx::Delete => {
                let ps = self.chosen_paths();
                if !ps.is_empty() {
                    self.dialog = Some(Dialog::Delete(ps));
                }
            }
            Ctx::Restore => {
                for p in self.chosen_paths() {
                    self.restore(p);
                }
            }
            Ctx::Go(p) => self.go(p),
            Ctx::TerminalAt(p) => match sys::launch("/bin/terminal", &[], Some(&p)) {
                Ok(()) => say(&format!("terminal in {}", p.display())),
                Err(e) => self.status = format!("terminal: {e}"),
            },
            Ctx::AddPlace(p) => {
                let mut list = user_places();
                if !list.contains(&p) {
                    list.push(p.clone());
                    save_user_places(&list);
                    say(&format!("add place {}", p.display()));
                    self.status = format!("Added {} to Places", p.display());
                }
                let d = self.drives.clone();
                self.set_drives(d);
            }
            Ctx::RemovePlace(p) => {
                let mut list = user_places();
                list.retain(|x| *x != p);
                save_user_places(&list);
                say(&format!("remove place {}", p.display()));
                let d = self.drives.clone();
                self.set_drives(d);
            }
            Ctx::Mount(dev) => {
                if let Some(d) = self.drives.iter().find(|d| d.dev == dev).cloned() {
                    self.mount(&d);
                }
            }
            Ctx::Eject(dev) => {
                if let Some(d) = self.drives.iter().find(|d| d.dev == dev).cloned() {
                    self.eject(&d);
                }
            }
            Ctx::EmptyTrash => self.dialog = Some(Dialog::EmptyTrash),
            Ctx::Wallpaper => {
                if let Some(e) = sel {
                    say(&format!("wallpaper {}", e.path.display()));
                    let _ = std::process::Command::new("/bin/settings").arg("--wallpaper").arg(&e.path).spawn();
                }
            }
            Ctx::Properties(p) => self.dialog = Some(Dialog::Properties(p)),
            Ctx::NewFolder => self.prompt = Some((Prompt::NewFolder, "New folder".into())),
            Ctx::NewFile => {
                self.prompt = Some((Prompt::NewFile, "New file.txt".into()));
                self.select_stem = true;
            }
            Ctx::Sort(k) => {
                self.sort = k;
                self.load();
                say(&format!("sort {}", ["name", "size", "modified"][k as usize % 3]));
            }
            Ctx::Order(down) => {
                self.reverse = down;
                self.load();
                say(if down { "order descending" } else { "order ascending" });
            }
            Ctx::Hidden => {
                self.hidden = !self.hidden;
                self.load();
            }
        }
    }

    /// The changes waiting for the administrator, run through sudo (its
    /// -S reads the password): the first error, or None
    fn run_admin(&mut self, password: Option<String>, keep: bool) -> Result<(), String> {
        let ops = std::mem::take(&mut self.admin);
        for (k, op) in ops.iter().enumerate() {
            let argv = op.argv();
            let mut c = std::process::Command::new("/bin/sudo");
            c.arg("-S");
            if keep {
                c.arg("--remember");
            }
            c.args(&argv);
            c.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
            let r = c.spawn().and_then(|mut ch| {
                if let Some(mut si) = ch.stdin.take() {
                    let _ = writeln!(si, "{}", password.clone().unwrap_or_default());
                }
                ch.wait_with_output()
            });
            match r {
                Ok(o) if o.status.success() => {
                    say(&format!("as administrator: {}", argv.join(" ")));
                }
                Ok(o) => {
                    let e = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    let e = if e.is_empty() { String::from_utf8_lossy(&o.stdout).trim().to_string() } else { e };
                    // the rest waits again (a wrong password: asked again)
                    self.admin = ops[k..].to_vec();
                    self.load();
                    return Err(if e.is_empty() { format!("{} failed", argv[0]) } else { e });
                }
                Err(e) => {
                    self.admin = ops[k..].to_vec();
                    return Err(e.to_string());
                }
            }
        }
        self.load();
        Ok(())
    }

    /// The bar asking for the administrator's password (while changes wait)
    fn admin_bar(&mut self, ui: &mut Ui) {
        if self.admin.is_empty() {
            return;
        }
        // Remembered: tried without asking (sudo still has it, unless the
        // screen was locked meanwhile)
        if self.admin_kept && self.admin_pw.is_empty() {
            match self.run_admin(None, false) {
                Ok(()) => {
                    self.status = "Done as administrator".into();
                    return;
                }
                Err(_) => self.admin_kept = false,
            }
        }
        let dir = self.admin[0].dir();
        let mut go = false;
        let mut cancel = false;
        ui.label(&format!("The administrator's password is needed to change files in {}", dir.display()));
        ui.row(|ui| {
            ui.label("Your password:");
            let (_, enter) = ui.password_field("admin-pw", &mut self.admin_pw, 220.0);
            go = ui.primary_button("Continue") || enter;
            cancel = ui.button("Cancel");
        });
        ui.checkbox(&mut self.admin_keep, "Remember it until I log out or lock the screen");
        if !ui.has_focus("admin-pw") && !cancel {
            ui.set_focus("admin-pw");
        }
        if cancel || ui.input.keys.iter().any(|k| k.usage == 0x29) {
            self.admin.clear();
            self.admin_pw.clear();
            self.status = "Not changed".into();
            ui.set_focus("table");
            return;
        }
        if go {
            let pw = std::mem::take(&mut self.admin_pw);
            let keep = self.admin_keep;
            match self.run_admin(Some(pw), keep) {
                Ok(()) => {
                    self.admin_kept = keep;
                    self.status = if keep { "Done as administrator (the password is remembered)".into() } else { "Done as administrator".into() };
                    ui.set_focus("table");
                }
                Err(e) => {
                    let wrong = e.contains("incorrect password") || e.contains("not in the sudoers");
                    if !wrong {
                        self.admin.clear();
                        self.dialog = Some(Dialog::Info("Could not change it".into(), e));
                    } else {
                        self.status = if e.contains("sudoers") { "You are not an administrator".into() } else { "Wrong password".into() };
                        if e.contains("sudoers") {
                            self.admin.clear();
                        }
                    }
                }
            }
        }
    }

    fn shortcut(k: &rustica_ui::Key) -> bool {
        let alt = k.mods & MOD_ALT != 0;
        match k.usage {
            0x2A | 0x3B | 0x3E | 0x4C => !k.ctrl() && !alt || k.usage == 0x4C,
            0x52 | 0x50 | 0x28 => alt,
            0x06 | 0x1B | 0x19 | 0x0B => k.ctrl(),
            0x11 => k.ctrl() && k.shift(),
            _ => false,
        }
    }

    fn key(&mut self, k: &rustica_ui::Key, in_trash: bool) {
        let alt = k.mods & MOD_ALT != 0;
        match k.usage {
            0x2A => self.up(),                                    // Backspace
            0x52 if alt => self.up(),                             // Alt+Up
            0x50 if alt => {
                if let Some(p) = self.back.pop() {
                    self.go(p);
                    self.back.pop();
                }
            }
            0x28 if alt => {
                let p = self.sel().map(|e| e.path.clone()).unwrap_or(self.cwd.clone());
                self.dialog = Some(Dialog::Properties(p));
            }
            0x3B => {
                // F2
                if let Some(i) = self.selected {
                    self.start_rename(i);
                }
            }
            0x3E => self.load(),                                  // F5
            0x4C => {
                // Delete, Shift+Delete: every row chosen
                let ps = self.chosen_paths();
                if !ps.is_empty() {
                    if k.shift() || in_trash {
                        self.dialog = Some(Dialog::Delete(ps));
                    } else {
                        for p in ps {
                            self.trash(p);
                        }
                    }
                }
            }
            0x06 if k.ctrl() => self.copy(false),
            0x1B if k.ctrl() => self.copy(true),
            0x19 if k.ctrl() => self.paste(),
            0x11 if k.ctrl() && k.shift() => self.prompt = Some((Prompt::NewFolder, "New folder".into())),
            0x0B if k.ctrl() => {
                self.hidden = !self.hidden;
                self.load();
            }
            _ => {}
        }
    }

    fn open_with(&mut self, path: &Path, exec: &str, name: &str) {
        let p = path.display().to_string();
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match sys::launch(exec, &[&p], Some(&self.cwd)) {
            Ok(()) => {
                self.status = format!("Opened {file} with {name}");
                say(&format!("open {p} with {exec}"));
            }
            Err(err) => self.status = format!("{exec}: {err}"),
        }
    }

    fn dialogs(&mut self, ui: &mut Ui) {
        let Some(mut d) = self.dialog.take() else { return };
        let keep = match &mut d {
            Dialog::Delete(paths) => {
                let name = paths.first().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                match ui.dialog("Delete for good?", &format!("{name} will be deleted and cannot be restored."), &["Delete", "Cancel"]) {
                    Some(0) => {
                        self.delete(paths);
                        false
                    }
                    Some(_) => false,
                    None => true,
                }
            }
            Dialog::EmptyTrash => match ui.dialog("Empty the trash?", "Everything in the trash will be deleted for good.", &["Empty", "Cancel"]) {
                Some(0) => {
                    self.empty_trash();
                    false
                }
                Some(_) => false,
                None => true,
            },
            Dialog::Info(title, msg) => ui.dialog(title, msg, &["OK"]).is_none(),
            Dialog::Properties(p) => {
                let msg = self.properties(p).iter().map(|(k, v)| format!("{k}:  {v}")).collect::<Vec<_>>().join("\n");
                ui.dialog("Properties", &msg, &["Close"]).is_none()
            }
            Dialog::ChooseApp(path, apps, sel) => {
                let names: Vec<String> = apps.iter().map(|a| a.name.clone()).collect();
                let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let msg = if apps.is_empty() { "No app opens files.".to_string() } else { format!("Open {file} with:") };
                match ui.choose_dialog("Choose an app", &msg, &names, sel, "Open") {
                    Some(Some(i)) => {
                        let a = apps[i].clone();
                        let path = path.clone();
                        self.open_with(&path, &a.exec, &a.name);
                        false
                    }
                    Some(None) => false,
                    None => true,
                }
            }
        };
        if keep {
            self.dialog = Some(d);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // files --open FILE: the file opened with its app, no window
    // (2026-12-04: appctl's portal, for the browser's downloads)
    if args.first().map(|a| a.as_str()) == Some("--open") {
        let Some(p) = args.get(1).map(PathBuf::from) else {
            eprintln!("files: --open FILE");
            std::process::exit(2);
        };
        match sys::app_for(&p) {
            Some(app) => {
                let dir = p.parent().map(|d| d.to_path_buf());
                if let Err(e) = sys::launch(&app.exec, &[&p.display().to_string()], dir.as_deref()) {
                    eprintln!("files: {}: {e}", app.exec);
                    std::process::exit(1);
                }
                say(&format!("open {} with {}", p.display(), app.exec));
                return;
            }
            None => {
                // Nothing opens it: show it in its folder instead
                let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_else(sys::home);
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let _ = std::process::Command::new("/bin/files").arg(dir).arg("--select").arg(name).spawn();
                return;
            }
        }
    }
    // files --properties PATH: its folder, the properties shown
    let mut props = None;
    let args: Vec<String> = if args.first().map(|a| a.as_str()) == Some("--properties") && args.len() >= 2 {
        let p = PathBuf::from(&args[1]);
        props = Some(p.clone());
        let dir = p.parent().map(|d| d.display().to_string()).unwrap_or_else(|| "/".into());
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        vec![dir, "--select".into(), name]
    } else {
        args
    };
    // files [DIR] [--select NAME]
    let mut select = None;
    let mut dir = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--select" {
            select = args.get(i + 1).cloned();
            i += 2;
            continue;
        }
        dir = Some(PathBuf::from(&args[i]));
        i += 1;
    }
    let start = dir.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| sys::home()));
    if start == trash_dir().join("files") {
        let _ = std::fs::create_dir_all(&start);
    }
    let mut f = Files::new(start);
    if let Some(n) = select {
        f.selected = f.entries.iter().position(|e| e.name == n);
    }
    if let Some(p) = props {
        f.dialog = Some(Dialog::Properties(p));
    }
    say(&format!("started in {}", f.cwd.display()));
    let r = rustica_ui::run("Files", 860, 560, None, |ui, ctl| {
        let title = format!("{} — Files", f.cwd.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into()));
        ctl.requests.push(rustica_ui::Request::Title(title));
        f.frame(ui, ctl)
    });
    if let Err(e) = r {
        eprintln!("files: {e}");
        std::process::exit(1);
    }
}

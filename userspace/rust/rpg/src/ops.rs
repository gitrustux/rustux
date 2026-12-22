// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Installing and removing, safe against a power cut.
//!
//! Before anything changes, the whole plan goes to /var/lib/rpg/pending/
//! (the new control and files list, the scripts, and `actions`: a line
//! per path, what happens to it) and `journal` says which operation and
//! its phase:
//!
//!   begin       the new files are being written beside their places
//!               (PATH.rpg-tmp); nothing the system uses has changed.
//!               `rpg fix` undoes it: the .rpg-tmp files go, the old
//!               version stays as it was.
//!   staged      every new file is written and on the disk: from here
//!               the operation goes forward. Each PATH.rpg-tmp is
//!               renamed over PATH (one rename: a program sees the old
//!               file or the new one, never half of one), old files are
//!               deleted. `rpg fix` does what is left (a rename whose
//!               .rpg-tmp is gone was done).
//!   configure   the database says the new version; its postinst runs
//!               (again, after a power cut: scripts must be safe to run
//!               twice).
//!
//! Then journal and pending/ go. A removal starts at `staged` (its prerm
//! has run; the rest only deletes). Every rpg command that changes the
//! system finishes an interrupted operation first.
//!
//! Configuration files (everything in /etc) are the administrator's: one
//! changed since its package installed it is never overwritten; the new
//! one goes beside it as PATH.rpg-new. Removing keeps them (Status:
//! config-files) until --purge.

use crate::control::{Control, Rel};
use crate::db::{self, Db, Lock};
use crate::pkg::{sha256_hex, FType, FileEntry, Package};
use crate::{sys, version};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const TMP: &str = ".rpg-tmp";
/// On the boot partition: where a system image's files are written before
/// they are renamed into EFI/Rustica (B6, docs/BOOT.md "The boot
/// partition"), so a half-written one is never beside the images rboot
/// and the kernel look at, and leftovers are in one place
pub const STAGING: &str = "rustica/staging";
const NEW: &str = ".rpg-new";
/// Driver packages' files kept for rpg rollback (FoxLabs AI9)
pub const DRIVERS_KEPT: &str = "/var/lib/rpg/drivers";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    /// PATH.rpg-tmp renamed over PATH
    Rename,
    /// PATH.rpg-tmp renamed to PATH.rpg-new (a changed configuration file)
    New,
    /// The file is already as the package has it
    Skip,
    /// An old file deleted
    Delete,
    /// An old configuration file, changed here: left
    Keep,
    /// An old folder removed if empty
    Rmdir,
}

impl Act {
    fn word(self) -> &'static str {
        match self {
            Act::Rename => "rename",
            Act::New => "new",
            Act::Skip => "skip",
            Act::Delete => "delete",
            Act::Keep => "keep",
            Act::Rmdir => "rmdir",
        }
    }
    fn from(w: &str) -> Option<Act> {
        Some(match w {
            "rename" => Act::Rename,
            "new" => Act::New,
            "skip" => Act::Skip,
            "delete" => Act::Delete,
            "keep" => Act::Keep,
            "rmdir" => Act::Rmdir,
            _ => return None,
        })
    }
}

/// The operation in progress, as journal and pending/ hold it
struct Op {
    op: String, // install, remove
    name: String,
    version: String,
    old: Option<String>,
    phase: String,
    /// The package's status entry when done (None: removed entirely)
    control: Option<Control>,
    /// The files list when done
    files: Vec<FileEntry>,
    postinst: Option<Vec<u8>>,
    prerm: Option<Vec<u8>>,
    postrm: Option<Vec<u8>>,
    actions: Vec<(Act, String)>,
}

pub struct Ctx {
    pub db: Db,
    /// rpg install --preinstalled (root; the installer service, for the
    /// apps that come with the system): their Origin is system
    pub preinstalled: bool,
}

/// Where an app came from (the database's Origin, FoxDen step FD7c):
/// FoxDen and the system's own are checked by the project; a package file
/// or another app source is not
pub fn from_foxden(origin: &str) -> bool {
    origin == "foxden" || origin == "system"
}

/// How an Origin reads
pub fn origin_words(origin: &str) -> String {
    match origin {
        "foxden" => "FoxDen".into(),
        "system" => "the system".into(),
        "file" => "a package file".into(),
        o => match o.strip_prefix("source ") {
            Some(u) => format!("the app source {u}"),
            None => "somewhere unknown".into(),
        },
    }
}

fn err(p: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", p.display())
}

/// RPG_TEST_PAUSE=stage:N or rename:N (scripts/run-packages-test.sh):
/// stop after the N-th file of that phase, with everything on the disk,
/// so the test can cut the power there
fn test_pause(phase: &str, n: usize) {
    if let Ok(v) = std::env::var("RPG_TEST_PAUSE") {
        if v == format!("{phase}:{n}") {
            sys::sync_all();
            eprintln!("rpg: test pause ({phase} {n})");
            loop {
                std::thread::sleep(std::time::Duration::from_secs(3600));
            }
        }
    }
}

impl Ctx {
    fn pending(&self) -> PathBuf {
        self.db.dir().join("pending")
    }
    fn journal(&self) -> PathBuf {
        self.db.dir().join("journal")
    }

    pub fn interrupted(&self) -> Option<String> {
        let t = std::fs::read_to_string(self.journal()).ok()?;
        let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(&format!("{k} "))).unwrap_or("?").to_string();
        Some(format!("{} of {} {}", get("op"), get("package"), get("version")))
    }

    fn write_journal(&self, op: &Op) -> Result<(), String> {
        let t = format!(
            "op {}\npackage {}\nversion {}\nold {}\nphase {}\n",
            op.op,
            op.name,
            op.version,
            op.old.as_deref().unwrap_or("-"),
            op.phase
        );
        db::write_atomic(&self.journal(), t.as_bytes(), 0o644)?;
        sys::sync_all();
        Ok(())
    }

    fn save_pending(&self, op: &Op) -> Result<(), String> {
        let p = self.pending();
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).map_err(|e| err(&p, e))?;
        if let Some(c) = &op.control {
            db::write_atomic(&p.join("control"), c.text().as_bytes(), 0o644)?;
        }
        db::write_atomic(&p.join("files"), crate::pkg::files_text(&op.files).as_bytes(), 0o644)?;
        let acts: String = op.actions.iter().map(|(a, path)| format!("{}\t{path}\n", a.word())).collect();
        db::write_atomic(&p.join("actions"), acts.as_bytes(), 0o644)?;
        for (w, d) in [("postinst", &op.postinst), ("prerm", &op.prerm), ("postrm", &op.postrm)] {
            if let Some(d) = d {
                db::write_atomic(&p.join(w), d, 0o755)?;
            }
        }
        Ok(())
    }

    fn load_op(&self) -> Result<Option<Op>, String> {
        let Ok(t) = std::fs::read_to_string(self.journal()) else { return Ok(None) };
        let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(&format!("{k} "))).map(str::to_string);
        let p = self.pending();
        let control = match std::fs::read_to_string(p.join("control")) {
            Ok(c) => Some(Control::parse(&c)?),
            Err(_) => None,
        };
        let files = crate::pkg::parse_files(&std::fs::read_to_string(p.join("files")).unwrap_or_default())?;
        let mut actions = Vec::new();
        for l in std::fs::read_to_string(p.join("actions")).unwrap_or_default().lines() {
            let (a, path) = l.split_once('\t').ok_or("pending/actions: a bad line")?;
            actions.push((Act::from(a).ok_or("pending/actions: a bad action")?, path.to_string()));
        }
        let old = get("old").filter(|o| o != "-");
        Ok(Some(Op {
            op: get("op").ok_or("journal: no op")?,
            name: get("package").ok_or("journal: no package")?,
            version: get("version").unwrap_or_default(),
            old,
            phase: get("phase").ok_or("journal: no phase")?,
            control,
            files,
            postinst: std::fs::read(p.join("postinst")).ok(),
            prerm: std::fs::read(p.join("prerm")).ok(),
            postrm: std::fs::read(p.join("postrm")).ok(),
            actions,
        }))
    }

    /// Finish (or undo) an interrupted operation. Ok(false): there was none.
    pub fn fix(&self) -> Result<bool, String> {
        let Some(mut op) = self.load_op()? else {
            self.clean_staging();
            return Ok(false);
        };
        match op.phase.as_str() {
            "begin" => {
                for (a, p) in &op.actions {
                    if matches!(a, Act::Rename | Act::New) {
                        let _ = std::fs::remove_file(self.tmp_of(p));
                    }
                }
                self.finish()?;
                println!(
                    "rpg: undid the interrupted {} of {} {}: {}",
                    op.op,
                    op.name,
                    op.version,
                    match &op.old {
                        Some(o) => format!("{} stays at {o}", op.name),
                        None => format!("{} is not installed", op.name),
                    }
                );
            }
            "staged" | "configure" => {
                println!("rpg: finishing the interrupted {} of {} {}", op.op, op.name, op.version);
                self.forward(&mut op)?;
            }
            p => return Err(format!("journal: an unknown phase {p}")),
        }
        Ok(true)
    }

    fn finish(&self) -> Result<(), String> {
        let _ = std::fs::remove_dir_all(self.pending());
        db::remove_if_there(&self.journal())?;
        sys::sync_all();
        Ok(())
    }

    fn tmp_of(&self, p: &str) -> PathBuf {
        let target = self.db.path(p);
        if let (Some(b), Some(name)) = (&self.db.boot, target.file_name()) {
            if target.parent() == Some(b.join("EFI/Rustica").as_path()) {
                let mut n = name.to_os_string();
                n.push(TMP);
                return b.join(STAGING).join(n);
            }
        }
        let mut s = target.into_os_string();
        s.push(TMP);
        PathBuf::from(s)
    }

    /// With no operation in progress (under the lock), nothing in the boot
    /// partition's staging folder belongs to one: a file there is left from
    /// a cut whose journal did not reach the disk, or from a copy that was
    /// not rpg's (rustica-migrate-boot cleans its own)
    fn clean_staging(&self) {
        let Some(b) = &self.db.boot else { return };
        let Ok(rd) = std::fs::read_dir(b.join(STAGING)) else { return };
        let mut n = 0;
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().ends_with(TMP) && std::fs::remove_file(e.path()).is_ok() {
                n += 1;
            }
        }
        if n > 0 {
            println!("rpg: removed {n} unfinished file{} from the boot partition's {STAGING}", if n == 1 { "" } else { "s" });
        }
    }
    fn new_of(&self, p: &str) -> PathBuf {
        let mut s = self.db.path(p).into_os_string();
        s.push(NEW);
        PathBuf::from(s)
    }

    /// From `staged` on: the renames and deletions, the database, the
    /// postinst
    fn forward(&self, op: &mut Op) -> Result<(), String> {
        if op.phase == "staged" {
            let mut n = 0;
            for (a, p) in &op.actions {
                let target = self.db.path(p);
                match a {
                    Act::Rename | Act::New => {
                        let tmp = self.tmp_of(p);
                        if tmp.symlink_metadata().is_ok() {
                            let to = if *a == Act::New { self.new_of(p) } else { target.clone() };
                            // A folder where a file goes: only an empty one
                            if to.symlink_metadata().map(|m| m.is_dir()).unwrap_or(false) {
                                std::fs::remove_dir(&to).map_err(|e| err(&to, e))?;
                            }
                            std::fs::rename(&tmp, &to).map_err(|e| err(&to, e))?;
                            n += 1;
                            test_pause("rename", n);
                        }
                    }
                    Act::Delete => {
                        if target.symlink_metadata().map(|m| !m.is_dir()).unwrap_or(false) {
                            std::fs::remove_file(&target).map_err(|e| err(&target, e))?;
                        }
                    }
                    Act::Rmdir => {
                        let _ = std::fs::remove_dir(&target); // only if empty
                    }
                    Act::Skip | Act::Keep => {}
                }
            }
            sys::sync_all();
            // The database
            let mut all = self.db.status()?;
            all.retain(|c| c.name() != op.name);
            match &op.control {
                Some(c) => {
                    all.push(c.clone());
                    self.db.write_info(&op.name, &op.files, op.postinst.as_deref(), op.prerm.as_deref(), op.postrm.as_deref())?;
                }
                None => self.db.remove_info(&op.name)?,
            }
            self.db.save_status(&all)?;
            op.phase = "configure".into();
            self.write_journal(op)?;
        }
        if op.op == "install" {
            if let Some(s) = &op.postinst {
                let args: Vec<String> = match &op.old {
                    Some(o) => vec!["upgrade".into(), o.clone()],
                    None => vec!["install".into()],
                };
                self.run_script(&op.name, "postinst", s, &args);
            }
        } else if op.op == "remove" {
            // After the files are gone (the image packages update the boot
            // entries then)
            if let Some(s) = &op.postrm {
                self.run_script(&op.name, "postrm", s, &["remove".to_string()]);
            }
        }
        self.finish()
    }

    /// A package's script, by the system's shell (with --root: in the
    /// root, RPG_ROOT set)
    fn run_script(&self, name: &str, which: &str, script: &[u8], args: &[String]) {
        let p = self.pending().join(format!("run-{which}"));
        if std::fs::create_dir_all(self.pending()).is_err() || db::write_atomic(&p, script, 0o755).is_err() {
            eprintln!("rpg: {name}: cannot write its {which} script");
            return;
        }
        let shell = ["/bin/shell", "/bin/sh"].into_iter().find(|s| Path::new(s).exists()).unwrap_or("/bin/sh");
        let r = std::process::Command::new(shell)
            .arg(&p)
            .args(args)
            .current_dir(&self.db.root)
            .env("RPG_ROOT", &self.db.root)
            .env("RPG_PACKAGE", name)
            .status();
        match r {
            Ok(s) if s.success() => {}
            Ok(s) => eprintln!("rpg: {name}: its {which} script failed ({s})"),
            Err(e) => eprintln!("rpg: {name}: its {which} script: {e}"),
        }
        let _ = std::fs::remove_file(&p);
    }

    /// Before changing anything: an interrupted operation finished first
    pub fn begin(&self) -> Result<Lock, String> {
        if !sys::is_root() && self.db.root == Path::new("/") {
            return Err("changing the system's packages needs root (sudo rpg ...)".into());
        }
        let lock = Lock::take(&self.db)?;
        // A migration to the boot partition (rustica-migrate-boot, B5)
        // moves the images: nothing changes meanwhile (it checks this lock
        // after writing its state, so one of the two always sees the other)
        if let Ok(t) = std::fs::read_to_string(self.db.path("/var/lib/rustica/migrate-boot")) {
            let phase = t.lines().find_map(|l| l.strip_prefix("phase ")).unwrap_or("?").to_string();
            return Err(format!(
                "the kernels are being moved to the boot partition ({phase}): {}; nothing was changed",
                if phase == "switched" { "restart first, then try again" } else { "rustica-migrate-boot status says how far it is" }
            ));
        }
        self.fix()?;
        Ok(lock)
    }

    /// rpg install ./FILE.rpg ...
    /// Install packages read already (from files, or downloaded), each
    /// with its mark: Some(true) installed for another package,
    /// Some(false) asked for, None as the database has it; and an app's
    /// origin (foxden, system, file, "source URL")
    pub fn install_packages(&self, items: Vec<(Package, Option<bool>, Option<String>)>) -> Result<(), String> {
        let mut pkgs = Vec::new();
        let mut marks = Vec::new();
        let mut origins = Vec::new();
        for (p, m, o) in items {
            pkgs.push(p);
            marks.push(m);
            origins.push(o);
        }
        // Dependencies and conflicts, with the whole set as installed
        let installed = self.db.installed()?;
        let names: BTreeSet<String> = pkgs.iter().map(|p| p.control.name().to_string()).collect();
        let mut world: Vec<Control> = installed.iter().filter(|c| !names.contains(c.name())).cloned().collect();
        world.extend(pkgs.iter().map(|p| p.control.clone()));
        for p in &pkgs {
            let c = &p.control;
            for clause in c.rels("Depends") {
                if !clause.iter().any(|r| satisfied(r, &world)) {
                    return Err(format!(
                        "{} {} needs {}{}",
                        c.name(),
                        c.version(),
                        clause.iter().map(Rel::text).collect::<Vec<_>>().join(" or "),
                        describe_have(&clause, &world)
                    ));
                }
            }
            for other in &world {
                if other.name() == c.name() {
                    continue;
                }
                for r in c.rels("Conflicts").iter().flatten() {
                    if matches(r, other) {
                        return Err(format!("{} conflicts with {} {}, which is installed", c.name(), other.name(), other.version()));
                    }
                }
                for r in other.rels("Conflicts").iter().flatten() {
                    if matches(r, c) {
                        return Err(format!("{} {} conflicts with {}", other.name(), other.version(), c.name()));
                    }
                }
            }
        }
        // Dependencies within the set go first
        let mut order: Vec<usize> = Vec::new();
        let mut placed = BTreeSet::new();
        while order.len() < pkgs.len() {
            let before = order.len();
            for (i, p) in pkgs.iter().enumerate() {
                if placed.contains(&i) {
                    continue;
                }
                let waits = p.control.rels("Depends").iter().flatten().any(|r| {
                    pkgs.iter().enumerate().any(|(j, q)| j != i && !placed.contains(&j) && q.control.name() == r.name)
                });
                if !waits {
                    order.push(i);
                    placed.insert(i);
                }
            }
            if order.len() == before {
                // A cycle: the rest as given
                for i in 0..pkgs.len() {
                    if placed.insert(i) {
                        order.push(i);
                    }
                }
            }
        }
        for i in order {
            self.install_one(&pkgs[i], marks[i], origins[i].as_deref())?;
        }
        Ok(())
    }

    fn install_one(&self, p: &Package, auto: Option<bool>, origin: Option<&str>) -> Result<(), String> {
        let c = &p.control;
        let name = c.name().to_string();
        let old_entry = self.db.entry(&name)?;
        let old = old_entry.as_ref().filter(|e| e.get("Status") == Some("installed")).map(|e| e.version().to_string());
        if old.is_some() && c.is_app() {
            // FoxDen step FD7a: the same developer as the installed one
            let installed = std::fs::read_to_string(self.db.path(&format!("{}/manifest", crate::app::dir(&name)))).ok().and_then(|t| crate::app::parse_manifest(&t).ok());
            if let Some(i) = installed {
                crate::app::same_developer(&i, &crate::app::check(p)?).map_err(|e| format!("{e}; nothing was changed"))?;
            }
            // FoxDen step FD7c: an app from FoxDen (or the system's) is
            // replaced only from FoxDen: not by a package file or another
            // source, which could claim to be its developer
            let was = old_entry.as_ref().and_then(|e| e.get("Origin")).unwrap_or("");
            let new = origin.unwrap_or("file");
            if from_foxden(was) && !from_foxden(new) {
                return Err(format!(
                    "{name}: installed from {}; {} does not replace it (rpg remove {name} first, to install the other); nothing was changed",
                    origin_words(was),
                    origin_words(new)
                ));
            }
        }
        let old_files = self.db.files_of(&name)?;
        let old_map: BTreeMap<&str, &FileEntry> = old_files.iter().map(|f| (f.path.as_str(), f)).collect();
        let owners = self.db.owners()?;
        // Files of other packages
        for f in &p.files {
            if f.typ == FType::Dir {
                continue;
            }
            if let Some(o) = owners.get(&f.path) {
                let others: Vec<&String> = o.iter().filter(|n| **n != name).collect();
                if !others.is_empty() {
                    return Err(format!("{}: {} belongs to {} too; nothing was changed", name, f.path, others.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")));
                }
            }
            let on_disk = self.db.path(&f.path);
            if let Ok(m) = on_disk.symlink_metadata() {
                if m.is_dir() && std::fs::read_dir(&on_disk).map(|mut d| d.next().is_some()).unwrap_or(true) {
                    return Err(format!("{name}: {} is a folder with files in it here; the package has a file there", f.path));
                }
            }
        }
        // What happens to each path
        let mut actions = Vec::new();
        let mut kept_notes = Vec::new();
        let new_paths: BTreeSet<&str> = p.files.iter().map(|f| f.path.as_str()).collect();
        for f in &p.files {
            match f.typ {
                FType::Dir => {}
                FType::Link => actions.push((Act::Rename, f.path.clone())),
                FType::File if !f.conf => actions.push((Act::Rename, f.path.clone())),
                FType::File => {
                    let here = std::fs::read(self.db.path(&f.path)).ok().map(|d| sha256_hex(&d));
                    let was = old_map.get(f.path.as_str()).map(|o| o.hash.clone());
                    let a = match here {
                        None => Act::Rename,
                        Some(h) if h == f.hash => Act::Skip,
                        Some(h) if was.as_deref() == Some(h.as_str()) => Act::Rename,
                        Some(_) => {
                            kept_notes.push(f.path.clone());
                            Act::New
                        }
                    };
                    actions.push((a, f.path.clone()));
                }
            }
        }
        // Old files the new version does not have; folders deepest first
        let mut old_dirs = Vec::new();
        for f in &old_files {
            if new_paths.contains(f.path.as_str()) {
                continue;
            }
            match f.typ {
                FType::Dir => old_dirs.push(f.path.clone()),
                _ if f.conf && self.changed(f) => actions.push((Act::Keep, f.path.clone())),
                _ => actions.push((Act::Delete, f.path.clone())),
            }
        }
        old_dirs.sort_by_key(|d| std::cmp::Reverse(d.len()));
        for d in old_dirs {
            if top_level(&d) {
                continue;
            }
            if owners.get(&d).map_or(true, |o| o.iter().all(|n| *n == name)) {
                actions.push((Act::Rmdir, d));
            }
        }
        let mut control = c.clone();
        control.set("Status", "installed");
        // Installed for another package (rpg autoremove), held (rpg hold):
        // kept across upgrades
        let was = |f: &str| old_entry.as_ref().filter(|_| old.is_some()).and_then(|e| e.get(f)).map(str::to_string);
        match auto.unwrap_or(was("Auto").as_deref() == Some("yes")) {
            true => control.set("Auto", "yes"),
            false => control.remove("Auto"),
        }
        // (a hold from rpg rollback, FoxLabs AI9, ends when another version
        // is installed by name: rpg upgrade never picks a held one)
        let rolled = was("Rolled-Back").filter(|_| old.as_deref() == Some(c.version()));
        if was("Hold").as_deref() == Some("yes") && (was("Rolled-Back").is_none() || rolled.is_some()) {
            control.set("Hold", "yes");
        }
        if let Some(r) = rolled {
            control.set("Rolled-Back", &r);
        } else if was("Rolled-Back").is_some() {
            println!("{name}: no longer held (it was held by rpg rollback)");
        }
        // Where an app came from (FoxDen step FD7c)
        control.remove("Origin");
        control.remove("Signed");
        if c.from_app_sources() {
            control.set("Origin", origin.unwrap_or("file"));
        } else if let Some(sig) = origin.and_then(|o| o.strip_prefix("signed ")) {
            // (2026-12-17) a system package: its source's suite, the key
            // that signed it, the source (SUITE KEYID KEYNAME URL)
            control.set("Signed", sig);
        }
        let mut op = Op {
            op: "install".into(),
            name: name.clone(),
            version: c.version().to_string(),
            old: old.clone(),
            phase: "begin".into(),
            control: Some(control),
            files: p.files.clone(),
            postinst: p.postinst.clone(),
            prerm: p.prerm.clone(),
            postrm: p.postrm.clone(),
            actions,
        };
        self.save_pending(&op)?;
        self.write_journal(&op)?;
        let mut made = Vec::new();
        if let Err(e) = self.stage(&op, p, &mut made) {
            // Nothing the system uses has changed yet: undo at once
            for (a, path) in &op.actions {
                if matches!(a, Act::Rename | Act::New) {
                    let _ = std::fs::remove_file(self.tmp_of(path));
                }
            }
            for d in made.iter().rev() {
                let _ = std::fs::remove_dir(d);
            }
            self.finish()?;
            let hint = if e.contains("os error 30") && self.db.root == Path::new("/") {
                " (on Rustux, /bin, /usr and /boot are the boot image, read-only: packages go in /opt, /etc and /var, the system image in /boot/efi)"
            } else {
                ""
            };
            return Err(format!("{name}: {e}{hint}; nothing was changed"));
        }
        sys::sync_all();
        op.phase = "staged".into();
        self.write_journal(&op)?;
        self.forward(&mut op)?;
        let n = p.files.iter().filter(|f| f.typ != FType::Dir).count();
        match &old {
            Some(o) if o == c.version() => println!("{name} {}: installed again ({n} files)", c.version()),
            Some(o) => println!("{name}: {o} -> {} ({n} files)", c.version()),
            None => println!("{name} {}: installed ({n} files)", c.version()),
        }
        for k in kept_notes {
            println!("  {k}: changed here, so kept; the package's new one is {k}{NEW}");
        }
        for (a, k) in &op.actions {
            if *a == Act::Keep {
                println!("  {k}: changed here, so kept (no longer in the package)");
            }
        }
        if c.kind() == "driver" {
            self.keep_driver(p, origin)?;
        }
        // A driver package (FoxLabs AI0): devmgr reads the drivers files
        // again and starts it for a device that has no driver running (one
        // that replaces a running driver, "override", takes over at the
        // next start or with devctl restore)
        if c.kind() == "driver" && self.db.path("/drivers") == std::path::Path::new("/drivers") {
            match std::process::Command::new("/bin/devctl").arg("rescan").output() {
                Ok(o) if o.status.success() => print!("  devmgr: {}", String::from_utf8_lossy(&o.stdout)),
                _ => println!("  (devmgr did not read the drivers files again: devctl rescan, or restart)"),
            }
        }
        Ok(())
    }

    /// A driver package's file kept (FoxLabs AI9), for rpg rollback:
    /// DRIVERS/NAME/current.rpg is the installed version's, previous.rpg
    /// the one before it (each with its origin beside it). Installing the
    /// same version again changes neither
    fn keep_driver(&self, p: &Package, origin: Option<&str>) -> Result<(), String> {
        let Some(raw) = &p.raw else { return Ok(()) };
        let d = self.db.path(&format!("{DRIVERS_KEPT}/{}", p.control.name()));
        std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        let cur = d.join("current.rpg");
        let same = std::fs::read(&cur).ok().and_then(|b| Package::read(&b).ok()).is_some_and(|q| q.control.version() == p.control.version());
        if !same && cur.exists() {
            std::fs::rename(&cur, d.join("previous.rpg")).map_err(|e| format!("{}: {e}", cur.display()))?;
            let _ = std::fs::rename(d.join("current.origin"), d.join("previous.origin"));
        }
        crate::db::write_atomic(&cur, raw, 0o644)?;
        crate::db::write_atomic(&d.join("current.origin"), origin.unwrap_or("file").as_bytes(), 0o644)
    }

    /// rpg rollback NAME (FoxLabs AI9): the driver package's version
    /// before this one installed again, and held, so that rpg upgrade does
    /// not bring the new one back (rpg unhold NAME lets it)
    pub fn rollback(&self, name: &str) -> Result<(), String> {
        let d = self.db.path(&format!("{DRIVERS_KEPT}/{name}"));
        let entry = self.db.entry(name)?.filter(|e| e.get("Status") == Some("installed"));
        let Some(e) = entry else { return Err(format!("{name} is not installed")) };
        if e.kind() != "driver" {
            return Err(format!("{name}: rollback is for driver packages (Kind: driver); this one is {}", e.kind()));
        }
        let prev = d.join("previous.rpg");
        let bytes = std::fs::read(&prev).map_err(|_| format!("{name} {}: no earlier version kept (one is kept from its next upgrade on)", e.version()))?;
        let p = Package::read(&bytes).map_err(|e| format!("{}: {e}", prev.display()))?;
        check_installable(&p).map_err(|e| format!("{}: {e}", prev.display()))?;
        if p.control.name() != name {
            return Err(format!("{}: the package inside is {}, not {name}", prev.display(), p.control.name()));
        }
        let origin = std::fs::read_to_string(d.join("previous.origin")).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
        println!("{name}: back from {} to {}", e.version(), p.control.version());
        self.install_packages(vec![(p, None, origin)])?;
        self.set_field(name, "Hold", Some("yes"))?;
        self.set_field(name, "Rolled-Back", Some(e.version()))?;
        println!("{name}: held, so that rpg upgrade leaves it at this version (rpg install {name} or rpg unhold {name} takes new ones again)");
        Ok(())
    }

    /// A configuration file changed since its package installed it?
    fn changed(&self, f: &FileEntry) -> bool {
        match std::fs::read(self.db.path(&f.path)) {
            Ok(d) => sha256_hex(&d) != f.hash,
            Err(_) => false,
        }
    }

    /// The folders, then each new file beside its place (PATH.rpg-tmp; a
    /// system image's on the boot partition in its staging folder)
    fn stage(&self, op: &Op, p: &Package, made: &mut Vec<PathBuf>) -> Result<(), String> {
        let root = sys::is_root();
        for f in p.files.iter().filter(|f| f.typ == FType::Dir) {
            let d = self.db.path(&f.path);
            match d.symlink_metadata() {
                Ok(m) if m.is_dir() => {}
                Ok(_) => return Err(format!("{}: there is a file where the package has a folder", f.path)),
                Err(_) => {
                    // The folders made, outermost first, to undo
                    let mut missing = Vec::new();
                    let mut a = d.as_path();
                    while a.symlink_metadata().is_err() {
                        missing.push(a.to_path_buf());
                        match a.parent() {
                            Some(p) => a = p,
                            None => break,
                        }
                    }
                    std::fs::create_dir_all(&d).map_err(|e| err(&d, e))?;
                    made.extend(missing.into_iter().rev());
                    let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(f.mode));
                    if root {
                        let _ = sys::chown(&d, f.uid, f.gid);
                    }
                }
            }
        }
        let byp: BTreeMap<&str, &FileEntry> = p.files.iter().map(|f| (f.path.as_str(), f)).collect();
        let mut n = 0;
        for (a, path) in &op.actions {
            if !matches!(a, Act::Rename | Act::New) {
                continue;
            }
            let f = byp[path.as_str()];
            let tmp = self.tmp_of(path);
            // (the file's folder too: in the staging folder they differ)
            let target = self.db.path(path);
            for parent in [target.parent(), tmp.parent()].into_iter().flatten() {
                if parent.symlink_metadata().is_err() {
                    std::fs::create_dir_all(parent).map_err(|e| err(parent, e))?;
                    made.push(parent.to_path_buf());
                }
            }
            let _ = std::fs::remove_file(&tmp);
            match f.typ {
                FType::Link => std::os::unix::fs::symlink(&f.hash, &tmp).map_err(|e| err(&tmp, e))?,
                _ => {
                    use std::io::Write;
                    // (each step named in its error: a report says which failed)
                    let step = |what: &str, e: std::io::Error| format!("{} ({}): {}", tmp.display(), what, e);
                    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp).map_err(|e| step("create", e))?;
                    out.write_all(&p.data[path.as_str()]).map_err(|e| step("write", e))?;
                    out.sync_all().map_err(|e| step("sync", e))?;
                    drop(out);
                    // A system image's files are read back before anything
                    // switches to them (FAT has no journal: docs/BOOT.md
                    // "Upgrades and power cuts")
                    if path.rsplit('/').next().is_some_and(crate::db::image_file) {
                        let back = crate::pkg::sha256_file(&tmp).map_err(|e| step("read back", e))?;
                        if back != f.hash {
                            return Err(format!("{}: what was written reads back differently (the disk?); nothing was changed", tmp.display()));
                        }
                    }
                    if root {
                        let _ = sys::chown(&tmp, f.uid, f.gid);
                    }
                    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(f.mode)).map_err(|e| step("permissions", e))?;
                }
            }
            n += 1;
            test_pause("stage", n);
        }
        Ok(())
    }

    /// Change one field of an installed package's status entry (Hold,
    /// Auto); None removes it. Under the lock.
    pub fn set_field(&self, name: &str, field: &str, value: Option<&str>) -> Result<(), String> {
        let mut all = self.db.status()?;
        let Some(e) = all.iter_mut().find(|c| c.name() == name && c.get("Status") == Some("installed")) else {
            return Err(format!("{name} is not installed"));
        };
        match value {
            Some(v) => e.set(field, v),
            None => e.remove(field),
        }
        self.db.save_status(&all)
    }

    /// rpg remove [--purge] NAME...
    pub fn remove(&self, names: &[String], purge: bool) -> Result<(), String> {
        let status = self.db.status()?;
        let set: BTreeSet<&str> = names.iter().map(|s| s.as_str()).collect();
        for n in names {
            match status.iter().find(|c| c.name() == n) {
                Some(c) if c.get("Status") == Some("installed") => {}
                Some(_) if purge => {}
                Some(_) => return Err(format!("{n} is not installed (its configuration files are: rpg remove --purge {n})")),
                None => return Err(format!("{n} is not installed")),
            }
        }
        // Packages that need them
        let remaining: Vec<Control> = status.iter().filter(|c| c.get("Status") == Some("installed") && !set.contains(c.name())).cloned().collect();
        for c in &remaining {
            for clause in c.rels("Depends") {
                if !clause.iter().any(|r| satisfied(r, &remaining)) {
                    let all: Vec<Control> = status.iter().filter(|c| c.get("Status") == Some("installed")).cloned().collect();
                    if clause.iter().any(|r| satisfied(r, &all)) {
                        return Err(format!(
                            "{} {} needs {}; remove it too (rpg remove {} {})",
                            c.name(),
                            c.version(),
                            clause.iter().map(Rel::text).collect::<Vec<_>>().join(" or "),
                            names.join(" "),
                            c.name()
                        ));
                    }
                }
            }
        }
        for n in names {
            self.remove_one(n, purge)?;
            // (a driver's kept versions go with it)
            let _ = std::fs::remove_dir_all(self.db.path(&format!("{DRIVERS_KEPT}/{n}")));
        }
        Ok(())
    }

    fn remove_one(&self, name: &str, purge: bool) -> Result<(), String> {
        let entry = self.db.entry(name)?.ok_or(format!("{name} is not installed"))?;
        let was_installed = entry.get("Status") == Some("installed");
        let files = self.db.files_of(name)?;
        if was_installed {
            if let Ok(s) = std::fs::read(self.db.script(name, "prerm")) {
                self.run_script(name, "prerm", &s, &["remove".to_string()]);
            }
        }
        let owners = self.db.owners()?;
        let mut actions = Vec::new();
        let mut kept = Vec::new();
        let mut dirs = Vec::new();
        for f in &files {
            match f.typ {
                FType::Dir => dirs.push(f.path.clone()),
                _ if f.conf && !purge => {
                    actions.push((Act::Keep, f.path.clone()));
                    kept.push(f.clone());
                }
                _ => {
                    actions.push((Act::Delete, f.path.clone()));
                    if f.conf {
                        // and what rpg put beside it
                        actions.push((Act::Delete, format!("{}{NEW}", f.path)));
                    }
                }
            }
        }
        // The folders holding kept files stay the package's too, so that
        // --purge removes them later
        for f in &files {
            if f.typ == FType::Dir && kept.iter().any(|k| k.typ != FType::Dir && k.path.starts_with(&format!("{}/", f.path))) {
                kept.push(f.clone());
            }
        }
        dirs.sort_by_key(|d| std::cmp::Reverse(d.len()));
        for d in dirs {
            if top_level(&d) {
                continue;
            }
            if owners.get(&d).map_or(true, |o| o.iter().all(|n| n == name)) {
                actions.push((Act::Rmdir, d));
            }
        }
        // Kept configuration files stay the package's (Status: config-files)
        let control = if kept.iter().all(|k| k.typ == FType::Dir) {
            None
        } else {
            let mut c = entry.clone();
            c.set("Status", "config-files");
            Some(c)
        };
        let mut op = Op {
            op: "remove".into(),
            name: name.to_string(),
            version: entry.version().to_string(),
            old: Some(entry.version().to_string()),
            phase: "staged".into(),
            control,
            files: kept.clone(),
            postinst: None,
            prerm: None,
            // Its postrm runs after the removal (kept with the
            // configuration files' entry, for --purge)
            postrm: if was_installed { std::fs::read(self.db.script(name, "postrm")).ok() } else { None },
            actions,
        };
        self.save_pending(&op)?;
        self.write_journal(&op)?;
        self.forward(&mut op)?;
        // An app's data in the users' homes (FoxDen step FD1)
        let is_app = entry.is_app();
        if is_app && purge {
            let homes: Vec<String> = std::fs::read_to_string(self.db.path("/etc/passwd"))
                .unwrap_or_default()
                .lines()
                .filter_map(|l| l.split(':').nth(5).map(str::to_string))
                .filter(|h| h.starts_with('/') && h != "/")
                .collect();
            for d in crate::app::data_dirs(&homes, name) {
                let p = self.db.path(&d);
                if p.exists() {
                    std::fs::remove_dir_all(&p).map_err(|e| format!("{}: {e}", p.display()))?;
                    println!("{name}: removed {d}");
                }
            }
        }
        if !was_installed {
            println!("{name}: its configuration files removed");
        } else if kept.iter().all(|k| k.typ == FType::Dir) {
            println!("{name} {}: removed{}", entry.version(), if is_app && !purge { " (the users' data for it stays: rpg remove --purge removes it)" } else { "" });
        } else {
            println!("{name} {}: removed; its configuration files are kept (rpg remove --purge {name} removes them)", entry.version());
        }
        Ok(())
    }
}

/// A package file, read and checked: whole, for this computer, not an app
pub fn read_file(f: &str) -> Result<Package, String> {
    let bytes = std::fs::read(f).map_err(|e| format!("{f}: {e}"))?;
    let p = Package::read(&bytes).map_err(|e| format!("{f}: {e}"))?;
    check_installable(&p).map_err(|e| format!("{f}: {e}"))?;
    Ok(p)
}

pub fn check_installable(p: &Package) -> Result<(), String> {
    let a = p.control.arch();
    if a != "all" && a != std::env::consts::ARCH {
        return Err(format!("a package for {a}; this computer is {}", std::env::consts::ARCH));
    }
    if p.control.is_app() {
        // FoxDen step FD1: everything in its own folder (app.rs)
        crate::app::check(p)?;
    } else if p.control.is_mod() {
        // 0.2.62, P1: the same for mods (modpkg.rs)
        crate::modpkg::check(p)?;
    } else if p.control.kind() == "driver" {
        // FoxLabs AI9: /drivers/NAME/ only (drvpkg.rs)
        crate::drvpkg::check(p)?;
    } else if let Some(f) = p.files.iter().find(|f| f.path == "/apps" && f.typ != FType::Dir || f.path.starts_with("/apps/")) {
        return Err(format!("{}: /apps is for apps (Kind: app); a system package has nothing there", f.path));
    } else if let Some(f) = p.files.iter().find(|f| f.path == "/mods" && f.typ != FType::Dir || f.path.starts_with("/mods/")) {
        return Err(format!("{}: /mods is for mods (Kind: mod); a system package has nothing there", f.path));
    }
    Ok(())
}

/// /etc, /opt, /var...: never removed with a package, even if empty
fn top_level(d: &str) -> bool {
    !d.trim_start_matches('/').contains('/')
}

/// Does an installed (or about to be) package satisfy this relation, by
/// name and version or by Provides?
pub fn satisfied(r: &Rel, world: &[Control]) -> bool {
    world.iter().any(|c| matches(r, c))
}

fn matches(r: &Rel, c: &Control) -> bool {
    if c.name() == r.name {
        return match &r.op {
            Some((op, v)) => version::satisfies(c.version(), op, v),
            None => true,
        };
    }
    // Provides: names only (no versions)
    r.op.is_none() && c.rels("Provides").iter().flatten().any(|p| p.name == r.name)
}

fn describe_have(clause: &[Rel], world: &[Control]) -> String {
    for r in clause {
        if let Some(c) = world.iter().find(|c| c.name() == r.name) {
            return format!("; {} {} is installed", c.name(), c.version());
        }
    }
    ", which is not installed".into()
}

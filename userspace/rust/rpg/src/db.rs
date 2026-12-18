// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The package database, /var/lib/rpg (under --root ROOT when given):
//!   status              a stanza per package: its control fields and
//!                       Status: installed (or config-files: removed,
//!                       its configuration files kept)
//!   info/NAME.files     the package's files list (pkg.rs's format)
//!   info/NAME.postinst, .prerm, .postrm   its scripts
//!   journal, pending/   the operation in progress (ops.rs): written
//!                       before anything changes, removed when done
//!   lock                the running rpg's process ID and when it started
//! Changes go to a new file renamed into place.
//!
//! RPG_ESP=DIR puts the EFI partition, /boot/efi, at DIR instead of
//! under the root (the installer mounts it beside the new root: step E3);
//! package scripts inherit it.
//!
//! The boot partition (docs/BOOT.md "The boot partition"): when one is
//! mounted at /boot/rustica (it has a loader folder), or RPG_BOOT=DIR names
//! it, the system images' files that packages put in /boot/efi/EFI/Rustica
//! (rustux-VERSION.efi, system-VERSION.img) go there instead; everything
//! else, rboot too, stays on the EFI partition. Packages keep one set of
//! paths, so an older rpg (the old layout) installs them on the EFI
//! partition as before.

use crate::control::{self, Control};
use crate::pkg::{self, FileEntry};
use crate::sys;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct Db {
    pub root: PathBuf,
    /// Where /boot/efi is, when not under the root (RPG_ESP)
    pub esp: Option<PathBuf>,
    /// The boot partition, when there is one (RPG_BOOT, else /boot/rustica)
    pub boot: Option<PathBuf>,
}

/// A system image's file: the kernel or the image it loads
pub fn image_file(name: &str) -> bool {
    (name.starts_with("rustux") && name.ends_with(".efi")) || (name.starts_with("system") && name.ends_with(".img"))
}

impl Db {
    pub fn new(root: &Path) -> Db {
        let esp = std::env::var_os("RPG_ESP").filter(|v| !v.is_empty()).map(PathBuf::from);
        let boot = std::env::var_os("RPG_BOOT").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| {
            let b = root.join("boot/rustica");
            b.join("loader").is_dir().then_some(b)
        });
        Db { root: root.to_path_buf(), esp, boot }
    }

    /// An absolute path of the system rpg manages, on this computer
    pub fn path(&self, abs: &str) -> PathBuf {
        if let (Some(b), Some(rest)) = (&self.boot, abs.strip_prefix("/boot/efi/EFI/Rustica/")) {
            if !rest.contains('/') && image_file(rest) {
                return b.join("EFI/Rustica").join(rest);
            }
        }
        if let Some(e) = &self.esp {
            if abs == "/boot/efi" {
                return e.clone();
            }
            if let Some(rest) = abs.strip_prefix("/boot/efi/") {
                return e.join(rest);
            }
        }
        self.root.join(abs.trim_start_matches('/'))
    }

    pub fn dir(&self) -> PathBuf {
        self.path("/var/lib/rpg")
    }

    pub fn ensure(&self) -> Result<(), String> {
        for d in [self.dir(), self.dir().join("info")] {
            std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        Ok(())
    }

    pub fn status(&self) -> Result<Vec<Control>, String> {
        let p = self.dir().join("status");
        match std::fs::read_to_string(&p) {
            Ok(t) => control::parse_stanzas(&t).map_err(|e| format!("{}: {e}", p.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!("{}: {e}", p.display())),
        }
    }

    pub fn save_status(&self, all: &[Control]) -> Result<(), String> {
        let mut sorted: Vec<&Control> = all.iter().collect();
        sorted.sort_by(|a, b| a.name().cmp(b.name()));
        let text: String = sorted.iter().map(|c| c.text()).collect::<Vec<_>>().join("\n");
        write_atomic(&self.dir().join("status"), text.as_bytes(), 0o644)
    }

    /// The installed packages (not those removed with their
    /// configuration files kept)
    pub fn installed(&self) -> Result<Vec<Control>, String> {
        Ok(self.status()?.into_iter().filter(|c| c.get("Status") == Some("installed")).collect())
    }

    pub fn entry(&self, name: &str) -> Result<Option<Control>, String> {
        Ok(self.status()?.into_iter().find(|c| c.name() == name))
    }

    pub fn files_of(&self, name: &str) -> Result<Vec<FileEntry>, String> {
        let p = self.dir().join("info").join(format!("{name}.files"));
        match std::fs::read_to_string(&p) {
            Ok(t) => pkg::parse_files(&t).map_err(|e| format!("{}: {e}", p.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!("{}: {e}", p.display())),
        }
    }

    /// Every path of every package: path -> the packages listing it
    pub fn owners(&self) -> Result<BTreeMap<String, Vec<String>>, String> {
        let mut m: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for c in self.status()? {
            for f in self.files_of(c.name())? {
                m.entry(f.path).or_default().push(c.name().to_string());
            }
        }
        Ok(m)
    }

    pub fn script(&self, name: &str, which: &str) -> PathBuf {
        self.dir().join("info").join(format!("{name}.{which}"))
    }

    /// A package's files list and scripts into info/
    pub fn write_info(&self, name: &str, files: &[FileEntry], postinst: Option<&[u8]>, prerm: Option<&[u8]>, postrm: Option<&[u8]>) -> Result<(), String> {
        write_atomic(&self.dir().join("info").join(format!("{name}.files")), pkg::files_text(files).as_bytes(), 0o644)?;
        for (which, d) in [("postinst", postinst), ("prerm", prerm), ("postrm", postrm)] {
            let p = self.script(name, which);
            match d {
                Some(d) => write_atomic(&p, d, 0o755)?,
                None => remove_if_there(&p)?,
            }
        }
        Ok(())
    }

    pub fn remove_info(&self, name: &str) -> Result<(), String> {
        for w in ["files", "postinst", "prerm", "postrm"] {
            remove_if_there(&self.dir().join("info").join(format!("{name}.{w}")))?;
        }
        Ok(())
    }
}

pub fn remove_if_there(p: &Path) -> Result<(), String> {
    match std::fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

/// Write a file under a temporary name, to the disk, then rename it
/// into place
pub fn write_atomic(p: &Path, data: &[u8], mode: u32) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = p.with_file_name(format!("{}.new", p.file_name().unwrap().to_string_lossy()));
    let err = |e: std::io::Error| format!("{}: {e}", tmp.display());
    {
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(&tmp).map_err(err)?;
        f.write_all(data).map_err(err)?;
        f.sync_all().map_err(err)?;
    }
    std::fs::rename(&tmp, p).map_err(|e| format!("{}: {e}", p.display()))
}

/// Only one rpg changes the system at a time. The lock holds the
/// process's ID and the computer's uptime then, and its holder writes it
/// again every few seconds while it works (a heartbeat). A lock is stale,
/// and taken over, when it is from before a restart (its uptime is later
/// than now), or when its process is not to be seen and it has not been
/// written for 30 seconds. One that is held is waited for, a minute at
/// most (the installer service installs the apps that come with the
/// system when the computer starts).
///
/// 2026-12-03: `kill(pid, 0)` only sees processes in the caller's own job
/// tree on Rustux, so an rpg run by the installer service (its own job)
/// looked gone to an rpg run from a terminal, which took its lock and
/// undid its install half-way (found by the packages test, once the
/// browser came with the system). The heartbeat tells them apart; a lock
/// file still empty (just made, its line not yet written) is waited for too.
pub struct Lock {
    path: PathBuf,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    beat: Option<std::thread::JoinHandle<()>>,
}

/// How long a lock whose process cannot be seen stays good without being
/// written again
const LOCK_FRESH: std::time::Duration = std::time::Duration::from_secs(30);
const LOCK_BEAT: std::time::Duration = std::time::Duration::from_secs(3);

impl Lock {
    pub fn take(db: &Db) -> Result<Lock, String> {
        db.ensure()?;
        let path = db.dir().join("lock");
        let me = format!("{} {}\n", sys::pid(), sys::uptime());
        let mut waited = 0u32;
        let mut said = false;
        loop {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut f) => {
                    let _ = f.write_all(me.as_bytes());
                    drop(f);
                    return Ok(Lock::beating(path, me));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let t = std::fs::read_to_string(&path).unwrap_or_default();
                    let age = std::fs::metadata(&path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|m| std::time::SystemTime::now().duration_since(m).ok())
                        .unwrap_or_default();
                    let mut w = t.split_whitespace();
                    let pid: i32 = w.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                    let up: i64 = w.next().and_then(|s| s.parse().ok()).unwrap_or(i64::MAX);
                    let fresh = age < LOCK_FRESH;
                    let held = if t.trim().is_empty() {
                        // just made by another rpg, its line not written yet
                        fresh
                    } else {
                        pid != sys::pid() && up <= sys::uptime() && (sys::alive(pid) || fresh)
                    };
                    if held {
                        if waited >= 240 {
                            return Err(format!("another rpg is changing the system (process {pid}); wait for it to finish"));
                        }
                        if !said {
                            eprintln!("rpg: waiting for another rpg (process {pid}) to finish");
                            said = true;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        waited += 1;
                        continue;
                    }
                    let _ = std::fs::remove_file(&path); // stale
                    waited += 1;
                    if waited > 480 {
                        return Err(format!("{}: cannot take the lock", path.display()));
                    }
                }
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
    }

    /// The lock taken: a thread writes its line again every few seconds
    fn beating(path: PathBuf, me: String) -> Lock {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (p, s) = (path.clone(), stop.clone());
        let beat = std::thread::Builder::new()
            .name("rpg-lock".into())
            .spawn(move || {
                let step = std::time::Duration::from_millis(250);
                let mut since = std::time::Duration::ZERO;
                while !s.load(std::sync::atomic::Ordering::Relaxed) {
                    std::thread::sleep(step);
                    since += step;
                    if since >= LOCK_BEAT {
                        since = std::time::Duration::ZERO;
                        // only our own lock (never one another rpg took)
                        if std::fs::read_to_string(&p).map(|t| t == me).unwrap_or(false) {
                            let _ = std::fs::write(&p, me.as_bytes());
                        }
                    }
                }
            })
            .ok();
        Lock { path, stop, beat }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(b) = self.beat.take() {
            let _ = b.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! FoxLabs' driver projects (AI5, LB10 2026-12-16; docs/LAB.md "AI5"):
//! a project is a folder of the user's, ~/Lab/projects/NAME/:
//!
//!   project.toml   the device, the base driver or template, the goal
//!   base/          the base driver's source as it was (read only)
//!   src/           the driver being changed (a copy of base/, or a template)
//!   tests/         profile.toml: the test profile (AI7 runs it)
//!   docs/          hardware notes, references
//!   patches/       src/ against base/ (diff_base writes it)
//!   results/       test runs (AI6, AI7)
//!   history/       every change proposed, with its reason and whether the
//!                  user accepted it: the project's undo
//!   conversations/ the assistant's conversations about it
//!
//! The model's tools in Development mode are run here, by the client
//! (FoxLabs, `lab ask --project`), never by labd (which cannot read the
//! user's home): every path is checked to stay inside the project, writes
//! only in src/, tests/ and docs/, and a write is a proposal the user
//! accepts or rejects. Also: the test profiles' format and its checker.

use std::path::{Component, Path, PathBuf};

pub const SOURCE: &str = "/usr/src/rustica";
pub const PROFILES: &str = "/usr/share/lab/profiles";
pub const TEMPLATES: &str = "/usr/share/lab/templates";
/// Where the model may write
pub const WRITABLE: [&str; 3] = ["src", "tests", "docs"];

pub fn home() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/root".into())
}

pub fn projects_dir() -> PathBuf {
    PathBuf::from(format!("{}/Lab/projects", home()))
}

pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 40 && !n.starts_with('.') && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

pub fn list() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(projects_dir())
        .map(|r| r.flatten().filter(|e| e.path().join("project.toml").is_file()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// The drivers whose source is in the bundle (bases for a project)
pub fn bases() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(format!("{SOURCE}/drivers"))
        .map(|r| r.flatten().filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".c").map(String::from)).filter(|n| !["devmgr", "soundd", "hwinfo"].contains(&n.as_str())).collect())
        .unwrap_or_default();
    v.sort();
    v
}

pub fn templates() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(TEMPLATES).map(|r| r.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
    v.sort();
    v
}

/// The class of profile that fits a base driver
pub fn class_of(base: &str) -> &'static str {
    match base {
        "hda" => "audio",
        "e1000e" | "igc" | "rtl8125" | "virtio-net" => "network",
        "nvme" | "ahci" | "virtio-blk" | "usb-storage" => "storage",
        "ps2kbd" => "usb",
        _ => "basic",
    }
}

#[derive(Clone, Debug, Default)]
pub struct Project {
    pub dir: PathBuf,
    pub name: String,
    pub device: String,
    pub base: String,
    pub template: String,
    pub language: String,
    pub goal: String,
    pub created: String,
}

fn toml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()))?;
        } else {
            std::fs::copy(&p, to.join(e.file_name()))?;
            make_writable(&to.join(e.file_name()));
        }
    }
    Ok(())
}

/// A file of src/ the person's to change: the system's sources are read
/// only and fs::copy keeps that (LB13b: on the PC the assistant's first
/// accepted change failed with "Permission denied"); projects made before
/// are mended when a change is written
fn make_writable(p: &Path) {
    if let Ok(m) = std::fs::metadata(p) {
        if m.permissions().readonly() {
            crate::diag::set_mode(&p.display().to_string(), 0o644);
        }
    }
}

fn set_readonly(p: &Path) {
    if let Ok(m) = std::fs::metadata(p) {
        let mut perm = m.permissions();
        perm.set_readonly(true);
        let _ = std::fs::set_permissions(p, perm);
    }
}

impl Project {
    /// A new project: from a base driver (its source copied) or a template
    pub fn create(name: &str, base: &str, template: &str, device: &str, goal: &str) -> Result<Project, String> {
        if !valid_name(name) {
            return Err("a project's name is letters, digits, - _ . (at most 40)".into());
        }
        if base.is_empty() == template.is_empty() {
            return Err("start from a base driver or a template (one of them)".into());
        }
        let dir = projects_dir().join(name);
        if dir.exists() {
            return Err(format!("there is already a project {name}"));
        }
        let lang;
        let mut files: Vec<(PathBuf, PathBuf)> = Vec::new();
        if !base.is_empty() {
            let src = PathBuf::from(format!("{SOURCE}/drivers/{base}.c"));
            if !src.is_file() {
                return Err(format!("no driver {base} in the source bundle ({SOURCE}/drivers)"));
            }
            files.push((src, PathBuf::from(format!("{base}.c"))));
            lang = "C";
        } else {
            let t = Path::new(TEMPLATES).join(template);
            if !valid_name(template) || !t.is_dir() {
                return Err(format!("no template {template} (there are: {})", templates().join(", ")));
            }
            lang = if t.join("Cargo.toml").exists() { "Rust" } else { "C" };
        }
        for d in ["base", "src", "tests", "docs", "patches", "results", "history", "conversations"] {
            std::fs::create_dir_all(dir.join(d)).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        crate::diag::set_mode(&format!("{}/Lab", home()), 0o700);
        for (from, rel) in &files {
            std::fs::copy(from, dir.join("src").join(rel)).map_err(|e| e.to_string())?;
            make_writable(&dir.join("src").join(rel));
            std::fs::copy(from, dir.join("base").join(rel)).map_err(|e| e.to_string())?;
            set_readonly(&dir.join("base").join(rel));
        }
        if !template.is_empty() {
            copy_dir(&Path::new(TEMPLATES).join(template), &dir.join("src")).map_err(|e| e.to_string())?;
            // the template's DRIVER becomes the project's name
            let mut v = Vec::new();
            let p = Project { dir: dir.clone(), ..Default::default() };
            p.walk(&dir.join("src"), &mut v);
            for l in v {
                let f = dir.join(l.split('\t').next().unwrap_or(""));
                if let Ok(t) = std::fs::read_to_string(&f) {
                    let _ = std::fs::write(&f, t.replace("DRIVER", name));
                }
            }
        }
        let class = if !base.is_empty() { class_of(base) } else { "basic" };
        let prof = format!("{PROFILES}/{class}.toml");
        if Path::new(&prof).is_file() {
            let _ = std::fs::copy(&prof, dir.join("tests/profile.toml"));
        }
        let tm = rustica_ui::clock::local(rustica_ui::clock::now());
        let created = format!("{}-{:02}-{:02}", tm.year + 1900, tm.mon + 1, tm.mday);
        let toml = format!(
            "# A FoxLabs driver project (docs/LAB.md \"AI5\")\nname = {}\ndevice = {}\nbase = {}\ntemplate = {}\nlanguage = {}\nclass = {}\ngoal = {}\ncreated = {}\n",
            toml_str(name),
            toml_str(device),
            toml_str(base),
            toml_str(template),
            toml_str(lang),
            toml_str(class),
            toml_str(goal),
            toml_str(&created)
        );
        std::fs::write(dir.join("project.toml"), toml).map_err(|e| e.to_string())?;
        let mut hw = format!("# Hardware notes: {name}\n\nThe device: {}\n\n", if device.is_empty() { "(not chosen)" } else { device });
        if !device.is_empty() && !device.starts_with('-') {
            hw.push_str("```\n");
            hw.push_str(&crate::diag::run("/bin/hwinfo", &["--device", device]));
            hw.push_str("```\n\nReferences used (name each: datasheets, the Linux driver by name and version as a reference only):\n\n");
        }
        let _ = std::fs::write(dir.join("docs/hardware.md"), hw);
        Project::open(name)
    }

    pub fn open(name: &str) -> Result<Project, String> {
        if !valid_name(name) {
            return Err(format!("not a project's name: {name}"));
        }
        let dir = projects_dir().join(name);
        let t = std::fs::read_to_string(dir.join("project.toml")).map_err(|_| format!("no project {name} (lab project list)"))?;
        let v: toml::Table = t.parse().map_err(|e| format!("project.toml: {e}"))?;
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        Ok(Project { dir, name: s("name"), device: s("device"), base: s("base"), template: s("template"), language: s("language"), goal: s("goal"), created: s("created") })
    }

    pub fn toml(&self) -> String {
        std::fs::read_to_string(self.dir.join("project.toml")).unwrap_or_default()
    }

    /// A path the model named, inside the project, or why not; `write`:
    /// only under src/, tests/ or docs/, never through a link
    pub fn resolve(&self, rel: &str, write: bool) -> Result<PathBuf, String> {
        let rel = rel.trim().trim_start_matches("./");
        let p = Path::new(rel);
        if rel.is_empty() || p.is_absolute() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
            return Err(format!("{rel}: a path inside the project (like src/hda.c), without .. or a leading /"));
        }
        let first = p.components().next().map(|c| c.as_os_str().to_string_lossy().to_string()).unwrap_or_default();
        if write && !WRITABLE.contains(&first.as_str()) {
            return Err(format!("{rel}: changes go only in src/, tests/ or docs/"));
        }
        // no link on the way (a link could lead out)
        let mut cur = self.dir.clone();
        for c in p.components() {
            cur.push(c);
            if let Ok(m) = std::fs::symlink_metadata(&cur) {
                if m.file_type().is_symlink() {
                    return Err(format!("{rel}: a link; not followed"));
                }
            }
        }
        Ok(self.dir.join(p))
    }

    pub fn read_file(&self, rel: &str, from: usize, to: usize) -> Result<String, String> {
        let p = self.resolve(rel, false)?;
        let t = std::fs::read_to_string(&p).map_err(|e| format!("{rel}: {e}"))?;
        let lines: Vec<&str> = t.lines().collect();
        let from = from.max(1);
        let to = to.min(lines.len()).min(from + 999);
        if from > lines.len() {
            return Ok(format!("({rel} has {} lines)", lines.len()));
        }
        let mut out = String::new();
        for (k, l) in lines[from - 1..to].iter().enumerate() {
            out.push_str(&format!("{:5}  {l}\n", from + k));
        }
        if to < lines.len() || from > 1 {
            out.push_str(&format!("[lines {from}-{to} of {}]\n", lines.len()));
        }
        Ok(out)
    }

    fn walk(&self, dir: &Path, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut es: Vec<_> = rd.flatten().collect();
        es.sort_by_key(|e| e.file_name());
        for e in es {
            let p = e.path();
            let rel = p.strip_prefix(&self.dir).unwrap_or(&p).to_string_lossy().to_string();
            if rel.starts_with("conversations") || rel.starts_with("history") {
                continue;
            }
            match std::fs::symlink_metadata(&p) {
                Ok(m) if m.is_dir() => self.walk(&p, out),
                Ok(m) if m.is_file() => out.push(format!("{rel}\t{} bytes", m.len())),
                _ => {}
            }
        }
    }

    pub fn list_files(&self, rel: &str) -> Result<String, String> {
        let root = if rel.trim().is_empty() || rel.trim() == "." { self.dir.clone() } else { self.resolve(rel, false)? };
        let mut v = Vec::new();
        self.walk(&root, &mut v);
        Ok(if v.is_empty() { "(no files)".into() } else { v.join("\n") + "\n" })
    }

    pub fn search(&self, pattern: &str, rel: &str) -> Result<String, String> {
        let pat = pattern.to_lowercase();
        if pat.len() < 2 {
            return Err("give at least two letters to look for".into());
        }
        let root = if rel.trim().is_empty() { self.dir.clone() } else { self.resolve(rel, false)? };
        let mut files = Vec::new();
        if root.is_file() {
            files.push(root.strip_prefix(&self.dir).unwrap_or(&root).to_string_lossy().to_string());
        } else {
            let mut v = Vec::new();
            self.walk(&root, &mut v);
            files = v.into_iter().map(|l| l.split('\t').next().unwrap_or("").to_string()).collect();
        }
        let mut out = String::new();
        let mut n = 0;
        for f in files {
            for (k, l) in std::fs::read_to_string(self.dir.join(&f)).unwrap_or_default().lines().enumerate() {
                if l.to_lowercase().contains(&pat) {
                    n += 1;
                    if n <= 150 {
                        out.push_str(&format!("{f}:{}: {}\n", k + 1, l.trim()));
                    }
                }
            }
        }
        if n > 150 {
            out.push_str(&format!("[{} more: narrow the search]\n", n - 150));
        }
        Ok(if out.is_empty() { format!("nothing matches {pattern}") } else { out })
    }

    /// src/ against base/: a unified diff (also kept as patches/BASE.patch)
    pub fn diff_base(&self) -> String {
        let mut out = String::new();
        let mut names: Vec<String> = Vec::new();
        for d in ["base", "src"] {
            if let Ok(rd) = std::fs::read_dir(self.dir.join(d)) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().to_string();
                    if e.path().is_file() && !names.contains(&n) {
                        names.push(n);
                    }
                }
            }
        }
        names.sort();
        for n in names {
            let a = std::fs::read_to_string(self.dir.join("base").join(&n)).unwrap_or_default();
            let b = std::fs::read_to_string(self.dir.join("src").join(&n)).unwrap_or_default();
            if a != b {
                out.push_str(&unified(&a, &b, &format!("base/{n}"), &format!("src/{n}")));
            }
        }
        if !self.base.is_empty() {
            let _ = std::fs::write(self.dir.join(format!("patches/{}.patch", self.base)), &out);
        }
        if out.is_empty() {
            "src/ is the same as base/ (no changes yet)".into()
        } else {
            out
        }
    }

    /// A proposed change to one file (not yet made)
    pub fn propose_write(&self, rel: &str, content: &str) -> Result<Change, String> {
        let p = self.resolve(rel, true)?;
        let before = std::fs::read_to_string(&p).ok();
        if before.as_deref() == Some(content) {
            return Err(format!("{rel}: that is already its content"));
        }
        Ok(Change { path: rel.trim().trim_start_matches("./").to_string(), diff: unified(before.as_deref().unwrap_or(""), content, &format!("a/{rel}"), &format!("b/{rel}")), before, after: content.to_string() })
    }

    /// Replace `old` (which must occur exactly once) by `new` in a file
    pub fn propose_edit(&self, rel: &str, old: &str, new: &str) -> Result<Change, String> {
        let p = self.resolve(rel, true)?;
        let t = std::fs::read_to_string(&p).map_err(|e| format!("{rel}: {e}"))?;
        if old.is_empty() {
            return Err("old_text is empty: quote the text to replace".into());
        }
        match t.matches(old).count() {
            0 => return Err(format!("{rel}: old_text is not in the file (read it again: it must match exactly, spaces included)")),
            1 => {}
            n => return Err(format!("{rel}: old_text occurs {n} times; quote more around it so it is unique")),
        }
        self.propose_write(rel, &t.replacen(old, new, 1))
    }

    fn next_entry(&self) -> u32 {
        std::fs::read_dir(self.dir.join("history"))
            .map(|r| r.flatten().filter_map(|e| e.file_name().to_string_lossy().get(..4).and_then(|x| x.parse::<u32>().ok())).max().unwrap_or(0))
            .unwrap_or(0)
            + 1
    }

    /// Record a proposal and the user's answer; make it if accepted
    pub fn decide(&self, c: &Change, tool: &str, reason: &str, accepted: bool, note: &str) -> Result<u32, String> {
        let n = self.next_entry();
        let tm = rustica_ui::clock::local(rustica_ui::clock::now());
        let e = serde_json::json!({
            "n": n, "time": format!("{}-{:02}-{:02} {:02}:{:02}:{:02}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min, tm.sec),
            "tool": tool, "path": c.path, "reason": reason, "accepted": accepted, "note": note,
            "diff": c.diff, "before": c.before, "after": if accepted { Some(&c.after) } else { None },
        });
        std::fs::write(self.dir.join(format!("history/{n:04}-{}.json", if accepted { "accepted" } else { "rejected" })), serde_json::to_string_pretty(&e).unwrap_or_default()).map_err(|e| e.to_string())?;
        if accepted {
            let p = self.resolve(&c.path, true)?;
            if let Some(d) = p.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            make_writable(&p);
            std::fs::write(&p, &c.after).map_err(|e| format!("{}: {e}", c.path))?;
        }
        Ok(n)
    }

    /// The history: (number, accepted, tool, path, reason), oldest first
    pub fn history(&self) -> Vec<(u32, String, String, String, String)> {
        let mut v: Vec<(u32, String, String, String, String)> = std::fs::read_dir(self.dir.join("history"))
            .map(|r| {
                r.flatten()
                    .filter_map(|e| {
                        let t = std::fs::read_to_string(e.path()).ok()?;
                        let j: serde_json::Value = serde_json::from_str(&t).ok()?;
                        let state = if j["tool"] == "undo" { "undone".to_string() } else if j["accepted"] == true { "accepted".to_string() } else { "rejected".to_string() };
                        Some((j["n"].as_u64()? as u32, state, j["tool"].as_str()?.to_string(), j["path"].as_str()?.to_string(), j["reason"].as_str().unwrap_or("").to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        v.sort_by_key(|x| x.0);
        v
    }

    /// Undo the last accepted change not undone yet: its file as it was before
    pub fn undo(&self) -> Result<String, String> {
        let mut entries: Vec<serde_json::Value> = std::fs::read_dir(self.dir.join("history"))
            .map(|r| r.flatten().filter_map(|e| serde_json::from_str(&std::fs::read_to_string(e.path()).ok()?).ok()).collect())
            .unwrap_or_default();
        entries.sort_by_key(|j| j["n"].as_u64().unwrap_or(0));
        let undone: Vec<u64> = entries.iter().filter(|j| j["tool"] == "undo").filter_map(|j| j["undoes"].as_u64()).collect();
        let Some(last) = entries.iter().rev().find(|j| j["accepted"] == true && j["tool"] != "undo" && !undone.contains(&j["n"].as_u64().unwrap_or(0))) else {
            return Err("nothing to undo".into());
        };
        let path = last["path"].as_str().unwrap_or("").to_string();
        let p = self.resolve(&path, true)?;
        let now = std::fs::read_to_string(&p).unwrap_or_default();
        make_writable(&p);
        match last["before"].as_str() {
            Some(b) => std::fs::write(&p, b).map_err(|e| e.to_string())?,
            None => std::fs::remove_file(&p).map_err(|e| e.to_string())?,
        }
        let n = self.next_entry();
        let e = serde_json::json!({"n": n, "tool": "undo", "undoes": last["n"], "path": path, "accepted": true, "reason": format!("undo of change {}", last["n"]),
            "diff": unified(&now, last["before"].as_str().unwrap_or(""), &format!("a/{path}"), &format!("b/{path}"))});
        let _ = std::fs::write(self.dir.join(format!("history/{n:04}-undo.json")), serde_json::to_string_pretty(&e).unwrap_or_default());
        Ok(format!("change {} undone ({path})", last["n"]))
    }
}

#[derive(Clone, Debug)]
pub struct Change {
    pub path: String,
    pub before: Option<String>,
    pub after: String,
    pub diff: String,
}

/// A unified diff of two texts, three lines of context
pub fn unified(a: &str, b: &str, na: &str, nb: &str) -> String {
    let x: Vec<&str> = a.lines().collect();
    let y: Vec<&str> = b.lines().collect();
    // the common start and end, then a longest common subsequence of the middle
    let mut pre = 0;
    while pre < x.len() && pre < y.len() && x[pre] == y[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < x.len() - pre && suf < y.len() - pre && x[x.len() - 1 - suf] == y[y.len() - 1 - suf] {
        suf += 1;
    }
    let (xm, ym) = (&x[pre..x.len() - suf], &y[pre..y.len() - suf]);
    // ops over the whole: ' ' same, '-' only a, '+' only b
    let mut ops: Vec<(char, usize, usize)> = (0..pre).map(|k| (' ', k, k)).collect();
    if xm.len() * ym.len() > 4_000_000 {
        // too large to align: all of a's middle out, all of b's in
        ops.extend((0..xm.len()).map(|k| ('-', pre + k, 0)));
        ops.extend((0..ym.len()).map(|k| ('+', 0, pre + k)));
    } else {
        let (n, m) = (xm.len(), ym.len());
        let mut l = vec![0u32; (n + 1) * (m + 1)];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                l[i * (m + 1) + j] = if xm[i] == ym[j] { l[(i + 1) * (m + 1) + j + 1] + 1 } else { l[(i + 1) * (m + 1) + j].max(l[i * (m + 1) + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && xm[i] == ym[j] {
                ops.push((' ', pre + i, pre + j));
                i += 1;
                j += 1;
            } else if i < n && (j == m || l[(i + 1) * (m + 1) + j] >= l[i * (m + 1) + j + 1]) {
                // what goes, before what comes (as diff -u shows it)
                ops.push(('-', pre + i, 0));
                i += 1;
            } else {
                ops.push(('+', 0, pre + j));
                j += 1;
            }
        }
    }
    ops.extend((0..suf).map(|k| (' ', x.len() - suf + k, y.len() - suf + k)));
    // hunks: changes with three lines around them
    let changed: Vec<usize> = ops.iter().enumerate().filter(|(_, o)| o.0 != ' ').map(|(k, _)| k).collect();
    if changed.is_empty() {
        return String::new();
    }
    let mut out = format!("--- {na}\n+++ {nb}\n");
    let mut k = 0;
    while k < changed.len() {
        let start = changed[k].saturating_sub(3);
        let mut end = changed[k] + 3;
        while k + 1 < changed.len() && changed[k + 1] <= end + 3 {
            k += 1;
            end = changed[k] + 3;
        }
        let end = end.min(ops.len() - 1);
        let h = &ops[start..=end];
        let a0 = h.iter().find(|o| o.0 != '+').map(|o| o.1 + 1).unwrap_or(0);
        let b0 = h.iter().find(|o| o.0 != '-').map(|o| o.2 + 1).unwrap_or(0);
        let ac = h.iter().filter(|o| o.0 != '+').count();
        let bc = h.iter().filter(|o| o.0 != '-').count();
        out.push_str(&format!("@@ -{},{ac} +{},{bc} @@\n", if ac == 0 { a0.saturating_sub(1) } else { a0 }, if bc == 0 { b0.saturating_sub(1) } else { b0 }));
        for o in h {
            match o.0 {
                ' ' => out.push_str(&format!(" {}\n", x[o.1])),
                '-' => out.push_str(&format!("-{}\n", x[o.1])),
                _ => out.push_str(&format!("+{}\n", y[o.2])),
            }
        }
        k += 1;
    }
    out
}

// ---- test profiles ----

/// The programs a profile's `command` step may run (AI7's test manager
/// runs them in a Lab session; a profile is the project's, so the model
/// may write it: it cannot add a program to this list)
pub const PROFILE_COMMANDS: [&str; 14] = ["ping", "nettest", "curl", "ip", "soundctl", "edutest", "lsusb", "lspci", "hwinfo", "devctl", "lsblk", "blkid", "sha256sum", "sleep"];
pub const STEP_KINDS: [&str; 5] = ["status", "line", "command", "ask", "watch"];

/// "10s", "5m", "1h" in seconds
pub fn duration(s: &str) -> Option<u64> {
    let s = s.trim();
    let (n, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
    let n: u64 = n.parse().ok()?;
    match unit {
        "s" | "" => Some(n),
        "m" | "min" => Some(n * 60),
        "h" => Some(n * 3600),
        _ => None,
    }
}

/// Check a profile: a list of problems (empty: it is good) and a summary
pub fn check_profile(text: &str) -> (Vec<String>, String) {
    let mut bad = Vec::new();
    let v: toml::Table = match text.parse() {
        Ok(v) => v,
        Err(e) => return (vec![format!("not TOML: {e}")], String::new()),
    };
    let s = |t: &toml::Table, k: &str| t.get(k).and_then(|x| x.as_str()).map(String::from);
    let class = s(&v, "class").unwrap_or_default();
    if !["network", "audio", "usb", "storage", "basic"].contains(&class.as_str()) {
        bad.push(format!("class: network, audio, usb, storage or basic (not \"{class}\")"));
    }
    if let Some(t) = s(&v, "time_limit") {
        if duration(&t).is_none_or(|d| d == 0 || d > 4 * 3600) {
            bad.push(format!("time_limit: a duration up to 4h, like 15m (not \"{t}\")"));
        }
    } else {
        bad.push("time_limit is missing (like 15m)".into());
    }
    for k in ["max_interrupts_per_second", "max_dma_kib"] {
        if let Some(x) = v.get(k) {
            if x.as_integer().is_none_or(|n| n <= 0) {
                bad.push(format!("{k}: a whole number above 0 (not {x})"));
            }
        }
    }
    let steps = v.get("step").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    if steps.is_empty() {
        bad.push("no [[step]]".into());
    }
    let mut ids = Vec::new();
    let mut people = 0;
    for (k, st) in steps.iter().enumerate() {
        let Some(t) = st.as_table() else {
            bad.push(format!("step {}: not a table", k + 1));
            continue;
        };
        let id = s(t, "id").unwrap_or_default();
        let at = format!("step {} ({})", k + 1, if id.is_empty() { "no id" } else { &id });
        if id.is_empty() || ids.contains(&id) {
            bad.push(format!("{at}: each step needs an id of its own"));
        }
        ids.push(id.clone());
        if s(t, "name").is_none() {
            bad.push(format!("{at}: name is missing"));
        }
        let kind = s(t, "kind").unwrap_or_default();
        if !STEP_KINDS.contains(&kind.as_str()) {
            bad.push(format!("{at}: kind is one of {}", STEP_KINDS.join(", ")));
        }
        for key in ["within", "duration"] {
            if let Some(d) = s(t, key) {
                if duration(&d).is_none() {
                    bad.push(format!("{at}: {key} \"{d}\" is not a duration"));
                }
            }
        }
        // every command a step runs: one of the test commands, nothing more
        for key in ["run", "before"] {
            if let Some(r) = s(t, key) {
                let prog = r.split_whitespace().next().unwrap_or("");
                if !PROFILE_COMMANDS.contains(&prog) {
                    bad.push(format!("{at}: {key}: {prog} is not one of the test commands ({})", PROFILE_COMMANDS.join(" ")));
                }
                if r.contains(['|', ';', '&', '>', '<', '`', '$', '\n']) {
                    bad.push(format!("{at}: {key} is one command, without | ; & > < ` $"));
                }
            }
        }
        match kind.as_str() {
            "status" | "line" => {
                if s(t, "pattern").is_none() {
                    bad.push(format!("{at}: a {kind} step needs a pattern"));
                }
            }
            "command" => {
                if s(t, "run").is_none() {
                    bad.push(format!("{at}: a command step needs run"));
                }
            }
            "ask" => {
                people += 1;
                if s(t, "question").is_none() {
                    bad.push(format!("{at}: an ask step needs a question"));
                }
            }
            "watch" => {
                if s(t, "duration").is_none() {
                    bad.push(format!("{at}: a watch step needs a duration"));
                }
            }
            _ => {}
        }
    }
    let summary = format!("{class}: {} steps ({people} asking a person), at most {}", steps.len(), s(&v, "time_limit").unwrap_or_default());
    (bad, summary)
}

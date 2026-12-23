// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! App packages (FoxDen step FD1, FOXDEN.md): `Kind: app` in the control
//! file. An app is kept apart from the system: everything it has is in
//! /apps/ID/ (ID its package name, reverse DNS: org.rustica.calculator),
//! described by /apps/ID/manifest, in the control file's format:
//!
//!   Id: org.rustica.example        the package's name
//!   Name: Example                  what the launcher shows
//!   Summary: an example app        one line
//!   Exec: bin/example ARG...       relative to /apps/ID
//!   Icon: icon.png                 optional, relative to /apps/ID
//!   Categories: Utility Graphics   optional
//!   Permissions: network files:documents   optional (FD2 applies them)
//!   Screenshots: shots/1.png ...   optional, relative to /apps/ID (FoxDen
//!                                  shows them: step FD5)
//!   Platform: 1                    the platform level it is made for
//!   Developer: io.github.alice      optional (FoxDen step FD7a): who
//!                                  makes it; the app's ID is under it
//!   Developer-Name: Alice           optional, with Developer
//!   Source: https://...            optional: where its source is
//!
//! A web app (`Kind: webapp`, docs/WEBAPPS.md) is a site the browser
//! shows in a window of its own: no program, its folder holds `webapp`
//! (the site's addresses, see WebApp), its icon, an optional bridge
//! script and screenshots. rpg build writes its manifest from `webapp`
//! (Kind: webapp, no Exec), so the launcher, the panel and FoxDen list it
//! as any app; `appctl run ID` starts the browser's app window for it.
//!
//! An installed app's update must come from the same Developer (none
//! stays none): an app's ID cannot pass to someone else.
//!
//! `rpg build DIR` makes one from DIR/RPG/control (Kind: app) and the
//! rest of DIR as the app's folder. rpg refuses an app with anything
//! outside its folder, scripts (they would run as root), set-user or
//! set-group bits, links that leave its folder, relations to other
//! packages (apps are self-contained), or a platform level this system
//! does not have. The users' data for it is in ~/.local/share/apps/ID,
//! ~/.config/apps/ID and ~/.cache/apps/ID (`rpg remove --purge` removes
//! them).

use crate::control::Control;
use crate::pkg::{FType, Package};

/// The platform level this system offers (FOXDEN.md: the C library's and
/// the toolkit's interfaces, the services an app may use)
pub const PLATFORM: u32 = 1;

/// What an app may ask for (FOXDEN.md, "Permissions")
pub const PERMISSIONS: [&str; 13] = [
    "network",
    "files:documents",
    "files:pictures",
    "files:music",
    "files:videos",
    "files:downloads",
    "files:home",
    "removable",
    "audio",
    "camera",
    "location",
    "system",
    // FoxLabs' assistant for apps: /svc/lab-app (AI4, 2026-12-22)
    "lab",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub exec: String,
    pub icon: Option<String>,
    pub categories: Vec<String>,
    pub permissions: Vec<String>,
    pub screenshots: Vec<String>,
    pub platform: u32,
    pub developer: Option<String>,
    pub developer_name: Option<String>,
    pub source: Option<String>,
    /// A web app (Kind: webapp in the manifest): no Exec
    pub webapp: bool,
}

/// The app's folder
pub fn dir(id: &str) -> String {
    format!("/apps/{id}")
}

/// Reverse DNS: two or more parts of a-z, 0-9 and -, each starting with
/// a letter or digit
pub fn valid_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('.').collect();
    parts.len() >= 2
        && id.len() <= 128
        && parts.iter().all(|p| !p.is_empty() && p.as_bytes()[0].is_ascii_alphanumeric() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
}

/// A path inside the app's folder, given relative to it: no "..", no
/// leading "/"
fn inside(rel: &str) -> bool {
    !rel.is_empty() && !rel.starts_with('/') && rel.split('/').all(|c| !c.is_empty() && c != "." && c != "..")
}

pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let c = Control::parse(text).map_err(|e| format!("the manifest: {e}"))?;
    let need = |k: &str| c.get(k).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string).ok_or(format!("the manifest has no {k}"));
    let words = |k: &str| c.get(k).map(|v| v.split_whitespace().map(str::to_string).collect()).unwrap_or_default();
    let platform = need("Platform")?;
    let webapp = c.get("Kind").map(str::trim) == Some("webapp");
    let opt = |k: &str| c.get(k).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    Ok(Manifest {
        id: need("Id")?,
        name: need("Name")?,
        summary: need("Summary")?,
        exec: if webapp { String::new() } else { need("Exec")? },
        icon: c.get("Icon").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()),
        categories: words("Categories"),
        permissions: words("Permissions"),
        screenshots: words("Screenshots"),
        platform: platform.parse().map_err(|_| format!("Platform {platform}: a number (this system has {PLATFORM})"))?,
        developer: opt("Developer"),
        developer_name: opt("Developer-Name"),
        source: opt("Source"),
        webapp,
    })
}

/// The checks an app package must pass (rpg build and rpg install)
pub fn check(p: &Package) -> Result<Manifest, String> {
    let id = p.control.name();
    if !valid_id(id) {
        return Err(format!("{id}: an app's name is its ID, reverse DNS (org.rustica.example)"));
    }
    for f in ["Depends", "Pre-Depends", "Conflicts", "Breaks", "Provides", "Replaces"] {
        if p.control.get(f).is_some() {
            return Err(format!("{f}: an app is self-contained (no relations to other packages)"));
        }
    }
    if p.postinst.is_some() || p.prerm.is_some() || p.postrm.is_some() {
        return Err("an app has no scripts (they would run as root)".into());
    }
    let root = dir(id);
    let mut has_root = false;
    for f in &p.files {
        if f.path == "/apps" && f.typ == FType::Dir {
            continue;
        }
        if f.path == root {
            has_root = f.typ == FType::Dir;
            continue;
        }
        let Some(rel) = f.path.strip_prefix(&format!("{root}/")) else {
            return Err(format!("{}: outside the app's folder {root}", f.path));
        };
        if f.mode & 0o6000 != 0 {
            return Err(format!("{}: set-user or set-group bits in an app", f.path));
        }
        if f.typ == FType::Link {
            // Relative and inside: from the link's folder
            let base: Vec<&str> = rel.split('/').collect();
            let mut at: Vec<&str> = base[..base.len() - 1].to_vec();
            if f.hash.starts_with('/') {
                return Err(format!("{} -> {}: a link that leaves the app's folder", f.path, f.hash));
            }
            for c in f.hash.split('/') {
                match c {
                    "" | "." => {}
                    ".." => {
                        if at.pop().is_none() {
                            return Err(format!("{} -> {}: a link that leaves the app's folder", f.path, f.hash));
                        }
                    }
                    c => at.push(c),
                }
            }
        }
    }
    if !has_root {
        return Err(format!("no {root} in the package"));
    }
    if p.control.kind() == "webapp" {
        return check_webapp(p, &root);
    }
    let text = p.data.get(&format!("{root}/manifest")).ok_or(format!("no {root}/manifest"))?;
    let m = parse_manifest(&String::from_utf8_lossy(text))?;
    if m.id != id {
        return Err(format!("the manifest's Id {} is not the package's name {id}", m.id));
    }
    if m.platform == 0 || m.platform > PLATFORM {
        return Err(format!("made for platform {}; this system has platform {PLATFORM} (a newer Rustica runs it)", m.platform));
    }
    let prog = m.exec.split_whitespace().next().unwrap_or("");
    let exe = p.files.iter().find(|f| inside(prog) && f.path == format!("{root}/{prog}") && f.typ == FType::File);
    match exe {
        Some(f) if f.mode & 0o111 != 0 => {}
        Some(_) => return Err(format!("Exec {prog}: not executable")),
        None => return Err(format!("Exec {prog}: not a file in the app's folder")),
    }
    if let Some(i) = &m.icon {
        if !inside(i) || !p.files.iter().any(|f| f.path == format!("{root}/{i}") && f.typ == FType::File) {
            return Err(format!("Icon {i}: not a file in the app's folder"));
        }
    }
    for s in &m.screenshots {
        if !inside(s) || !p.files.iter().any(|f| f.path == format!("{root}/{s}") && f.typ == FType::File) {
            return Err(format!("Screenshots {s}: not a file in the app's folder"));
        }
    }
    if let Some(bad) = m.permissions.iter().find(|x| !PERMISSIONS.contains(&x.as_str())) {
        return Err(format!("Permissions: {bad}? (known: {})", PERMISSIONS.join(" ")));
    }
    // FoxDen step FD7a: the app's ID is under its developer's
    match &m.developer {
        Some(d) if !valid_id(d) => return Err(format!("Developer {d}: reverse DNS (io.github.alice)")),
        Some(d) if !id.starts_with(&format!("{d}.")) => return Err(format!("Developer {d}: the app's ID {id} is not under it ({d}.NAME)")),
        None if m.developer_name.is_some() => return Err("Developer-Name without Developer".into()),
        _ => {}
    }
    if let Some(s) = &m.source {
        if !s.starts_with("https://") || s.contains(char::is_whitespace) {
            return Err(format!("Source {s}: an https:// address"));
        }
    }
    Ok(m)
}

// ---- web apps (docs/WEBAPPS.md) ----

/// A web app's `webapp` file (the control file's format)
#[derive(Debug, Clone, PartialEq)]
pub struct WebApp {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub version: String,
    /// The first page (https://, inside the Scope)
    pub start: String,
    /// The addresses that stay in the app's window: prefixes, each
    /// https://HOST/...
    pub scope: Vec<String>,
    /// Sign-in providers' addresses, which stay in the window too
    pub sign_in: Vec<String>,
    /// #RRGGBB: the window's toolbar
    pub theme: Option<String>,
    pub icon: String,
    pub categories: Vec<String>,
    pub ua_append: Option<String>,
    /// A script for the app's own pages (at most 64 KiB)
    pub bridge: Option<String>,
    pub size: Option<(u32, u32)>,
    pub min_size: Option<(u32, u32)>,
    pub screenshots: Vec<String>,
    pub developer: Option<String>,
    pub developer_name: Option<String>,
    pub homepage: Option<String>,
    pub support: Option<String>,
}

/// The largest bridge script (WEBAPPS.md, FoxDen's checks)
pub const BRIDGE_MAX: usize = 64 * 1024;

/// An https:// prefix: a host of a-z, 0-9, . - and an optional :port,
/// then a path ending in /
fn https_prefix(u: &str) -> bool {
    let Some(rest) = u.strip_prefix("https://") else { return false };
    let (host, path) = rest.split_once('/').map(|(h, p)| (h, p)).unwrap_or((rest, ""));
    let host_ok = !host.is_empty() && host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-' || b == b':');
    host_ok && rest.contains('/') && (path.is_empty() || path.ends_with('/')) && u.bytes().all(|b| b > b' ' && b < 0x7f)
}

/// An https:// address (any path)
fn https_url(u: &str) -> bool {
    let Some(rest) = u.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty() && host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-' || b == b':') && u.bytes().all(|b| b > b' ' && b < 0x7f)
}

fn size_of(v: &str, k: &str) -> Result<(u32, u32), String> {
    let bad = || format!("{k} {v}: WIDTHxHEIGHT, each 200 to 8000");
    let (w, h) = v.split_once('x').ok_or_else(bad)?;
    let (w, h): (u32, u32) = (w.trim().parse().map_err(|_| bad())?, h.trim().parse().map_err(|_| bad())?);
    if !(200..=8000).contains(&w) || !(200..=8000).contains(&h) {
        return Err(bad());
    }
    Ok((w, h))
}

pub fn parse_webapp(text: &str) -> Result<WebApp, String> {
    let c = Control::parse(text).map_err(|e| format!("webapp: {e}"))?;
    let opt = |k: &str| c.get(k).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let need = |k: &str| opt(k).ok_or(format!("webapp has no {k}"));
    let words = |k: &str| c.get(k).map(|v| v.split_whitespace().map(str::to_string).collect()).unwrap_or_default();
    let w = WebApp {
        id: need("Id")?,
        name: need("Name")?,
        summary: need("Summary")?,
        version: need("Version")?,
        start: need("Start-URL")?,
        scope: words("Scope"),
        sign_in: words("Sign-In"),
        theme: opt("Theme-Color"),
        icon: need("Icon")?,
        categories: words("Categories"),
        ua_append: opt("User-Agent-Append"),
        bridge: opt("Bridge"),
        size: opt("Window-Size").map(|v| size_of(&v, "Window-Size")).transpose()?,
        min_size: opt("Window-Min-Size").map(|v| size_of(&v, "Window-Min-Size")).transpose()?,
        screenshots: words("Screenshots"),
        developer: opt("Developer"),
        developer_name: opt("Developer-Name"),
        homepage: opt("Homepage"),
        support: opt("Support"),
    };
    if w.name.chars().count() > 60 || w.name.contains(['\n', '\t']) {
        return Err("Name: one line, at most 60 characters".into());
    }
    if w.scope.is_empty() {
        return Err("webapp has no Scope (the addresses that stay in its window)".into());
    }
    if let Some(bad) = w.scope.iter().chain(&w.sign_in).find(|p| !https_prefix(p)) {
        return Err(format!("{bad}: Scope and Sign-In are https:// addresses ending in / (https://example.com/)"));
    }
    if !https_url(&w.start) {
        return Err(format!("Start-URL {}: an https:// address", w.start));
    }
    if !w.scope.iter().any(|p| w.start.starts_with(p.as_str())) {
        return Err(format!("Start-URL {}: not inside the Scope", w.start));
    }
    if let Some(t) = &w.theme {
        if t.len() != 7 || !t.starts_with('#') || !t[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("Theme-Color {t}: #RRGGBB"));
        }
    }
    if let Some(u) = &w.ua_append {
        if u.len() > 64 || !u.bytes().all(|b| (b' '..0x7f).contains(&b)) {
            return Err(format!("User-Agent-Append {u}: at most 64 printable ASCII characters"));
        }
    }
    if let (Some(s), Some(m)) = (w.size, w.min_size) {
        if s.0 < m.0 || s.1 < m.1 {
            return Err("Window-Size is smaller than Window-Min-Size".into());
        }
    }
    for (k, v) in [("Homepage", &w.homepage), ("Support", &w.support)] {
        if let Some(u) = v {
            if !https_url(u) {
                return Err(format!("{k} {u}: an https:// address"));
            }
        }
    }
    Ok(w)
}

/// The manifest rpg build writes for a web app (from its webapp file)
pub fn webapp_manifest(w: &WebApp) -> String {
    let mut m = format!("Id: {}\nName: {}\nSummary: {}\nKind: webapp\nIcon: {}\n", w.id, w.name, w.summary, w.icon);
    if !w.categories.is_empty() {
        m.push_str(&format!("Categories: {}\n", w.categories.join(" ")));
    }
    if !w.screenshots.is_empty() {
        m.push_str(&format!("Screenshots: {}\n", w.screenshots.join(" ")));
    }
    m.push_str(&format!("Platform: {PLATFORM}\n"));
    if let Some(d) = &w.developer {
        m.push_str(&format!("Developer: {d}\n"));
    }
    if let Some(d) = &w.developer_name {
        m.push_str(&format!("Developer-Name: {d}\n"));
    }
    m
}

/// A web app package: Architecture all; in its folder only the manifest
/// (the one rpg build writes), webapp, its icon, its bridge and its
/// screenshots, plain files, none executable
fn check_webapp(p: &Package, root: &str) -> Result<Manifest, String> {
    let id = p.control.name();
    if p.control.arch() != "all" {
        return Err(format!("Architecture {}: a web app is all (the same on every machine)", p.control.arch()));
    }
    let text = p.data.get(&format!("{root}/webapp")).ok_or(format!("no {root}/webapp"))?;
    let w = parse_webapp(&String::from_utf8_lossy(text))?;
    if w.id != id {
        return Err(format!("webapp's Id {} is not the package's name {id}", w.id));
    }
    let mut allowed: Vec<String> = vec!["manifest".into(), "webapp".into(), w.icon.clone()];
    allowed.extend(w.bridge.iter().cloned());
    allowed.extend(w.screenshots.iter().cloned());
    for a in &allowed {
        if !inside(a) {
            return Err(format!("{a}: not inside the web app's folder"));
        }
        if !p.files.iter().any(|f| f.path == format!("{root}/{a}") && f.typ == FType::File) {
            return Err(format!("{a}: not a file in the web app's folder"));
        }
    }
    for f in &p.files {
        let Some(rel) = f.path.strip_prefix(&format!("{root}/")) else { continue };
        match f.typ {
            FType::Link => return Err(format!("{}: a web app has no links", f.path)),
            FType::File if f.mode & 0o111 != 0 => return Err(format!("{}: a web app has no programs (an executable file)", f.path)),
            FType::File if !allowed.iter().any(|a| a == rel) => {
                return Err(format!("{}: a web app holds webapp, its icon, its bridge and screenshots only", f.path));
            }
            // a folder only on the way to an allowed file
            FType::Dir if !allowed.iter().any(|a| a.starts_with(&format!("{rel}/"))) => return Err(format!("{}: a folder with nothing of the web app's", f.path)),
            _ => {}
        }
    }
    if let Some(b) = &w.bridge {
        let n = p.data.get(&format!("{root}/{b}")).map(|d| d.len()).unwrap_or(0);
        if n > BRIDGE_MAX {
            return Err(format!("Bridge {b}: {n} bytes, at most {BRIDGE_MAX}"));
        }
    }
    let text = p.data.get(&format!("{root}/manifest")).ok_or(format!("no {root}/manifest (rpg build writes it from webapp)"))?;
    let text = String::from_utf8_lossy(text);
    if text != webapp_manifest(&w) {
        return Err(format!("{root}/manifest is not the one webapp gives (rpg build writes it; a web app's folder has none of its own)"));
    }
    let m = parse_manifest(&text)?;
    match &m.developer {
        Some(d) if !valid_id(d) => return Err(format!("Developer {d}: reverse DNS (io.github.alice)")),
        Some(d) if !id.starts_with(&format!("{d}.")) => return Err(format!("Developer {d}: the web app's ID {id} is not under it ({d}.NAME)")),
        None if m.developer_name.is_some() => return Err("Developer-Name without Developer".into()),
        _ => {}
    }
    Ok(m)
}

/// An update of an installed app must be from the same developer (FoxDen
/// step FD7a): the installed manifest's Developer against the new one's
pub fn same_developer(installed: &Manifest, new: &Manifest) -> Result<(), String> {
    if installed.developer != new.developer {
        let who = |d: &Option<String>| d.clone().unwrap_or_else(|| "no developer".into());
        return Err(format!(
            "{}: the installed app is {}'s, this one {}'s: an app does not pass to another developer (remove it first to install the other)",
            new.id,
            who(&installed.developer),
            who(&new.developer)
        ));
    }
    Ok(())
}

/// The users' data folders for an app (for --purge), as absolute paths
pub fn data_dirs(homes: &[String], id: &str) -> Vec<String> {
    let mut v = Vec::new();
    for h in homes {
        for sub in [".local/share/apps", ".config/apps", ".cache/apps"] {
            v.push(format!("{}/{sub}/{id}", h.trim_end_matches('/')));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::{self, Entry, Kind};
    use crate::pkg::{files_text, sha256_hex, FileEntry};

    const MANIFEST: &str = "Id: org.rustica.example\nName: Example\nSummary: an example\nExec: bin/example -a\nPermissions: network\nPlatform: 1\n";

    fn pkg(control: &str, files: Vec<(&str, FType, u32, Vec<u8>)>, script: bool) -> Result<Package, String> {
        let mut list = Vec::new();
        let mut entries = vec![Entry { path: "control".into(), mode: 0o644, kind: Kind::File(control.as_bytes().to_vec()) }];
        let mut data = Vec::new();
        for (p, t, mode, d) in &files {
            let hash = match t {
                FType::File => sha256_hex(d),
                FType::Link => String::from_utf8(d.clone()).unwrap(),
                FType::Dir => String::new(),
            };
            list.push(FileEntry { typ: *t, mode: *mode, uid: 0, gid: 0, hash: hash.clone(), conf: false, path: p.to_string() });
            let kind = match t {
                FType::File => Kind::File(d.clone()),
                FType::Link => Kind::Symlink(hash),
                FType::Dir => Kind::Dir,
            };
            data.push(Entry { path: format!("data{p}"), mode: *mode, kind });
        }
        entries.push(Entry { path: "files".into(), mode: 0o644, kind: Kind::File(files_text(&list).into_bytes()) });
        if script {
            entries.push(Entry { path: "scripts/postinst".into(), mode: 0o755, kind: Kind::File(b"true".to_vec()) });
        }
        entries.extend(data);
        Package::read(&archive::write(&entries))
    }

    const CONTROL: &str = "Package: org.rustica.example\nVersion: 1.0\nArchitecture: all\nKind: app\nDescription: an example\n";

    fn good(extra: Vec<(&'static str, FType, u32, Vec<u8>)>) -> Vec<(&'static str, FType, u32, Vec<u8>)> {
        let mut v = vec![
            ("/apps", FType::Dir, 0o755, vec![]),
            ("/apps/org.rustica.example", FType::Dir, 0o755, vec![]),
            ("/apps/org.rustica.example/bin", FType::Dir, 0o755, vec![]),
            ("/apps/org.rustica.example/bin/example", FType::File, 0o755, b"\x7fELF".to_vec()),
            ("/apps/org.rustica.example/manifest", FType::File, 0o644, MANIFEST.as_bytes().to_vec()),
        ];
        v.extend(extra);
        v
    }

    #[test]
    fn a_good_app() {
        let p = pkg(CONTROL, good(vec![("/apps/org.rustica.example/lib", FType::Link, 0o777, b"bin".to_vec())]), false).unwrap();
        let m = check(&p).unwrap();
        assert_eq!(m.name, "Example");
        assert_eq!(m.permissions, vec!["network"]);
    }

    #[test]
    fn refused() {
        let cases: Vec<(String, Vec<(&'static str, FType, u32, Vec<u8>)>, bool, &str)> = vec![
            (CONTROL.into(), good(vec![("/etc", FType::Dir, 0o755, vec![]), ("/etc/x", FType::File, 0o644, b"x".to_vec())]), false, "outside the app's folder"),
            (CONTROL.into(), good(vec![]), true, "no scripts"),
            (CONTROL.into(), good(vec![("/apps/org.rustica.example/su", FType::File, 0o4755, b"x".to_vec())]), false, "set-user"),
            (CONTROL.into(), good(vec![("/apps/org.rustica.example/l", FType::Link, 0o777, b"/etc/shadow".to_vec())]), false, "leaves"),
            (CONTROL.into(), good(vec![("/apps/org.rustica.example/bin/l", FType::Link, 0o777, b"../../x".to_vec())]), false, "leaves"),
            (CONTROL.replace("Kind: app\n", "Kind: app\nDepends: libc\n"), good(vec![]), false, "self-contained"),
            (CONTROL.replace("org.rustica.example", "example"), good(vec![]), false, "reverse DNS"),
        ];
        for (c, files, script, want) in cases {
            let e = pkg(&c, files, script).and_then(|p| check(&p).map(|_| ())).unwrap_err();
            assert!(e.contains(want), "{e:?} should say {want:?}");
        }
        // The manifest itself
        for (m, want) in [
            (MANIFEST.replace("Platform: 1", "Platform: 2"), "platform 2"),
            (MANIFEST.replace("Id: org.rustica.example", "Id: org.other.app"), "not the package's name"),
            (MANIFEST.replace("Exec: bin/example -a", "Exec: bin/nothere"), "not a file"),
            (MANIFEST.replace("Exec: bin/example -a", "Exec: ../../bin/shell"), "not a file"),
            (MANIFEST.replace("Permissions: network", "Permissions: root"), "Permissions: root?"),
        ] {
            let mut files = good(vec![]);
            files[4].3 = m.into_bytes();
            let e = check(&pkg(CONTROL, files, false).unwrap()).unwrap_err();
            assert!(e.contains(want), "{e:?} should say {want:?}");
        }
        let mut files = good(vec![]);
        files[3].2 = 0o644;
        assert!(check(&pkg(CONTROL, files, false).unwrap()).unwrap_err().contains("not executable"));
    }

    #[test]
    fn ids() {
        assert!(valid_id("org.rustica.calculator"));
        assert!(valid_id("com.example-co.app2"));
        assert!(!valid_id("calculator"));
        assert!(!valid_id("org..x"));
        assert!(!valid_id("org.Rustica.x"));
        assert!(!valid_id("org.rustica.x+y"));
    }
    const WCONTROL: &str = "Package: com.example.site\nVersion: 1.0-1\nArchitecture: all\nKind: webapp\nDescription: a site\n";
    const WEBAPP: &str = "Id: com.example.site\nName: Site\nSummary: a site\nVersion: 1.0\nStart-URL: https://example.com/app/\nScope: https://example.com/\nSign-In: https://accounts.google.com/\nTheme-Color: #1B4D1F\nIcon: icon.png\nBridge: bridge.js\nWindow-Size: 1280x800\nWindow-Min-Size: 800x600\nDeveloper: com.example\n";

    fn wfiles(webapp: &str, extra: Vec<(&'static str, FType, u32, Vec<u8>)>) -> Vec<(&'static str, FType, u32, Vec<u8>)> {
        let m = webapp_manifest(&parse_webapp(webapp).unwrap_or_else(|_| parse_webapp(WEBAPP).unwrap()));
        let mut v = vec![
            ("/apps", FType::Dir, 0o755, vec![]),
            ("/apps/com.example.site", FType::Dir, 0o755, vec![]),
            ("/apps/com.example.site/webapp", FType::File, 0o644, webapp.as_bytes().to_vec()),
            ("/apps/com.example.site/manifest", FType::File, 0o644, m.into_bytes()),
            ("/apps/com.example.site/icon.png", FType::File, 0o644, b"png".to_vec()),
            ("/apps/com.example.site/bridge.js", FType::File, 0o644, b"1".to_vec()),
        ];
        v.extend(extra);
        v
    }

    #[test]
    fn a_good_webapp() {
        let p = pkg(WCONTROL, wfiles(WEBAPP, vec![]), false).unwrap();
        let m = check(&p).unwrap();
        assert!(m.webapp);
        assert_eq!(m.exec, "");
        assert_eq!(m.name, "Site");
        // the manifest read back as any app's
        let again = parse_manifest(&webapp_manifest(&parse_webapp(WEBAPP).unwrap())).unwrap();
        assert!(again.webapp && again.icon.as_deref() == Some("icon.png"));
    }

    #[test]
    fn webapps_refused() {
        let cases: Vec<(String, String, Vec<(&'static str, FType, u32, Vec<u8>)>, &str)> = vec![
            (WCONTROL.replace("Architecture: all", "Architecture: x86_64"), WEBAPP.into(), vec![], "Architecture x86_64"),
            (WCONTROL.into(), WEBAPP.into(), vec![("/apps/com.example.site/run.sh", FType::File, 0o755, b"x".to_vec())], "no programs"),
            (WCONTROL.into(), WEBAPP.into(), vec![("/apps/com.example.site/other.txt", FType::File, 0o644, b"x".to_vec())], "only"),
            (WCONTROL.into(), WEBAPP.into(), vec![("/apps/com.example.site/l", FType::Link, 0o777, b"icon.png".to_vec())], "no links"),
            (WCONTROL.into(), WEBAPP.replace("Start-URL: https://example.com/app/", "Start-URL: https://other.com/"), vec![], "not inside the Scope"),
            (WCONTROL.into(), WEBAPP.replace("Start-URL: https://example.com/app/", "Start-URL: http://example.com/app/"), vec![], "https://"),
            (WCONTROL.into(), WEBAPP.replace("Scope: https://example.com/", "Scope: https://example.com"), vec![], "ending in /"),
            (WCONTROL.into(), WEBAPP.replace("Theme-Color: #1B4D1F", "Theme-Color: green"), vec![], "#RRGGBB"),
            (WCONTROL.into(), WEBAPP.replace("Window-Size: 1280x800", "Window-Size: 600x400"), vec![], "smaller"),
            (WCONTROL.into(), WEBAPP.replace("Developer: com.example", "Developer: org.other"), vec![], "not under it"),
            (WCONTROL.into(), WEBAPP.replace("Id: com.example.site", "Id: com.example.other"), vec![], "not the package's name"),
        ];
        for (c, w, extra, want) in cases {
            let e = pkg(&c, wfiles(&w, extra), false).and_then(|p| check(&p).map(|_| ())).unwrap_err();
            assert!(e.contains(want), "{e:?} should say {want:?}");
        }
        // a bridge over 64 KiB; a manifest of its own
        let mut f = wfiles(WEBAPP, vec![]);
        f[5].3 = vec![b' '; BRIDGE_MAX + 1];
        assert!(pkg(WCONTROL, f, false).and_then(|p| check(&p).map(|_| ())).unwrap_err().contains("at most"));
        let mut f = wfiles(WEBAPP, vec![]);
        f[3].3 = b"Id: com.example.site\nName: Site\nSummary: s\nExec: icon.png\nPlatform: 1\n".to_vec();
        assert!(pkg(WCONTROL, f, false).and_then(|p| check(&p).map(|_| ())).unwrap_err().contains("not the one webapp gives"));
    }
}

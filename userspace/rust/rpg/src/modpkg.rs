// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Mod packages (0.2.62, P1, docs/MODS.md): `Kind: mod` in the control
//! file. A mod changes how the desktop looks and holds data only (no
//! program, no scripts), so it needs no sandbox: everything it has is in
//! /mods/ID/ (ID its package name, reverse DNS as an app's), in a folder
//! for each slot it fills, named in the control file:
//!
//!   Mod-Slots: theme wallpaper
//!
//!   theme       themes/NAME.theme: key=#RRGGBB lines, as
//!               /usr/share/rustica/themes (Settings > Appearance lists
//!               them, the toolkit and the compositor find them by NAME)
//!   wallpaper   wallpapers/NAME.png, .jpg, .jpeg or .qoi (Settings >
//!               Appearance lists them)
//!
//! Fonts and icon packs are slots to come (M2-M5): rpg refuses a slot it
//! does not know, so a mod never claims what nothing reads. Mods come
//! from app sources, signed with an apps key, as apps do; anyone may
//! install one from FoxDen (the installer service), an administrator one
//! from a package file. `rpg build DIR` makes one from DIR/RPG/control and
//! the rest of DIR as the mod's folder.

use crate::app::valid_id;
use crate::pkg::{FType, Package};

/// The slots this system reads
pub const SLOTS: [&str; 2] = ["theme", "wallpaper"];

/// The mod's folder
pub fn dir(id: &str) -> String {
    format!("/mods/{id}")
}

/// A slot's folder in the mod's, and whether a file there belongs to it
fn slot_dir(slot: &str) -> &'static str {
    match slot {
        "theme" => "themes",
        _ => "wallpapers",
    }
}

fn slot_file(slot: &str, name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    match slot {
        "theme" => lower.ends_with(".theme") && lower.len() > 6,
        _ => [".png", ".jpg", ".jpeg", ".qoi"].iter().any(|e| lower.ends_with(e) && lower.len() > e.len()),
    }
}

/// A theme file: key=#RRGGBB lines (# comments, blank lines)
fn check_theme(path: &str, data: &[u8]) -> Result<(), String> {
    let text = std::str::from_utf8(data).map_err(|_| format!("{path}: not text"))?;
    let mut keys = 0;
    for (i, l) in text.lines().enumerate() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let (k, v) = l.split_once('=').ok_or(format!("{path}:{}: not key=#RRGGBB", i + 1))?;
        let v = v.trim();
        // (its name as Settings shows it: text)
        if k.trim() == "name" {
            if v.is_empty() {
                return Err(format!("{path}:{}: an empty name", i + 1));
            }
            continue;
        }
        let hex = v.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        if k.trim().is_empty() || hex.is_none() {
            return Err(format!("{path}:{}: not key=#RRGGBB", i + 1));
        }
        keys += 1;
    }
    if keys == 0 {
        return Err(format!("{path}: no colours"));
    }
    Ok(())
}

/// The slots a mod fills (its Mod-Slots), checked
pub fn slots(p: &Package) -> Result<Vec<String>, String> {
    let s: Vec<String> = p.control.get("Mod-Slots").map(|v| v.split_whitespace().map(str::to_string).collect()).unwrap_or_default();
    if s.is_empty() {
        return Err(format!("no Mod-Slots (what the mod fills: {})", SLOTS.join(" ")));
    }
    if let Some(bad) = s.iter().find(|x| !SLOTS.contains(&x.as_str())) {
        return Err(format!("Mod-Slots: {bad}? (this system reads {})", SLOTS.join(" ")));
    }
    Ok(s)
}

/// The checks a mod package must pass (rpg build and rpg install): its
/// slots
pub fn check(p: &Package) -> Result<Vec<String>, String> {
    let id = p.control.name();
    if !valid_id(id) {
        return Err(format!("{id}: a mod's name is its ID, reverse DNS (io.github.alice.night-theme)"));
    }
    for f in ["Depends", "Pre-Depends", "Conflicts", "Breaks", "Provides", "Replaces"] {
        if p.control.get(f).is_some() {
            return Err(format!("{f}: a mod is self-contained (no relations to other packages)"));
        }
    }
    if p.postinst.is_some() || p.prerm.is_some() || p.postrm.is_some() {
        return Err("a mod has no scripts (data only)".into());
    }
    let slots = slots(p)?;
    let root = dir(id);
    let mut has_root = false;
    for f in &p.files {
        if f.path == "/mods" && f.typ == FType::Dir {
            continue;
        }
        if f.path == root {
            has_root = f.typ == FType::Dir;
            continue;
        }
        if f.path.strip_prefix(&format!("{root}/")).is_none() {
            return Err(format!("{}: outside the mod's folder {root}", f.path));
        }
        match f.typ {
            FType::Link => return Err(format!("{}: a link in a mod (files and folders only)", f.path)),
            FType::File if f.mode & 0o7111 != 0 => {
                return Err(format!("{}: executable or set-user bits in a mod (data only)", f.path));
            }
            _ => {}
        }
    }
    if !has_root {
        return Err(format!("no {root} in the package"));
    }
    for s in &slots {
        let d = format!("{root}/{}/", slot_dir(s));
        let mut n = 0;
        for f in p.files.iter().filter(|f| f.typ == FType::File) {
            let Some(name) = f.path.strip_prefix(&d) else { continue };
            if name.contains('/') || !slot_file(s, name) {
                return Err(format!("{}: not a {s} ({d} holds {})", f.path, if s == "theme" { "NAME.theme files" } else { "pictures: .png .jpg .jpeg .qoi" }));
            }
            if s == "theme" {
                let data = p.data.get(&f.path).ok_or(format!("{}: missing from the package", f.path))?;
                check_theme(&f.path, data)?;
            }
            n += 1;
        }
        if n == 0 {
            return Err(format!("Mod-Slots has {s}, but {d} has nothing"));
        }
    }
    Ok(slots)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_files() {
        assert!(check_theme("t", b"# a theme\nname=Night\nbackground=#101010\naccent=#ff8800\n").is_ok());
        assert!(check_theme("t", b"background=#1010\n").is_err());
        assert!(check_theme("t", b"background 101010\n").is_err());
        assert!(check_theme("t", b"# nothing\n").is_err());
        assert!(slot_file("wallpaper", "Night.JPG") && !slot_file("wallpaper", ".png") && !slot_file("theme", "x.txt"));
    }
}

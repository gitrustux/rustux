// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Driver packages (FoxLabs AI9, docs/DRIVERS.md "Driver packages"):
//! `Kind: driver` in the control file. devmgr reads
//! /drivers/NAME/drivers.conf (NAME the package's name) and runs the
//! programs it names, as root, outside any sandbox, so what one may hold
//! is narrow:
//!
//!   /drivers/NAME/drivers.conf   its lines, as /etc/drivers ("VVVV:DDDD
//!                                /drivers/NAME/PROGRAM [display]
//!                                [override]"); every program it names is
//!                                in the package, under /drivers/NAME/
//!   /drivers/NAME/...            the programs and their data
//!
//! No scripts, no links, nothing set-user or set-group, nothing others
//! may change (devmgr refuses such a program anyway). The hardware
//! database's package (named hwdb) is the one exception: it holds
//! /var/lib/hwdb/rustica.tsv (what hwinfo and lspci read after the
//! image's /usr/share/hwdb/rustica.tsv) and no drivers.conf.

use crate::pkg::{FType, Package};

pub const HWDB: &str = "hwdb";
pub const HWDB_FILE: &str = "/var/lib/hwdb/rustica.tsv";

/// The package's folder
pub fn dir(name: &str) -> String {
    format!("/drivers/{name}")
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 64 && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-.+".contains(&b)) && n.as_bytes()[0].is_ascii_alphanumeric()
}

/// The checks a driver package must pass (rpg build and rpg install):
/// the programs its drivers.conf names
pub fn check(p: &Package) -> Result<Vec<String>, String> {
    let name = p.control.name();
    if !valid_name(name) {
        return Err(format!("{name}: a driver package's name is lower-case letters, digits and - . + (it names /drivers/NAME)"));
    }
    if p.postinst.is_some() || p.prerm.is_some() || p.postrm.is_some() {
        return Err("a driver package has no scripts (rpg asks devmgr to read the drivers files again)".into());
    }
    let hwdb = name == HWDB;
    let root = dir(name);
    let allowed_dirs: &[&str] = if hwdb { &["/var", "/var/lib", "/var/lib/hwdb"] } else { &["/drivers"] };
    for f in &p.files {
        if f.typ == FType::Dir && (allowed_dirs.contains(&f.path.as_str()) || (!hwdb && f.path == root)) {
            continue;
        }
        let inside = if hwdb { f.path == HWDB_FILE } else { f.path.starts_with(&format!("{root}/")) };
        if !inside {
            return Err(format!("{}: outside {}", f.path, if hwdb { HWDB_FILE } else { &root }));
        }
        if f.typ == FType::Link {
            return Err(format!("{}: a link in a driver package (files and folders only)", f.path));
        }
        if f.mode & 0o6000 != 0 {
            return Err(format!("{}: set-user or set-group bits in a driver package", f.path));
        }
        if f.mode & 0o022 != 0 {
            return Err(format!("{}: others may change it (mode {:o}; devmgr refuses such a driver)", f.path, f.mode & 0o7777));
        }
    }
    if hwdb {
        let data = p.data.get(HWDB_FILE).ok_or(format!("the hwdb package has no {HWDB_FILE}"))?;
        std::str::from_utf8(data).map_err(|_| format!("{HWDB_FILE}: not text"))?;
        return Ok(Vec::new());
    }
    let conf_path = format!("{root}/drivers.conf");
    let conf = p.data.get(&conf_path).ok_or(format!("no {conf_path} in the package (the lines devmgr reads)"))?;
    let text = std::str::from_utf8(conf).map_err(|_| format!("{conf_path}: not text"))?;
    let mut progs = Vec::new();
    for (i, l) in text.lines().enumerate() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let w: Vec<&str> = l.split_whitespace().collect();
        if w.len() < 2 {
            return Err(format!("{conf_path}:{}: PATTERN PROGRAM [display] [override]", i + 1));
        }
        if let Some(bad) = w[2..].iter().find(|x| !matches!(**x, "display" | "override")) {
            return Err(format!("{conf_path}:{}: {bad}? (display, override)", i + 1));
        }
        let prog = w[1];
        let f = p.files.iter().find(|f| f.path == prog && f.typ == FType::File);
        match f {
            None => return Err(format!("{conf_path}:{}: {prog} is not in the package (its programs are under {root}/)", i + 1)),
            Some(f) if f.mode & 0o100 == 0 => return Err(format!("{prog}: not executable")),
            _ => {}
        }
        if !progs.iter().any(|x| x == prog) {
            progs.push(prog.to_string());
        }
    }
    if progs.is_empty() {
        return Err(format!("{conf_path}: no driver lines"));
    }
    Ok(progs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(valid_name("rtl8125") && valid_name("amd-display") && valid_name("hwdb"));
        assert!(!valid_name("../x") && !valid_name("Rtl") && !valid_name("") && !valid_name("-x"));
    }
}

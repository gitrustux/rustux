// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! which, file and tree (2026-12-22): small commands the checklist's
//! "Later" list asked for.

use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn strings(args: Vec<OsString>) -> Vec<String> {
    args.iter().skip(1).map(|a| a.to_string_lossy().into_owned()).collect()
}

/// which [-a] NAME...: the file the shell would run for each NAME (the
/// first in $PATH that is not a folder, as the shell looks); 1 if one is
/// not found
pub fn which_main(args: Vec<OsString>) -> i32 {
    let mut all = false;
    let mut names = Vec::new();
    for a in strings(args) {
        match a.as_str() {
            "-a" => all = true,
            "--help" | "-h" => {
                println!("Usage: which [-a] NAME...\n\nThe file the shell runs for each NAME, from $PATH (-a: every one).");
                return 0;
            }
            _ => names.push(a),
        }
    }
    if names.is_empty() {
        eprintln!("which: a command's name");
        return 2;
    }
    let path = std::env::var("PATH").unwrap_or_else(|_| "/bin:/opt/bin".into());
    let mut code = 0;
    for n in &names {
        let found = lookup(n, &path, all);
        if found.is_empty() {
            code = 1;
        }
        for f in found {
            println!("{f}");
        }
    }
    code
}

/// The files NAME could be run from, in $PATH's order
pub fn lookup(name: &str, path: &str, all: bool) -> Vec<String> {
    let mut out = Vec::new();
    if name.contains('/') {
        if fs::metadata(name).map(|m| !m.is_dir()).unwrap_or(false) {
            out.push(name.to_string());
        }
        return out;
    }
    for dir in path.split(':') {
        let p = format!("{}/{}", if dir.is_empty() { "." } else { dir }, name);
        if fs::metadata(&p).map(|m| !m.is_dir()).unwrap_or(false) {
            out.push(p);
            if !all {
                break;
            }
        }
    }
    out
}

/// file [-b] PATH...: what each file holds, from its first bytes
pub fn file_main(args: Vec<OsString>) -> i32 {
    let mut brief = false;
    let mut paths = Vec::new();
    for a in strings(args) {
        match a.as_str() {
            "-b" | "--brief" => brief = true,
            "--help" | "-h" => {
                println!("Usage: file [-b] PATH...\n\nWhat each file holds, from its first bytes (-b: without the name).");
                return 0;
            }
            _ => paths.push(a),
        }
    }
    if paths.is_empty() {
        eprintln!("file: a file's name");
        return 2;
    }
    let mut code = 0;
    for p in &paths {
        let what = match describe_path(p) {
            Ok(w) => w,
            Err(e) => {
                code = 1;
                format!("cannot open ({})", words(&e))
            }
        };
        if brief {
            println!("{what}");
        } else {
            println!("{p}: {what}");
        }
    }
    code
}

/// An error in words, without Rust's " (os error N)"
fn words(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.find(" (os error") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

fn describe_path(p: &str) -> std::io::Result<String> {
    let lm = fs::symlink_metadata(p)?;
    if lm.file_type().is_symlink() {
        return Ok(format!("symbolic link to {}", fs::read_link(p)?.display()));
    }
    if lm.is_dir() {
        return Ok("directory".into());
    }
    if !lm.is_file() {
        return Ok("special file".into());
    }
    let mut head = Vec::with_capacity(4096);
    fs::File::open(p)?.take(4096).read_to_end(&mut head)?;
    let exec = lm.permissions().mode() & 0o111 != 0;
    Ok(describe(&head, p, exec))
}

/// What these first bytes are (`name` for the few kinds known by their
/// extension too, such as an rpg package)
pub fn describe(b: &[u8], name: &str, exec: bool) -> String {
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if b.is_empty() {
        return "empty".into();
    }
    if b.len() >= 20 && b.starts_with(b"\x7fELF") {
        return elf(b);
    }
    if b.starts_with(&[0x1f, 0x8b]) {
        return if ext == "rpg" { "gzip compressed data (an rpg package)".into() } else { "gzip compressed data".into() };
    }
    if b.len() >= 262 && &b[257..262] == b"ustar" {
        return "POSIX tar archive".into();
    }
    let known: &[(&[u8], &str)] = &[
        (b"\x89PNG\r\n\x1a\n", "PNG image"),
        (b"\xff\xd8\xff", "JPEG image"),
        (b"GIF87a", "GIF image"),
        (b"GIF89a", "GIF image"),
        (b"%PDF-", "PDF document"),
        (b"PK\x03\x04", "Zip archive"),
        (b"\x28\xb5\x2f\xfd", "Zstandard compressed data"),
        (b"\xfd7zXZ\x00", "XZ compressed data"),
        (b"BZh", "bzip2 compressed data"),
        (b"OggS", "Ogg data"),
        (b"fLaC", "FLAC audio"),
        (b"ID3", "MP3 audio (ID3 tag)"),
        (b"wOFF", "WOFF font"),
        (b"wOF2", "WOFF2 font"),
        (b"\x00\x01\x00\x00", "TrueType font"),
        (b"OTTO", "OpenType font"),
        (b"SQLite format 3\x00", "SQLite 3 database"),
        (b"MZ", "DOS/Windows executable (PE)"),
    ];
    for (magic, what) in known {
        if b.starts_with(magic) {
            if *what == "PNG image" && b.len() >= 24 {
                let w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
                let h = u32::from_be_bytes([b[20], b[21], b[22], b[23]]);
                return format!("PNG image, {w} x {h}");
            }
            return what.to_string();
        }
    }
    if b.len() >= 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WAVE" {
        return "WAVE audio".into();
    }
    if b.len() >= 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" {
        return "WebP image".into();
    }
    if b.len() >= 2 && b.starts_with(b"BM") && ext == "bmp" {
        return "BMP image".into();
    }
    text(b, exec)
}

fn elf(b: &[u8]) -> String {
    let bits = if b[4] == 2 { "64-bit" } else { "32-bit" };
    let le = b[5] == 1;
    let u16_at = |o: usize| if le { u16::from_le_bytes([b[o], b[o + 1]]) } else { u16::from_be_bytes([b[o], b[o + 1]]) };
    let kind = match u16_at(16) {
        1 => "relocatable",
        2 => "executable",
        3 => "shared object or position-independent executable",
        4 => "core dump",
        _ => "of an unknown kind",
    };
    let arch = match u16_at(18) {
        0x3e => "x86-64",
        0xb7 => "ARM64 (aarch64)",
        0xf3 => "RISC-V",
        0x03 => "x86",
        0x28 => "ARM",
        _ => "an unknown CPU",
    };
    format!("ELF {bits} {} {kind}, {arch}", if le { "LSB" } else { "MSB" })
}

fn text(b: &[u8], exec: bool) -> String {
    // A partial UTF-8 character at the cut (4096 bytes) still counts as text
    let s = match std::str::from_utf8(b) {
        Ok(s) => s,
        Err(e) if e.error_len().is_none() => std::str::from_utf8(&b[..e.valid_up_to()]).unwrap_or(""),
        Err(_) => return "data".into(),
    };
    if s.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\x0c' | '\x1b')) {
        return "data".into();
    }
    let mut what = if let Some(rest) = s.strip_prefix("#!") {
        let interp = rest.lines().next().unwrap_or("").trim();
        let prog = interp.split_whitespace().next().unwrap_or("");
        let prog = if crate::util::base_name(prog) == "env" { interp.split_whitespace().nth(1).unwrap_or(prog) } else { prog };
        format!("{} script{}", crate::util::base_name(prog), if exec { ", executable" } else { "" })
    } else {
        let t = s.trim_start();
        if (t.starts_with('{') || t.starts_with('[')) && looks_like_json(t) {
            "JSON text".into()
        } else if t.starts_with("<?xml") {
            "XML document".into()
        } else if t.get(..9).is_some_and(|h| h.eq_ignore_ascii_case("<!doctype")) || t.starts_with("<html") {
            "HTML document".into()
        } else if s.is_ascii() {
            "ASCII text".into()
        } else {
            "UTF-8 text".into()
        }
    };
    if s.contains("\r\n") {
        what.push_str(", with CRLF line endings");
    }
    what
}

/// Enough like JSON: only JSON's characters outside strings
fn looks_like_json(t: &str) -> bool {
    let mut in_str = false;
    let mut esc = false;
    for c in t.chars() {
        if in_str {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
        } else if c == '"' {
            in_str = true;
        } else if !(c.is_ascii_whitespace() || c.is_ascii_alphanumeric() || "{}[]:,.-+".contains(c)) {
            return false;
        }
    }
    true
}

/// tree [-a] [-d] [-L DEPTH] [DIR...]: the folders and files below DIR
pub fn tree_main(args: Vec<OsString>) -> i32 {
    let mut opt = TreeOpts { all: false, dirs_only: false, depth: usize::MAX };
    let mut dirs = Vec::new();
    let a = strings(args);
    let mut i = 0;
    while i < a.len() {
        match a[i].as_str() {
            "-a" => opt.all = true,
            "-d" => opt.dirs_only = true,
            "-L" => {
                i += 1;
                match a.get(i).and_then(|n| n.parse::<usize>().ok()).filter(|n| *n > 0) {
                    Some(n) => opt.depth = n,
                    None => {
                        eprintln!("tree: -L takes a depth of 1 or more");
                        return 2;
                    }
                }
            }
            "--help" | "-h" => {
                println!("Usage: tree [-a] [-d] [-L DEPTH] [DIR...]\n\nThe folders and files below each DIR (.), sorted by name.");
                println!("  -a  hidden files too   -d  folders only   -L  at most DEPTH levels");
                return 0;
            }
            s if s.starts_with('-') && s.len() > 1 => {
                eprintln!("tree: unknown option {s}");
                return 2;
            }
            s => dirs.push(s.to_string()),
        }
        i += 1;
    }
    if dirs.is_empty() {
        dirs.push(".".into());
    }
    let mut code = 0;
    let (mut nd, mut nf) = (0, 0);
    for d in &dirs {
        match fs::metadata(d) {
            Ok(m) if m.is_dir() => {
                println!("{d}");
                walk(Path::new(d), "", 1, &opt, &mut nd, &mut nf);
            }
            Ok(_) => {
                println!("{d} [not a folder]");
                code = 1;
            }
            Err(e) => {
                println!("{d} [{}]", words(&e));
                code = 1;
            }
        }
    }
    println!();
    let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    if opt.dirs_only {
        println!("{}", plural(nd, "directory", "directories"));
    } else {
        println!("{}, {}", plural(nd, "directory", "directories"), plural(nf, "file", "files"));
    }
    code
}

struct TreeOpts {
    all: bool,
    dirs_only: bool,
    depth: usize,
}

fn walk(dir: &Path, prefix: &str, level: usize, opt: &TreeOpts, nd: &mut usize, nf: &mut usize) {
    let mut entries: Vec<(String, bool, Option<String>)> = match fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let lt = e.file_type().ok();
                let link = lt.filter(|t| t.is_symlink()).and_then(|_| fs::read_link(e.path()).ok()).map(|l| l.display().to_string());
                // a link to a folder is shown, not followed
                let is_dir = link.is_none() && lt.map(|t| t.is_dir()).unwrap_or(false);
                (name, is_dir, link)
            })
            .filter(|(n, d, _)| (opt.all || !n.starts_with('.')) && (!opt.dirs_only || *d))
            .collect(),
        Err(e) => {
            println!("{prefix}[{}]", words(&e));
            return;
        }
    };
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let n = entries.len();
    for (k, (name, is_dir, link)) in entries.into_iter().enumerate() {
        let last = k + 1 == n;
        match &link {
            Some(l) => println!("{prefix}{}{name} -> {l}", if last { "└── " } else { "├── " }),
            None => println!("{prefix}{}{name}", if last { "└── " } else { "├── " }),
        }
        if is_dir {
            *nd += 1;
            if level < opt.depth {
                let next = format!("{prefix}{}", if last { "    " } else { "│   " });
                walk(&dir.join(&name), &next, level + 1, opt, nd, nf);
            }
        } else {
            *nf += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(describe(b"", "x", false), "empty");
        assert_eq!(describe(b"hello\n", "x", false), "ASCII text");
        assert_eq!(describe("h\u{e9}llo\r\n".as_bytes(), "x", false), "UTF-8 text, with CRLF line endings");
        assert_eq!(describe(b"#!/bin/sh\necho\n", "x", true), "sh script, executable");
        assert_eq!(describe(b"#!/usr/bin/env python3\n", "x", false), "python3 script");
        assert_eq!(describe(b"{\"a\": [1, 2.5, true]}\n", "x", false), "JSON text");
        assert_eq!(describe(b"{ not json; }", "x", false), "ASCII text");
        assert_eq!(describe(b"\x1f\x8b\x08\x00", "a.rpg", false), "gzip compressed data (an rpg package)");
        assert_eq!(describe(b"\x00\x01\x02\xff", "x", false), "data");
        assert_eq!(describe(b"<!DOCTYPE html><p>", "x", false), "HTML document");
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&640u32.to_be_bytes());
        png.extend_from_slice(&480u32.to_be_bytes());
        assert_eq!(describe(&png, "x", false), "PNG image, 640 x 480");
        let mut e = vec![0x7f, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        e.extend_from_slice(&3u16.to_le_bytes());
        e.extend_from_slice(&0xf3u16.to_le_bytes());
        assert_eq!(describe(&e, "x", true), "ELF 64-bit LSB shared object or position-independent executable, RISC-V");
    }

    #[test]
    fn utf8_cut_at_the_end_is_text() {
        let mut b = "é".repeat(10).into_bytes();
        b.push(0xc3); // the first byte of another é
        assert_eq!(describe(&b, "x", false), "UTF-8 text");
    }
}

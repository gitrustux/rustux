// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! `--json` for the uutils commands (Rustux, 2026-12-23; docs/COMMANDS.md
//! "Output"): one JSON object per line, as `ps --json` and `grep --json`.
//! The multi-call binary hands a command here when `--json` is among its
//! arguments; uutils itself is not changed. Each command takes the few
//! options that matter for its JSON (the rest are refused with a message
//! rather than ignored):
//!
//!   ls [-a|-A] [-d] [-R] [-L] [PATH...]   an object per entry (-l -1 -h taken)
//!   stat [-L] PATH...                     an object per file
//!   wc [FILE...]                          per file, and a total for several
//!   du [-s] [-a] [PATH...]                bytes (apparent) and on disk
//!   df [PATH...]                          the mounts of /etc/mtab, or PATHs'
//!   id [USER], whoami, uname, date [-u], pwd, nproc
//!   realpath PATH..., readlink [-f] PATH...
//!   env, printenv [NAME...]
//!   md5sum, sha256sum, cksum [FILE...]   (the command's own output, as JSON)

use std::ffi::{CStr, CString, OsString};
use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const COMMANDS: &[&str] = &[
    "ls", "stat", "wc", "du", "df", "id", "whoami", "uname", "date", "pwd", "nproc", "realpath", "readlink", "env",
    "printenv", "md5sum", "sha256sum", "cksum",
];

/// A JSON string
fn js(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn jp(p: &Path) -> String {
    js(&p.to_string_lossy())
}

/// One object: (key, already-encoded value) pairs
fn obj(fields: &[(&str, String)]) -> String {
    let mut o = String::from("{");
    for (i, (k, v)) in fields.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        o.push_str(&js(k));
        o.push(':');
        o.push_str(v);
    }
    o.push('}');
    o
}

struct Out {
    w: io::BufWriter<io::Stdout>,
    status: i32,
}

impl Out {
    fn line(&mut self, s: String) {
        if writeln!(self.w, "{s}").is_err() {
            // (a closed pipe: stop quietly, as the commands do)
            std::process::exit(self.status.max(1));
        }
    }
    fn err(&mut self, cmd: &str, what: &dyn std::fmt::Display, e: &dyn std::fmt::Display) {
        let _ = self.w.flush();
        // (as GNU's: "No such file or directory", without Rust's "(os error 2)")
        let e = e.to_string();
        let e = e.split(" (os error").next().unwrap_or(&e);
        eprintln!("{cmd}: {what}: {e}");
        self.status = 1;
    }
}

fn user_name(uid: u32) -> Option<String> {
    unsafe {
        let p = libc::getpwuid(uid);
        if p.is_null() { None } else { Some(CStr::from_ptr((*p).pw_name).to_string_lossy().into_owned()) }
    }
}

fn group_name(gid: u32) -> Option<String> {
    unsafe {
        let g = libc::getgrgid(gid);
        if g.is_null() { None } else { Some(CStr::from_ptr((*g).gr_name).to_string_lossy().into_owned()) }
    }
}

fn opt_str(s: Option<String>) -> String {
    s.map(|s| js(&s)).unwrap_or_else(|| "null".into())
}

fn kind(t: &fs::FileType) -> &'static str {
    if t.is_symlink() {
        "link"
    } else if t.is_dir() {
        "directory"
    } else if t.is_file() {
        "file"
    } else if t.is_char_device() {
        "char"
    } else if t.is_block_device() {
        "block"
    } else if t.is_fifo() {
        "fifo"
    } else if t.is_socket() {
        "socket"
    } else {
        "other"
    }
}

/// rwxr-xr-x (with s, t)
fn perm(mode: u32) -> String {
    let mut s = String::new();
    for (shift, special, ch) in [(6, 0o4000, 's'), (3, 0o2000, 's'), (0, 0o1000, 't')] {
        let b = (mode >> shift) & 7;
        s.push(if b & 4 != 0 { 'r' } else { '-' });
        s.push(if b & 2 != 0 { 'w' } else { '-' });
        s.push(match (b & 1 != 0, mode & special != 0) {
            (true, true) => ch,
            (false, true) => ch.to_ascii_uppercase(),
            (true, false) => 'x',
            (false, false) => '-',
        });
    }
    s
}

fn entry(path: &Path, name: &str, m: &fs::Metadata, full: bool) -> String {
    let mut f = vec![
        ("name", js(name)),
        ("path", jp(path)),
        ("type", js(kind(&m.file_type()))),
        ("size", m.size().to_string()),
        ("mode", js(&format!("{:04o}", m.mode() & 0o7777))),
        ("perm", js(&perm(m.mode()))),
        ("uid", m.uid().to_string()),
        ("gid", m.gid().to_string()),
        ("user", opt_str(user_name(m.uid()))),
        ("group", opt_str(group_name(m.gid()))),
        ("nlink", m.nlink().to_string()),
        ("mtime", m.mtime().to_string()),
    ];
    if full {
        f.push(("atime", m.atime().to_string()));
        f.push(("ctime", m.ctime().to_string()));
        f.push(("inode", m.ino().to_string()));
        f.push(("dev", m.dev().to_string()));
        f.push(("blocks", m.blocks().to_string()));
    }
    if m.file_type().is_symlink() {
        f.push(("target", fs::read_link(path).map(|t| jp(&t)).unwrap_or_else(|_| "null".into())));
    }
    obj(&f)
}

/// The options (single letters, bundled or not) and the operands; an
/// option outside `allowed` is refused
fn split(cmd: &str, args: &[OsString], allowed: &str) -> Result<(String, Vec<OsString>), String> {
    let mut opts = String::new();
    let mut ops = Vec::new();
    let mut done = false;
    for a in args {
        let b = a.as_bytes();
        if done || b.len() < 2 || b[0] != b'-' {
            ops.push(a.clone());
        } else if a == "--" {
            done = true;
        } else if a == "--json" {
        } else if b[1] == b'-' {
            return Err(format!("{cmd}: {} is not taken with --json", a.to_string_lossy()));
        } else {
            for &c in &b[1..] {
                if !allowed.contains(c as char) {
                    return Err(format!("{cmd}: -{} is not taken with --json (it takes: {})", c as char, if allowed.is_empty() { "none".into() } else { allowed.chars().map(|c| format!("-{c}")).collect::<Vec<_>>().join(" ") }));
                }
                opts.push(c as char);
            }
        }
    }
    Ok((opts, ops))
}

fn ls(o: &mut Out, opts: &str, ops: Vec<OsString>) {
    let all = opts.contains('a');
    let almost = opts.contains('A');
    let dir_itself = opts.contains('d');
    let recurse = opts.contains('R');
    let follow = opts.contains('L');
    let ops = if ops.is_empty() { vec![OsString::from(".")] } else { ops };
    let meta = |p: &Path| if follow { fs::metadata(p) } else { fs::symlink_metadata(p) };
    fn list(o: &mut Out, dir: &Path, all: bool, almost: bool, recurse: bool, meta: &dyn Fn(&Path) -> io::Result<fs::Metadata>) {
        let rd = match fs::read_dir(dir) {
            Ok(r) => r,
            Err(e) => return o.err("ls", &dir.display(), &e),
        };
        let mut names: Vec<OsString> = rd.filter_map(|e| e.ok().map(|e| e.file_name())).collect();
        names.sort();
        let mut lines = Vec::new();
        if all {
            for d in [".", ".."] {
                if let Ok(m) = meta(&dir.join(d)) {
                    lines.push((dir.join(d), d.to_string(), m));
                }
            }
        }
        for n in names {
            let name = n.to_string_lossy().into_owned();
            if name.starts_with('.') && !all && !almost {
                continue;
            }
            let p = dir.join(&n);
            match meta(&p) {
                Ok(m) => lines.push((p, name, m)),
                Err(e) => o.err("ls", &p.display(), &e),
            }
        }
        for (p, n, m) in &lines {
            o.line(entry(p, n, m, false));
        }
        if recurse {
            for (p, n, m) in lines {
                if m.is_dir() && n != "." && n != ".." {
                    list(o, &p, all, almost, recurse, meta);
                }
            }
        }
    }
    for a in ops {
        let p = PathBuf::from(&a);
        match meta(&p) {
            Ok(m) if m.is_dir() && !dir_itself => list(o, &p, all, almost, recurse, &meta),
            Ok(m) => {
                let n = p.to_string_lossy().into_owned();
                o.line(entry(&p, &n, &m, false));
            }
            Err(e) => o.err("ls", &format!("cannot access '{}'", p.display()), &e),
        }
    }
}

fn stat(o: &mut Out, opts: &str, ops: Vec<OsString>) {
    if ops.is_empty() {
        eprintln!("stat: missing operand");
        o.status = 1;
        return;
    }
    for a in ops {
        let p = PathBuf::from(&a);
        let m = if opts.contains('L') { fs::metadata(&p) } else { fs::symlink_metadata(&p) };
        match m {
            Ok(m) => o.line(entry(&p, &p.to_string_lossy(), &m, true)),
            Err(e) => o.err("stat", &format!("cannot stat '{}'", p.display()), &e),
        }
    }
}

fn wc(o: &mut Out, ops: Vec<OsString>) {
    let count = |r: &mut dyn Read| -> io::Result<[u64; 4]> {
        let mut buf = Vec::new();
        r.read_to_end(&mut buf)?;
        let lines = buf.iter().filter(|&&b| b == b'\n').count() as u64;
        let s = String::from_utf8_lossy(&buf);
        let words = s.split_whitespace().count() as u64;
        Ok([lines, words, s.chars().count() as u64, buf.len() as u64])
    };
    let line = |name: Option<&str>, c: &[u64; 4]| {
        obj(&[("file", name.map(js).unwrap_or_else(|| "null".into())), ("lines", c[0].to_string()), ("words", c[1].to_string()), ("chars", c[2].to_string()), ("bytes", c[3].to_string())])
    };
    if ops.is_empty() {
        match count(&mut io::stdin().lock()) {
            Ok(c) => o.line(line(None, &c)),
            Err(e) => o.err("wc", &"standard input", &e),
        }
        return;
    }
    let mut total = [0u64; 4];
    for a in &ops {
        let name = a.to_string_lossy();
        let r = if name == "-" { count(&mut io::stdin().lock()) } else { fs::File::open(a).and_then(|mut f| count(&mut f)) };
        match r {
            Ok(c) => {
                for i in 0..4 {
                    total[i] += c[i];
                }
                o.line(line(Some(&name), &c));
            }
            Err(e) => o.err("wc", &name, &e),
        }
    }
    if ops.len() > 1 {
        let s = line(Some("total"), &total);
        o.line(s.replacen("{\"file\":\"total\"", "{\"total\":true,\"file\":null", 1));
    }
}

fn du(o: &mut Out, opts: &str, ops: Vec<OsString>) {
    let summary = opts.contains('s');
    let files = opts.contains('a');
    let ops = if ops.is_empty() { vec![OsString::from(".")] } else { ops };
    // (apparent bytes, bytes on disk); hard links counted once
    fn walk(o: &mut Out, p: &Path, depth: usize, summary: bool, files: bool, seen: &mut std::collections::HashSet<(u64, u64)>) -> (u64, u64) {
        let m = match fs::symlink_metadata(p) {
            Ok(m) => m,
            Err(e) => {
                o.err("du", &format!("cannot access '{}'", p.display()), &e);
                return (0, 0);
            }
        };
        if m.nlink() > 1 && !m.is_dir() && !seen.insert((m.dev(), m.ino())) {
            return (0, 0);
        }
        let mut t = (m.size(), m.blocks() * 512);
        if m.is_dir() {
            match fs::read_dir(p) {
                Ok(rd) => {
                    let mut kids: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
                    kids.sort();
                    for k in kids {
                        let s = walk(o, &k, depth + 1, summary, files, seen);
                        t.0 += s.0;
                        t.1 += s.1;
                    }
                }
                Err(e) => o.err("du", &format!("cannot read directory '{}'", p.display()), &e),
            }
        }
        if depth == 0 || (!summary && (m.is_dir() || files)) {
            o.line(obj(&[("path", jp(p)), ("bytes", t.0.to_string()), ("disk_bytes", t.1.to_string())]));
        }
        t
    }
    let mut seen = std::collections::HashSet::new();
    for a in ops {
        walk(o, Path::new(&a), 0, summary, files, &mut seen);
    }
}

fn df(o: &mut Out, ops: Vec<OsString>) {
    // the mounts: /etc/mtab (device, place, type, options)
    let mtab = fs::read_to_string("/etc/mtab").unwrap_or_default();
    let mounts: Vec<(String, String, String)> = mtab
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let (d, p, t) = (w.next()?, w.next()?, w.next()?);
            if d.starts_with('#') { None } else { Some((d.to_string(), p.to_string(), t.to_string())) }
        })
        .collect();
    let mut want: Vec<(String, String, String, String)> = Vec::new(); // (asked, device, place, type)
    if ops.is_empty() {
        for (d, p, t) in &mounts {
            want.push((p.clone(), d.clone(), p.clone(), t.clone()));
        }
    } else {
        for a in &ops {
            let asked = a.to_string_lossy().into_owned();
            let full = fs::canonicalize(a).unwrap_or_else(|_| PathBuf::from(a));
            // the longest mount place that holds it
            let best = mounts
                .iter()
                .filter(|(_, p, _)| full.starts_with(p))
                .max_by_key(|(_, p, _)| p.len())
                .cloned()
                .unwrap_or(("-".into(), "/".into(), "-".into()));
            want.push((asked, best.0, best.1, best.2));
        }
    }
    for (asked, dev, place, ty) in want {
        let c = match CString::new(asked.as_bytes()) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let mut v: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut v) } != 0 {
            o.err("df", &asked, &io::Error::last_os_error());
            continue;
        }
        let f = v.f_frsize.max(1) as u64;
        let (size, free, avail) = (v.f_blocks as u64 * f, v.f_bfree as u64 * f, v.f_bavail as u64 * f);
        o.line(obj(&[
            ("filesystem", js(&dev)),
            ("type", js(&ty)),
            ("mounted_on", js(&place)),
            ("bytes", size.to_string()),
            ("used", size.saturating_sub(free).to_string()),
            ("available", avail.to_string()),
            ("inodes", (v.f_files as u64).to_string()),
            ("inodes_free", (v.f_ffree as u64).to_string()),
        ]));
    }
}

fn id(o: &mut Out, ops: Vec<OsString>) {
    let (uid, gid, euid, egid, groups): (u32, u32, u32, u32, Vec<u32>) = if let Some(u) = ops.first() {
        let c = CString::new(u.as_bytes()).unwrap_or_default();
        let pw = unsafe { libc::getpwnam(c.as_ptr()) };
        if pw.is_null() {
            eprintln!("id: '{}': no such user", u.to_string_lossy());
            o.status = 1;
            return;
        }
        let (uid, gid) = unsafe { ((*pw).pw_uid, (*pw).pw_gid) };
        let mut gs = vec![0 as libc::gid_t; 64];
        let mut n = gs.len() as libc::c_int;
        unsafe { libc::getgrouplist(c.as_ptr(), gid, gs.as_mut_ptr(), &mut n) };
        gs.truncate(n.max(0) as usize);
        (uid, gid, uid, gid, gs)
    } else {
        let mut gs = vec![0 as libc::gid_t; 64];
        let n = unsafe { libc::getgroups(gs.len() as libc::c_int, gs.as_mut_ptr()) };
        gs.truncate(n.max(0) as usize);
        unsafe { (libc::getuid(), libc::getgid(), libc::geteuid(), libc::getegid(), gs) }
    };
    let list = |v: &[u32]| format!("[{}]", v.iter().map(|g| obj(&[("gid", g.to_string()), ("name", opt_str(group_name(*g)))])).collect::<Vec<_>>().join(","));
    o.line(obj(&[
        ("uid", uid.to_string()),
        ("user", opt_str(user_name(uid))),
        ("gid", gid.to_string()),
        ("group", opt_str(group_name(gid))),
        ("euid", euid.to_string()),
        ("egid", egid.to_string()),
        ("groups", list(&groups)),
    ]));
}

fn uname(o: &mut Out) {
    let mut u: libc::utsname = unsafe { std::mem::zeroed() };
    unsafe { libc::uname(&mut u) };
    let f = |a: &[libc::c_char]| js(&unsafe { CStr::from_ptr(a.as_ptr()) }.to_string_lossy());
    o.line(obj(&[("sysname", f(&u.sysname)), ("nodename", f(&u.nodename)), ("release", f(&u.release)), ("version", f(&u.version)), ("machine", f(&u.machine))]));
}

/// 2026-12-23T10:20:30Z, or with the local offset
fn iso(t: i64, local: bool) -> String {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // (64 bits on Rustux; libc's time_t alias is deprecated)
    let tt: i64 = t;
    let tp = &tt as *const i64 as *const _;
    unsafe {
        if local { libc::localtime_r(tp, &mut tm) } else { libc::gmtime_r(tp, &mut tm) };
    }
    let off = if local { tm.tm_gmtoff as i64 } else { 0 };
    let zone = if off == 0 { "Z".to_string() } else { format!("{}{:02}:{:02}", if off < 0 { '-' } else { '+' }, off.abs() / 3600, off.abs() / 60 % 60) };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{zone}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

fn date(o: &mut Out, opts: &str) {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let t = d.as_secs() as i64;
    let mut f = vec![("epoch", t.to_string()), ("ns", d.subsec_nanos().to_string()), ("utc", js(&iso(t, false)))];
    if !opts.contains('u') {
        f.push(("local", js(&iso(t, true))));
        f.push(("tz", opt_str(std::env::var("TZ").ok().or_else(|| fs::read_link("/etc/localtime").ok().map(|p| p.to_string_lossy().trim_start_matches("/usr/share/zoneinfo/").to_string())))));
    }
    o.line(obj(&f));
}

fn paths(o: &mut Out, cmd: &str, opts: &str, ops: Vec<OsString>) {
    if ops.is_empty() {
        eprintln!("{cmd}: missing operand");
        o.status = 1;
        return;
    }
    for a in ops {
        let p = PathBuf::from(&a);
        let r = if cmd == "readlink" && !opts.contains('f') { fs::read_link(&p) } else { fs::canonicalize(&p) };
        match r {
            Ok(t) => o.line(obj(&[("path", jp(&p)), (if cmd == "readlink" && !opts.contains('f') { "target" } else { "resolved" }, jp(&t))])),
            Err(e) => o.err(cmd, &p.display(), &e),
        }
    }
}

fn env(o: &mut Out, names: Vec<OsString>) {
    if names.is_empty() {
        let mut v: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        v.sort();
        for (k, val) in v {
            o.line(obj(&[("name", js(&k.to_string_lossy())), ("value", js(&val.to_string_lossy()))]));
        }
        return;
    }
    for n in names {
        match std::env::var_os(&n) {
            Some(v) => o.line(obj(&[("name", js(&n.to_string_lossy())), ("value", js(&v.to_string_lossy()))])),
            None => o.status = 1,
        }
    }
}

/// md5sum, sha256sum, cksum: the command itself (without --json), its
/// lines as JSON
fn sums(o: &mut Out, cmd: &str, ops: Vec<OsString>) {
    let me = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("/bin/coreutils"));
    let child = std::process::Command::new(me)
        .arg(cmd)
        .args(&ops)
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return o.err(cmd, &"cannot run", &e),
    };
    let out = child.stdout.take().unwrap();
    for l in io::BufReader::new(out).lines().map_while(Result::ok) {
        if cmd == "cksum" {
            // CRC SIZE [NAME]
            let mut w = l.splitn(3, ' ');
            let (c, s, n) = (w.next().unwrap_or(""), w.next().unwrap_or(""), w.next());
            o.line(obj(&[("file", n.map(js).unwrap_or_else(|| "null".into())), ("crc", c.parse::<u64>().map(|v| v.to_string()).unwrap_or_else(|_| js(c))), ("bytes", s.parse::<u64>().map(|v| v.to_string()).unwrap_or_else(|_| js(s)))]));
        } else {
            // HASH  NAME (a name with \ or a newline starts the line with \)
            let escaped = l.starts_with('\\');
            let l = if escaped { &l[1..] } else { &l[..] };
            let (h, n) = l.split_once("  ").or_else(|| l.split_once(" *")).unwrap_or((l, "-"));
            let n = if escaped { n.replace("\\n", "\n").replace("\\\\", "\\") } else { n.to_string() };
            o.line(obj(&[("file", if n == "-" { "null".into() } else { js(&n) }), ("algorithm", js(if cmd == "md5sum" { "md5" } else { "sha256" })), ("hash", js(h))]));
        }
    }
    let code = child.wait().map(|s| s.code().unwrap_or(1)).unwrap_or(1);
    if code != 0 {
        o.status = code;
    }
}

/// Whether `util args` asks for JSON: --json before any --; env only on
/// its own (`env X=1 prog --json` is prog's option)
pub fn wants(util: &str, args: &[OsString]) -> bool {
    if !COMMANDS.contains(&util) {
        return false;
    }
    if util == "env" {
        return args.len() == 1 && args[0] == "--json";
    }
    args.iter().take_while(|a| *a != "--").any(|a| a == "--json")
}

/// Run `util` with `args` (its name not among them) as JSON: the exit status
pub fn run(util: &str, args: Vec<OsString>) -> i32 {
    // (-l, -1, -h, -k, -T: the JSON has every field and plain numbers
    // anyway, so they are taken and change nothing)
    let allowed = match util {
        "ls" => "aAdRLl1h",
        "stat" => "L",
        "du" => "sahk",
        "df" => "hkT",
        "date" => "u",
        "readlink" => "f",
        _ => "",
    };
    let (opts, ops) = match split(util, &args, allowed) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let mut o = Out { w: io::BufWriter::new(io::stdout()), status: 0 };
    match util {
        "ls" => ls(&mut o, &opts, ops),
        "stat" => stat(&mut o, &opts, ops),
        "wc" => wc(&mut o, ops),
        "du" => du(&mut o, &opts, ops),
        "df" => df(&mut o, ops),
        "id" => id(&mut o, ops),
        "whoami" => {
            let u = unsafe { libc::geteuid() };
            o.line(obj(&[("uid", u.to_string()), ("user", opt_str(user_name(u)))]));
        }
        "uname" => uname(&mut o),
        "date" => date(&mut o, &opts),
        "pwd" => match std::env::current_dir() {
            Ok(d) => o.line(obj(&[("path", jp(&d))])),
            Err(e) => o.err("pwd", &"the current directory", &e),
        },
        "nproc" => {
            let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
            o.line(obj(&[("cpus", n.to_string())]));
        }
        "realpath" | "readlink" => paths(&mut o, util, &opts, ops),
        "env" | "printenv" => env(&mut o, ops),
        "md5sum" | "sha256sum" | "cksum" => sums(&mut o, util, ops),
        _ => return 2,
    }
    let _ = o.w.flush();
    o.status
}

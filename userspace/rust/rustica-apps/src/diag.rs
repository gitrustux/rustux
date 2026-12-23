// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Diagnostic reports (FoxLabs AI2, 2026-12-10; docs/LAB.md): what
//! `diagreport` and FoxLabs share. Std only, so its tests run on the host
//! (`rustc --test`).
//!
//! A report is a folder, `rustica-diag-DATE-N/`:
//!
//! ```text
//!   manifest.json   the format, topic, device, when, the version, the files,
//!                   the redactions made (kinds and counts, never the values),
//!                   what the user changed in review
//!   description.txt what the user wrote, if anything
//!   system/         version, command line, uptime, memory
//!   hardware/       hwinfo --json, lsusb --json, lspci -vv; with
//!                   --registers, registers.txt and .json (devctl dump)
//!   drivers/        devctl, its events, the topic's drivers' last lines
//!   logs/           dmesg, the system log's lines for the topic's services
//!   services/       the topic's own state (soundctl, ip, lsblk, bootctl...)
//!   tests/          the topic's quick tests (ping, a name looked up)
//! ```
//!
//! then packed as `rustica-diag-DATE-N.tar.gz` once reviewed. The values
//! replaced (the private map) are kept apart, in
//! `~/.cache/foxlabs/NAME.redactions` (0600), so the review screen can put
//! one back; they are never in the report.

#![allow(dead_code)]

use std::collections::HashMap;
use std::process::{Command, Stdio};

pub const FORMAT: u32 = 1;
pub const TOPICS: [&str; 8] = ["all", "audio", "network", "usb", "display", "storage", "boot", "browser"];

// ---- redaction ----

/// Replaces what could identify a person or a machine, the same value
/// always by the same placeholder (mac1, user1...), so a report stays
/// readable. Private IPv4 addresses stay (they say how the network is set
/// up); MAC addresses keep their maker's half.
pub struct Redactor {
    /// Names to replace (user and host names): the value, its kind
    names: Vec<(String, &'static str)>,
    /// value -> placeholder, by kind
    map: HashMap<String, String>,
    counts: HashMap<&'static str, usize>,
    next: HashMap<&'static str, usize>,
}

impl Redactor {
    pub fn new() -> Self {
        let mut r = Redactor { names: Vec::new(), map: HashMap::new(), counts: HashMap::new(), next: HashMap::new() };
        if let Ok(h) = std::fs::read_to_string("/etc/hostname") {
            r.add_name(h.trim(), "host");
        }
        // every person's account (uid 1000 and up) and whoever runs this
        if let Ok(p) = std::fs::read_to_string("/etc/passwd") {
            for l in p.lines() {
                let f: Vec<&str> = l.split(':').collect();
                if f.len() > 2 && f[2].parse::<u32>().is_ok_and(|u| (1000..60000).contains(&u)) {
                    r.add_name(f[0], "user");
                }
            }
        }
        for v in ["USER", "LOGNAME", "SUDO_USER"] {
            if let Ok(u) = std::env::var(v) {
                r.add_name(&u, "user");
            }
        }
        r
    }

    /// A name to replace (not "root", "rustica" or anything under 3 letters:
    /// too common to be anyone's)
    pub fn add_name(&mut self, n: &str, kind: &'static str) {
        let n = n.trim();
        if n.len() < 3 || ["root", "rustica", "rustux", "localhost", "nobody", "www-data"].contains(&n) {
            return;
        }
        if !self.names.iter().any(|(x, _)| x == n) {
            self.names.push((n.to_string(), kind));
            // longer first: "alice2" before "alice"
            self.names.sort_by_key(|(x, _)| std::cmp::Reverse(x.len()));
        }
    }

    fn placeholder(&mut self, value: &str, kind: &'static str) -> String {
        *self.counts.entry(kind).or_insert(0) += 1;
        if let Some(p) = self.map.get(value) {
            return p.clone();
        }
        let n = self.next.entry(kind).or_insert(0);
        *n += 1;
        let p = if kind.contains("ipv6") { format!("{kind}-{n}") } else { format!("{kind}{n}") };
        self.map.insert(value.to_string(), p.clone());
        p
    }

    /// The kinds replaced and how many times (for the manifest)
    pub fn counts(&self) -> Vec<(String, usize)> {
        let mut v: Vec<(String, usize)> = self.counts.iter().map(|(k, n)| (k.to_string(), *n)).collect();
        v.sort();
        v
    }

    /// placeholder -> the value it replaced (the private map)
    pub fn private_map(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = self.map.iter().map(|(val, p)| (p.clone(), val.clone())).collect();
        v.sort();
        v
    }

    pub fn apply(&mut self, text: &str) -> String {
        let b = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        while i < b.len() {
            let boundary = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b':' || b[i - 1] == b'.');
            // aa:bb:cc:dd:ee:ff: the maker's half kept
            if boundary && i + 17 <= b.len() && is_mac(&b[i..i + 17]) && !b.get(i + 17).is_some_and(|c| c.is_ascii_hexdigit() || *c == b':') {
                let mac = text[i..i + 17].to_ascii_lowercase();
                if mac != "00:00:00:00:00:00" && mac != "ff:ff:ff:ff:ff:ff" {
                    let p = self.placeholder(&mac, "mac");
                    out.push_str(&text[i..i + 9]);
                    out.push_str(&p);
                } else {
                    out.push_str(&text[i..i + 17]);
                }
                i += 17;
                continue;
            }
            if boundary && b[i].is_ascii_digit() {
                if let Some((len, ip)) = ipv4(&text[i..]) {
                    let s = &text[i..i + len];
                    if is_public(ip) {
                        let p = self.placeholder(s, "public-ip");
                        out.push_str(&p);
                    } else {
                        out.push_str(s);
                    }
                    i += len;
                    continue;
                }
            }
            if boundary && b[i].is_ascii_hexdigit() || (boundary && b[i] == b':' && b.get(i + 1) == Some(&b':')) {
                if let Some(len) = ipv6_len(&text[i..]) {
                    let s = text[i..i + len].to_ascii_lowercase();
                    if s != "::1" && s != "::" {
                        let kind = if s.starts_with("fe80:") { "link-ipv6" } else { "ipv6" };
                        let p = self.placeholder(&s, kind);
                        out.push_str(&p);
                        i += len;
                        continue;
                    }
                }
            }
            // name@example.org
            if b[i] == b'@' && i > 0 {
                let start = out.rfind(|c: char| !(c.is_ascii_alphanumeric() || "._+-".contains(c))).map(|k| k + 1).unwrap_or(0);
                let local = out[start..].to_string();
                let rest = &text[i + 1..];
                let dlen = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-')).unwrap_or(rest.len());
                let domain = rest[..dlen].trim_end_matches('.');
                // (a real domain: letters at the end, "example.org"; not
                // usb@1-4.2, a USB device's place)
                let tld = domain.rsplit('.').next().unwrap_or("");
                if !local.is_empty() && domain.contains('.') && domain.len() > 3 && tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()) {
                    let whole = format!("{local}@{domain}");
                    let p = self.placeholder(&whole, "email");
                    out.truncate(start);
                    out.push_str(&p);
                    i += 1 + domain.len();
                    continue;
                }
            }
            let c = text[i..].chars().next().unwrap_or(' ');
            out.push(c);
            i += c.len_utf8();
        }
        // user and host names, whole words only
        for (n, kind) in self.names.clone() {
            let mut res = String::with_capacity(out.len());
            let mut rest = out.as_str();
            while let Some(k) = rest.find(n.as_str()) {
                let before = rest[..k].chars().last();
                let after = rest[k + n.len()..].chars().next();
                let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-');
                res.push_str(&rest[..k]);
                if word(before) || word(after) {
                    res.push_str(&n);
                } else {
                    let p = self.placeholder(&n, kind);
                    res.push_str(&p);
                }
                rest = &rest[k + n.len()..];
            }
            res.push_str(rest);
            out = res;
        }
        out
    }
}

fn is_mac(b: &[u8]) -> bool {
    (0..17).all(|k| if k % 3 == 2 { b[k] == b':' || b[k] == b'-' } else { b[k].is_ascii_hexdigit() }) && b[2] == b[5]
}

fn ipv4(t: &str) -> Option<(usize, [u8; 4])> {
    let b = t.as_bytes();
    let mut ip = [0u8; 4];
    let mut i = 0;
    for (k, part) in ip.iter_mut().enumerate() {
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() && i - start < 3 {
            i += 1;
        }
        if i == start {
            return None;
        }
        *part = t[start..i].parse::<u16>().ok().filter(|v| *v < 256)? as u8;
        if k < 3 {
            if b.get(i) != Some(&b'.') {
                return None;
            }
            i += 1;
        }
    }
    // not part of a longer number or a version (1.2.3.4.5)
    if b.get(i).is_some_and(|c| c.is_ascii_digit()) || (b.get(i) == Some(&b'.') && b.get(i + 1).is_some_and(|c| c.is_ascii_digit())) {
        return None;
    }
    Some((i, ip))
}

/// Public servers everyone uses (DNS): kept, they say nothing of the user
const WELL_KNOWN: [[u8; 4]; 8] = [[1, 1, 1, 1], [1, 0, 0, 1], [8, 8, 8, 8], [8, 8, 4, 4], [9, 9, 9, 9], [149, 112, 112, 112], [208, 67, 222, 222], [208, 67, 220, 220]];

fn is_public(ip: [u8; 4]) -> bool {
    !(WELL_KNOWN.contains(&ip)
        || ip[0] == 10
        || ip[0] == 127
        || ip[0] == 0
        || ip[0] >= 224
        || (ip[0] == 192 && ip[1] == 168)
        || (ip[0] == 172 && (16..32).contains(&ip[1]))
        || (ip[0] == 169 && ip[1] == 254)
        || (ip[0] == 100 && (64..128).contains(&ip[1])))
}

/// The length of an IPv6 address at the start of t (with "::" or seven
/// colons, groups of at most four hex digits, a hex letter or "::" in
/// it: not a time like 19:40:46 or a MAC), or None
fn ipv6_len(t: &str) -> Option<usize> {
    let b = t.as_bytes();
    let mut i = 0;
    let mut colons = 0;
    let mut group = 0;
    let mut double = false;
    let mut letter = false;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_hexdigit() {
            group += 1;
            if group > 4 {
                return None;
            }
            letter |= c.is_ascii_alphabetic();
        } else if c == b':' {
            if i > 0 && b[i - 1] == b':' {
                if double {
                    break;
                }
                double = true;
            }
            colons += 1;
            group = 0;
        } else {
            break;
        }
        i += 1;
    }
    // a prefix length (/64) belongs to it
    let mut end = i;
    while end > 0 && b[end - 1] == b':' && !(end >= 2 && b[end - 2] == b':') {
        end -= 1;
    }
    if b.get(end).is_some_and(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let ok = (double && colons >= 2 || colons == 7) && (letter || double) && colons >= 2;
    if !ok {
        return None;
    }
    Some(end)
}

// ---- collecting ----

/// A command's output (stdout then stderr), never failing: a missing
/// program or an error is said in the text
pub fn run(cmd: &str, args: &[&str]) -> String {
    match Command::new(cmd).args(args).stdin(Stdio::null()).output() {
        Ok(o) => {
            let mut t = String::from_utf8_lossy(&o.stdout).to_string();
            let e = String::from_utf8_lossy(&o.stderr);
            if !e.trim().is_empty() {
                t.push_str(&e);
            }
            if !o.status.success() && t.trim().is_empty() {
                t = format!("({cmd} ended with {})\n", o.status);
            }
            t
        }
        Err(e) => format!("({cmd} could not run: {e})\n"),
    }
}

/// As root: directly when already root, otherwise through sudo with the
/// password given (a line on its stdin). None: no password and not root
/// (sudo is not tried, so no failed attempt is counted), or the password
/// was not accepted
pub fn run_admin(password: Option<&str>, cmd: &str, args: &[&str]) -> Option<String> {
    use std::io::Write;
    if is_root() {
        return Some(run(cmd, args));
    }
    // (LB7: a user in adm reads the system log without the password)
    if cmd == "/bin/logs" && can_read_log() {
        return Some(run(cmd, args));
    }
    let password = password?;
    let mut c = Command::new("/bin/sudo");
    c.args(["-S", cmd]).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let o = c
        .spawn()
        .and_then(|mut ch| {
            if let Some(mut si) = ch.stdin.take() {
                let _ = writeln!(si, "{password}");
            }
            ch.wait_with_output()
        })
        .ok()?;
    let err = String::from_utf8_lossy(&o.stderr).to_lowercase();
    if !o.status.success() && (err.contains("password") || err.contains("sudo") || err.contains("not allowed")) {
        return None;
    }
    Some(String::from_utf8_lossy(&o.stdout).to_string())
}

pub fn is_root() -> bool {
    run("/bin/id", &["-u"]).trim() == "0"
}

/// What a topic looks at
pub struct Plan {
    /// drivers whose last lines go in (by name; empty: all of them)
    pub drivers: Vec<&'static str>,
    /// PCI classes whose devices' drivers go in ("02" network)
    pub classes: Vec<&'static str>,
    /// the system log's units
    pub units: Vec<&'static str>,
    /// kernel log lines containing one of these (case ignored; empty: all)
    pub kernel: Vec<&'static str>,
    /// services/NAME.txt: a command and its arguments
    pub services: Vec<(&'static str, &'static str, Vec<&'static str>)>,
    /// The system log's lines with one of these only (empty: all of the
    /// units' lines): the browser's, among the desktop session's
    pub grep: Vec<&'static str>,
}

/// Services that show more to the administrator (run through sudo when the
/// password was given): the boots in the log, the disks' filesystems
const ADMIN_SERVICES: [&str; 2] = ["boots", "lsblk"];

pub fn plan(topic: &str) -> Plan {
    let mut p = Plan { drivers: vec![], classes: vec![], units: vec!["devmgr"], kernel: vec![], services: vec![], grep: vec![] };
    let add = |t: &str, p: &mut Plan| match t {
        "audio" => {
            p.drivers.extend(["hda"]);
            p.classes.push("04");
            p.units.push("sound");
            p.kernel.extend(["hda", "sound"]);
            p.services.push(("soundctl", "/bin/soundctl", vec!["status"]));
        }
        "network" => {
            p.drivers.extend(["e1000e", "igc", "rtl8125", "virtio-net"]);
            p.classes.push("02");
            p.units.extend(["netd", "timesync", "sshd"]);
            p.kernel.extend(["e1000e", "igc", "rtl8125", "virtio-net", "net"]);
            p.services.push(("ip-addr", "/bin/ip", vec!["addr"]));
            p.services.push(("ip-route", "/bin/ip", vec!["route"]));
            p.services.push(("ip6-route", "/bin/ip", vec!["-6", "route"]));
            p.services.push(("netcfg", "/bin/netcfg", vec![]));
            p.services.push(("resolv.conf", "/bin/cat", vec!["/etc/resolv.conf"]));
            p.services.push(("ss", "/bin/ss", vec!["-t", "-u", "-a", "-n"]));
        }
        "usb" => {
            p.drivers.extend(["usb-storage"]);
            p.classes.push("0c");
            p.kernel.extend(["usb"]);
            p.services.push(("lsusb-tree", "/bin/lsusb", vec!["-t"]));
        }
        "display" => {
            p.drivers.extend(["display", "virtio-gpu"]);
            p.classes.push("03");
            p.units.push("desktop");
            p.kernel.extend(["gop", "display", "framebuffer", "virtio-gpu", "fault"]);
            p.services.push(("display", "/bin/devctl", vec!["status", "display"]));
            p.services.push(("display-lines", "/bin/devctl", vec!["lines", "display"]));
        }
        "storage" => {
            p.drivers.extend(["nvme", "virtio-blk", "usb-storage"]);
            p.classes.push("01");
            p.units.push("mounts");
            p.kernel.extend(["nvme", "usb", "blk", "ext", "fat", "mount"]);
            p.services.push(("lsblk", "/bin/lsblk", vec!["-f"]));
            p.services.push(("df", "/bin/df", vec!["-h"]));
            // the filesystem service's connections in use (IUsed of 1000)
            p.services.push(("fsd-connections", "/bin/df", vec!["-i", "/run"]));
            p.services.push(("fstab", "/bin/cat", vec!["/etc/fstab"]));
            p.services.push(("mtab", "/bin/cat", vec!["/etc/mtab"]));
        }
        "boot" => {
            p.units.extend(["init", "logd", "mounts"]);
            p.services.push(("bootctl", "/bin/bootctl", vec!["status"]));
            p.services.push(("efibootmgr", "/bin/efibootmgr", vec![]));
            p.services.push(("svc", "/bin/svc", vec!["list"]));
            p.services.push(("boots", "/bin/logs", vec!["--list-boots"]));
        }
        "browser" => {
            // (LB6: the browser's log is in the desktop session's)
            p.units = vec!["desktop"];
            p.grep.extend(["browser:", "appctl:", "org.rustica.browser"]);
            p.kernel.extend(["netsurf", "fault"]);
            p.services.push(("browser-package", "/bin/rpg", vec!["show", "org.rustica.browser"]));
            p.services.push(("browser-threads", "/bin/threads", vec!["netsurf"]));
            p.services.push(("default-apps", "/bin/sh", vec!["-c", "cat ~/.config/rustica/defaults 2>/dev/null"]));
            // (2026-12-17) pages' own errors, the newest 150: why a page
            // stopped when the browser did not
            p.services.push(("page-errors", "/bin/sh", vec!["-c", "cat ~/.local/share/apps/org.rustica.browser/page-errors.txt ~/.local/share/netsurf/page-errors.txt 2>/dev/null | tail -n 150"]));
        }
        _ => {}
    };
    if topic == "all" {
        for t in TOPICS.iter().skip(1).filter(|t| **t != "browser") {
            add(t, &mut p);
        }
        p.drivers.clear(); // all of them
        p.classes.clear();
        p.kernel.clear();
    } else {
        add(topic, &mut p);
    }
    p
}

/// A report being made: its folder and what went in
pub struct Report {
    pub dir: String,
    pub topic: String,
    pub device: String,
    pub files: Vec<String>,
    pub notes: Vec<String>,
    pub red: Option<Redactor>,
}

impl Report {
    pub fn put(&mut self, rel: &str, text: &str) {
        let text = match &mut self.red {
            Some(r) => r.apply(text),
            None => text.to_string(),
        };
        let path = format!("{}/{rel}", self.dir);
        if let Some(p) = std::path::Path::new(&path).parent() {
            let _ = std::fs::create_dir_all(p);
        }
        if std::fs::write(&path, text).is_ok() {
            self.files.push(rel.to_string());
        }
    }
}

/// A new folder for a report: DIR/rustica-diag-DATE-N (N from 1)
pub fn new_dir(base: &str, date: &str) -> String {
    let _ = std::fs::create_dir_all(base);
    for n in 1.. {
        let d = format!("{base}/rustica-diag-{date}-{n}");
        if !std::path::Path::new(&d).exists() && !std::path::Path::new(&format!("{d}.tar.gz")).exists() {
            return d;
        }
    }
    unreachable!()
}

pub fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// The report: collect, write, the manifest; the private map apart.
/// `logs`: the system log wanted (it is root's and adm's): read directly
/// by root, otherwise through sudo with `admin`, the administrator's
/// password (None: not tried)
#[allow(clippy::too_many_arguments)]
/// Where the register lists are (FoxLabs AI2b, R1): DRIVER.regs
pub const REGS_DIR: &str = "/usr/share/hwdb/regs";

pub fn make(base: &str, date: &str, version: &str, topic: &str, device: &str, description: &str, redact: bool, logs: bool, admin: Option<&str>, private_dir: &str) -> Report {
    make_with(base, date, version, topic, device, description, redact, logs, admin, private_dir, false)
}

/// make, and with registers: hardware/registers.txt and registers.json,
/// devctl dump of the report's devices whose driver has a register list
/// (as root: the password; the private registers and the PCIe serial
/// number left out)
pub fn make_with(base: &str, date: &str, version: &str, topic: &str, device: &str, description: &str, redact: bool, logs: bool, admin: Option<&str>, private_dir: &str, registers: bool) -> Report {
    let dir = new_dir(base, date);
    let _ = std::fs::create_dir_all(&dir);
    let mut r = Report { dir: dir.clone(), topic: topic.into(), device: device.into(), files: vec![], notes: vec![], red: if redact { Some(Redactor::new()) } else { None } };
    let p = plan(topic);
    if !description.trim().is_empty() {
        r.put("description.txt", description);
    }
    // system
    let mut sys = run("/bin/uname", &["-a"]);
    sys += &std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    sys += &format!("command line: {}", std::fs::read_to_string("/run/cmdline").unwrap_or_default());
    sys += &run("/bin/uptime", &[]);
    sys += &run("/bin/free", &["-h"]);
    r.put("system/system.txt", &sys);
    // hardware
    r.put("hardware/hwinfo.json", &run("/bin/hwinfo", &["--json"]));
    r.put("hardware/hwinfo.txt", &run("/bin/hwinfo", &[]));
    r.put("hardware/lsusb.json", &run("/bin/lsusb", &["--json"]));
    // (LB7) FoxLabs' GPU report: the display path, each GPU, what its driver needs
    if topic == "all" || topic == "display" {
        r.put("hardware/gpu.txt", &run("/bin/foxlabs", &["--report", "gpu", "--stdout"]));
    }
    if device.is_empty() {
        r.put("hardware/lspci.txt", &run("/bin/lspci", &["-vv", "-nn", "-k"]));
    } else {
        r.put("hardware/device.txt", &run("/bin/hwinfo", &["--device", device]));
        if device.contains(':') && !device.starts_with("usb") {
            r.put("hardware/lspci.txt", &run("/bin/lspci", &["-vv", "-nn", "-k", "-s", device]));
        }
    }
    // drivers: all their states and events; the topic's lines
    r.put("drivers/devctl.json", &run("/bin/devctl", &["status", "--json"]));
    r.put("drivers/events.txt", &run("/bin/devctl", &["events"]));
    let states = run("/bin/devctl", &["status"]);
    let pci_classes = run("/bin/hwinfo", &["--json"]);
    let mut lines = String::new();
    let mut dump_places: Vec<String> = Vec::new();
    for l in states.lines().skip(1) {
        let w: Vec<&str> = l.split_whitespace().collect();
        if w.len() < 2 || w[1] == "-" {
            continue;
        }
        let (place, drv) = (w[0], w[1]);
        let wanted = if !device.is_empty() {
            place == device
        } else {
            p.drivers.is_empty() && p.classes.is_empty() || p.drivers.contains(&drv) || p.classes.iter().any(|c| pci_classes.contains(&format!("\"where\": \"{place}\", \"vendor\"")) && class_of(&pci_classes, place).starts_with(c))
        };
        if wanted {
            lines += &format!("== {place} {drv} ==\n{}\n", run("/bin/devctl", &["lines", place]));
            if place.contains(':') && !place.starts_with("usb") && std::path::Path::new(&format!("{REGS_DIR}/{drv}.regs")).exists() {
                dump_places.push(place.to_string());
            }
        }
    }
    r.put("drivers/lines.txt", &lines);
    if registers {
        let (mut txt, mut js, mut refused) = (String::new(), Vec::new(), false);
        for place in &dump_places {
            match (run_admin(admin, "/bin/devctl", &["dump", place]), run_admin(admin, "/bin/devctl", &["dump", place, "--json"])) {
                (Some(t), Some(j)) => {
                    txt += &format!("{t}\n");
                    if let (Some(a), Some(b)) = (j.find('{'), j.rfind('}')) {
                        js.push(j[a..=b].to_string());
                    }
                }
                _ => refused = true,
            }
        }
        if refused && js.is_empty() {
            r.notes.push(if admin.is_some() { "the registers are not in it: the password was not accepted".into() } else { "the registers are not in it: they need the administrator's password".into() });
        } else if dump_places.is_empty() {
            r.notes.push("no registers: none of its devices' drivers has a register list".into());
        } else {
            r.put("hardware/registers.txt", &txt);
            r.put("hardware/registers.json", &format!("[{}]\n", js.join(",\n")));
        }
    }
    // logs: the kernel's (anyone's), the system log's (the administrator's)
    let dm = run("/bin/dmesg", &[]);
    let kernel: String = if p.kernel.is_empty() {
        dm
    } else {
        dm.lines().filter(|l| {
            let l = l.to_lowercase();
            p.kernel.iter().any(|k| l.contains(k)) || l.contains("fault") || l.contains("panic")
        }).map(|l| format!("{l}\n")).collect()
    };
    r.put("logs/kernel.txt", &kernel);
    // (AI2b R3) the previous boot's kernel log, if the crash log kept it
    if topic == "all" || topic == "boot" {
        let prev = run("/bin/dmesg", &["--previous"]);
        if !prev.trim().is_empty() {
            r.put("logs/previous-boot.txt", &prev);
        }
    }
    let mut args: Vec<&str> = vec!["-b", "-n", "3000", "-o", "short-iso"];
    if topic != "all" {
        for u in &p.units {
            args.push("-u");
            args.push(u);
        }
    }
    let log = if logs { run_admin(admin, "/bin/logs", &args) } else { None };
    match log {
        Some(t) => {
            let t = if p.grep.is_empty() { t } else { t.lines().filter(|l| p.grep.iter().any(|g| l.contains(g))).map(|l| format!("{l}\n")).collect() };
            r.put("logs/system.txt", &collapse(&t, 3))
        }
        None if !logs => r.notes.push("the system log was left out".into()),
        None if admin.is_some() => r.notes.push("the system log is not in it: the password was not accepted".into()),
        None => r.notes.push("the system log is not in it: it needs the administrator's password".into()),
    }
    if logs && (topic == "boot" || topic == "all") {
        if let Some(t) = run_admin(admin, "/bin/logs", &["-b", "-1", "-p", "warning", "-n", "500", "-o", "short-iso"]) {
            r.put("logs/previous-boot-warnings.txt", &t);
        }
        // How the previous boot ended, every line (2026-12-21, L2: a boot
        // that locked up shows its last minutes here after the restart)
        if let Some(t) = run_admin(admin, "/bin/logs", &["-b", "-1", "-n", "400", "-o", "short-iso"]) {
            r.put("logs/previous-boot-end.txt", &collapse(&t, 3));
        }
    }
    // the topic's services
    for (name, cmd, a) in &p.services {
        let out = if logs && ADMIN_SERVICES.contains(name) { run_admin(admin, cmd, a).unwrap_or_else(|| run(cmd, a)) } else { run(cmd, a) };
        r.put(&format!("services/{name}.txt"), &out);
    }
    // the browser: the last site suite's report (FoxLabs > Browser)
    if topic == "browser" {
        let home = std::env::var("HOME").unwrap_or_default();
        let mut suites: Vec<String> = std::fs::read_dir(format!("{home}/Diagnostics"))
            .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.starts_with("browser-suite-")).collect())
            .unwrap_or_default();
        suites.sort();
        if let Some(last) = suites.last() {
            if let Ok(t) = std::fs::read_to_string(format!("{home}/Diagnostics/{last}/report.txt")) {
                r.put("tests/browser-suite.txt", &format!("{last}\n{t}"));
            }
        }
    }
    // quick tests
    if topic == "network" || topic == "all" {
        let mut t = String::new();
        let route = run("/bin/ip", &["route"]);
        if let Some(gw) = route.lines().find(|l| l.starts_with("default via ")).and_then(|l| l.split_whitespace().nth(2)) {
            t += &format!("$ ping -c 3 {gw}   (the router)\n{}\n", run("/bin/ping", &["-c", "3", gw]));
        } else {
            t += "no default route: no router to ping\n\n";
        }
        t += &format!("$ host rustux.com\n{}\n", run("/bin/host", &["rustux.com"]));
        t += &format!("$ ping -c 2 1.1.1.1\n{}\n", run("/bin/ping", &["-c", "2", "1.1.1.1"]));
        r.put("tests/network.txt", &t);
    }
    write_manifest(&r, version, date, &[]);
    // the private map, apart (to put values back in review)
    if let Some(red) = &r.red {
        let _ = std::fs::create_dir_all(private_dir);
        let name = dir.rsplit('/').next().unwrap_or("report");
        let path = format!("{private_dir}/{name}.redactions");
        let text: String = red.private_map().iter().map(|(p, v)| format!("{p}\t{v}\n")).collect();
        if std::fs::write(&path, text).is_ok() {
            set_mode(&path, 0o600);
        }
    }
    r
}

fn class_of(hwinfo_json: &str, place: &str) -> String {
    let key = format!("\"where\": \"{place}\"");
    hwinfo_json
        .find(&key)
        .and_then(|i| hwinfo_json[i..].find("\"class\": \"").map(|j| i + j + 10))
        .map(|k| hwinfo_json[k..k + 2].to_string())
        .unwrap_or_default()
}

pub fn set_mode(path: &str, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

/// The manifest, written again after review (`changes`: what the user did)
pub fn write_manifest(r: &Report, version: &str, date: &str, changes: &[String]) {
    let mut files = r.files.clone();
    files.sort();
    files.dedup();
    let mut j = format!("{{\n  \"format\": {FORMAT},\n  \"made_by\": \"diagreport (FoxLabs)\",\n  \"topic\": {},\n  \"device\": {},\n  \"date\": {},\n  \"version\": {},\n",
        json_str(&r.topic), json_str(&r.device), json_str(date), json_str(version));
    j += "  \"files\": [";
    for (k, f) in files.iter().enumerate() {
        let size = std::fs::metadata(format!("{}/{f}", r.dir)).map(|m| m.len()).unwrap_or(0);
        j += &format!("{}\n    {{\"path\": {}, \"bytes\": {size}}}", if k > 0 { "," } else { "" }, json_str(f));
    }
    j += "\n  ],\n  \"redacted\": ";
    match &r.red {
        Some(red) => {
            j += "{";
            for (k, (kind, n)) in red.counts().iter().enumerate() {
                j += &format!("{}{}: {n}", if k > 0 { ", " } else { "" }, json_str(kind));
            }
            j += "}";
        }
        None => j += "false",
    }
    j += ",\n  \"redaction_rules\": \"MAC addresses keep their maker's half; public IPv4 and all IPv6 addresses, user and host names and e-mail addresses are replaced, the same value by the same placeholder; private IPv4 addresses stay\",\n";
    j += "  \"notes\": [";
    for (k, n) in r.notes.iter().enumerate() {
        j += &format!("{}{}", if k > 0 { ", " } else { "" }, json_str(n));
    }
    j += "],\n  \"review\": [";
    for (k, c) in changes.iter().enumerate() {
        j += &format!("{}{}", if k > 0 { ", " } else { "" }, json_str(c));
    }
    j += "]\n}\n";
    let _ = std::fs::write(format!("{}/manifest.json", r.dir), j);
}

/// A log with the same message (numbers aside) more than `keep` times
/// kept to its first `keep`, the rest counted at the end (LB6: Google's
/// ad scripts' "unreachable code" warnings filled most of a browser log)
pub fn collapse(text: &str, keep: usize) -> String {
    let key = |l: &str| -> String {
        // the message: after "TAG[PID]: " (the time and host before it)
        let m = l.find("]: ").map(|i| &l[i + 3..]).unwrap_or(l);
        let mut k = String::with_capacity(m.len());
        let mut last_digit = false;
        for c in m.chars().take(120) {
            if c.is_ascii_digit() {
                if !last_digit {
                    k.push('#');
                }
                last_digit = true;
            } else {
                k.push(c);
                last_digit = false;
            }
        }
        k
    };
    let mut seen: HashMap<String, (usize, String)> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut out = String::with_capacity(text.len());
    for l in text.lines() {
        let k = key(l);
        let e = seen.entry(k.clone()).or_insert_with(|| {
            order.push(k.clone());
            (0, l.to_string())
        });
        e.0 += 1;
        if e.0 <= keep {
            out.push_str(l);
            out.push('\n');
        }
    }
    let left: Vec<&String> = order.iter().filter(|k| seen[*k].0 > keep).collect();
    if !left.is_empty() {
        out.push_str(&format!("\n== {} kinds of line repeated: the first {keep} of each are above; how many more ==\n", left.len()));
        for k in left {
            let (n, first) = &seen[k];
            out.push_str(&format!("{:>6} more  {}\n", n - keep, first.chars().take(240).collect::<String>()));
        }
    }
    out
}

// ---- review ----

/// The private map of a report: placeholder -> value
pub fn read_map(private_dir: &str, dir: &str) -> HashMap<String, String> {
    let name = dir.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    std::fs::read_to_string(format!("{private_dir}/{name}.redactions"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('\t').map(|(p, v)| (p.to_string(), v.to_string())))
        .collect()
}

/// The placeholders in a line (longest first, so mac12 before mac1)
pub fn placeholders_in(line: &str, map: &HashMap<String, String>) -> Vec<String> {
    let mut v: Vec<String> = map.keys().filter(|p| contains_word(line, p)).cloned().collect();
    v.sort_by_key(|p| std::cmp::Reverse(p.len()));
    v
}

fn contains_word(line: &str, p: &str) -> bool {
    let mut rest = line;
    while let Some(k) = rest.find(p) {
        let after = rest[k + p.len()..].chars().next();
        if !after.is_some_and(|c| c.is_ascii_digit()) {
            return true;
        }
        rest = &rest[k + p.len()..];
    }
    false
}

/// A line with its placeholders' values put back
pub fn restore_line(line: &str, map: &HashMap<String, String>) -> String {
    let mut out = line.to_string();
    for p in placeholders_in(line, map) {
        let v = &map[&p];
        let mut res = String::new();
        let mut rest = out.as_str();
        while let Some(k) = rest.find(p.as_str()) {
            let after = rest[k + p.len()..].chars().next();
            res.push_str(&rest[..k]);
            if after.is_some_and(|c| c.is_ascii_digit()) {
                res.push_str(&p);
            } else if p.starts_with("mac") && k >= 9 && rest[..k].ends_with(':') {
                // the maker's half is already there: the rest of the MAC
                res.truncate(res.len() - 9);
                res.push_str(v);
            } else {
                res.push_str(v);
            }
            rest = &rest[k + p.len()..];
        }
        res.push_str(rest);
        out = res;
    }
    out
}

/// Pack the reviewed folder as NAME.tar.gz beside it: its path
/// A redactor that goes on with a report's own placeholders: the values
/// its private map holds keep theirs, new ones get the next numbers
pub fn redactor_for(private_dir: &str, dir: &str) -> Redactor {
    let mut r = Redactor::new();
    for (p, v) in read_map(private_dir, dir) {
        // "mac3" -> mac, "link-ipv6-2" -> link-ipv6
        let (kind, n) = match p.rsplit_once('-').filter(|(k, _)| k.ends_with("ipv6")) {
            Some((k, n)) => (k.to_string(), n.parse::<usize>().unwrap_or(0)),
            None => {
                let k = p.trim_end_matches(|c: char| c.is_ascii_digit());
                (k.to_string(), p[k.len()..].parse::<usize>().unwrap_or(0))
            }
        };
        let Some(kind) = KINDS.iter().find(|k| **k == kind) else { continue };
        let next = r.next.entry(kind).or_insert(0);
        *next = (*next).max(n);
        r.map.insert(v, p);
    }
    r
}

/// Every kind of placeholder `Redactor` makes
const KINDS: [&str; 7] = ["mac", "public-ip", "ipv6", "link-ipv6", "host", "user", "email"];

/// Add a file to a report made before (a conversation with the assistant,
/// AI4): redacted as the report was (the same placeholders for the same
/// values), listed in its manifest, its private map kept up to date; a
/// packed copy beside it packed again. The report's name and the file's
/// path in it
pub fn add_file(dir: &str, private_dir: &str, rel: &str, text: &str) -> Result<String, String> {
    let dir = dir.trim_end_matches('/');
    let mpath = format!("{dir}/manifest.json");
    let mut m: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&mpath).map_err(|e| format!("{mpath}: {e}"))?).map_err(|e| format!("{mpath}: {e}"))?;
    let redacted = m["redacted"].is_object();
    let mut red = redactor_for(private_dir, dir);
    let out = if redacted { red.apply(text) } else { text.to_string() };
    let path = format!("{dir}/{rel}");
    if let Some(p) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, &out).map_err(|e| format!("{path}: {e}"))?;
    let files = m["files"].as_array_mut().ok_or("the manifest has no files")?;
    files.retain(|f| f["path"].as_str() != Some(rel));
    files.push(serde_json::json!({"path": rel, "bytes": out.len()}));
    if redacted {
        for (kind, n) in red.counts() {
            let had = m["redacted"][&kind].as_u64().unwrap_or(0);
            m["redacted"][&kind] = serde_json::json!(had + n as u64);
        }
        let name = dir.rsplit('/').next().unwrap_or("report");
        let mp = format!("{private_dir}/{name}.redactions");
        let text: String = red.private_map().iter().map(|(p, v)| format!("{p}\t{v}\n")).collect();
        if std::fs::write(&mp, text).is_ok() {
            set_mode(&mp, 0o600);
        }
    }
    std::fs::write(&mpath, serde_json::to_string_pretty(&m).unwrap_or_default() + "\n").map_err(|e| e.to_string())?;
    if std::path::Path::new(&format!("{dir}.tar.gz")).exists() {
        pack(dir)?;
    }
    Ok(format!("{}/{rel}", dir.rsplit('/').next().unwrap_or(dir)))
}

pub fn pack(dir: &str) -> Result<String, String> {
    let d = dir.trim_end_matches('/');
    let (parent, name) = d.rsplit_once('/').ok_or("no folder")?;
    let out = format!("{d}.tar.gz");
    let o = Command::new("/bin/tar").args(["-czf", &out, "-C", parent, name]).output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
    }
    Ok(out)
}

// ---- crash reports (LB7) ----

/// A crash found: what crashed, how, its signature (the same crash, the
/// same signature: one report a boot, the rest counted) and its lines
#[derive(Clone, Debug, PartialEq)]
pub struct Crash {
    /// The line it was found by (a line found again is not a new crash)
    pub key: String,
    pub program: String,
    pub kind: String,
    pub signature: String,
    pub lines: Vec<String>,
}

/// A message with what changes between runs taken out: numbers, addresses
fn sig_text(s: &str) -> String {
    let mut o = String::new();
    let mut last = ' ';
    for c in s.chars() {
        let c2 = if c.is_ascii_digit() { '#' } else { c };
        if c2 == '#' && last == '#' {
            continue;
        }
        o.push(c2);
        last = c2;
    }
    o.replace("0x#", "#").chars().take(160).collect()
}

/// The crashes in the kernel's log, the drivers' events and (when it can
/// be read: root, adm) the system log
pub fn crashes_in(dmesg: &str, events: &str, system: &str) -> Vec<Crash> {
    let mut v = Vec::new();
    // [FAULT] Page fault (vector 0xE) in user mode, pid 0x60 rip=... program=NAME koid=N
    for l in dmesg.lines() {
        if let Some(i) = l.find("[FAULT] ") {
            let f = &l[i + 8..];
            let user = f.contains("in user mode");
            let program = f.split(" program=").nth(1).map(|r| r.split_whitespace().next().unwrap_or("").to_string()).unwrap_or_else(|| if user { "a program".into() } else { "the kernel".into() });
            let what = f.split(" (vector").next().unwrap_or("fault").to_string();
            let rip = f.split(" rip=").nth(1).and_then(|r| r.split_whitespace().next()).unwrap_or("");
            // (the place in the program: the low bits of rip, which stay
            // the same where programs load at the same address)
            v.push(Crash {
                key: l.trim().to_string(),
                program: program.clone(),
                kind: if user { what.to_lowercase() } else { format!("kernel {}", what.to_lowercase()) },
                signature: format!("{program}|{what}|{rip}"),
                lines: vec![l.trim().to_string()],
            });
        }
    }
    // (AI2b R3) the crash log's word on the previous boot: a kernel panic
    // (from memory, or the firmware's variable), or no shutdown at all
    let dl: Vec<&str> = dmesg.lines().collect();
    for (k, l) in dl.iter().enumerate() {
        let Some(i) = l.find("[pstore] ") else { continue };
        let t = &l[i + 9..];
        let panic = t.split_once(") ended in a kernel panic: ").map(|x| x.1).or_else(|| t.strip_prefix("the firmware kept a kernel panic of boot ").and_then(|r| r.split_once(": ")).map(|x| x.1));
        let stopped = t.starts_with("the previous boot (") && t.contains(") ended without a shutdown");
        if panic.is_none() && !stopped {
            continue;
        }
        // with the lines after it ("| ..." and "its log is kept")
        let mut lines = vec![l.trim().to_string()];
        lines.extend(dl[k + 1..].iter().take_while(|x| x.contains("[pstore] | ") || x.contains("[pstore] its ")).map(|x| x.trim().to_string()));
        let (kind, signature) = match panic {
            Some(m) => ("kernel panic (the previous boot)".to_string(), format!("kernel|panic|{}", sig_text(m))),
            None => ("stopped without a shutdown (the previous boot)".to_string(), "kernel|no shutdown".to_string()),
        };
        // (the region and the variable tell of the same panic only once:
        // pstore says the variable's only when the region did not)
        v.push(Crash { key: l.trim().to_string(), program: "the kernel".into(), kind, signature, lines });
    }
    // devctl events: WHERE DRIVER gave up: ended 5 times in a row (code N)
    for l in events.lines() {
        if l.contains("gave up") {
            let w: Vec<&str> = l.split_whitespace().collect();
            let drv = w.iter().position(|x| *x == "gave").and_then(|i| i.checked_sub(1)).and_then(|i| w.get(i)).unwrap_or(&"a driver").to_string();
            v.push(Crash { key: l.trim().to_string(), program: drv.clone(), kind: "driver gave up".into(), signature: format!("{drv}|gave up|{}", sig_text(l.split("gave up").nth(1).unwrap_or(""))), lines: vec![l.trim().to_string()] });
        }
    }
    // Rust programs' panics, and the browser starting after a crash
    let sys: Vec<&str> = system.lines().collect();
    for (i, l) in sys.iter().enumerate() {
        // TIME HOST TAG[PID]: MESSAGE (or TAG: MESSAGE, logger's)
        let third = l.splitn(3, ' ').nth(2).unwrap_or(l);
        let (tagpart, msg) = third.split_once(": ").unwrap_or(("", third));
        let tag = tagpart.split('[').next().unwrap_or("").to_string();
        if let Some(k) = msg.find("panicked at ") {
            let program = if msg.starts_with("browser:") { "browser".to_string() } else { tag.clone() };
            let place = msg[k + 12..].split_whitespace().next().unwrap_or("").trim_end_matches(':').to_string();
            let mut lines: Vec<String> = sys[i.saturating_sub(5)..(i + 6).min(sys.len())].iter().map(|x| x.to_string()).collect();
            lines.dedup();
            v.push(Crash { key: l.to_string(), program: program.clone(), kind: "panic".into(), signature: format!("{program}|panic|{}", sig_text(&place)), lines });
        } else if msg.starts_with("browser: restored") && msg.contains("after a crash") {
            // (2026-12-21: with the browser's last lines before it, when
            // the log has them: what it was doing)
            let mut lines: Vec<String> = sys[..i].iter().rev().filter(|x| x.contains(" browser: ") && !x.contains("servo WARN")).take(12).map(|x| x.to_string()).collect();
            lines.reverse();
            lines.push(l.to_string());
            v.push(Crash { key: l.to_string(), program: "browser".into(), kind: "ended unexpectedly (found at its next start)".into(), signature: "browser|ended unexpectedly".into(), lines });
        }
    }
    v
}

/// The settings FoxLabs keeps (~/.config/foxlabs/settings: key=value)
pub fn setting(home: &str, key: &str) -> Option<String> {
    std::fs::read_to_string(format!("{home}/.config/foxlabs/settings"))
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{key}=")).map(|v| v.trim().to_string()))
}

pub fn set_setting(home: &str, key: &str, value: &str) {
    let path = format!("{home}/.config/foxlabs/settings");
    let _ = std::fs::create_dir_all(format!("{home}/.config/foxlabs"));
    let mut lines: Vec<String> = std::fs::read_to_string(&path).unwrap_or_default().lines().filter(|l| !l.starts_with(&format!("{key}="))).map(String::from).collect();
    lines.push(format!("{key}={value}"));
    let _ = std::fs::write(&path, lines.join("\n") + "\n");
}

/// Whether this user may read the system log without a password (adm)
pub fn can_read_log() -> bool {
    is_root() || std::fs::File::open("/var/log/system.log").is_ok()
}

/// A crash report: rustica-diag-crash-DATE-N (the inbox takes the
/// rustica-diag- prefix), packed at once; its manifest names the crash
pub fn make_crash(base: &str, date: &str, version: &str, c: &Crash, count: usize, private_dir: &str) -> Report {
    let dir = new_dir(base, &format!("crash-{date}"));
    let _ = std::fs::create_dir_all(&dir);
    let mut r = Report { dir: dir.clone(), topic: "crash".into(), device: String::new(), files: vec![], notes: vec![], red: Some(Redactor::new()) };
    r.put("crash.txt", &format!("program: {}\nwhat: {}\nsignature: {}\nseen this boot: {count}\n\n{}\n", c.program, c.kind, c.signature, c.lines.join("\n")));
    let mut sys = run("/bin/uname", &["-a"]);
    sys += &std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    sys += &run("/bin/uptime", &[]);
    sys += &run("/bin/free", &["-h"]);
    r.put("system/system.txt", &sys);
    r.put("hardware/hwinfo.txt", &run("/bin/hwinfo", &[]));
    let dm = run("/bin/dmesg", &[]);
    let tail: Vec<&str> = dm.lines().rev().take(200).collect();
    r.put("logs/kernel.txt", &tail.into_iter().rev().map(|l| format!("{l}\n")).collect::<String>());
    // (AI2b R3) a crash of the previous boot: the end of its log
    if c.kind.ends_with("(the previous boot)") {
        let prev = run("/bin/dmesg", &["--previous"]);
        let tail: Vec<&str> = prev.lines().rev().take(300).collect();
        if !tail.is_empty() {
            r.put("logs/previous-boot.txt", &tail.into_iter().rev().map(|l| format!("{l}\n")).collect::<String>());
        }
    }
    if can_read_log() {
        let g = if c.program == "browser" { "browser:".to_string() } else { c.program.clone() };
        let t = run("/bin/logs", &["-b", "-n", "400", "-o", "short-iso", "-g", &g]);
        r.put("logs/system.txt", &collapse(&t, 3));
    } else {
        r.notes.push("the system log is not in it (FoxLabs > Reports: let reports include it)".into());
    }
    write_manifest(&r, version, date, &[]);
    // the crash in the manifest (for rustux.com's grouping)
    let m = std::fs::read_to_string(format!("{dir}/manifest.json")).unwrap_or_default();
    let m = m.replacen("{\n", &format!("{{\n  \"crash\": {{\"program\": {}, \"kind\": {}, \"signature\": {}, \"count\": {count}}},\n", json_str(&c.program), json_str(&c.kind), json_str(&r.red.as_mut().map(|x| x.apply(&c.signature)).unwrap_or_default())), 1);
    let _ = std::fs::write(format!("{dir}/manifest.json"), m);
    if let Some(red) = &r.red {
        let _ = std::fs::create_dir_all(private_dir);
        let name = dir.rsplit('/').next().unwrap_or("report");
        let path = format!("{private_dir}/{name}.redactions");
        let text: String = red.private_map().iter().map(|(p, v)| format!("{p}\t{v}\n")).collect();
        if std::fs::write(&path, text).is_ok() {
            set_mode(&path, 0o600);
        }
    }
    r
}

/// The crashes not seen yet this boot: (crash, how many times now). The
/// signatures seen are kept in /tmp (memory: a new boot starts afresh)
pub fn new_crashes(uid: &str, found: Vec<Crash>) -> Vec<(Crash, usize)> {
    let path = format!("/tmp/foxlabs-crashes-{uid}");
    let mut seen: HashMap<String, usize> = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('\t').map(|(n, s)| (s.to_string(), n.parse().unwrap_or(0))))
        .collect();
    // lines already counted (the same log line found again) are skipped by
    // their text; the counts per signature go up for new ones
    let lpath = format!("/tmp/foxlabs-crash-lines-{uid}");
    let mut lines: std::collections::HashSet<String> = std::fs::read_to_string(&lpath).unwrap_or_default().lines().map(String::from).collect();
    let mut out = Vec::new();
    for c in found {
        if !lines.insert(c.key.clone()) {
            continue;
        }
        let n = seen.entry(c.signature.clone()).or_insert(0);
        *n += 1;
        if *n == 1 {
            out.push((c, 1));
        }
    }
    let _ = std::fs::write(&path, seen.iter().map(|(s, n)| format!("{n}\t{s}\n")).collect::<String>());
    let _ = std::fs::write(&lpath, lines.into_iter().map(|l| l + "\n").collect::<String>());
    set_mode(&path, 0o600);
    set_mode(&lpath, 0o600);
    out
}

// ---- sending (AI8-lite) ----

/// Where reports are sent: `url=` in /etc/foxlabs/upload.conf, else
/// rustux.com's inbox
/// rustux.com takes reports up to this size (web/diag/lib.php)
pub const MAX_SEND: u64 = 8 << 20;

pub const DEFAULT_URL: &str = "https://rustux.com/rustica/diag/upload.php";

pub fn upload_url() -> String {
    std::fs::read_to_string("/etc/foxlabs/upload.conf")
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.trim().strip_prefix("url=").map(|u| u.trim().to_string()))
        .filter(|u| u.starts_with("http"))
        .unwrap_or_else(|| DEFAULT_URL.to_string())
}

/// The receipt rustux.com gives
#[derive(Clone, Debug, PartialEq)]
pub struct Receipt {
    pub id: String,
    pub delete: String,
}

/// A string value of a flat JSON object (the server's answers)
fn json_field(j: &str, key: &str) -> Option<String> {
    let k = format!("\"{key}\"");
    let i = j.find(&k)? + k.len();
    let rest = j[i..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let mut out = String::new();
    let mut esc = false;
    for c in rest.chars() {
        match (esc, c) {
            (true, c) => {
                out.push(c);
                esc = false;
            }
            (false, '\\') => esc = true,
            (false, '"') => return Some(out),
            (false, c) => out.push(c),
        }
    }
    None
}

/// What the server answered, with its HTTP status (curl's -w line last)
pub fn parse_answer(out: &str) -> Result<Receipt, String> {
    let (body, code) = out.trim_end().rsplit_once('\n').unwrap_or(("", out.trim()));
    let code: u32 = code.trim().parse().unwrap_or(0);
    if code == 201 {
        if let (Some(id), Some(delete)) = (json_field(body, "id"), json_field(body, "delete")) {
            return Ok(Receipt { id, delete });
        }
    }
    Err(match (code, json_field(body, "error")) {
        (0, _) => "rustux.com could not be reached".to_string(),
        (_, Some(e)) => format!("rustux.com said: {e} ({code})"),
        _ => format!("rustux.com answered {code}"),
    })
}

/// Send a packed report (only ever when the user asks): its receipt
pub fn send(path: &str, url: &str) -> Result<Receipt, String> {
    if !path.ends_with(".tar.gz") || !std::path::Path::new(path).is_file() {
        return Err(format!("{path}: not a packed report (.tar.gz)"));
    }
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > MAX_SEND {
        return Err("the report is larger than 8 MB (rustux.com's limit): remove its largest files in the review".into());
    }
    let version = std::fs::read_to_string("/etc/os-release")
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix("VERSION_ID=").map(|v| v.trim_matches('"').to_string()))
        .unwrap_or_default();
    let o = Command::new("/bin/curl")
        .args(["-s", "-S", "-m", "180", "-H", "Content-Type: application/gzip", "-H", &format!("X-Rustica-Version: {version}"), "--data-binary", &format!("@{path}"), "-w", "\n%{http_code}", url])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("curl could not run: {e}"))?;
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    match parse_answer(&out) {
        Err(e) if !o.status.success() => Err(format!("{e}: {}", String::from_utf8_lossy(&o.stderr).trim())),
        r => r,
    }
}

/// ~/Diagnostics/sent.tsv: when, the file, the receipt's id, its delete link
pub fn record_sent(diag_dir: &str, file: &str, r: &Receipt, when: &str) {
    use std::io::Write;
    let path = format!("{diag_dir}/sent.tsv");
    let new = !std::path::Path::new(&path).exists();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        if new {
            let _ = writeln!(f, "# sent\tfile\treceipt\tdelete link (keep it private: it deletes the report)");
        }
        let name = file.rsplit('/').next().unwrap_or(file);
        let _ = writeln!(f, "{when}\t{name}\t{}\t{}", r.id, r.delete);
    }
    set_mode(&path, 0o600);
}

/// The reports sent: file name -> (when, receipt id, delete link)
pub fn sent_list(diag_dir: &str) -> HashMap<String, (String, String, String)> {
    std::fs::read_to_string(format!("{diag_dir}/sent.tsv"))
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.len() >= 4).then(|| (f[1].to_string(), (f[0].to_string(), f[2].to_string(), f[3].to_string())))
        })
        .collect()
}

/// A sent report deleted from rustux.com with its delete link (only ever
/// when the user asks): the link's own page, POSTed to, answering JSON
pub fn delete_sent(link: &str) -> Result<(), String> {
    if !link.starts_with("https://") && !link.starts_with("http://") {
        return Err("no delete link".into());
    }
    let o = Command::new("/bin/curl")
        .args(["-s", "-S", "-m", "60", "-X", "POST", "-H", "Accept: application/json", "-w", "\n%{http_code}", link])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("curl could not run: {e}"))?;
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    let (body, code) = out.rsplit_once('\n').unwrap_or(("", &out));
    match code.trim().parse::<u32>().unwrap_or(0) {
        200 => Ok(()),
        // (gone already: deleted before, or kept its 180 days)
        404 => Ok(()),
        0 => Err("rustux.com could not be reached".into()),
        c => Err(json_field(body, "error").map(|e| format!("rustux.com said: {e} ({c})")).unwrap_or(format!("rustux.com answered {c}"))),
    }
}

/// Reports taken off this computer (2026-12-17, FoxLabs' Clear): each
/// packed report, its unpacked folder beside it, its line in sent.tsv
/// (its delete link with it) and in .crashes-not-sent. How many went.
pub fn forget_reports(diag_dir: &str, names: &[String]) -> usize {
    let mut n = 0;
    for name in names {
        if !name.starts_with("rustica-diag-") || !name.ends_with(".tar.gz") || name.contains('/') {
            continue;
        }
        if std::fs::remove_file(format!("{diag_dir}/{name}")).is_ok() {
            n += 1;
        }
        let folder = format!("{diag_dir}/{}", name.trim_end_matches(".tar.gz"));
        if std::path::Path::new(&folder).is_dir() {
            let _ = std::fs::remove_dir_all(&folder);
        }
    }
    for (file, keep_header) in [("sent.tsv", true), (".crashes-not-sent", false)] {
        let path = format!("{diag_dir}/{file}");
        let Ok(t) = std::fs::read_to_string(&path) else { continue };
        let kept: Vec<&str> = t
            .lines()
            .filter(|l| (keep_header && l.starts_with('#')) || !names.iter().any(|n| l.split('\t').any(|f| f == n) || l.trim() == n))
            .collect();
        let mut text = kept.join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        let _ = std::fs::write(&path, text);
    }
    n
}

/// The packed reports in a folder, newest first
pub fn packed(diag_dir: &str) -> Vec<String> {
    let mut v: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(diag_dir)
        .map(|d| {
            d.flatten()
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    (n.starts_with("rustica-diag-") && n.ends_with(".tar.gz")).then(|| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), n))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v.reverse();
    v.into_iter().map(|(_, n)| n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red() -> Redactor {
        let mut r = Redactor { names: vec![], map: HashMap::new(), counts: HashMap::new(), next: HashMap::new() };
        r.add_name("labtest-host", "host");
        r.add_name("alice", "user");
        r
    }

    #[test]
    fn macs() {
        let mut r = red();
        let t = r.apply("eth0 52:54:00:12:34:56 and 52:54:00:12:34:56, eth1 00:d8:61:e4:17:25; zero 00:00:00:00:00:00");
        assert_eq!(t, "eth0 52:54:00:mac1 and 52:54:00:mac1, eth1 00:d8:61:mac2; zero 00:00:00:00:00:00");
    }

    #[test]
    fn ips() {
        let mut r = red();
        let t = r.apply("lease 10.0.2.15/24 router 192.168.1.1 to 203.0.113.7, again 203.0.113.7; dns 8.8.8.8; version 1.2.3.4.5; time 19:40:46");
        assert_eq!(t, "lease 10.0.2.15/24 router 192.168.1.1 to public-ip1, again public-ip1; dns 8.8.8.8; version 1.2.3.4.5; time 19:40:46");
    }

    #[test]
    fn ipv6() {
        let mut r = red();
        let t = r.apply("inet6 fe80::5054:ff:fe12:3456/64 and 2001:db8::1 lo ::1 at 12:30:45");
        assert_eq!(t, "inet6 link-ipv6-1/64 and ipv6-1 lo ::1 at 12:30:45");
    }

    #[test]
    fn names_and_email() {
        let mut r = red();
        let t = r.apply("labtest-host: /home/alice/x by alice (alice2 stays) mail alice.b@example.org.");
        assert_eq!(t, "host1: /home/user1/x by user1 (alice2 stays) mail email1.");
    }

    #[test]
    fn added_file_keeps_the_placeholders() {
        let t = std::env::temp_dir().join(format!("diag-add-{}", std::process::id()));
        let (dir, private) = (t.join("rustica-diag-x-1"), t.join("private"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&private).unwrap();
        std::fs::write(dir.join("manifest.json"), r#"{"files": [{"path": "a.txt", "bytes": 3}], "redacted": {"mac": 1}}"#).unwrap();
        std::fs::write(private.join("rustica-diag-x-1.redactions"), "mac1\t52:54:00:12:34:56\n").unwrap();
        let (d, p) = (dir.to_str().unwrap(), private.to_str().unwrap());
        let r = add_file(d, p, "conversations/c.md", "the card 52:54:00:12:34:56 and 52:54:00:ab:cd:ef").unwrap();
        assert_eq!(r, "rustica-diag-x-1/conversations/c.md");
        let out = std::fs::read_to_string(dir.join("conversations/c.md")).unwrap();
        assert_eq!(out, "the card 52:54:00:mac1 and 52:54:00:mac2");
        let m: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(m["files"].as_array().unwrap().len(), 2);
        assert_eq!(m["redacted"]["mac"], 3);
        let map = std::fs::read_to_string(private.join("rustica-diag-x-1.redactions")).unwrap();
        assert!(map.contains("mac1\t52:54:00:12:34:56") && map.contains("mac2\t52:54:00:ab:cd:ef"), "{map}");
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn restore() {
        let mut r = red();
        let t = r.apply("eth0 52:54:00:12:34:56 to 203.0.113.7 by alice");
        let map: HashMap<String, String> = r.private_map().into_iter().collect();
        assert_eq!(restore_line(&t, &map), "eth0 52:54:00:12:34:56 to 203.0.113.7 by alice");
        assert_eq!(placeholders_in(&t, &map).len(), 3);
    }

    #[test]
    fn usb_places_are_not_email() {
        let mut r = red();
        assert_eq!(r.apply("usb@1-4.2 keyboard; usb@0-13 hub; me@mail.example.com"), "usb@1-4.2 keyboard; usb@0-13 hub; email1");
    }

    #[test]
    fn repeats() {
        let l = "t h a[1]: warn at x.js:7101:15100: unreachable\n".repeat(5) + "t h a[1]: other\n" + &"t h a[1]: warn at x.js:7101:16921: unreachable\n".repeat(2);
        let c = collapse(&l, 3);
        assert_eq!(c.lines().filter(|x| x.contains("unreachable")).count(), 4);
        assert!(c.contains("     4 more  t h a[1]: warn at x.js:7101:15100"));
        assert!(c.contains("other"));
    }

    #[test]
    fn crashes() {
        let dm = "[  12.5] [FAULT] Page fault (vector 0xE) in user mode, pid 0x60 rip=0x1004c7 rsp=0x10 error=0x6 addr=0x0 program=netsurf koid=99\n[ 13.0] other";
        let ev = "12:00:01 00:03.0 edu gave up: ended 5 times in a row (code -1025)\n";
        let sys = "2026-12-11T09:00:00 host desktop[1114]: browser: restored 2 tabs after a crash\n2026-12-11T09:00:01 host desktop[1114]: thread 'main' panicked at src/x.rs:12:5:\n";
        let c = crashes_in(dm, ev, sys);
        assert_eq!(c.len(), 4);
        assert_eq!(c[0].program, "netsurf");
        assert_eq!(c[0].kind, "page fault");
        assert_eq!(c[1].program, "edu");
        assert_eq!(c[1].kind, "driver gave up");
        assert_eq!(c[2].signature, "browser|ended unexpectedly");
        assert_eq!(c[3].kind, "panic");
        assert_eq!(c[3].signature, "desktop|panic|src/x.rs:#:#");
        // (2026-12-21) the browser's lines before it go with it; the system
        // going down with the browser open is not the browser's crash
        let sys = "T host desktop[1]: browser: load https://a\nT host desktop[1]: browser: servo WARN x\nT host init[1]: other\nT host desktop[1]: browser: restored 1 tabs after a crash\nT host desktop[1]: browser: restored 3 tabs after the system restarted\n";
        let c = crashes_in("", "", sys);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].lines, vec!["T host desktop[1]: browser: load https://a", "T host desktop[1]: browser: restored 1 tabs after a crash"]);
    }

    #[test]
    fn previous_boot() {
        let dm = "[pstore] the previous boot (7) ended in a kernel panic: panicked at src/x.rs:12:5:\n[pstore] its log is kept: dmesg --previous\nother\n\
                  [pstore] the previous boot (8) ended without a shutdown or a panic (a reset, a hang, or the power): dmesg --previous has its last lines\n[pstore] | a\n[pstore] | b\n\
                  [pstore] the previous boot (9) ended with a restart or power-off\n[pstore] the firmware kept a kernel panic of boot 4: oops 0x1234\n";
        let c = crashes_in(dm, "", "");
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].kind, "kernel panic (the previous boot)");
        assert_eq!(c[0].signature, "kernel|panic|panicked at src/x.rs:#:#:");
        assert_eq!(c[0].lines.len(), 2);
        assert_eq!(c[1].kind, "stopped without a shutdown (the previous boot)");
        assert_eq!(c[1].lines.len(), 3);
        assert_eq!(c[2].signature, "kernel|panic|oops #x#");
    }

    #[test]
    fn answers() {
        let ok = "{\"id\":\"20261211-abc\",\"delete\":\"https://x/delete.php?id=1&token=2\",\"kept_days\":180}\n\n201";
        assert_eq!(parse_answer(ok), Ok(Receipt { id: "20261211-abc".into(), delete: "https://x/delete.php?id=1&token=2".into() }));
        assert_eq!(parse_answer("{\"error\":\"too many\"}\n429"), Err("rustux.com said: too many (429)".into()));
        assert_eq!(parse_answer("\n000"), Err("rustux.com could not be reached".into()));
    }

    #[test]
    fn topics() {
        assert!(plan("network").services.iter().any(|s| s.0 == "ip-addr"));
        assert!(plan("all").drivers.is_empty());
        assert!(plan("audio").drivers.contains(&"hda"));
        assert!(plan("browser").grep.contains(&"browser:") && plan("browser").units == vec!["desktop"]);
        assert!(plan("all").grep.is_empty());
    }
}

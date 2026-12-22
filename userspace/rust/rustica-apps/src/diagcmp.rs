// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! diagcompare's comparison (FoxLabs AI2b, R2; docs/LAB.md "Comparing with
//! Linux"): two reports' `hardware/registers.json` (a Linux reference
//! capture from tools/rx-refcapture.sh, a Rustica report from diagreport
//! --registers; or two of either), side by side.
//!
//! Devices are matched by vendor:device (several of the same: in order of
//! their PCI address); registers by name. Registers flagged "noise"
//! (pointers, DMA addresses, interrupt status) are listed apart: they
//! differ between any two readings. The configuration spaces are
//! compared by field: the header's fields by name (the BARs and the
//! interrupt line as noise: each system assigns them), then each
//! capability by its ID (the PCI Express capability's control and status
//! fields by name), then each extended capability's dwords.
//!
//! Tested by `cargo test --lib` on the host (scripts/run-refcapture-test.sh
//! runs the command on a capture and a report).

#![allow(dead_code)]

use serde_json::Value;

/// A device's dump (devctl dump --json, or rx-refcapture's)
#[derive(Clone, Debug)]
pub struct Dev {
    pub place: String,
    pub vendor: String,
    pub device: String,
    pub driver: String,
    pub regs: Vec<Reg>,
    pub config: Vec<u8>,
    pub serial_hidden: bool,
}

#[derive(Clone, Debug)]
pub struct Reg {
    pub name: String,
    pub where_: String,
    pub value: Option<String>,
    pub error: Option<String>,
    pub noise: bool,
    pub private: bool,
}

/// One report: where it came from and its devices
#[derive(Clone, Debug, Default)]
pub struct Side {
    pub label: String,
    pub made_by: String,
    pub version: String,
    pub devs: Vec<Dev>,
    pub notes: Vec<String>,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn hex(t: &str) -> Vec<u8> {
    (0..t.len() / 2).filter_map(|i| u8::from_str_radix(&t[2 * i..2 * i + 2], 16).ok()).collect()
}

/// registers.json's text: its devices
pub fn parse_dumps(text: &str) -> Result<Vec<Dev>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("registers.json: {e}"))?;
    let arr = v.as_array().ok_or("registers.json: not a list")?;
    let mut out = vec![];
    for d in arr {
        let mut regs = vec![];
        for r in d.get("registers").and_then(|x| x.as_array()).map(|a| a.as_slice()).unwrap_or(&[]) {
            let flags = s(r, "flags");
            let bar = r.get("bar").and_then(|x| x.as_u64()).unwrap_or(0);
            regs.push(Reg {
                name: s(r, "name"),
                where_: format!("bar{bar}+0x{:0>4}", s(r, "offset")),
                value: r.get("value").and_then(|x| x.as_str()).map(|x| x.to_string()),
                error: r.get("error").and_then(|x| x.as_str()).map(|x| x.to_string()),
                noise: flags.split_whitespace().any(|f| f == "noise"),
                private: flags.split_whitespace().any(|f| f == "private"),
            });
        }
        // (rx-refcapture: the Linux driver, and the Rustica driver its list is for)
        let drv = match (s(d, "driver"), s(d, "rustica_driver")) {
            (l, r) if !r.is_empty() && r != l => format!("{l} (Linux; Rustica's {r})"),
            (l, _) => l,
        };
        out.push(Dev {
            place: s(d, "where"),
            vendor: s(d, "vendor").to_lowercase(),
            device: s(d, "device").to_lowercase(),
            driver: drv,
            regs,
            config: hex(&s(d, "config")),
            serial_hidden: d.get("serial_hidden").and_then(|x| x.as_bool()).unwrap_or(false),
        });
    }
    Ok(out)
}

/// A report: a folder, or a .tar.gz (unpacked into a folder under tmp)
pub fn load(path: &str, tmp: &str) -> Result<Side, String> {
    let mut dir = path.trim_end_matches('/').to_string();
    if path.ends_with(".tar.gz") || path.ends_with(".tgz") {
        let to = format!("{tmp}/{}", path.rsplit('/').next().unwrap_or("r").trim_end_matches(".tar.gz").trim_end_matches(".tgz"));
        let _ = std::fs::remove_dir_all(&to);
        std::fs::create_dir_all(&to).map_err(|e| format!("{to}: {e}"))?;
        let tar = if std::path::Path::new("/bin/tar").exists() { "/bin/tar" } else { "tar" };
        let ok = std::process::Command::new(tar).args(["-xzf", path, "-C", &to]).status().map(|s| s.success()).unwrap_or(false);
        if !ok {
            return Err(format!("{path}: cannot unpack it"));
        }
        // its one folder
        dir = std::fs::read_dir(&to)
            .ok()
            .and_then(|mut d| d.find_map(|e| e.ok().filter(|e| e.path().is_dir()).map(|e| e.path().to_string_lossy().to_string())))
            .unwrap_or(to);
    }
    let man: Value = std::fs::read_to_string(format!("{dir}/manifest.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let regs = std::fs::read_to_string(format!("{dir}/hardware/registers.json")).map_err(|_| {
        format!("{path}: no hardware/registers.json (diagreport --registers, or tools/rx-refcapture.sh, makes it)")
    })?;
    Ok(Side {
        label: path.rsplit('/').next().unwrap_or(path).to_string(),
        made_by: s(&man, "made_by"),
        version: s(&man, "version"),
        devs: parse_dumps(&regs)?,
        notes: man.get("notes").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|n| n.as_str().map(|x| x.to_string())).collect()).unwrap_or_default(),
    })
}

/// The Linux captures in a folder (~/Diagnostics), the newest first
pub fn linux_captures(dir: &str) -> Vec<String> {
    let mut v: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    (n.starts_with("rustica-linuxref-") && n.ends_with(".tar.gz")).then(|| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), n))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v.reverse();
    v.into_iter().map(|(_, n)| n).collect()
}

/// A difference: what, the two values, whether it is noise
#[derive(Clone, Debug, PartialEq)]
pub struct Diff {
    pub name: String,
    pub where_: String,
    pub a: String,
    pub b: String,
    pub noise: bool,
}

/// A pair of devices, compared
#[derive(Clone, Debug, Default)]
pub struct DevCmp {
    pub id: String,
    pub a_place: String,
    pub b_place: String,
    pub a_driver: String,
    pub b_driver: String,
    pub regs: Vec<Diff>,
    pub regs_same: usize,
    /// read on one side only (an error or private on the other)
    pub regs_one_side: Vec<Diff>,
    pub config: Vec<Diff>,
    pub config_same: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Cmp {
    pub devs: Vec<DevCmp>,
    pub only_a: Vec<String>,
    pub only_b: Vec<String>,
}

fn rd(c: &[u8], off: usize, len: usize) -> Option<u64> {
    if off + len > c.len() {
        return None;
    }
    Some((0..len).fold(0u64, |v, i| v | (c[off + i] as u64) << (8 * i)))
}

/// The header's fields (type 0): name, offset, length, noise
const HEADER: [(&str, usize, usize, bool); 23] = [
    ("Vendor ID", 0x00, 2, false),
    ("Device ID", 0x02, 2, false),
    ("Command", 0x04, 2, false),
    ("Status", 0x06, 2, false),
    ("Revision ID", 0x08, 1, false),
    ("Class code", 0x09, 3, false),
    ("Cache line size", 0x0c, 1, false),
    ("Latency timer", 0x0d, 1, false),
    ("Header type", 0x0e, 1, false),
    ("BIST", 0x0f, 1, false),
    ("BAR0", 0x10, 4, true),
    ("BAR1", 0x14, 4, true),
    ("BAR2", 0x18, 4, true),
    ("BAR3", 0x1c, 4, true),
    ("BAR4", 0x20, 4, true),
    ("BAR5", 0x24, 4, true),
    ("Subsystem vendor ID", 0x2c, 2, false),
    ("Subsystem ID", 0x2e, 2, false),
    ("Expansion ROM", 0x30, 4, true),
    ("Capabilities pointer", 0x34, 1, false),
    ("Interrupt line", 0x3c, 1, true),
    ("Interrupt pin", 0x3d, 1, false),
    ("Max latency", 0x3f, 1, false),
];

fn cap_name(id: u8) -> String {
    match id {
        0x01 => "Power Management".into(),
        0x05 => "MSI".into(),
        0x09 => "Vendor Specific".into(),
        0x0d => "Bridge Subsystem".into(),
        0x10 => "PCI Express".into(),
        0x11 => "MSI-X".into(),
        0x12 => "SATA".into(),
        0x13 => "Advanced Features".into(),
        _ => format!("capability 0x{id:02x}"),
    }
}

fn ext_name(id: u16) -> String {
    match id {
        0x0001 => "Advanced Error Reporting".into(),
        0x0002 => "Virtual Channel".into(),
        0x0003 => "Device Serial Number".into(),
        0x0004 => "Power Budgeting".into(),
        0x000b => "Vendor Specific (extended)".into(),
        0x000d => "Access Control Services".into(),
        0x000e => "ARI".into(),
        0x0010 => "SR-IOV".into(),
        0x0015 => "Resizable BAR".into(),
        0x0018 => "Latency Tolerance Reporting".into(),
        0x0019 => "Secondary PCI Express".into(),
        0x001e => "L1 PM Substates".into(),
        0x0025 => "Data Link Feature".into(),
        0x0026 => "Physical Layer 16 GT/s".into(),
        0x0027 => "Lane Margining".into(),
        _ => format!("extended capability 0x{id:04x}"),
    }
}

/// The capabilities: (ID, its offset), in the list's order
fn caps(c: &[u8]) -> Vec<(u8, usize)> {
    let mut out = vec![];
    if rd(c, 0x06, 2).unwrap_or(0) & 0x10 == 0 {
        return out;
    }
    let mut p = rd(c, 0x34, 1).unwrap_or(0) as usize & !3;
    while p >= 0x40 && p + 2 <= c.len().min(256) && out.len() < 48 {
        out.push((c[p], p));
        p = c[p + 1] as usize & !3;
    }
    out
}

fn ext_caps(c: &[u8]) -> Vec<(u16, usize, usize)> {
    // (ID, offset, length: to the next one or 4096)
    let mut out: Vec<(u16, usize, usize)> = vec![];
    let mut p = 0x100;
    while p + 4 <= c.len() && out.len() < 64 {
        let h = rd(c, p, 4).unwrap_or(0) as u32;
        if h == 0 || h == 0xffff_ffff {
            break;
        }
        out.push(((h & 0xffff) as u16, p, 0));
        let next = (h >> 20) as usize;
        if next <= p {
            break;
        }
        p = next;
    }
    let mut offs: Vec<usize> = out.iter().map(|x| x.1).collect();
    offs.sort();
    for e in out.iter_mut() {
        let next = offs.iter().find(|&&o| o > e.1).copied().unwrap_or(c.len());
        e.2 = (next - e.1).min(64);
    }
    out
}

/// The PCI Express capability's fields: name, offset in it, length, noise
const PCIE: [(&str, usize, usize, bool); 10] = [
    ("PCIe Capabilities", 0x02, 2, false),
    ("Device Capabilities", 0x04, 4, false),
    ("Device Control", 0x08, 2, false),
    ("Device Status", 0x0a, 2, true),
    ("Link Capabilities", 0x0c, 4, false),
    ("Link Control", 0x10, 2, false),
    ("Link Status", 0x12, 2, false),
    ("Device Control 2", 0x28, 2, false),
    ("Link Control 2", 0x30, 2, false),
    ("Link Status 2", 0x32, 2, false),
];

fn fmt(v: Option<u64>, len: usize) -> String {
    match v {
        Some(v) => format!("0x{v:0w$x}", w = len * 2),
        None => "-".into(),
    }
}

fn cmp_config(a: &[u8], b: &[u8], out: &mut Vec<Diff>, same: &mut usize) {
    if a.len() < 64 || b.len() < 64 {
        return;
    }
    #[allow(clippy::too_many_arguments)]
    fn field(out: &mut Vec<Diff>, same: &mut usize, name: String, where_: String, va: Option<u64>, vb: Option<u64>, len: usize, noise: bool) {
        if va == vb {
            *same += 1;
        } else {
            out.push(Diff { name, where_, a: fmt(va, len), b: fmt(vb, len), noise });
        }
    }
    for (name, off, len, noise) in HEADER {
        field(out, same, name.into(), format!("0x{off:03x}"), rd(a, off, len), rd(b, off, len), len, noise);
    }
    let (ca, cb) = (caps(a), caps(b));
    let mut ids: Vec<u8> = ca.iter().chain(cb.iter()).map(|x| x.0).collect();
    ids.sort();
    ids.dedup();
    for id in ids {
        let (pa, pb) = (ca.iter().find(|x| x.0 == id).map(|x| x.1), cb.iter().find(|x| x.0 == id).map(|x| x.1));
        let name = cap_name(id);
        match (pa, pb) {
            (Some(pa), Some(pb)) => {
                let w = |p: usize| if pa == pb { format!("0x{p:03x}") } else { format!("0x{pa:03x}/0x{pb:03x}") };
                match id {
                    0x10 => {
                        for (f, off, len, noise) in PCIE {
                            field(out, same, format!("{name}: {f}"), w(pa + off), rd(a, pa + off, len), rd(b, pb + off, len), len, noise);
                        }
                    }
                    0x01 => field(out, same, format!("{name}: PMCSR"), w(pa + 4), rd(a, pa + 4, 2), rd(b, pb + 4, 2), 2, false),
                    0x05 => {
                        field(out, same, format!("{name}: Message Control"), w(pa + 2), rd(a, pa + 2, 2), rd(b, pb + 2, 2), 2, false);
                        // the address and data: each system's own
                        field(out, same, format!("{name}: Message Address"), w(pa + 4), rd(a, pa + 4, 4), rd(b, pb + 4, 4), 4, true);
                    }
                    0x11 => field(out, same, format!("{name}: Message Control"), w(pa + 2), rd(a, pa + 2, 2), rd(b, pb + 2, 2), 2, false),
                    _ => {
                        let len = (a.len().min(256) - pa).min(16);
                        for k in (2..len).step_by(2) {
                            field(out, same, format!("{name}: +0x{k:02x}"), w(pa + k), rd(a, pa + k, 2), rd(b, pb + k, 2), 2, false);
                        }
                    }
                }
            }
            (Some(_), None) => out.push(Diff { name, where_: String::new(), a: "present".into(), b: "absent".into(), noise: false }),
            (None, Some(_)) => out.push(Diff { name, where_: String::new(), a: "absent".into(), b: "present".into(), noise: false }),
            (None, None) => {}
        }
    }
    let (ea, eb) = (ext_caps(a), ext_caps(b));
    let mut ids: Vec<u16> = ea.iter().chain(eb.iter()).map(|x| x.0).collect();
    ids.sort();
    ids.dedup();
    for id in ids {
        let name = ext_name(id);
        let (pa, pb) = (ea.iter().find(|x| x.0 == id), eb.iter().find(|x| x.0 == id));
        match (pa, pb) {
            (Some(&(_, pa, la)), Some(&(_, pb, lb))) => {
                if id == 3 {
                    continue; // the serial number: never compared
                }
                // AER's status registers: errors seen, noise
                for k in (4..la.min(lb)).step_by(4) {
                    let noise = id == 1 && (k == 4 || k == 0x10);
                    field(out, same, format!("{name}: +0x{k:02x}"), format!("0x{:03x}", pa + k), rd(a, pa + k, 4), rd(b, pb + k, 4), 4, noise);
                }
            }
            (Some(_), None) => out.push(Diff { name, where_: String::new(), a: "present".into(), b: "absent".into(), noise: false }),
            (None, Some(_)) => out.push(Diff { name, where_: String::new(), a: "absent".into(), b: "present".into(), noise: false }),
            (None, None) => {}
        }
    }
}

fn cmp_dev(a: &Dev, b: &Dev) -> DevCmp {
    let mut c = DevCmp {
        id: format!("{}:{}", a.vendor, a.device),
        a_place: a.place.clone(),
        b_place: b.place.clone(),
        a_driver: a.driver.clone(),
        b_driver: b.driver.clone(),
        ..Default::default()
    };
    let show = |r: &Reg| match (&r.value, &r.error) {
        (Some(v), _) => format!("0x{v}"),
        (None, Some(e)) => format!("({e})"),
        (None, None) => "(private)".into(),
    };
    for ra in &a.regs {
        let rb = b.regs.iter().find(|r| r.name == ra.name);
        let Some(rb) = rb else {
            c.regs_one_side.push(Diff { name: ra.name.clone(), where_: ra.where_.clone(), a: show(ra), b: "(not in its list)".into(), noise: ra.noise });
            continue;
        };
        match (&ra.value, &rb.value) {
            (Some(x), Some(y)) if x == y => c.regs_same += 1,
            (Some(_), Some(_)) => c.regs.push(Diff { name: ra.name.clone(), where_: ra.where_.clone(), a: show(ra), b: show(rb), noise: ra.noise || rb.noise }),
            (None, None) if ra.private && rb.private && ra.error.is_none() && rb.error.is_none() => {}
            _ => c.regs_one_side.push(Diff { name: ra.name.clone(), where_: ra.where_.clone(), a: show(ra), b: show(rb), noise: ra.noise }),
        }
    }
    for rb in &b.regs {
        if !a.regs.iter().any(|r| r.name == rb.name) {
            c.regs_one_side.push(Diff { name: rb.name.clone(), where_: rb.where_.clone(), a: "(not in its list)".into(), b: show(rb), noise: rb.noise });
        }
    }
    cmp_config(&a.config, &b.config, &mut c.config, &mut c.config_same);
    c
}

/// Two reports' devices compared
pub fn compare(a: &Side, b: &Side) -> Cmp {
    let mut cmp = Cmp::default();
    let mut used = vec![false; b.devs.len()];
    let mut ad: Vec<&Dev> = a.devs.iter().collect();
    ad.sort_by(|x, y| x.place.cmp(&y.place));
    for da in ad {
        let mut cand: Vec<usize> = (0..b.devs.len()).filter(|&k| !used[k] && b.devs[k].vendor == da.vendor && b.devs[k].device == da.device).collect();
        // the same place first, else in order
        cand.sort_by_key(|&k| (b.devs[k].place != da.place, b.devs[k].place.clone()));
        match cand.first() {
            Some(&k) => {
                used[k] = true;
                cmp.devs.push(cmp_dev(da, &b.devs[k]));
            }
            None => cmp.only_a.push(format!("{} {}:{} {}", da.place, da.vendor, da.device, da.driver)),
        }
    }
    for (k, db) in b.devs.iter().enumerate() {
        if !used[k] {
            cmp.only_b.push(format!("{} {}:{} {}", db.place, db.vendor, db.device, db.driver));
        }
    }
    cmp
}

/// As text: what differs first, the noise apart; `all`: also what is the same
pub fn text(a: &Side, b: &Side, c: &Cmp, all: bool) -> String {
    let mut t = format!("A: {} ({}{})\nB: {} ({}{})\n", a.label, a.made_by, if a.version.is_empty() { String::new() } else { format!(", {}", a.version) },
        b.label, b.made_by, if b.version.is_empty() { String::new() } else { format!(", {}", b.version) });
    for n in a.notes.iter().filter(|n| n.contains("register") || n.contains("iomem")) {
        t += &format!("A's note: {n}\n");
    }
    for n in b.notes.iter().filter(|n| n.contains("register")) {
        t += &format!("B's note: {n}\n");
    }
    let row = |d: &Diff| {
        if d.where_.is_empty() {
            format!("    {:<44} A {:<12} B {}\n", d.name, d.a, d.b)
        } else {
            format!("    {:<30} {:<13} A {:<12} B {}\n", d.name, d.where_, d.a, d.b)
        }
    };
    for d in &c.devs {
        t += &format!("\n== {} (A {} {}; B {} {}) ==\n", d.id, d.a_place, d.a_driver, d.b_place, d.b_driver);
        let (real, noise): (Vec<&Diff>, Vec<&Diff>) = d.regs.iter().partition(|x| !x.noise);
        t += &format!("  registers: {} differ, {} the same, {} noise, {} read on one side only\n", real.len(), d.regs_same, noise.len(), d.regs_one_side.len());
        for x in &real {
            t += &row(x);
        }
        let (creal, cnoise): (Vec<&Diff>, Vec<&Diff>) = d.config.iter().partition(|x| !x.noise);
        t += &format!("  configuration space: {} fields differ, {} the same, {} noise\n", creal.len(), d.config_same, cnoise.len());
        for x in &creal {
            t += &row(x);
        }
        if !d.regs_one_side.is_empty() {
            t += "  read on one side only:\n";
            for x in &d.regs_one_side {
                t += &row(x);
            }
        }
        if all || !noise.is_empty() || !cnoise.is_empty() {
            t += "  noise (differs between any two readings; for reference):\n";
            for x in noise.iter().chain(cnoise.iter()) {
                t += &row(x);
            }
        }
    }
    if !c.only_a.is_empty() {
        t += "\nonly in A:\n";
        for x in &c.only_a {
            t += &format!("  {x}\n");
        }
    }
    if !c.only_b.is_empty() {
        t += "\nonly in B:\n";
        for x in &c.only_b {
            t += &format!("  {x}\n");
        }
    }
    if c.devs.is_empty() {
        t += "\nno device is in both\n";
    }
    t
}

fn diff_json(d: &Diff) -> Value {
    serde_json::json!({"name": d.name, "where": d.where_, "a": d.a, "b": d.b, "noise": d.noise})
}

pub fn json(a: &Side, b: &Side, c: &Cmp) -> String {
    let devs: Vec<Value> = c
        .devs
        .iter()
        .map(|d| {
            serde_json::json!({
                "id": d.id, "a": {"where": d.a_place, "driver": d.a_driver}, "b": {"where": d.b_place, "driver": d.b_driver},
                "registers": d.regs.iter().map(diff_json).collect::<Vec<_>>(), "registers_same": d.regs_same,
                "registers_one_side": d.regs_one_side.iter().map(diff_json).collect::<Vec<_>>(),
                "config": d.config.iter().map(diff_json).collect::<Vec<_>>(), "config_same": d.config_same,
            })
        })
        .collect();
    let v = serde_json::json!({
        "a": {"file": a.label, "made_by": a.made_by, "version": a.version},
        "b": {"file": b.label, "made_by": b.made_by, "version": b.version},
        "devices": devs, "only_a": c.only_a, "only_b": c.only_b,
    });
    serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(vendor: u16, device: u16, lnkctl: u16) -> String {
        let mut c = vec![0u8; 4096];
        c[0..2].copy_from_slice(&vendor.to_le_bytes());
        c[2..4].copy_from_slice(&device.to_le_bytes());
        c[6] = 0x10; // a capabilities list
        c[0x10] = 0x04;
        c[0x34] = 0x40;
        // PM at 0x40 -> PCIe at 0x50
        c[0x40] = 0x01;
        c[0x41] = 0x50;
        c[0x50] = 0x10;
        c[0x51] = 0x00;
        c[0x60..0x62].copy_from_slice(&lnkctl.to_le_bytes());
        // the DSN at 0x100 (different serials must not differ)
        c[0x100..0x104].copy_from_slice(&(0x0001_0003u32).to_le_bytes());
        c[0x104] = (lnkctl & 0xff) as u8;
        c.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn dumps(status: &str, rdt: &str, lnkctl: u16, bar: u32) -> String {
        let mut c = cfg(0x8086, 0x10d3, lnkctl);
        // a BAR assigned elsewhere: noise
        let b = format!("{:08x}", bar.swap_bytes());
        c.replace_range(0x20..0x28, &b);
        format!(
            r#"[{{"where": "00:03.0", "vendor": "8086", "device": "10d3", "driver": "e1000e", "registers": [
            {{"name": "STATUS", "bar": 0, "offset": "8", "width": 32, "flags": "", "value": "{status}"}},
            {{"name": "RDT", "bar": 0, "offset": "2818", "width": 32, "flags": "noise", "value": "{rdt}"}},
            {{"name": "RAL0", "bar": 0, "offset": "5400", "width": 32, "flags": "private", "value": null}},
            {{"name": "FWSM", "bar": 0, "offset": "5b54", "width": 32, "flags": "", "error": "blocked"}}
            ], "config": "{c}"}}]"#
        )
    }

    fn side(t: &str) -> Side {
        Side { devs: parse_dumps(t).unwrap(), ..Default::default() }
    }

    #[test]
    fn registers_and_fields() {
        let a = side(&dumps("00080783", "00000010", 0x0042, 0xfebc0000));
        let b = side(&dumps("00080780", "00000020", 0x0040, 0xc0000000));
        let c = compare(&a, &b);
        assert_eq!(c.devs.len(), 1);
        let d = &c.devs[0];
        assert_eq!(d.regs.iter().filter(|x| !x.noise).map(|x| x.name.as_str()).collect::<Vec<_>>(), ["STATUS"]);
        assert_eq!(d.regs.iter().filter(|x| x.noise).count(), 1);
        assert_eq!(d.regs_one_side.len(), 1, "FWSM: an error on both sides is read on neither");
        let real: Vec<&str> = d.config.iter().filter(|x| !x.noise).map(|x| x.name.as_str()).collect();
        assert_eq!(real, ["PCI Express: Link Control"], "{:?}", d.config);
        assert!(d.config.iter().any(|x| x.noise && x.name == "BAR0"));
        let t = text(&a, &b, &c, false);
        assert!(t.contains("PCI Express: Link Control") && t.contains("0x0042") && t.contains("noise"), "{t}");
        assert!(serde_json::from_str::<Value>(&json(&a, &b, &c)).is_ok());
    }

    #[test]
    fn unmatched_devices() {
        let a = side(&dumps("1", "1", 0, 0));
        let b = side("[]");
        let c = compare(&a, &b);
        assert!(c.devs.is_empty() && c.only_a.len() == 1 && c.only_b.is_empty());
        assert!(text(&a, &b, &c, false).contains("no device is in both"));
    }
}

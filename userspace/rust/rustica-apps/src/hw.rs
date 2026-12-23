// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The devices as `hwinfo --json` lists them (FoxLabs AI1), shared by
//! FoxLabs and Settings > About > Hardware (the compatibility report,
//! 2026-12-22): each device, what needs the user's attention, and in plain
//! words what works and what does not.

use serde_json::Value;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Dev {
    pub bus: String,
    pub place: String,
    pub vendor: String,
    pub device: String,
    pub class: String,
    pub name: String,
    pub family: String,
    pub driver: String,
    pub state: String,
    pub status: String,
    pub support: String,
    pub works: String,
    pub missing: String,
    pub note: String,
    pub restarts: u64,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

/// One device of hwinfo's `devices`
pub fn dev_of(v: &Value) -> Dev {
    Dev {
        bus: s(v, "bus"),
        place: s(v, "where"),
        vendor: s(v, "vendor"),
        device: s(v, "device"),
        class: s(v, "class"),
        name: s(v, "name"),
        family: s(v, "family"),
        driver: s(v, "driver"),
        state: s(v, "state"),
        status: s(v, "status"),
        support: s(v, "support"),
        works: s(v, "works"),
        missing: s(v, "missing"),
        note: s(v, "note"),
        restarts: v.get("restarts").and_then(|x| x.as_u64()).unwrap_or(0),
    }
}

/// hwinfo's answer: the whole of it and its devices
pub fn parse(text: &str) -> Result<(Value, Vec<Dev>), String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("hwinfo's answer could not be read: {e}"))?;
    let devs = v.get("devices").and_then(|d| d.as_array()).map(|a| a.iter().map(dev_of).collect()).unwrap_or_default();
    Ok((v, devs))
}

/// The families a person misses when they do not work
const IMPORTANT: [&str; 8] = ["network", "wifi", "gpu", "audio", "storage", "usb", "input", "bluetooth"];

/// Something about this device worth the user's attention
pub fn problem(d: &Dev) -> Option<String> {
    if d.state == "gave up" {
        return Some(format!("its driver {} gave up after ending five times in a row", d.driver));
    }
    if d.state == "unbound" {
        return Some(format!("its driver {} was stopped by hand", d.driver));
    }
    if d.status.starts_with("error") {
        return Some(format!("{} says: {}", d.driver, d.status));
    }
    if d.restarts >= 3 {
        return Some(format!("its driver {} was restarted {} times", d.driver, d.restarts));
    }
    if d.state == "failed" {
        return Some(if d.note.is_empty() { "the kernel could not set it up".into() } else { d.note.clone() });
    }
    if IMPORTANT.contains(&d.family.as_str()) && (d.support == "none" || d.support == "unknown") {
        return Some(format!("no driver: {}", if d.missing.is_empty() { "not supported yet" } else { &d.missing }));
    }
    None
}

/// A family's name for people
pub fn family_name(f: &str) -> &'static str {
    match f {
        "network" => "Wired network",
        "wifi" => "Wi-Fi",
        "gpu" => "Graphics",
        "audio" => "Sound",
        "storage" => "Storage",
        "usb" => "USB",
        "input" => "Keyboard and mouse",
        "bluetooth" => "Bluetooth",
        "video" => "Camera and video",
        "bridge" => "Bridge",
        "system" => "System device",
        "security" => "Security",
        "test" => "Test device",
        _ => "Other",
    }
}

/// How well it works, for people
pub fn support_words(d: &Dev) -> &'static str {
    match d.support.as_str() {
        "full" => "Works",
        "partial" => "Works in part",
        "none" => "Not supported yet",
        "untested" => "Should work (not tested on this kind)",
        _ => "Not known to Rustica",
    }
}

/// The report's line for a device: "Wi-Fi: Intel AX201: not supported
/// yet (no driver: firmware and WPA)"
pub fn report_line(d: &Dev) -> String {
    let name = if d.name.is_empty() { format!("{}:{}", d.vendor, d.device) } else { d.name.clone() };
    let mut t = format!("{}: {}: {}", family_name(&d.family), name, support_words(d));
    let mut more = Vec::new();
    if let Some(p) = problem(d) {
        more.push(p);
    } else if d.support != "full" && !d.missing.is_empty() {
        more.push(format!("missing: {}", d.missing));
    }
    if d.support == "partial" && !d.works.is_empty() {
        more.push(format!("works: {}", d.works));
    }
    if !more.is_empty() {
        t += &format!(" ({})", more.join("; "));
    }
    t
}

/// The order of the report: what needs attention, then what does not
/// work, then in part, then the rest; within each by family
pub fn report_order(devs: &[Dev]) -> Vec<Dev> {
    let rank = |d: &Dev| -> u8 {
        if problem(d).is_some() {
            0
        } else {
            match d.support.as_str() {
                "none" | "unknown" | "" => 1,
                "partial" => 2,
                "untested" => 3,
                _ => 4,
            }
        }
    };
    let mut v = devs.to_vec();
    v.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| family_name(&a.family).cmp(family_name(&b.family))).then_with(|| a.place.cmp(&b.place)));
    v
}

/// The question for FoxLabs' assistant about a device that does not
/// fully work (Explain, AI4)
pub fn explain_question(d: &Dev) -> String {
    let id = format!("{}:{}", d.vendor, d.device);
    if d.driver.is_empty() {
        format!("Why does {} ({}, {}) have no driver on Rustica? What would it take to make it work?", d.name, d.place, id)
    } else {
        format!("Why is {} ({}, {}) only {} supported (driver {}, {})? What would it take to make it work fully?", d.name, d.place, id, d.support, d.driver, d.state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(family: &str, support: &str, driver: &str) -> Dev {
        Dev { family: family.into(), support: support.into(), driver: driver.into(), name: "N".into(), place: "00:01.0".into(), state: "running".into(), ..Default::default() }
    }

    #[test]
    fn lines() {
        let mut w = dev("wifi", "none", "");
        w.missing = "firmware and WPA".into();
        assert_eq!(report_line(&w), "Wi-Fi: N: Not supported yet (no driver: firmware and WPA)");
        let mut a = dev("audio", "partial", "hda");
        a.works = "speakers".into();
        a.missing = "headphone switching".into();
        assert_eq!(report_line(&a), "Sound: N: Works in part (missing: headphone switching; works: speakers)");
        assert_eq!(report_line(&dev("network", "full", "e1000e")), "Wired network: N: Works");
        let mut g = dev("network", "full", "rtl8125");
        g.state = "gave up".into();
        assert!(report_line(&g).contains("gave up"));
    }

    #[test]
    fn order() {
        let v = vec![dev("network", "full", "e1000e"), dev("audio", "partial", "hda"), dev("other", "none", ""), dev("wifi", "none", "")];
        let o: Vec<String> = report_order(&v).iter().map(|d| d.family.clone()).collect();
        assert_eq!(o, ["wifi", "other", "audio", "network"]);
    }

    #[test]
    fn parses() {
        let (_, d) = parse(r#"{"devices":[{"where":"00:02.0","family":"gpu","support":"full","restarts":2}]}"#).unwrap();
        assert_eq!(d[0].place, "00:02.0");
        assert_eq!(d[0].restarts, 2);
        assert!(parse("nope").is_err());
    }
}

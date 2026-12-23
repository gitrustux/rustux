// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! labtry: a candidate driver tried on this computer's own hardware (AI7,
//! LB12 2026-12-16; docs/LAB.md "AI7"). The plan's `devctl try`. A test
//! crosses three boots, so that a driver under test, which can write any
//! memory by DMA (no IOMMU yet: AI7b), never runs with a disk writable:
//!
//!   labtry prepare --user U --project DIR --run RUN --device ADDR [--no-reboot]
//!       (root; FoxLabs' "Test on this computer…" after the person approves,
//!       or `sudo labtry prepare ...`): checks the candidate's signature (this
//!       computer's lab key), refuses a display or storage controller, copies
//!       the candidate and the profile to the ESP (\rustica\lab\test), notes
//!       the test in the firmware (LabTest), sets the next boot to the boot
//!       menu's Lab entry (rboot: "... (Lab: hardware tests)")
//!   labtry run
//!       (the Lab session: `lab` on the command line, every disk
//!       write-locked; the console's unit): reads the test from the ESP
//!       (read only), unmounts it, runs labtest on the hardware (questions at
//!       the console, the watchdog, the LabRunning marker), puts the
//!       system's driver back, keeps the result in the firmware (LabResult),
//!       restarts
//!   labtry import [--discard]
//!       (each normal boot): the result (or, after a hang, the marker:
//!       where it stopped) into the project's results/try-N/; a project
//!       not found keeps it in the firmware (--discard: /var/lib/lab-tries)
//!
//! Every test is approved by its person first (FoxLabs shows what it is,
//! what can happen, and asks for the password); nothing here starts one.

use rustica_apps::project::check_profile;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const ESP_TEST: &str = "rustica/lab/test";
const RUN_DIR: &str = "/run/lab";

fn die(m: &str) -> ! {
    eprintln!("labtry: {m}");
    std::process::exit(1)
}

fn arg(a: &[String], k: &str) -> Option<String> {
    a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned()
}

fn out(cmd: &str, args: &[&str]) -> (bool, String) {
    match Command::new(cmd).args(args).output() {
        Ok(o) => (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))),
        Err(e) => (false, e.to_string()),
    }
}

/// A command whose output goes to this one's (mount starts a filesystem
/// server that keeps the descriptors it was given: a pipe would never end)
fn status(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd).args(args).stdin(Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
}

/// The same, its messages dropped (tried again and again while disks come up)
fn status_quiet(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
}

fn var_get(name: &str) -> Option<Value> {
    let o = Command::new("/bin/labvar").args(["get", name]).output().ok()?;
    if !o.status.success() {
        return None;
    }
    serde_json::from_slice(&o.stdout).ok()
}

fn var_set(name: &str, v: &Value) -> bool {
    let Ok(mut c) = Command::new("/bin/labvar").args(["set", name, "-"]).stdin(Stdio::piped()).spawn() else { return false };
    if let Some(mut i) = c.stdin.take() {
        use std::io::Write;
        let _ = i.write_all(v.to_string().as_bytes());
    }
    c.wait().map(|s| s.success()).unwrap_or(false)
}

fn var_del(name: &str) {
    let _ = Command::new("/bin/labvar").args(["del", name]).status();
}

fn is_root() -> bool {
    rustica_apps::diag::is_root()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The candidate's signature: made by this computer's lab key (labd), over
/// its SHA-256
fn verify(cand: &[u8], sig: &Value) -> Result<String, String> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let sum = ring::digest::digest(&ring::digest::SHA256, cand);
    if sig["sha256"].as_str() != Some(&hex(sum.as_ref())) {
        return Err("the candidate is not the one that was signed (its SHA-256 differs)".into());
    }
    let ours = std::fs::read_to_string("/var/lib/lab/lab-key.pub").map_err(|_| "this computer has no lab key (labd makes it with the first build)".to_string())?;
    if sig["key"].as_str().map(str::trim) != Some(ours.trim()) {
        return Err("the candidate was signed for another computer (not this one's lab key)".into());
    }
    let key = b64.decode(ours.trim()).map_err(|_| "the lab key is damaged")?;
    let s = b64.decode(sig["ed25519"].as_str().unwrap_or("")).map_err(|_| "the signature is damaged")?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(sum.as_ref(), &s).map_err(|_| "the signature does not verify".to_string())?;
    Ok(hex(sum.as_ref()))
}

/// The ESP, mounted (rw for prepare, ro in the Lab session): its folder
fn esp(ro: bool) -> Option<PathBuf> {
    let (_, m) = out("/bin/mount", &[]);
    if !ro && m.lines().any(|l| l.contains(" /boot/efi ")) {
        return Some(PathBuf::from("/boot/efi"));
    }
    let at = format!("{RUN_DIR}/esp");
    let _ = std::fs::create_dir_all(&at);
    let opts = if ro { "ro" } else { "rw" };
    if status_quiet("/bin/mount", &["-o", opts, "EFI", &at]) {
        return Some(PathBuf::from(at));
    }
    // (no LoaderDevicePartUUID: started without rboot) any FAT filesystem
    // holding a prepared test
    let (_, b) = out("/bin/blkid", &[]);
    for l in b.lines() {
        if !(l.contains("TYPE=\"vfat\"") || l.contains("TYPE=\"fat")) {
            continue;
        }
        let dev = l.split(':').next().unwrap_or("").trim().trim_start_matches("/dev/");
        if dev.is_empty() || !status_quiet("/bin/mount", &["-o", opts, dev, &at]) {
            continue;
        }
        if !ro || Path::new(&at).join(ESP_TEST).join("test.json").is_file() {
            return Some(PathBuf::from(at));
        }
        let _ = status("/bin/umount", &[&at]);
    }
    None
}

fn device_class(addr: &str) -> Option<u32> {
    let (_, o) = out("/bin/lspci", &["--json"]);
    let v: Value = serde_json::from_str(&o).ok()?;
    v.as_array()?.iter().find(|d| d["slot"].as_str().map(|s| s.trim_start_matches("0000:")) == Some(addr)).and_then(|d| d["class"].as_str().and_then(|c| u32::from_str_radix(c.trim_start_matches("0x"), 16).ok()).or(d["class"].as_u64().map(|c| c as u32)))
}

fn prepare(a: &[String]) {
    if !is_root() {
        die("prepare needs root (FoxLabs asks for the password; or sudo labtry prepare ...)");
    }
    let (Some(user), Some(project), Some(run), Some(device)) = (arg(a, "--user"), arg(a, "--project"), arg(a, "--run"), arg(a, "--device")) else {
        die("usage: labtry prepare --user U --project DIR --run RUN --device ADDR [--no-reboot]")
    };
    // through sudo: only one's own projects
    if let Ok(su) = std::env::var("SUDO_USER") {
        if !su.is_empty() && su != user {
            die(&format!("{su} prepares tests of their own projects only"));
        }
    }
    let pdir = PathBuf::from(&project);
    let home = if user == "root" { "/root".to_string() } else { format!("/home/{user}") };
    let canon = pdir.canonicalize().unwrap_or_else(|_| die(&format!("no project {project}")));
    if !canon.starts_with(format!("{home}/Lab/projects")) {
        die(&format!("{project}: not one of {user}'s projects"));
    }
    if !run.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        die("not a run's name");
    }
    let rdir = canon.join("results").join(&run);
    let cand = std::fs::read(rdir.join("candidate")).unwrap_or_else(|_| die(&format!("{run} has no candidate (build it first)")));
    let sig: Value = std::fs::read_to_string(rdir.join("candidate.sig")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| die(&format!("{run}: no signature")));
    let sum = verify(&cand, &sig).unwrap_or_else(|e| die(&e));
    let profile = std::fs::read_to_string(canon.join("tests/profile.toml")).unwrap_or_else(|_| die("the project has no tests/profile.toml"));
    let (bad, summary) = check_profile(&profile);
    if !bad.is_empty() {
        die(&format!("tests/profile.toml: {}", bad.join("; ")));
    }
    // the device: here, and not one this test must not take away
    let (_, st) = out("/bin/devctl", &["status", "--json"]);
    let devs: Value = serde_json::from_str(&st).unwrap_or(json!([]));
    let Some(d) = devs.as_array().and_then(|v| v.iter().find(|x| x["where"] == device.as_str())).cloned() else {
        die(&format!("no device {device} on this computer (devctl status)"))
    };
    match device_class(&device).map(|c| c >> 8) {
        Some(0x03) => die("a display controller: not tested here (the screen would go with it)"),
        Some(0x01) => die("a storage controller: not until the IOMMU (AI7b); the Lab session needs its disk to start"),
        _ => {}
    }
    let Some(e) = esp(false) else { die("the EFI system partition could not be found or mounted") };
    let id = format!("{}-{}", rustica_ui::clock::now(), std::process::id());
    let dst = e.join(ESP_TEST);
    let _ = std::fs::remove_dir_all(&dst);
    std::fs::create_dir_all(&dst).unwrap_or_else(|x| die(&format!("{}: {x}", dst.display())));
    let test = json!({"id": id, "user": user, "project": canon.display().to_string(), "run": run, "device": device,
        "system_driver": d["driver"], "sha256": sum, "profile": summary, "prepared": rustica_ui::clock::now()});
    std::fs::write(dst.join("candidate"), &cand).unwrap_or_else(|x| die(&x.to_string()));
    std::fs::write(dst.join("profile.toml"), &profile).unwrap_or_else(|x| die(&x.to_string()));
    std::fs::write(dst.join("test.json"), serde_json::to_string_pretty(&test).unwrap_or_default()).unwrap_or_else(|x| die(&x.to_string()));
    if !var_set("LabTest", &json!({"id": id, "device": device})) {
        die("the firmware's variable could not be set (no runtime services?)");
    }
    // the try's folder in the project, the person's
    let n = (1..10000).find(|n| !canon.join(format!("results/try-{n}")).exists()).unwrap_or(0);
    let tdir = canon.join(format!("results/try-{n}"));
    let _ = std::fs::create_dir_all(&tdir);
    let _ = std::fs::write(tdir.join("test.json"), serde_json::to_string_pretty(&test).unwrap_or_default());
    let _ = Command::new("/bin/chown").args(["-R", &format!("{user}:{user}"), &tdir.display().to_string()]).status();
    // the next boot: the Lab entry, once
    let (_, entries) = out("/bin/labvar", &["entries"]);
    let (_, sel) = out("/bin/labvar", &["selected"]);
    let mine = format!("{}-lab", sel.trim());
    let lab = entries.lines().find(|l| *l == mine).or_else(|| entries.lines().find(|l| l.ends_with("-lab"))).map(String::from);
    match &lab {
        Some(l) => {
            let (ok, m) = out("/bin/bootctl", &["set-oneshot", l]);
            if !ok {
                die(&format!("the next boot could not be set: {}", m.trim()));
            }
            println!("labtry: prepared try-{n} of {} ({device}, {summary}); the next boot: {l}", canon.file_name().unwrap_or_default().to_string_lossy());
        }
        None => println!("labtry: prepared try-{n}; the boot menu has no Lab entry (an installed system's rboot adds it): start the Lab session by hand (its kernel options: root=live lab)"),
    }
    if !a.iter().any(|x| x == "--no-reboot") && lab.is_some() {
        println!("labtry: restarting into the Lab session");
        let _ = Command::new("/bin/reboot").status();
    }
}

fn pause(secs: u64, what: &str) {
    use std::io::{BufRead, Write};
    print!("{what} in {secs} s (Enter: now) ");
    let _ = std::io::stdout().flush();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut l = String::new();
        let _ = std::io::stdin().lock().read_line(&mut l);
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(Duration::from_secs(secs));
    println!();
}

fn run() {
    println!("\n==== Rustica Lab: hardware tests (every disk is write-locked) ====\n");
    let Some(t) = var_get("LabTest") else {
        println!("No test is prepared (FoxLabs > Projects > Test on this computer).");
        pause(60, "Restarting");
        let _ = Command::new("/bin/reboot").status();
        return;
    };
    // (the test is taken now: a crash or a hang does not start it again)
    var_del("LabTest");
    println!("Reading the test from the EFI system partition…");
    let id = t["id"].as_str().unwrap_or("").to_string();
    // The Lab session starts no `mounts` (which waits for the disks at a
    // normal start): on a real computer the NVMe and USB disks come up
    // seconds after this unit; up to 90 s for the ESP (LB12 on the PC: the
    // first try found no disk yet)
    let mut found = esp(true);
    if found.is_none() {
        println!("Waiting for the disks (the EFI system partition)…");
        for _ in 0..45 {
            std::thread::sleep(Duration::from_secs(2));
            found = esp(true);
            if found.is_some() {
                break;
            }
        }
    }
    let Some(e) = found else {
        println!("labtry: the EFI system partition with the test was not found");
        let _ = var_set("LabResult", &json!({"id": id, "error": "the Lab session could not read the test from the ESP"}));
        pause(60, "Restarting");
        let _ = Command::new("/bin/reboot").status();
        return;
    };
    let src = e.join(ESP_TEST);
    let dst = PathBuf::from(format!("{RUN_DIR}/candidates/{}", id.replace('/', "")));
    let _ = std::fs::create_dir_all(&dst);
    let mut ok = true;
    for f in ["candidate", "profile.toml", "test.json"] {
        ok &= std::fs::copy(src.join(f), dst.join(f)).is_ok();
    }
    let _ = status("/bin/umount", &[&e.display().to_string()]);
    let test: Value = std::fs::read_to_string(dst.join("test.json")).ok().and_then(|x| serde_json::from_str(&x).ok()).unwrap_or(json!({}));
    if !ok || test["id"] != id.as_str() {
        let _ = var_set("LabResult", &json!({"id": id, "error": "the test on the ESP is not the one prepared"}));
        println!("labtry: the test on the ESP is not the one prepared");
        pause(60, "Restarting");
        let _ = Command::new("/bin/reboot").status();
        return;
    }
    rustica_apps::diag::set_mode(&dst.join("candidate").display().to_string(), 0o755);
    let dev = test["device"].as_str().unwrap_or("").to_string();
    println!("Project:   {}", test["project"].as_str().unwrap_or("").rsplit('/').next().unwrap_or(""));
    println!("Device:    {dev} (its driver here: {})", test["system_driver"].as_str().unwrap_or("?"));
    println!("Candidate: {} (SHA-256 {}…)", test["run"].as_str().unwrap_or(""), &test["sha256"].as_str().unwrap_or("")[..12.min(test["sha256"].as_str().unwrap_or("").len())]);
    println!("Profile:   {}", test["profile"].as_str().unwrap_or(""));
    let iommu = std::process::Command::new("/bin/dmesg").output().map(|o| {
        // (on: AMD-Vi or, since 2026-12-23, Intel's VT-d)
        let l = String::from_utf8_lossy(&o.stdout);
        l.contains("iommu: AMD-Vi at") || l.contains("iommu: VT-d on (")
    }).unwrap_or(false);
    println!("DMA:       {}", if iommu { "confined by the IOMMU (only the memory the candidate pins)" } else { "NOT confined (no IOMMU in use): the candidate can reach all memory" });
    println!("\nThe system's driver comes back at the end, whatever happens; a crash or a hang of the whole computer is told at the next start.");
    // (no reading of the console here: the test's questions read it)
    println!("Starting in 10 s");
    std::thread::sleep(Duration::from_secs(10));
    let res = Command::new("/bin/labtest")
        .args(["--profile", &dst.join("profile.toml").display().to_string(), "--device", &dev, "--candidate", &dst.join("candidate").display().to_string(), "--json", &format!("{RUN_DIR}/result.json"), "--marker", &id])
        .status();
    let r: Value = std::fs::read_to_string(format!("{RUN_DIR}/result.json")).ok().and_then(|x| serde_json::from_str(&x).ok()).unwrap_or(json!({"error": format!("labtest did not finish: {res:?}")}));
    // the firmware keeps 16 KB at most: the steps, and the driver's last lines
    let mut keep = json!({"id": id, "result": r.clone(), "finished": rustica_ui::clock::now()});
    if keep.to_string().len() > 15000 {
        let l = r["driver_lines"].as_str().unwrap_or("").to_string();
        keep["result"]["driver_lines"] = json!(l.chars().rev().take(3000).collect::<String>().chars().rev().collect::<String>());
        if let Some(steps) = keep["result"]["steps"].as_array_mut() {
            for s in steps.iter_mut() {
                let d: String = s["detail"].as_str().unwrap_or("").chars().take(300).collect();
                s["detail"] = json!(d);
            }
        }
    }
    let saved = var_set("LabResult", &keep);
    var_del("LabRunning");
    println!(
        "\nThe test: {} passed, {} failed, {} skipped{}; the system's driver is back: {}. {}",
        r["passed"],
        r["failed"],
        r["skipped"],
        r["stopped"].as_str().map(|s| format!(" (stopped: {s})")).unwrap_or_default(),
        if r["restored"] == json!(true) { "yes" } else { "NO" },
        if saved { "The result goes to the project at the next start." } else { "The result could not be kept in the firmware." }
    );
    pause(30, "Restarting into your system");
    let _ = Command::new("/bin/reboot").status();
}

/// A result or a marker from the firmware into its project
fn import(discard: bool) {
    let result = var_get("LabResult");
    let running = var_get("LabRunning");
    if result.is_none() && running.is_none() {
        return;
    }
    let id = result.as_ref().or(running.as_ref()).and_then(|v| v["id"].as_str().or(v["test"].as_str())).unwrap_or("").to_string();
    // the try it belongs to: results/try-N/test.json with that id, in any user's projects
    let mut found: Option<PathBuf> = None;
    let mut homes: Vec<PathBuf> = std::fs::read_dir("/home").map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    homes.push(PathBuf::from("/root"));
    'outer: for h in homes {
        for p in std::fs::read_dir(h.join("Lab/projects")).map(|r| r.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default() {
            for t in std::fs::read_dir(p.join("results")).map(|r| r.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default() {
                let j: Value = std::fs::read_to_string(t.join("test.json")).ok().and_then(|x| serde_json::from_str(&x).ok()).unwrap_or(json!({}));
                if j["id"] == id.as_str() && !id.is_empty() {
                    found = Some(t);
                    break 'outer;
                }
            }
        }
    }
    let rec = match (&result, &running) {
        (Some(r), _) => json!({"finished": true, "result": r["result"], "error": r["error"]}),
        (None, Some(m)) => json!({"finished": false, "last_step": m["step"], "elapsed": m["elapsed"], "last_lines": m["lines"],
            "note": "the test did not finish: the computer hung, crashed or was switched off during it; the last step written is where"}),
        _ => json!({}),
    };
    // its project not here (yet: a home not mounted, a disk not there):
    // the firmware keeps it for the next import; --discard drops it
    let dir = match found {
        Some(d) => d,
        None if discard => PathBuf::from("/var/lib/lab-tries").join(id.replace('/', "")),
        None => {
            println!("labtry: the hardware test {id}'s project is not here: kept for later (labtry import --discard drops it into /var/lib/lab-tries)");
            return;
        }
    };
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("result.json"), serde_json::to_string_pretty(&rec).unwrap_or_default());
    if let Some(owner) = dir.to_str().and_then(|d| d.strip_prefix("/home/")).and_then(|d| d.split('/').next()) {
        let _ = Command::new("/bin/chown").args(["-R", &format!("{owner}:{owner}"), &dir.display().to_string()]).status();
    }
    if rec["finished"] == json!(true) {
        let r = &rec["result"];
        println!("labtry: the hardware test {id} is in {}: {} passed, {} failed, {} skipped; the system's driver back: {}", dir.display(), r["passed"], r["failed"], r["skipped"], r["restored"]);
    } else {
        println!("labtry: the last hardware test did not finish (it stopped at {}); kept in {}", rec["last_step"].as_str().unwrap_or("?"), dir.display());
    }
    var_del("LabResult");
    var_del("LabRunning");
    if let Some(e) = esp(false) {
        let _ = std::fs::remove_dir_all(e.join(ESP_TEST));
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(|s| s.as_str()) {
        Some("prepare") => prepare(&a),
        Some("run") => run(),
        Some("import") => import(a.iter().any(|x| x == "--discard")),
        _ => die("usage: labtry prepare --user U --project DIR --run RUN --device ADDR [--no-reboot] | run | import [--discard]"),
    }
}

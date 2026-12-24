// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! labd: FoxLabs' AI service, `/svc/lab` (AI3, 2026-12-11, `_stepLB9`;
//! docs/LAB.md, `man labd`, the plan in LABS.md).
//!
//! It alone holds the user's key for their AI provider and alone talks to
//! the provider; FoxLabs and `lab` ask it. Started by init as root (to
//! publish /svc/lab), it then becomes the system user `lab` (made by init,
//! `system_user=lab`, in group adm for the system log): `/var/lib/lab`
//! (0700, lab's) holds the key (0600), the settings and the usage.
//!
//! - The key: set once (checked with the provider's list of models, which
//!   costs nothing), never shown again, never logged, never in a reply or
//!   in the environment; "Forget the key" removes it. The user who sets it
//!   owns the assistant: only they may ask; an administrator may see its
//!   state and forget the key.
//! - Consent by kind of data (hardware, drivers, logs, source, reports,
//!   web), all off until the owner turns one on: a tool of a kind not
//!   allowed is not offered to the model, and refused if asked for anyway.
//! - The model's tools are a fixed list, read only, run here: the
//!   inventory, a device, the events, the drivers' states, the hardware
//!   database, the system log, Rustica's source and docs of this build
//!   (/usr/src/rustica), the reports the user attached (reviewed). What
//!   they return passes through the reports' redaction (names, MACs,
//!   public addresses, e-mail).
//! - Costs: every request's usage from the provider, priced by the
//!   settings' table, written to /var/lib/lab/usage.tsv; a monthly budget
//!   and one per project stop requests when reached.
//! - Every request and reply goes back to the client, which keeps them
//!   ("Show what was sent").
//! - Nothing happens without a request: no key, or turned off, and labd
//!   only answers "off".
//!
//! The protocol: a client connects to /svc/lab, sends one message
//! carrying a socket, writes one JSON request into it and shuts its
//! writing; labd answers with JSON lines (events), the last one with
//! "event": "done" or "error". `rustica_apps::lab` is the client.
//!
//! The provider: Anthropic's Messages API (tool use, prompt caching, the
//! web search tool), at https://api.anthropic.com, or what root puts in
//! /etc/lab.conf (`api=URL`: the tests' stand-in; only root can change it,
//! so no app can send the key elsewhere).

use rustica_apps::{diag, rx};
use serde_json::{json, Map, Value};
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const STATE: &str = "/var/lib/lab";
const DEFAULT_API: &str = "https://api.anthropic.com";
const DEFAULT_MODEL: &str = "claude-sonnet-5-5";
const SOURCE: &str = "/usr/src/rustica";
const PROMPT: &str = "/usr/share/lab/assistant.md";
const MAX_RESULT: usize = 20000;
const MAX_ROUNDS: usize = 10;

/// The kinds of data the model may be given, each the owner's choice
pub const KINDS: [&str; 8] = ["hardware", "drivers", "logs", "source", "reports", "web", "project", "apps"];

/// The most an app's question may hold (`/svc/lab-app`)
const APP_MAX: usize = 16 << 10;

static LOCK: Mutex<()> = Mutex::new(());

// ---- users ----

fn passwd_line(f: impl Fn(&[&str]) -> bool) -> Option<Vec<String>> {
    let p = std::fs::read_to_string("/etc/passwd").ok()?;
    p.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|v| v.len() > 3 && f(v)).map(|v| v.iter().map(|s| s.to_string()).collect())
}

fn user_name(uid: u32) -> String {
    passwd_line(|v| v[2].parse::<u32>().ok() == Some(uid)).map(|v| v[0].clone()).unwrap_or_else(|| format!("uid {uid}"))
}

fn group_id(name: &str) -> Option<u32> {
    let g = std::fs::read_to_string("/etc/group").ok()?;
    g.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|v| v.len() > 2 && v[0] == name).and_then(|v| v[2].parse().ok())
}

fn is_admin(s: &rx::Sender) -> bool {
    if s.euid == 0 {
        return true;
    }
    let Some(g) = group_id("sudo") else { return false };
    s.egid == g || s.groups[..(s.ngroups as usize).min(16)].contains(&g)
}

extern "C" {
    fn setgroups(n: usize, list: *const u32) -> i32;
    fn setgid(g: u32) -> i32;
    fn setuid(u: u32) -> i32;
}

/// Root becomes `name` (with its groups): after publishing /svc/lab
fn become_user(name: &str) -> Result<(), String> {
    let v = passwd_line(|v| v[0] == name).ok_or(format!("no user {name} (init makes it: system_user=lab)"))?;
    let uid: u32 = v[2].parse().map_err(|_| "bad uid")?;
    let gid: u32 = v[3].parse().map_err(|_| "bad gid")?;
    let mut groups = vec![gid];
    if let Ok(g) = std::fs::read_to_string("/etc/group") {
        for l in g.lines() {
            let f: Vec<&str> = l.split(':').collect();
            if f.len() > 3 && f[3].split(',').any(|m| m == name) {
                if let Ok(x) = f[2].parse() {
                    groups.push(x);
                }
            }
        }
    }
    unsafe {
        if setgroups(groups.len(), groups.as_ptr()) != 0 || setgid(gid) != 0 || setuid(uid) != 0 {
            return Err("the credentials could not be changed".into());
        }
    }
    Ok(())
}

// ---- settings, key, usage ----

fn settings() -> Value {
    let mut v: Value = std::fs::read_to_string(format!("{STATE}/settings.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(json!({}));
    let o = v.as_object_mut().unwrap();
    o.entry("enabled").or_insert(json!(false));
    o.entry("model").or_insert(json!(DEFAULT_MODEL));
    o.entry("budget_month").or_insert(json!(5.0));
    o.entry("budget_project").or_insert(json!(2.0));
    let c = o.entry("consents").or_insert(json!({}));
    if let Some(c) = c.as_object_mut() {
        for k in KINDS {
            c.entry(k).or_insert(json!(false));
        }
    }
    let p = o.entry("prices").or_insert(json!({}));
    if let Some(p) = p.as_object_mut() {
        // USD per million tokens (docs.claude.com, 2026-12-11), editable;
        // Haiku 5.5 costs five times as much past 100,000 prompt tokens
        p.entry("claude-sonnet-5-5").or_insert(json!({"input": 2.0, "output": 10.0, "cache_write": 2.5, "cache_read": 0.2}));
        p.entry("claude-opus-5-5").or_insert(json!({"input": 4.0, "output": 20.0, "cache_write": 5.0, "cache_read": 0.2}));
        p.entry("claude-haiku-5-5").or_insert(json!({"input": 0.1, "output": 0.5, "cache_write": 0.125, "cache_read": 0.01,
            "over": {"tokens": 100000, "input": 0.5, "output": 2.5, "cache_write": 0.625, "cache_read": 0.05}}));
        p.entry("claude-fable-5-1").or_insert(json!({"input": 10.0, "output": 50.0, "cache_write": 12.5, "cache_read": 1.0}));
        p.entry("web_search").or_insert(json!({"per_search": 0.01}));
    }
    v
}

fn save_settings(v: &Value) {
    let p = format!("{STATE}/settings.json");
    let _ = std::fs::write(format!("{p}+"), serde_json::to_string_pretty(v).unwrap_or_default());
    diag::set_mode(&format!("{p}+"), 0o600);
    let _ = std::fs::rename(format!("{p}+"), &p);
}

fn key() -> Option<String> {
    std::fs::read_to_string(format!("{STATE}/key")).ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty())
}

fn save_key(k: &str) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let p = format!("{STATE}/key");
    let _ = std::fs::remove_file(&p);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&p).map_err(|e| format!("{p}: {e}"))?;
    f.write_all(k.as_bytes()).map_err(|e| e.to_string())?;
    diag::set_mode(&p, 0o600);
    Ok(())
}

fn api() -> String {
    let u = std::fs::read_to_string("/etc/lab.conf")
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.trim().strip_prefix("api=").map(|v| v.trim().trim_end_matches('/').to_string())))
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        .unwrap_or_else(|| DEFAULT_API.to_string());
    // (the 0.3.0 review, M4) api= over plain HTTP is for tests' stand-ins:
    // the key goes with every request, so the log says so, once a run
    static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if u.starts_with("http://") && !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        println!("labd: WARNING: api={u} is plain http://: the API key and every question are sent unencrypted (for a test's stand-in only)");
        let _ = std::io::stdout().flush();
    }
    u
}

fn month_of(t: i64) -> String {
    let tm = rustica_ui::clock::local(t);
    format!("{}-{:02}", tm.year + 1900, tm.mon + 1)
}

/// One request's usage priced: (cost in USD, whether the model's price is known)
fn price(s: &Value, model: &str, u: &Value) -> (f64, bool) {
    let n = |k: &str| u.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
    let (i, o, cw, cr) = (n("input_tokens"), n("output_tokens"), n("cache_creation_input_tokens"), n("cache_read_input_tokens"));
    let searches = u.get("server_tool_use").and_then(|x| x.get("web_search_requests")).and_then(|x| x.as_f64()).unwrap_or(0.0);
    let prices = &s["prices"];
    let known = prices.get(model).is_some();
    // unknown models are counted at the dearest known price
    let mut p = prices.get(model).cloned().unwrap_or_else(|| prices.get("claude-fable-5-1").cloned().unwrap_or(json!({"input": 10.0, "output": 50.0, "cache_write": 12.5, "cache_read": 1.0})));
    if let Some(over) = p.get("over").cloned() {
        if i + cw + cr > over["tokens"].as_f64().unwrap_or(f64::MAX) {
            p = over;
        }
    }
    let r = |k: &str| p.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
    let per_search = prices["web_search"]["per_search"].as_f64().unwrap_or(0.01);
    ((i * r("input") + o * r("output") + cw * r("cache_write") + cr * r("cache_read")) / 1e6 + searches * per_search, known)
}

struct Usage {
    month: f64,
    project: f64,
}

fn usage_of(owner: u32, project: &str) -> Usage {
    let now = month_of(rustica_ui::clock::now());
    let mut u = Usage { month: 0.0, project: 0.0 };
    for l in std::fs::read_to_string(format!("{STATE}/usage.tsv")).unwrap_or_default().lines() {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() < 10 {
            continue;
        }
        let cost: f64 = f[9].parse().unwrap_or(0.0);
        if f[0].parse::<i64>().map(month_of).as_deref() == Ok(now.as_str()) {
            u.month += cost;
        }
        if f[1].parse::<u32>().ok() == Some(owner) && f[2] == project {
            u.project += cost;
        }
    }
    u
}

fn record_usage(uid: u32, project: &str, model: &str, u: &Value, cost: f64) {
    let n = |k: &str| u.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
    let searches = u.get("server_tool_use").and_then(|x| x.get("web_search_requests")).and_then(|x| x.as_u64()).unwrap_or(0);
    let line = format!(
        "{}\t{uid}\t{}\t{model}\t{}\t{}\t{}\t{}\t{searches}\t{cost:.6}\n",
        rustica_ui::clock::now(),
        project.replace(['\t', '\n'], " "),
        n("input_tokens"),
        n("output_tokens"),
        n("cache_creation_input_tokens"),
        n("cache_read_input_tokens")
    );
    let p = format!("{STATE}/usage.tsv");
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(&p) {
        let _ = f.write_all(line.as_bytes());
    }
    diag::set_mode(&p, 0o600);
}

// ---- the builder (AI6, LB11) and the installation's lab key ----

/// The builder: (its URL, its token), set by the owner (lab builder set)
fn builder() -> Option<(String, String)> {
    let u = std::fs::read_to_string(format!("{STATE}/builder-url")).ok()?.trim().to_string();
    let t = std::fs::read_to_string(format!("{STATE}/builder-token")).ok()?.trim().to_string();
    (!u.is_empty() && !t.is_empty()).then_some((u, t))
}

/// A builder's path: through its PHP front (api.php?p=PATH) or straight
fn burl(base: &str, path: &str) -> String {
    if base.ends_with(".php") {
        format!("{base}?p={path}")
    } else {
        format!("{}{path}", base.trim_end_matches('/'))
    }
}

fn http_allowed() -> bool {
    std::fs::read_to_string("/etc/lab.conf").unwrap_or_default().lines().any(|l| l.trim() == "builder_http=yes")
}

/// The installation's lab key (Ed25519), made at first use: it signs the
/// candidates built for this computer, so a candidate cannot be passed off
/// as one from elsewhere (AI7's devctl try checks it); never a driver
/// package's signature (AI9: only the archive key)
fn lab_key() -> Result<ring::signature::Ed25519KeyPair, String> {
    use ring::signature::KeyPair;
    let p = format!("{STATE}/lab-key.pk8");
    let der = match std::fs::read(&p) {
        Ok(d) => d,
        Err(_) => {
            let rng = ring::rand::SystemRandom::new();
            let d = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| "no random numbers for the lab key")?;
            std::fs::write(&p, d.as_ref()).map_err(|e| e.to_string())?;
            diag::set_mode(&p, 0o600);
            d.as_ref().to_vec()
        }
    };
    let k = ring::signature::Ed25519KeyPair::from_pkcs8(&der).map_err(|_| "the lab key is damaged")?;
    let pubp = format!("{STATE}/lab-key.pub");
    let _ = std::fs::write(&pubp, base64::Engine::encode(&base64::engine::general_purpose::STANDARD, k.public_key().as_ref()));
    diag::set_mode(&pubp, 0o644);
    Ok(k)
}

fn builder_set(who: &rx::Sender, req: &Value) -> Value {
    let s = settings();
    if s["owner_uid"].as_u64().map(|u| u as u32) != Some(who.uid) && who.euid != 0 {
        return json!({"event": "error", "error": "only the assistant's owner can set the builder"});
    }
    let url = req["url"].as_str().unwrap_or("").trim().to_string();
    let tok = req["token"].as_str().unwrap_or("").trim().to_string();
    if !(url.starts_with("https://") || (url.starts_with("http://") && http_allowed())) || url.len() > 300 || url.contains(char::is_whitespace) {
        return json!({"event": "error", "error": "the builder's address starts with https:// (like https://rustux.com/rustica/lab-builder/api.php)"});
    }
    if tok.len() < 10 || tok.len() > 200 || !tok.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
        return json!({"event": "error", "error": "that does not look like a builder token (labbuildd.py token new NAME on the server)"});
    }
    let r = agent().and_then(|a| a.get(&burl(&url, "/v1/sdk")).set("X-Lab-Token", &tok).call().map_err(builder_error));
    let v: Value = match r.and_then(|r| r.into_string().map_err(|e| e.to_string())).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
        Ok(v) => v,
        Err(e) => return json!({"event": "error", "error": e}),
    };
    let tp = format!("{STATE}/builder-token");
    let _ = std::fs::remove_file(&tp);
    if std::fs::write(&tp, &tok).is_err() || std::fs::write(format!("{STATE}/builder-url"), &url).is_err() {
        return json!({"event": "error", "error": "the builder could not be kept"});
    }
    diag::set_mode(&tp, 0o600);
    println!("labd: the builder set by {}: {url}", user_name(who.uid));
    json!({"event": "done", "ok": true, "sdks": v["sdks"], "emulated": v["emulated"]})
}

fn builder_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, r) => {
            let body = r.into_string().unwrap_or_default();
            let msg = serde_json::from_str::<Value>(&body).ok().and_then(|v| v["error"].as_str().map(String::from)).unwrap_or_else(|| body.chars().take(200).collect());
            format!("the builder answered {code}: {msg}")
        }
        ureq::Error::Transport(t) => format!("the builder could not be reached: {t}"),
    }
}

/// Send a project to the builder, wait, fetch the candidate, sign it
fn build(conn: &Conn, who: &rx::Sender, req: &Value) {
    use base64::Engine;
    let s = settings();
    if s["owner_uid"].as_u64().map(|u| u as u32) != Some(who.uid) && who.euid != 0 {
        return conn.error("only the assistant's owner can build");
    }
    let Some((url, tok)) = builder() else { return conn.error("no builder set: Projects > Builder, or lab builder set URL") };
    let b64 = base64::engine::general_purpose::STANDARD;
    let Ok(body) = b64.decode(req["project_tgz"].as_str().unwrap_or("")) else { return conn.error("the project did not come") };
    let target = os_version();
    let a = match agent() {
        Ok(a) => a,
        Err(e) => return conn.error(&e),
    };
    let r = a.post(&burl(&url, "/v1/builds")).set("X-Lab-Token", &tok).set("X-Lab-Target", &target).set("Content-Type", "application/gzip").send_bytes(&body);
    let v: Value = match r.map_err(builder_error).and_then(|r| r.into_string().map_err(|e| e.to_string())).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
        Ok(v) => v,
        Err(e) => return conn.error(&e),
    };
    let id = v["id"].as_str().unwrap_or("").to_string();
    println!("labd: build {id} for {} ({} bytes, target {target})", user_name(who.uid), body.len());
    conn.send(&json!({"event": "build", "state": "queued", "id": id, "position": v["position"], "sdk": v["sdk"]}));
    let start = std::time::Instant::now();
    let mut last = String::new();
    let done = loop {
        std::thread::sleep(Duration::from_secs(4));
        if start.elapsed() > Duration::from_secs(3600) {
            return conn.error("the build took more than an hour");
        }
        let st: Value = match a.get(&burl(&url, &format!("/v1/builds/{id}"))).set("X-Lab-Token", &tok).call().map_err(builder_error).and_then(|r| r.into_string().map_err(|e| e.to_string())).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
            Ok(v) => v,
            Err(_) => continue, // a blip: ask again
        };
        let state = st["state"].as_str().unwrap_or("").to_string();
        if state == "done" {
            break st;
        }
        if state != last {
            if !conn.send(&json!({"event": "build", "state": state, "position": st["position"]})) {
                return;
            }
            last = state;
        }
    };
    let mut out = json!({"event": "done", "id": id, "result": done["result"], "log": done["log"], "test_log": done["test_log"]});
    if done["candidate"] == json!(true) {
        let cand = a.get(&burl(&url, &format!("/v1/builds/{id}/candidate"))).set("X-Lab-Token", &tok).call().map_err(builder_error).and_then(|r| {
            let mut v = Vec::new();
            std::io::Read::read_to_end(&mut std::io::Read::take(r.into_reader(), 64 << 20), &mut v).map(|_| v).map_err(|e| e.to_string())
        });
        match (cand, lab_key()) {
            (Ok(bytes), Ok(k)) => {
                use ring::signature::KeyPair;
                let sum = ring::digest::digest(&ring::digest::SHA256, &bytes);
                let sig = k.sign(sum.as_ref());
                out["candidate"] = json!(b64.encode(&bytes));
                out["signature"] = json!({"sha256": sum.as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>(), "ed25519": b64.encode(sig.as_ref()), "key": b64.encode(k.public_key().as_ref()), "for": "candidate on this computer only"});
            }
            (Err(e), _) | (_, Err(e)) => out["candidate_error"] = json!(e),
        }
    }
    println!("labd: build {id} done: built {}, {}", done["result"]["built"], if out["candidate"].is_string() { "signed for this computer" } else { "no candidate" });
    conn.send(&out);
}

// ---- the provider ----

#[allow(deprecated)] // (ring as curl uses it)
fn agent() -> Result<ureq::Agent, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(ureq::AgentBuilder::new()
        .tls_config(Arc::new(cfg))
        .user_agent("labd (Rustica FoxLabs)")
        .timeout_connect(Duration::from_secs(20))
        .timeout(Duration::from_secs(600))
        .redirects(0)
        .build())
}

/// The provider's error, in its own words where it gave them
fn provider_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, r) => {
            let body = r.into_string().unwrap_or_default();
            let msg = serde_json::from_str::<Value>(&body).ok().and_then(|v| v["error"]["message"].as_str().map(String::from)).unwrap_or_else(|| body.chars().take(300).collect());
            match code {
                401 => format!("the provider did not accept the key ({msg})"),
                429 => format!("the provider says too many requests for now ({msg})"),
                _ => format!("the provider answered {code}: {msg}"),
            }
        }
        ureq::Error::Transport(t) => format!("the provider could not be reached: {t}"),
    }
}

fn list_models(k: &str) -> Result<Vec<String>, String> {
    let r = agent()?.get(&format!("{}/v1/models?limit=100", api())).set("x-api-key", k).set("anthropic-version", "2023-06-01").call().map_err(provider_error)?;
    let v: Value = serde_json::from_str(&r.into_string().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(v["data"].as_array().map(|a| a.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect()).unwrap_or_default())
}

fn messages(k: &str, body: &Value) -> Result<Value, String> {
    let a = agent()?;
    let url = format!("{}/v1/messages", api());
    let text = serde_json::to_string(body).map_err(|e| e.to_string())?;
    for attempt in 0..2 {
        let r = a.post(&url).set("x-api-key", k).set("anthropic-version", "2023-06-01").set("content-type", "application/json").send_string(&text);
        match r {
            Ok(r) => {
                let t = r.into_string().map_err(|e| e.to_string())?;
                return serde_json::from_str(&t).map_err(|e| format!("the provider's answer could not be read: {e}"));
            }
            // too many requests, or overloaded: once more after a pause
            Err(ureq::Error::Status(c, r)) if attempt == 0 && (c == 429 || c == 529 || c == 503) => {
                let wait = r.header("retry-after").and_then(|v| v.parse::<u64>().ok()).unwrap_or(5).min(20);
                std::thread::sleep(Duration::from_secs(wait));
            }
            Err(e) => return Err(provider_error(e)),
        }
    }
    Err("the provider is busy; try again later".into())
}

// ---- the model's tools ----

fn tool(name: &str, desc: &str, props: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": desc, "input_schema": {"type": "object", "properties": props, "required": required}})
}

/// Each tool's kind of data, and its definition
fn tools() -> Vec<(&'static str, Value)> {
    let s = |d: &str| json!({"type": "string", "description": d});
    let i = |d: &str| json!({"type": "integer", "description": d});
    vec![
        ("hardware", tool("hw_inventory", "Every device (PCI, USB), its driver, the driver's state and status line and the support level from Rustica's hardware database; the CPU, memory, disks, network links and sound. Start here.", json!({}), &[])),
        ("hardware", tool("hw_device", "One device in detail: IDs, class, driver, state, what works and what is missing, and its driver's last lines.", json!({"where": s("Its address: a PCI address like 00:1f.3, usb:ID, or display")}), &["where"])),
        ("hardware", tool("hwdb", "Search Rustica's hardware database (/usr/share/hwdb/rustica.tsv: ID, name, family, support, what works, what is missing, machines tested) for an ID, a name or a driver.", json!({"query": s("Text to look for, e.g. 10ec:8126, ALC298, hda")}), &["query"])),
        ("drivers", tool("hw_events", "The hardware events devmgr keeps: drivers started, ended, restarted, gave up, status changes, USB devices coming and going.", json!({"count": i("How many of the latest (default 60)")}), &[])),
        ("drivers", tool("driver_state", "The drivers' states (state, restarts, endings, exit code, status line); with `where`, that device's driver and its last 20 lines.", json!({"where": s("A device's address (optional)")}), &[])),
        ("logs", tool("logs", "Lines of the system log (newest last), with private values replaced by placeholders.", json!({
            "grep": s("Only lines containing this text"),
            "unit": s("Only this service's lines (e.g. soundd, netd, devmgr, desktop)"),
            "since": s("From when: today, -10min, -2h, or a date"),
            "kernel": json!({"type": "boolean", "description": "Only the kernel's lines of this boot (dmesg)"}),
            "boot": i("0 this boot (default), -1 the one before"),
            "lines": i("At most this many (default 200, at most 1000)")}), &[])),
        ("source", tool("list_source", "The files of Rustica's source bundle for this build: drivers/ (each driver's C source), include/ (the driver and device headers), docs/ (the documentation).", json!({}), &[])),
        ("source", tool("read_source", "Read a file of the source bundle, with line numbers; long files in ranges.", json!({"path": s("e.g. drivers/hda.c or docs/SOUND.md"), "from_line": i("First line (default 1)"), "to_line": i("Last line (default from_line+399)")}), &["path"])),
        ("source", tool("search_source", "Lines of the source bundle matching a text (case-insensitive), with file and line number.", json!({"pattern": s("Text to look for"), "path": s("Only this file or folder (optional)")}), &["pattern"])),
        ("reports", tool("read_report", "A diagnostic report the user attached to this conversation (they reviewed it first). Without `file`, its list of files; with it, that file's lines.", json!({"report": s("The report's name"), "file": s("A file in it, e.g. logs/dmesg.txt"), "grep": s("Only lines containing this text"), "from_line": i("First line"), "to_line": i("Last line")}), &["report"])),
    ]
}

/// Development mode's tools (AI5): run by the client, in the project folder
fn project_tools() -> Vec<Value> {
    let s = |d: &str| json!({"type": "string", "description": d});
    let i = |d: &str| json!({"type": "integer", "description": d});
    vec![
        tool("list_files", "The project's files (project.toml, base/, src/, tests/, docs/, patches/, results/), with sizes.", json!({"path": s("A folder in the project (optional)")}), &[]),
        tool("read_file", "Read a file of the project, with line numbers; long files in ranges.", json!({"path": s("e.g. src/hda.c"), "from_line": i("First line (default 1)"), "to_line": i("Last line (default from_line+399)")}), &["path"]),
        tool("search_files", "Lines of the project's files matching a text (case-insensitive), with file and line.", json!({"pattern": s("Text to look for"), "path": s("Only this file or folder (optional)")}), &["pattern"]),
        tool("diff_base", "Your changes so far: src/ against base/ (the base driver as it was), a unified diff.", json!({}), &[]),
        tool("edit_file", "Propose replacing one exact piece of a file's text (it must occur once) by another. The user sees the diff and your reason and accepts or rejects it. Prefer this to write_file.", json!({"path": s("A file in src/, tests/ or docs/"), "old_text": s("The exact text to replace, enough of it to be unique"), "new_text": s("What replaces it"), "reason": s("Why, in a sentence or two: what it fixes and the evidence")}), &["path", "old_text", "new_text", "reason"]),
        tool("write_file", "Propose a whole file's content (a new file, or a rewrite). The user sees the diff and your reason and accepts or rejects it.", json!({"path": s("A file in src/, tests/ or docs/"), "content": s("The whole content"), "reason": s("Why")}), &["path", "content", "reason"]),
        tool("build", "Build the project on the user's builder with the Rustica SDK of their system, check the program, and (when QEMU has the device: edu, e1000e, virtio-net, hda, nvme) run tests/profile.toml against it in QEMU. Returns the compiler's messages when it does not build, else the test's results and the driver's last lines. A few minutes each; a few per question at most.", json!({}), &[]),
    ]
}

struct Ctx {
    consents: Map<String, Value>,
    reports: Vec<(String, Vec<(String, String)>)>,
    red: diag::Redactor,
}

fn allowed(c: &Ctx, kind: &str) -> bool {
    c.consents.get(kind).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn safe_arg(s: &str) -> bool {
    !s.is_empty() && s.len() < 200 && !s.starts_with('-') && !s.contains('\n')
}

fn clip(text: &str) -> String {
    if text.len() <= MAX_RESULT {
        return text.to_string();
    }
    let mut end = MAX_RESULT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let rest = text[end..].lines().count();
    format!("{}\n[... {rest} more lines not shown: ask for a narrower range or a search]", &text[..end])
}

fn numbered(text: &str, from: usize, to: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let from = from.max(1);
    let to = to.min(lines.len());
    if from > lines.len() {
        return format!("(the file has {} lines)", lines.len());
    }
    let mut out = String::new();
    for (k, l) in lines[from - 1..to].iter().enumerate() {
        out.push_str(&format!("{:5}  {l}\n", from + k));
    }
    if to < lines.len() {
        out.push_str(&format!("[lines {from}-{to} of {}]\n", lines.len()));
    }
    out
}

/// A path inside the source bundle, or why not
fn source_path(rel: &str) -> Result<std::path::PathBuf, String> {
    let rel = rel.trim().trim_start_matches("./");
    if rel.starts_with('/') || rel.split('/').any(|c| c == "..") {
        return Err(format!("{rel}: only files of the source bundle (drivers/, include/, docs/) can be read"));
    }
    let p = std::path::Path::new(SOURCE).join(rel);
    let c = p.canonicalize().map_err(|_| format!("{rel}: no such file in the source bundle (list_source lists them)"))?;
    let base = std::path::Path::new(SOURCE).canonicalize().map_err(|_| "the source bundle is not installed".to_string())?;
    if !c.starts_with(&base) {
        return Err(format!("{rel}: outside the source bundle"));
    }
    Ok(c)
}

fn walk(dir: &std::path::Path, out: &mut Vec<(String, u64)>, base: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut es: Vec<_> = rd.flatten().collect();
    es.sort_by_key(|e| e.file_name());
    for e in es {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out, base);
        } else if let Ok(m) = e.metadata() {
            out.push((p.strip_prefix(base).unwrap_or(&p).to_string_lossy().to_string(), m.len()));
        }
    }
}

/// Run one tool: (its result, whether it is an error)
fn run_tool(c: &mut Ctx, name: &str, input: &Value) -> (String, bool) {
    let Some((kind, _)) = tools().into_iter().find(|(_, t)| t["name"] == name) else {
        return (format!("there is no tool {name}"), true);
    };
    if !allowed(c, kind) {
        return (format!("not allowed: the user has not let the assistant see {} (FoxLabs > Assistant > What the assistant may see). Tell them what you would look at and why, and they may allow it.", kind_label(kind)), true);
    }
    let st = |k: &str| input.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let int = |k: &str| input.get(k).and_then(|v| v.as_i64());
    let (text, err, redact) = match name {
        "hw_inventory" => (diag::run("/bin/hwinfo", &[]), false, true),
        "hw_device" => {
            let w = st("where");
            if !safe_arg(&w) {
                ("give the device's address (where)".into(), true, false)
            } else {
                (diag::run("/bin/hwinfo", &["--device", &w]), false, true)
            }
        }
        "hwdb" => {
            let q = st("query").to_lowercase();
            if q.len() < 2 {
                ("give at least two letters to look for".into(), true, false)
            } else {
                let mut out = String::new();
                for f in ["/usr/share/hwdb/rustica.tsv", "/var/lib/hwdb/rustica.tsv"] {
                    for l in std::fs::read_to_string(f).unwrap_or_default().lines() {
                        if !l.starts_with('#') && l.to_lowercase().contains(&q) && out.lines().count() < 80 {
                            out.push_str(l);
                            out.push('\n');
                        }
                    }
                }
                (if out.is_empty() { format!("nothing in the hardware database matches {q}") } else { out }, false, false)
            }
        }
        "hw_events" => {
            let n = int("count").unwrap_or(60).clamp(1, 500).to_string();
            (diag::run("/bin/hwinfo", &["--events", "-n", &n]), false, true)
        }
        "driver_state" => {
            let w = st("where");
            if w.is_empty() {
                (diag::run("/bin/devctl", &["status"]), false, true)
            } else if !safe_arg(&w) {
                ("not a device's address".into(), true, false)
            } else {
                (format!("{}\n{}", diag::run("/bin/devctl", &["status", &w]), diag::run("/bin/devctl", &["lines", &w])), false, true)
            }
        }
        "logs" => {
            let mut a: Vec<String> = vec!["-n".into(), int("lines").unwrap_or(200).clamp(1, 1000).to_string(), "--no-pager".into()];
            if input.get("kernel").and_then(|v| v.as_bool()).unwrap_or(false) {
                a.push("-k".into());
            }
            let b = int("boot").unwrap_or(0);
            if b != 0 {
                a.push("-b".into());
                a.push(b.clamp(-20, 0).to_string());
            }
            let mut bad = false;
            for (k, flag) in [("grep", "-g"), ("unit", "-u"), ("since", "--since")] {
                let v = st(k);
                if !v.is_empty() {
                    bad |= v.contains('\n') || v.len() > 200;
                    a.push(flag.into());
                    a.push(v);
                }
            }
            if bad {
                ("one of the arguments is too long".into(), true, false)
            } else {
                let refs: Vec<&str> = a.iter().map(|s| s.as_str()).collect();
                (diag::collapse(&diag::run("/bin/logs", &refs), 3), false, true)
            }
        }
        "list_source" => {
            let mut files = Vec::new();
            walk(std::path::Path::new(SOURCE), &mut files, std::path::Path::new(SOURCE));
            if files.is_empty() {
                ("the source bundle is not installed on this computer".into(), true, false)
            } else {
                (files.iter().map(|(f, n)| format!("{f}\t{} lines-ish ({} bytes)\n", n / 40, n)).collect(), false, false)
            }
        }
        "read_source" => match source_path(&st("path")) {
            Err(e) => (e, true, false),
            Ok(p) => match std::fs::read_to_string(&p) {
                Ok(t) => {
                    let from = int("from_line").unwrap_or(1).max(1) as usize;
                    let to = int("to_line").map(|x| x.max(1) as usize).unwrap_or(from + 399).min(from + 999);
                    (numbered(&t, from, to), false, false)
                }
                Err(e) => (format!("{}: {e}", st("path")), true, false),
            },
        },
        "search_source" => {
            let pat = st("pattern").to_lowercase();
            let root = if st("path").is_empty() { source_path(".") } else { source_path(&st("path")) };
            match root {
                Err(e) => (e, true, false),
                Ok(_) if pat.len() < 2 => ("give at least two letters to look for".into(), true, false),
                Ok(r) => {
                    let mut files = Vec::new();
                    if r.is_dir() {
                        walk(&r, &mut files, std::path::Path::new(SOURCE));
                    } else {
                        files.push((r.strip_prefix(SOURCE).unwrap_or(&r).to_string_lossy().to_string(), 0));
                    }
                    let mut out = String::new();
                    let mut n = 0;
                    for (f, _) in &files {
                        for (k, l) in std::fs::read_to_string(format!("{SOURCE}/{f}")).unwrap_or_default().lines().enumerate() {
                            if l.to_lowercase().contains(&pat) {
                                n += 1;
                                if n <= 120 {
                                    out.push_str(&format!("{f}:{}: {}\n", k + 1, l.trim()));
                                }
                            }
                        }
                    }
                    if n > 120 {
                        out.push_str(&format!("[{} more matches: narrow the search]\n", n - 120));
                    }
                    (if out.is_empty() { format!("nothing matches {pat}") } else { out }, false, false)
                }
            }
        }
        "read_report" => {
            let r = st("report");
            match c.reports.iter().find(|(n, _)| *n == r || n.trim_end_matches(".tar.gz") == r.trim_end_matches(".tar.gz")) {
                None => (
                    format!(
                        "no report {r} is attached to this conversation (attached: {}). Only reports the user reviewed and attached can be read; ask them to attach one.",
                        if c.reports.is_empty() { "none".to_string() } else { c.reports.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>().join(", ") }
                    ),
                    true,
                    false,
                ),
                Some((_, files)) => {
                    let f = st("file");
                    if f.is_empty() {
                        (files.iter().map(|(n, t)| format!("{n}\t{} lines\n", t.lines().count())).collect(), false, false)
                    } else {
                        match files.iter().find(|(n, _)| *n == f || n.ends_with(&format!("/{f}"))) {
                            None => (format!("{f}: not in the report"), true, false),
                            Some((_, t)) => {
                                let g = st("grep").to_lowercase();
                                let text = if g.is_empty() {
                                    t.clone()
                                } else {
                                    t.lines().enumerate().filter(|(_, l)| l.to_lowercase().contains(&g)).map(|(k, l)| format!("{}: {l}\n", k + 1)).collect()
                                };
                                let from = int("from_line").unwrap_or(1).max(1) as usize;
                                let to = int("to_line").map(|x| x as usize).unwrap_or(usize::MAX);
                                (if g.is_empty() { numbered(&text, from, to) } else { text }, false, false)
                            }
                        }
                    }
                }
            }
        }
        _ => (format!("there is no tool {name}"), true, false),
    };
    let text = if redact { c.red.apply(&text) } else { text };
    (clip(&text), err)
}

fn kind_label(k: &str) -> &'static str {
    match k {
        "hardware" => "the hardware (devices, their IDs, the hardware database)",
        "drivers" => "the drivers' states, last lines and the hardware events",
        "logs" => "the system log",
        "source" => "Rustica's source and documentation",
        "reports" => "the diagnostic reports the user attaches",
        "web" => "the web (searches by the model)",
        "project" => "the files of the driver project being worked on (Development mode; each change shown for approval)",
        "apps" => "questions from apps given the lab permission (System Monitor's Explain): only the text they send, with no tools",
        _ => "that",
    }
}

// ---- requests ----

struct Conn {
    sock: rx::Handle,
    /// what came after the request's line (the client's tool results)
    pending: std::cell::RefCell<Vec<u8>>,
}

impl Conn {
    fn send(&self, v: &Value) -> bool {
        let mut t = serde_json::to_string(v).unwrap_or_default();
        t.push('\n');
        rx::socket_write_all(self.sock, t.as_bytes())
    }
    fn error(&self, msg: &str) {
        self.send(&json!({"event": "error", "error": msg}));
    }
    /// A project tool, run by the client in the user's project folder:
    /// its result, or None if the client went away
    fn client_tool(&self, id: &str, name: &str, input: &Value) -> Option<(String, bool)> {
        if !self.send(&json!({"event": "client_tool", "id": id, "name": name, "input": input})) {
            return None;
        }
        loop {
            let line = rx::socket_read_line_max(self.sock, &mut self.pending.borrow_mut(), 16 << 20)?;
            let v: Value = serde_json::from_str(&line).ok()?;
            if v["id"] == id {
                return Some((v["result"].as_str().unwrap_or("").to_string(), v["error"].as_bool().unwrap_or(false)));
            }
        }
    }
}

fn os_version() -> String {
    std::fs::read_to_string("/etc/os-release").unwrap_or_default().lines().find_map(|l| l.strip_prefix("VERSION_ID=").map(|v| v.trim_matches('"').to_string())).unwrap_or_default()
}

/// Merge neighbouring messages of the same role (a question after a
/// round of tool results that hit the limit)
fn normalize(msgs: Vec<Value>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for m in msgs {
        let role = m["role"].as_str().unwrap_or("user").to_string();
        let blocks = match &m["content"] {
            Value::String(s) => vec![json!({"type": "text", "text": s})],
            Value::Array(a) => a.clone(),
            _ => vec![],
        };
        if let Some(last) = out.last_mut() {
            if last["role"] == role.as_str() {
                if let Some(a) = last["content"].as_array_mut() {
                    a.extend(blocks);
                    continue;
                }
            }
        }
        out.push(json!({"role": role, "content": blocks}));
    }
    out
}

fn status(who: &rx::Sender) -> Value {
    let s = settings();
    let owner = s["owner_uid"].as_u64().map(|u| u as u32);
    let mine = owner == Some(who.uid) || is_admin(who);
    if !mine {
        return json!({"event": "done", "set_up": owner.is_some(), "yours": false, "owner": owner.map(user_name)});
    }
    let u = usage_of(owner.unwrap_or(who.uid), "");
    json!({
        "event": "done", "yours": owner == Some(who.uid), "admin": is_admin(who), "set_up": owner.is_some(),
        "key": key().is_some(), "owner": owner.map(user_name), "enabled": s["enabled"], "model": s["model"],
        "consents": s["consents"], "budget_month": s["budget_month"], "budget_project": s["budget_project"],
        "month_cost": u.month, "prices": s["prices"], "builder": builder().map(|b| b.0), "provider": if api() == DEFAULT_API { "Anthropic".to_string() } else { api() },
        "kinds": KINDS.iter().map(|k| json!({"kind": k, "label": kind_label(k)})).collect::<Vec<_>>(),
    })
}

fn set_key(who: &rx::Sender, req: &Value) -> Value {
    let s = settings();
    let owner = s["owner_uid"].as_u64().map(|u| u as u32);
    if owner.is_some_and(|o| o != who.uid) && !is_admin(who) {
        return json!({"event": "error", "error": format!("the assistant is set up by {}; only they or an administrator can change its key", user_name(owner.unwrap()))});
    }
    let k = req["key"].as_str().unwrap_or("").trim().to_string();
    if k.len() < 20 || k.len() > 400 || !k.bytes().all(|b| b.is_ascii_graphic()) {
        return json!({"event": "error", "error": "that does not look like an API key (it starts sk-ant-)"});
    }
    let models = match list_models(&k) {
        Ok(m) => m,
        Err(e) => return json!({"event": "error", "error": e}),
    };
    if let Err(e) = save_key(&k) {
        return json!({"event": "error", "error": e});
    }
    let mut s = settings();
    s["owner_uid"] = json!(who.uid);
    s["enabled"] = json!(true);
    if !models.is_empty() && !models.iter().any(|m| Some(m.as_str()) == s["model"].as_str()) && models.iter().any(|m| m == DEFAULT_MODEL) {
        s["model"] = json!(DEFAULT_MODEL);
    }
    save_settings(&s);
    println!("labd: a key set by {} (checked: {} models offered)", user_name(who.uid), models.len());
    json!({"event": "done", "ok": true, "models": models})
}

fn forget(who: &rx::Sender) -> Value {
    let mut s = settings();
    let owner = s["owner_uid"].as_u64().map(|u| u as u32);
    if owner.is_some_and(|o| o != who.uid) && !is_admin(who) {
        return json!({"event": "error", "error": "only the assistant's owner or an administrator can forget its key"});
    }
    let _ = std::fs::remove_file(format!("{STATE}/key"));
    s["enabled"] = json!(false);
    s.as_object_mut().unwrap().remove("owner_uid");
    save_settings(&s);
    println!("labd: the key forgotten, by {}", user_name(who.uid));
    json!({"event": "done", "ok": true})
}

fn change_settings(who: &rx::Sender, req: &Value) -> Value {
    let mut s = settings();
    let owner = s["owner_uid"].as_u64().map(|u| u as u32);
    if owner != Some(who.uid) && who.euid != 0 {
        return json!({"event": "error", "error": "only the assistant's owner can change what it may do"});
    }
    let mut changed = Vec::new();
    if let Some(m) = req["model"].as_str() {
        if m.is_empty() || m.len() > 64 || !m.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b'_') {
            return json!({"event": "error", "error": "not a model's name"});
        }
        s["model"] = json!(m);
        changed.push(format!("model {m}"));
    }
    if let Some(c) = req["consents"].as_object() {
        for (k, v) in c {
            if !KINDS.contains(&k.as_str()) || !v.is_boolean() {
                return json!({"event": "error", "error": format!("no kind of data {k}")});
            }
            s["consents"][k] = v.clone();
            changed.push(format!("{k} {}", if v.as_bool() == Some(true) { "allowed" } else { "not allowed" }));
        }
    }
    for k in ["budget_month", "budget_project"] {
        if let Some(b) = req[k].as_f64() {
            if !(0.0..=100000.0).contains(&b) {
                return json!({"event": "error", "error": "a budget is between $0 and $100,000"});
            }
            s[k] = json!(b);
            changed.push(format!("{k} ${b:.2}"));
        }
    }
    if let Some(e) = req["enabled"].as_bool() {
        if e && key().is_none() {
            return json!({"event": "error", "error": "there is no key: set one first"});
        }
        s["enabled"] = json!(e);
        changed.push(if e { "on".into() } else { "off".into() });
    }
    if let Some(p) = req["prices"].as_object() {
        for (m, v) in p {
            let ok = v.as_object().is_some_and(|o| o.values().all(|x| x.is_number() || x.is_object()));
            if !ok {
                return json!({"event": "error", "error": format!("prices for {m}: numbers (USD per million tokens)")});
            }
            s["prices"][m] = v.clone();
            changed.push(format!("prices of {m}"));
        }
    }
    save_settings(&s);
    println!("labd: settings changed by {}: {}", user_name(who.uid), changed.join(", "));
    json!({"event": "done", "ok": true})
}

fn usage(who: &rx::Sender) -> Value {
    let s = settings();
    let owner = s["owner_uid"].as_u64().map(|u| u as u32);
    if owner != Some(who.uid) && !is_admin(who) {
        return json!({"event": "error", "error": "only the assistant's owner or an administrator can see its costs"});
    }
    let now = month_of(rustica_ui::clock::now());
    let mut month = 0.0;
    let mut projects: Map<String, Value> = Map::new();
    let mut recent = Vec::new();
    for l in std::fs::read_to_string(format!("{STATE}/usage.tsv")).unwrap_or_default().lines() {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() < 10 {
            continue;
        }
        let cost: f64 = f[9].parse().unwrap_or(0.0);
        if f[0].parse::<i64>().map(month_of).as_deref() == Ok(now.as_str()) {
            month += cost;
        }
        let e = projects.entry(f[2].to_string()).or_insert(json!(0.0));
        *e = json!(e.as_f64().unwrap_or(0.0) + cost);
        recent.push(json!({"time": f[0].parse::<i64>().unwrap_or(0), "user": f[1].parse::<u32>().map(user_name).unwrap_or_default(), "project": f[2], "model": f[3],
            "input": f[4].parse::<u64>().unwrap_or(0), "output": f[5].parse::<u64>().unwrap_or(0), "cache_write": f[6].parse::<u64>().unwrap_or(0), "cache_read": f[7].parse::<u64>().unwrap_or(0), "cost": cost}));
    }
    let n = recent.len();
    let recent: Vec<Value> = recent.into_iter().skip(n.saturating_sub(30)).collect();
    json!({"event": "done", "month": now, "month_cost": month, "budget_month": s["budget_month"], "budget_project": s["budget_project"], "projects": projects, "recent": recent})
}

fn system_prompt(c: &Ctx) -> Vec<Value> {
    let base = std::fs::read_to_string(PROMPT).unwrap_or_else(|_| "You are FoxLabs' assistant in Rustica, a hardware diagnostic helper. Answer from the evidence your tools return and name it.".into());
    let tm = rustica_ui::clock::local(rustica_ui::clock::now());
    let yes: Vec<&str> = KINDS.iter().copied().filter(|k| allowed(c, k)).collect();
    let no: Vec<&str> = KINDS.iter().copied().filter(|k| !allowed(c, k)).collect();
    let mut d = format!(
        "Today is {}-{:02}-{:02}. This computer runs Rustica {}.\nThe user allows you to see: {}.\nNot allowed (no tools for these; if one would help, say which and why, and the user may allow it in FoxLabs): {}.\n",
        tm.year + 1900,
        tm.mon + 1,
        tm.mday,
        os_version(),
        if yes.is_empty() { "nothing yet".to_string() } else { yes.iter().map(|k| kind_label(k)).collect::<Vec<_>>().join("; ") },
        if no.is_empty() { "none".to_string() } else { no.iter().map(|k| kind_label(k)).collect::<Vec<_>>().join("; ") }
    );
    if !c.reports.is_empty() && allowed(c, "reports") {
        d.push_str("Reports the user attached (read them with read_report):\n");
        for (n, files) in &c.reports {
            d.push_str(&format!("- {n}: {}\n", files.iter().map(|(f, _)| f.as_str()).collect::<Vec<_>>().join(", ")));
        }
    }
    vec![json!({"type": "text", "text": base, "cache_control": {"type": "ephemeral"}}), json!({"type": "text", "text": d})]
}

/// `app`: the question came through /svc/lab-app (an app with the lab
/// permission, AI4): the "apps" consent is needed, and the model gets no
/// tools, reports or web search, so it sees only the text the app sent
fn ask(conn: &Conn, who: &rx::Sender, req: &Value, app: bool) {
    let s = settings();
    let owner = s["owner_uid"].as_u64().map(|u| u as u32);
    if owner.is_none() {
        return conn.error("the assistant is not set up: enter your key in FoxLabs > Assistant");
    }
    if owner != Some(who.uid) && who.euid != 0 {
        return conn.error(&format!("the assistant is set up by {}; only they can ask it", user_name(owner.unwrap())));
    }
    if s["enabled"] != json!(true) {
        return conn.error("the assistant is turned off");
    }
    let Some(k) = key() else { return conn.error("there is no key: enter it in FoxLabs > Assistant") };
    let project = req["project"].as_str().unwrap_or("conversations").chars().take(80).collect::<String>();
    let model = s["model"].as_str().unwrap_or(DEFAULT_MODEL).to_string();
    let rounds = req["max_rounds"].as_u64().unwrap_or(MAX_ROUNDS as u64).clamp(1, 25) as usize;
    let mut c = Ctx { consents: s["consents"].as_object().cloned().unwrap_or_default(), reports: Vec::new(), red: diag::Redactor::new() };
    if app && !allowed(&c, "apps") {
        return conn.error("apps may not ask the assistant: turn on \"Questions from apps\" in FoxLabs > Assistant > Settings");
    }
    if let Some(a) = req["reports"].as_array().filter(|_| !app) {
        if !a.is_empty() && !allowed(&c, "reports") {
            return conn.error("reports are not allowed: turn on \"Diagnostic reports I attach\" first");
        }
        for r in a {
            let name = r["name"].as_str().unwrap_or("report").to_string();
            let files = r["files"].as_object().map(|o| o.iter().map(|(f, t)| (f.clone(), t.as_str().unwrap_or("").to_string())).collect()).unwrap_or_default();
            c.reports.push((name, files));
        }
    }
    let mut defs: Vec<Value> = if app { Vec::new() } else { tools().into_iter().filter(|(kind, _)| allowed(&c, kind)).map(|(_, t)| t).collect() };
    // Development mode (AI5): a project of the user's, its tools run by the client
    let pinfo = req["project_info"].clone();
    let dev = !app && req["mode"] == "development" && pinfo.is_object();
    if dev {
        if !allowed(&c, "project") {
            return conn.error("the project's files are not allowed: turn on \"The files of a project I work on\" first");
        }
        defs.extend(project_tools());
    }
    if allowed(&c, "web") && !app {
        defs.push(json!({"type": "web_search_20250305", "name": "web_search", "max_uses": 5}));
    }
    let mut msgs = normalize(req["messages"].as_array().cloned().unwrap_or_default());
    if msgs.last().map(|m| m["role"] != "user").unwrap_or(true) {
        return conn.error("nothing to answer: the last message is not the user's");
    }
    let mut sys = system_prompt(&c);
    if app {
        sys.push(json!({"type": "text", "text": "This question comes from an app on the user's desktop (through /svc/lab-app), not from FoxLabs. You have no tools for it: answer from what the question itself says, briefly and in plain words, and say what FoxLabs could find out if the user asks there."}));
    }
    if dev {
        let mut t = std::fs::read_to_string("/usr/share/lab/development.md").unwrap_or_else(|_| "Development mode: work in the project with its tools; every change is shown to the user for approval.".into());
        t.push_str(&format!("\n\nThe project: {}\n\nproject.toml:\n```\n{}\n```\n", pinfo["name"].as_str().unwrap_or(""), pinfo["toml"].as_str().unwrap_or("")));
        sys.push(json!({"type": "text", "text": t}));
    }
    let mut new_msgs: Vec<Value> = Vec::new();
    // builds per question (AI6): the user's limit, then they are asked
    let max_builds = req["max_builds"].as_u64().unwrap_or(3).min(10);
    let mut builds = 0u64;
    let mut exchanges: Vec<Value> = Vec::new();
    let mut total = 0.0;
    let mut tokens = (0u64, 0u64, 0u64, 0u64);
    let mut stop = "end_turn".to_string();
    let mut price_unknown = false;
    for round in 0..=rounds {
        if round == rounds {
            stop = "rounds".into();
            break;
        }
        let u = usage_of(who.uid, &project);
        let bm = s["budget_month"].as_f64().unwrap_or(0.0);
        let bp = s["budget_project"].as_f64().unwrap_or(0.0);
        if u.month >= bm {
            stop = "budget".into();
            conn.send(&json!({"event": "budget", "which": "month", "spent": u.month, "budget": bm}));
            break;
        }
        if u.project >= bp {
            stop = "budget".into();
            conn.send(&json!({"event": "budget", "which": "project", "spent": u.project, "budget": bp}));
            break;
        }
        // the conversation so far, cached up to its last block (prompt caching)
        let mut out_msgs = msgs.clone();
        if let Some(last) = out_msgs.last_mut().and_then(|m| m["content"].as_array_mut()).and_then(|a| a.last_mut()) {
            if let Some(o) = last.as_object_mut() {
                o.insert("cache_control".into(), json!({"type": "ephemeral"}));
            }
        }
        let mut body = json!({"model": model, "max_tokens": 16000, "system": sys, "messages": out_msgs});
        if !defs.is_empty() {
            body["tools"] = json!(defs);
        }
        conn.send(&json!({"event": "request", "n": round + 1}));
        let resp = match messages(&k, &body) {
            Ok(r) => r,
            Err(e) => {
                println!("labd: a request by {} failed: {e}", user_name(who.uid));
                conn.send(&json!({"event": "error", "error": e, "messages": new_msgs, "exchanges": exchanges, "cost": total}));
                return;
            }
        };
        let usage = resp["usage"].clone();
        let (cost, known) = price(&s, &model, &usage);
        price_unknown |= !known;
        total += cost;
        let n = |k: &str| usage.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
        tokens.0 += n("input_tokens");
        tokens.1 += n("output_tokens");
        tokens.2 += n("cache_creation_input_tokens");
        tokens.3 += n("cache_read_input_tokens");
        record_usage(who.uid, &project, &model, &usage, cost);
        exchanges.push(json!({"request": body, "response": resp}));
        conn.send(&json!({"event": "cost", "cost": cost, "total": total, "usage": usage}));
        if let Some(t) = resp["type"].as_str() {
            if t == "error" {
                conn.send(&json!({"event": "error", "error": resp["error"]["message"], "messages": new_msgs, "exchanges": exchanges, "cost": total}));
                return;
            }
        }
        let content = resp["content"].as_array().cloned().unwrap_or_default();
        let am = json!({"role": "assistant", "content": content});
        msgs.push(am.clone());
        new_msgs.push(am);
        for b in &content {
            if b["type"] == "text" {
                conn.send(&json!({"event": "text", "text": b["text"]}));
            } else if b["type"] == "server_tool_use" {
                conn.send(&json!({"event": "tool", "name": b["name"], "input": b["input"], "server": true}));
            }
        }
        let sr = resp["stop_reason"].as_str().unwrap_or("end_turn").to_string();
        if sr == "pause_turn" {
            continue; // a server tool (the web search) goes on
        }
        if sr != "tool_use" {
            stop = sr;
            break;
        }
        let mut results = Vec::new();
        for b in &content {
            if b["type"] != "tool_use" {
                continue;
            }
            let name = b["name"].as_str().unwrap_or("");
            if name == "build" && dev {
                builds += 1;
            }
            let (text, err) = if name == "build" && dev && builds > max_builds {
                (format!("not built: {max_builds} builds already for this question (the user's limit). Say what you would change next and stop; the user decides whether to go on."), true)
            } else if dev && project_tools().iter().any(|t| t["name"] == name) {
                match conn.client_tool(b["id"].as_str().unwrap_or(""), name, &b["input"]) {
                    Some(r) => r,
                    None => {
                        println!("labd: the client of {} went away during a project tool", user_name(who.uid));
                        return;
                    }
                }
            } else {
                run_tool(&mut c, name, &b["input"])
            };
            println!("labd: tool {name} for {}{}", user_name(who.uid), if err { " (refused or failed)" } else { "" });
            conn.send(&json!({"event": "tool", "name": name, "input": b["input"], "error": err, "lines": text.lines().count()}));
            let mut r = json!({"type": "tool_result", "tool_use_id": b["id"], "content": text});
            if err {
                r["is_error"] = json!(true);
            }
            results.push(r);
        }
        let um = json!({"role": "user", "content": results});
        msgs.push(um.clone());
        new_msgs.push(um);
    }
    println!(
        "labd: {} asked ({project}): {} requests, {}+{} tokens ({} cached), ${total:.4}, {stop}",
        user_name(who.uid),
        exchanges.len(),
        tokens.0 + tokens.2 + tokens.3,
        tokens.1,
        tokens.3
    );
    let u = usage_of(who.uid, &project);
    if app {
        // an app gets the answer (the text events) and what it cost: not
        // the exchanges with the provider, nor the month's spending
        conn.send(&json!({"event": "done", "cost": total, "stop": stop}));
        return;
    }
    conn.send(&json!({
        "event": "done", "messages": new_msgs, "exchanges": exchanges, "cost": total, "stop": stop,
        "tokens": {"input": tokens.0, "output": tokens.1, "cache_write": tokens.2, "cache_read": tokens.3},
        "month_cost": u.month, "project_cost": u.project, "price_unknown": price_unknown, "model": model,
    }));
}

/// /svc/lab-app (AI4, 2026-12-22): what an app with the lab permission
/// may ask. Two requests: "status" (whether the assistant is on and apps
/// may ask) and "ask" with one question, `{"op":"ask","text":"..."}`: one
/// round, no tools, counted under the project "apps". Nothing else: no
/// key, settings, builds, reports or conversations
fn serve_app(ch: rx::Handle) {
    serve_on(ch, true)
}

fn serve(ch: rx::Handle) {
    serve_on(ch, false)
}

fn serve_on(ch: rx::Handle, app: bool) {
    // the request: one message carrying a socket
    let mut buf = [0u8; 64];
    let mut who = rx::Sender::default();
    let deadline = rx::monotonic() + 10_000_000_000;
    let sock = loop {
        match rx::channel_read(ch, &mut buf, Some(&mut who)) {
            Ok((_, Some(h))) => break h,
            Ok((_, None)) => {
                rx::close(ch);
                return;
            }
            Err(rx::ERR_SHOULD_WAIT) => {
                if rx::wait_one(ch, rx::CHANNEL_READABLE | rx::PEER_CLOSED, deadline) & rx::CHANNEL_READABLE == 0 {
                    rx::close(ch);
                    return;
                }
            }
            Err(_) => {
                rx::close(ch);
                return;
            }
        }
    };
    rx::close(ch);
    let conn = Conn { sock, pending: std::cell::RefCell::new(Vec::new()) };
    // the request: its first line (a project's ask goes on with the
    // client's tool results, a line each)
    let first = rx::socket_read_line_max(sock, &mut conn.pending.borrow_mut(), 64 << 20).ok_or_else(|| "nothing came, or more than 64 MB".to_string());
    let req = match first.and_then(|b| serde_json::from_str::<Value>(&b).map_err(|e| e.to_string())) {
        Ok(v) => v,
        Err(e) => {
            conn.error(&format!("the request could not be read: {e}"));
            rx::close(sock);
            return;
        }
    };
    let op = req["op"].as_str().unwrap_or("");
    if app {
        let s = settings();
        match op {
            "status" => {
                let on = s["enabled"] == json!(true) && key().is_some() && s["owner_uid"].as_u64().map(|u| u as u32) == Some(who.uid);
                conn.send(&json!({"event": "done", "on": on, "apps": s["consents"]["apps"] == json!(true)}));
            }
            "ask" => {
                let text: String = req["text"].as_str().unwrap_or("").chars().take(APP_MAX).collect();
                if text.trim().is_empty() {
                    conn.error("nothing asked");
                } else {
                    println!("labd: a question from an app, by {} ({} bytes)", user_name(who.uid), text.len());
                    let r = json!({"messages": [{"role": "user", "content": text}], "project": "apps", "max_rounds": 1});
                    ask(&conn, &who, &r, true);
                }
            }
            _ => conn.error(&format!("not for apps: {op}")),
        }
        rx::socket_shutdown_write(sock);
        rx::close(sock);
        return;
    }
    let reply = {
        // settings and the key change one at a time; asks run side by side
        let _g = if op == "ask" || op == "build" { None } else { Some(LOCK.lock().unwrap_or_else(|e| e.into_inner())) };
        match op {
            "status" => Some(status(&who)),
            "set_key" => Some(set_key(&who, &req)),
            "forget_key" => Some(forget(&who)),
            "settings" => Some(change_settings(&who, &req)),
            "usage" => Some(usage(&who)),
            "builder_set" => Some(builder_set(&who, &req)),
            "builder_forget" => {
                let s = settings();
                Some(if s["owner_uid"].as_u64().map(|u| u as u32) == Some(who.uid) || is_admin(&who) {
                    let _ = std::fs::remove_file(format!("{STATE}/builder-token"));
                    let _ = std::fs::remove_file(format!("{STATE}/builder-url"));
                    json!({"event": "done", "ok": true})
                } else {
                    json!({"event": "error", "error": "only the owner or an administrator"})
                })
            }
            "build" => {
                build(&conn, &who, &req);
                None
            }
            "ask" => {
                ask(&conn, &who, &req, false);
                None
            }
            _ => Some(json!({"event": "error", "error": format!("no such request: {op}")})),
        }
    };
    if let Some(r) = reply {
        conn.send(&r);
    }
    rx::socket_shutdown_write(sock);
    rx::close(sock);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--help") {
        println!("labd: FoxLabs' AI service (/svc/lab); started by init (man labd)");
        return;
    }
    let Some(listener) = rx::publish("/svc/lab") else {
        eprintln!("labd: cannot publish /svc/lab (init starts it as root)");
        std::process::exit(1);
    };
    let apps_listener = rx::publish("/svc/lab-app");
    if diag::is_root() {
        if let Err(e) = become_user("lab") {
            eprintln!("labd: {e}");
            std::process::exit(1);
        }
    }
    if std::fs::metadata(STATE).is_err() {
        eprintln!("labd: {STATE} is missing (init makes it: state_dir=lab)");
    }
    let s = settings();
    api(); // (says so now if it is plain http://)
    let _ = std::io::stdout().flush();
    println!(
        "labd: ready as {}; {}",
        user_name(unsafe { getuid_() }),
        match (s["owner_uid"].as_u64(), key().is_some()) {
            (Some(o), true) => format!("set up by {}, {}, model {}", user_name(o as u32), if s["enabled"] == json!(true) { "on" } else { "off" }, s["model"].as_str().unwrap_or("?")),
            _ => "no key: off".to_string(),
        }
    );
    // What apps with the lab permission reach (their sandbox shows them
    // this one, never /svc/lab)
    match apps_listener {
        Some(apps) => {
            std::thread::spawn(move || loop {
                rx::wait_one(apps, rx::CHANNEL_READABLE | rx::PEER_CLOSED, rx::TIME_INFINITE);
                for ch in rx::accept_all(apps) {
                    std::thread::spawn(move || serve_app(ch));
                }
            });
        }
        None => eprintln!("labd: cannot publish /svc/lab-app: apps cannot ask"),
    }
    loop {
        rx::wait_one(listener, rx::CHANNEL_READABLE | rx::PEER_CLOSED, rx::TIME_INFINITE);
        for ch in rx::accept_all(listener) {
            std::thread::spawn(move || serve(ch));
        }
    }
}

extern "C" {
    #[link_name = "getuid"]
    fn getuid_() -> u32;
}

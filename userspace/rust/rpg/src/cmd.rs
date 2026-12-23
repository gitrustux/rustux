// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The repository commands (step E2): update, upgrade, install NAME,
//! search, policy, depends, rdepends, download, hold, unhold,
//! autoremove, clean, source, key, index.

use crate::control::Control;
use crate::fetch::Fetcher;
use crate::keys::{self, Kind};
use crate::ops::{self, Ctx};
use crate::pkg::{sha256_hex, Package};
use crate::repo::{self, Avail};
use crate::solve::{self, Plan, Step};
use crate::version;
use std::io::Write;

pub fn fetcher(ctx: &Ctx) -> Fetcher {
    Fetcher::new(ctx.db.path("/etc/rpg/ca-certificates.pem"))
}

fn need_lists(ctx: &Ctx) -> Result<Vec<Avail>, String> {
    if !repo::have_lists(&ctx.db) {
        return Err("no package lists yet: rpg update first".into());
    }
    repo::available(&ctx.db).map(|av| for_installed(ctx, av))
}

/// What the sources have, FoxDen first (step FD7c): an app FoxDen has
/// comes from FoxDen only (another source's app of that ID, even newer,
/// is left out), and an app installed from FoxDen (or the system's)
/// takes its versions from FoxDen only, so nothing elsewhere is its
/// upgrade
fn for_installed(ctx: &Ctx, av: Vec<Avail>) -> Vec<Avail> {
    let installed = ctx.db.installed().unwrap_or_default();
    let in_store: std::collections::BTreeSet<String> = av.iter().filter(|a| a.store).map(|a| a.name().to_string()).collect();
    av.into_iter()
        .filter(|a| {
            a.source.kind != Kind::App
                || a.store
                || (!in_store.contains(a.name()) && !installed.iter().any(|c| c.name() == a.name() && c.get("Origin").is_some_and(ops::from_foxden)))
        })
        .collect()
}

pub fn update(ctx: &Ctx) -> Result<bool, String> {
    let mut f = fetcher(ctx);
    let failed = repo::update(&ctx.db, &mut f)?;
    let av = for_installed(ctx, repo::available(&ctx.db)?);
    let installed = ctx.db.installed()?;
    let up = upgradable(&installed, &av);
    let names: std::collections::BTreeSet<&str> = av.iter().map(|a| a.name()).collect();
    println!(
        "{} packages available; {}",
        names.len(),
        match up.len() {
            0 => "everything installed is up to date".to_string(),
            1 => "1 package can be upgraded (rpg list --upgradable; rpg upgrade)".to_string(),
            n => format!("{n} packages can be upgraded (rpg list --upgradable; rpg upgrade)"),
        }
    );
    Ok(failed == 0)
}

fn upgradable<'a>(installed: &[Control], av: &'a [Avail]) -> Vec<(Control, &'a Avail)> {
    let mut out = Vec::new();
    for c in installed {
        if let Some(a) = repo::candidate(av, c.name()) {
            if version::compare(a.version(), c.version()) == std::cmp::Ordering::Greater {
                out.push((c.clone(), a));
            }
        }
    }
    out
}

fn kib(n: u64) -> String {
    if n < 1024 * 1024 {
        format!("{} KiB", n.div_ceil(1024))
    } else {
        format!("{:.1} MiB", n as f64 / 1048576.0)
    }
}

/// An app's permissions in words, for the plan
fn permissions_text(p: Option<&str>) -> String {
    let words: Vec<&str> = p.unwrap_or("").split_whitespace().collect();
    if words.is_empty() {
        return "nothing (its own folder and data, a window)".into();
    }
    words.join(", ")
}

/// Show the plan; Ok(false) if the administrator says no
fn confirm(plan: &Plan, yes: bool) -> Result<bool, String> {
    let new: Vec<&Step> = plan.steps.iter().filter(|s| s.old.is_none()).collect();
    let up: Vec<&Step> = plan.steps.iter().filter(|s| s.old.is_some()).collect();
    if !new.is_empty() {
        println!("To install:");
        for s in &new {
            let why = s.why.as_ref().map(|w| format!(", for {w}")).unwrap_or_default();
            println!("  {} {}{why}", s.c.name(), s.c.version());
            // An app: what it is, and what it asks for (FoxDen step FD3)
            if s.c.is_app() {
                println!("    {}: {}", s.c.get("App-Name").unwrap_or(s.c.name()), s.c.get("App-Summary").unwrap_or(s.c.summary()));
                println!("    asks for: {}", permissions_text(s.c.get("Permissions")));
            }
            // A mod: what it changes (no program: nothing to ask for)
            if s.c.is_mod() {
                println!("    a mod: {} (data only)", s.c.get("Mod-Slots").unwrap_or("").split_whitespace().collect::<Vec<_>>().join(", "));
            }
        }
    }
    if !up.is_empty() {
        println!("To upgrade:");
        for s in &up {
            println!("  {} {} -> {}", s.c.name(), s.old.as_deref().unwrap_or("?"), s.c.version());
            if s.c.is_app() {
                println!("    asks for: {}", permissions_text(s.c.get("Permissions")));
            }
        }
    }
    for (n, why) in &plan.kept {
        println!("Kept back: {n}: {why}");
    }
    if plan.steps.is_empty() {
        return Ok(false);
    }
    let dl: u64 = plan.steps.iter().filter_map(|s| s.avail.as_ref()).map(|a| a.size).sum();
    let size: u64 = plan.steps.iter().filter_map(|s| s.c.get("Installed-Size")).filter_map(|v| v.parse::<u64>().ok()).sum();
    print!("{} to download, {} KiB installed. ", kib(dl), size);
    if yes {
        println!();
        return Ok(true);
    }
    print!("Continue? [Y/n] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).unwrap_or(0) == 0 {
        println!();
        println!("Abort (no answer; rpg ... -y does not ask).");
        return Ok(false);
    }
    let a = line.trim().to_lowercase();
    if a.is_empty() || a == "y" || a == "yes" {
        Ok(true)
    } else {
        println!("Abort.");
        Ok(false)
    }
}

/// Download what the plan needs (each one's size and SHA-256 checked
/// against the signed index), then install it all
fn carry_out(ctx: &Ctx, plan: Plan, files: Vec<Package>) -> Result<(), String> {
    let cache = ctx.db.path("/var/cache/rpg/archives");
    std::fs::create_dir_all(&cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    let mut f = fetcher(ctx);
    let mut files: Vec<Option<Package>> = files.into_iter().map(Some).collect();
    let mut items = Vec::new();
    for s in plan.steps {
        let origin = match (&s.avail, s.file) {
            (_, Some(_)) => Some(if ctx.preinstalled { "system".to_string() } else { "file".to_string() }),
            (Some(a), None) if a.source.kind == Kind::App => Some(a.origin()),
            // (2026-12-17) the system's: the key that signed its source
            (Some(a), None) => repo::signed(&ctx.db, &a.source).map(|t| format!("signed {t}")),
            _ => None,
        };
        let p = match (&s.avail, s.file) {
            (_, Some(i)) => files[i].take().ok_or("a package file twice")?,
            (Some(a), None) => {
                let base = a.filename.rsplit('/').next().unwrap_or(&a.filename).to_string();
                let path = cache.join(&base);
                let have = std::fs::read(&path).ok().filter(|d| d.len() as u64 == a.size && sha256_hex(d) == a.sha);
                let bytes = match have {
                    Some(d) => d,
                    None => {
                        println!("Get {} {} ({})", a.name(), a.version(), kib(a.size));
                        let d = f.get(&a.url()).map_err(|e| format!("{}: {}", a.url(), e.text()))?;
                        if d.len() as u64 != a.size || sha256_hex(&d) != a.sha {
                            return Err(format!(
                                "{} {}: the download's SHA-256 differs from the signed index: refused, nothing was installed",
                                a.name(),
                                a.version()
                            ));
                        }
                        crate::db::write_atomic(&path, &d, 0o644)?;
                        d
                    }
                };
                let p = Package::read(&bytes).map_err(|e| format!("{}: {e}", a.url()))?;
                if p.control.name() != a.name() || p.control.version() != a.version() {
                    return Err(format!("{}: the package inside is {} {}, not what the index says", a.url(), p.control.name(), p.control.version()));
                }
                ops::check_installable(&p).map_err(|e| format!("{}: {e}", a.url()))?;
                // Apps come from app sources, with an apps key (FoxDen
                // step FD3), and only apps do: never an app from a system
                // repository, never a system package from an app source
                match (a.source.kind, p.control.from_app_sources()) {
                    (Kind::System, true) => {
                        return Err(format!("{}: an app or mod in a system repository: refused (they come from app sources)", a.url()));
                    }
                    (Kind::App, false) => {
                        return Err(format!("{}: a system package from an app source: refused (system packages come from the system's sources)", a.url()));
                    }
                    _ => {}
                }
                p
            }
            (None, None) => return Err("a step with nothing to install".into()),
        };
        // Not from FoxDen (FoxDen step FD7c): said before it is installed
        if let Some(o) = origin.as_deref().filter(|o| !ops::from_foxden(o)) {
            if p.control.is_app() {
                let perms = crate::app::check(&p).map(|m| m.permissions).unwrap_or_default();
                println!(
                    "rpg: {} {} is not from FoxDen ({}): nobody has checked it. It runs in its sandbox with {}.",
                    p.control.name(),
                    p.control.version(),
                    ops::origin_words(o),
                    if perms.is_empty() { "no permissions".to_string() } else { format!("these permissions: {}", perms.join(" ")) }
                );
            }
        }
        items.push((p, s.auto, origin));
    }
    // Room for new system images first (2026-12-09)
    let new_imgs: Vec<(String, String, u64)> = items
        .iter()
        .filter(|(p, _, _)| p.control.get("Section") == Some("images") && p.control.name().starts_with("rustica-system-"))
        .map(|(p, _, _)| {
            let bytes = p.data.iter().filter(|(k, _)| k.trim_start_matches('/').starts_with("boot/efi/")).map(|(_, v)| v.len() as u64).sum();
            (p.control.name().to_string(), p.control.version().to_string(), bytes)
        })
        .collect();
    let first = crate::boot::make_room(&ctx.db, &ctx.db.installed()?, &new_imgs)?;
    if !first.is_empty() {
        println!("rpg: {} is short of room for the new system image: removing {} first (the running image stays)", if ctx.db.boot.is_some() { "the boot partition" } else { "the EFI partition" }, first.join(", "));
        ctx.remove(&first, false)?;
    }
    ctx.install_packages(items)?;
    // Two system images are kept (step E4): the newest and the running one
    let extra = crate::boot::extra_images(&ctx.db, &ctx.db.installed()?);
    if !extra.is_empty() {
        println!("rpg: two system images are kept (the newest and the running one): removing {}", extra.join(", "));
        ctx.remove(&extra, false)?;
    }
    Ok(())
}

/// What rpg install NAME... ./FILE.rpg... would do: the plan, the package
/// files read, and the installed packages new ones replace. None: nothing
/// to do (each is installed at the newest there is)
fn install_plan(ctx: &Ctx, args: &[String], mark: bool) -> Result<Option<(Plan, Vec<Package>, Vec<String>)>, String> {
    let installed = ctx.db.installed()?;
    let mut files = Vec::new();
    let mut targets = Vec::new();
    let names: Vec<&String> = args.iter().filter(|a| !(a.ends_with(".rpg") || a.contains('/'))).collect();
    let av = if names.is_empty() { repo::available(&ctx.db).unwrap_or_default() } else { need_lists(ctx)? };
    for a in args {
        if a.ends_with(".rpg") || a.contains('/') {
            let p = ops::read_file(a)?;
            let old = installed.iter().find(|c| c.name() == p.control.name()).map(|c| c.version().to_string());
            targets.push(Step { c: p.control.clone(), avail: None, file: Some(files.len()), old, auto: Some(false), why: None });
            files.push(p);
            continue;
        }
        let Some(cand) = repo::candidate(&av, a) else {
            let like: Vec<&str> = av.iter().map(|x| x.name()).filter(|n| n.contains(a.as_str())).collect::<std::collections::BTreeSet<_>>().into_iter().take(5).collect();
            return Err(format!(
                "{a}: no source has it{}",
                if like.is_empty() { " (rpg search, rpg update)".to_string() } else { format!(" (did you mean {}?)", like.join(", ")) }
            ));
        };
        if let Some(c) = installed.iter().find(|c| c.name() == a) {
            if version::compare(cand.version(), c.version()) != std::cmp::Ordering::Greater {
                if c.get("Auto") == Some("yes") {
                    if mark {
                        ctx.set_field(a, "Auto", None)?;
                    }
                    println!("{a} {}: the newest there is; now marked as installed by you", c.version());
                } else {
                    println!("{a} {}: the newest there is, installed", c.version());
                }
                continue;
            }
        }
        let old = installed.iter().find(|c| c.name() == a).map(|c| c.version().to_string());
        targets.push(Step { c: cand.c.clone(), avail: Some(cand.clone()), file: None, old, auto: Some(false), why: None });
    }
    if targets.is_empty() {
        return Ok(None);
    }
    // Replaces (with Conflicts, as Debian's): an installed package that a
    // new one takes the place of is removed first (the editions: rpg
    // install rustica-desktop replaces rustica-server)
    let mut replaced: Vec<String> = Vec::new();
    for t in &targets {
        for r in t.c.rels("Replaces").iter().flatten() {
            if let Some(i) = installed.iter().find(|i| i.name() == r.name && i.name() != t.c.name() && ops::satisfied(r, std::slice::from_ref(*i))) {
                if !replaced.contains(&i.name().to_string()) {
                    replaced.push(i.name().to_string());
                }
            }
        }
    }
    let staying: Vec<Control> = installed.iter().filter(|i| !replaced.contains(&i.name().to_string())).cloned().collect();
    let plan = solve::resolve(&staying, &av, targets)?;
    Ok(Some((plan, files, replaced)))
}

/// rpg install NAME... and ./FILE.rpg... together: names from the
/// sources, files as they are; their dependencies from the sources
pub fn install(ctx: &Ctx, args: &[String], yes: bool) -> Result<(), String> {
    let Some((plan, files, replaced)) = install_plan(ctx, args, true)? else { return Ok(()) };
    for n in &replaced {
        println!("{n} is replaced: removed first");
    }
    // Package files alone install without a question (as dpkg -i);
    // anything from a source is shown and asked about
    if plan.steps.iter().any(|s| s.avail.is_some()) && !confirm(&plan, yes)? {
        return Ok(());
    }
    if !replaced.is_empty() {
        ctx.remove(&replaced, false)?;
    }
    carry_out(ctx, plan, files)
}

/// rpg plan install|upgrade|remove ...: what the command would change, a
/// line a package, for the installer service (FoxDen step FD4), which
/// decides from it who may do it. Changes nothing; needs no root:
///   step OP NAME FROM TO KIND ORIGIN PERMISSIONS
/// OP install, upgrade or remove; FROM and TO "-" when none; KIND its
/// Kind (app, webapp, mod, system, service, driver); ORIGIN foxden (an app source a store key signs, FD7c), apps
/// (another app source), system (a system source), file (a package file)
/// or installed (a removal); PERMISSIONS what an app asks
/// for, joined by ",", or "-"
pub fn plan(ctx: &Ctx, args: &[String]) -> Result<(), String> {
    let perms_of = |c: &Control, file: Option<&Package>| -> String {
        if !c.is_app() {
            return "-".into();
        }
        let p: Vec<String> = match file {
            Some(p) => crate::app::check(p).map(|m| m.permissions).unwrap_or_default(),
            None => c.get("Permissions").map(|v| v.split_whitespace().map(str::to_string).collect()).unwrap_or_else(|| {
                // An installed app: its manifest
                std::fs::read_to_string(ctx.db.path(&format!("{}/manifest", crate::app::dir(c.name()))))
                    .ok()
                    .and_then(|t| crate::app::parse_manifest(&t).ok())
                    .map(|m| m.permissions)
                    .unwrap_or_default()
            }),
        };
        if p.is_empty() {
            "-".into()
        } else {
            p.join(",")
        }
    };
    let installed = ctx.db.installed()?;
    let removal = |n: &str| -> Result<String, String> {
        let c = installed.iter().find(|c| c.name() == n).ok_or(format!("{n} is not installed"))?;
        Ok(format!("step remove {n} {} - {} installed {}", c.version(), c.kind(), perms_of(c, None)))
    };
    let show = |plan: &Plan, files: &[Package]| {
        for s in &plan.steps {
            // foxden: an app source a store key signs (FoxDen step FD7c)
            let origin = match (&s.avail, s.file) {
                (Some(a), _) if a.source.kind == Kind::App && a.store => "foxden",
                (Some(a), _) if a.source.kind == Kind::App => "apps",
                (Some(_), _) => "system",
                _ => "file",
            };
            let file = s.file.and_then(|i| files.get(i));
            println!(
                "step {} {} {} {} {} {origin} {}",
                if s.old.is_some() { "upgrade" } else { "install" },
                s.c.name(),
                s.old.as_deref().unwrap_or("-"),
                s.c.version(),
                s.c.kind(),
                perms_of(&s.c, file)
            );
        }
    };
    match args.first().map(String::as_str) {
        Some("install") => {
            let items: Vec<String> = args[1..].iter().filter(|a| !matches!(a.as_str(), "-y" | "--yes")).cloned().collect();
            if items.is_empty() {
                return Err("plan install what?".into());
            }
            if let Some((plan, files, replaced)) = install_plan(ctx, &items, false)? {
                for n in &replaced {
                    println!("{}", removal(n)?);
                }
                show(&plan, &files);
            }
            Ok(())
        }
        Some("upgrade") => {
            let av = need_lists(ctx)?;
            show(&solve::upgrade(&installed, &av), &[]);
            Ok(())
        }
        Some("remove") => {
            for n in args[1..].iter().filter(|a| !a.starts_with('-')) {
                println!("{}", removal(n)?);
            }
            Ok(())
        }
        _ => Err("plan install NAME... | upgrade | remove NAME...".into()),
    }
}

pub fn upgrade(ctx: &Ctx, yes: bool) -> Result<(), String> {
    let av = need_lists(ctx)?;
    let installed = ctx.db.installed()?;
    let plan = solve::upgrade(&installed, &av);
    if plan.steps.is_empty() {
        for (n, why) in &plan.kept {
            println!("Kept back: {n}: {why}");
        }
        println!("Nothing to upgrade.");
        return Ok(());
    }
    if !confirm(&plan, yes)? {
        return Ok(());
    }
    carry_out(ctx, plan, Vec::new())
}

/// rpg upgrade --plan: what rpg upgrade would do, a line a package, for
/// programs (the installer service, Settings > Updates: step E6); changes
/// nothing and needs no root:
///   step NAME FROM TO SIZE WHY     (FROM "-": new; WHY "-": asked for)
///   kept NAME REASON
pub fn upgrade_plan(ctx: &Ctx) -> Result<(), String> {
    let av = need_lists(ctx)?;
    let installed = ctx.db.installed()?;
    let plan = solve::upgrade(&installed, &av);
    for s in &plan.steps {
        let one = |t: &str| if t.is_empty() { "-".to_string() } else { t.split_whitespace().collect::<Vec<_>>().join("_") };
        println!(
            "step {} {} {} {} {}",
            s.c.name(),
            one(s.old.as_deref().unwrap_or("")),
            s.c.version(),
            s.avail.as_ref().map(|a| a.size).unwrap_or(0),
            one(s.why.as_deref().unwrap_or(""))
        );
    }
    for (n, why) in &plan.kept {
        println!("kept {n} {}", why.replace('\n', " "));
    }
    Ok(())
}

pub fn autoremove(ctx: &Ctx, yes: bool) -> Result<(), String> {
    let installed = ctx.db.installed()?;
    let names = solve::unneeded(&installed);
    if names.is_empty() {
        println!("Nothing to remove: every package installed for another is still needed.");
        return Ok(());
    }
    println!("Installed for other packages and no longer needed:");
    for n in &names {
        let v = installed.iter().find(|c| c.name() == n).map(|c| c.version()).unwrap_or("");
        println!("  {n} {v}");
    }
    if !yes {
        print!("Remove them? [Y/n] ");
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).unwrap_or(0) == 0 || !matches!(line.trim().to_lowercase().as_str(), "" | "y" | "yes") {
            println!("Abort.");
            return Ok(());
        }
    }
    ctx.remove(&names, false)
}

pub fn search(ctx: &Ctx, args: &[String]) -> Result<(), String> {
    let names_only = args.iter().any(|a| a == "--names-only");
    // --kind KIND (FoxDen step FD8): only packages of that kind
    let kind = args.iter().position(|a| a == "--kind").and_then(|i| args.get(i + 1)).cloned();
    let words: Vec<String> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| !a.starts_with("--") && !(*i > 0 && args[i - 1] == "--kind"))
        .map(|(_, a)| a.to_lowercase())
        .collect();
    if words.is_empty() {
        return Err("search for what? (rpg search WORD...)".into());
    }
    let av = need_lists(ctx)?;
    let installed = ctx.db.installed()?;
    let mut seen = std::collections::BTreeSet::new();
    let mut hits: Vec<&Avail> = Vec::new();
    let mut names: Vec<&str> = av.iter().map(|a| a.name()).collect();
    names.sort();
    names.dedup();
    for n in names {
        let a = repo::candidate(&av, n).unwrap();
        let hay = if names_only {
            format!("{n} {}", a.c.get("App-Name").unwrap_or("")).to_lowercase()
        } else {
            format!("{n} {} {} {} {}", a.c.get("Description").unwrap_or(""), a.c.get("App-Name").unwrap_or(""), a.c.get("App-Summary").unwrap_or(""), a.c.get("Categories").unwrap_or("")).to_lowercase()
        };
        if kind.as_deref().is_some_and(|k| if k == "service" { !a.c.is_service() } else { a.c.kind() != k }) {
            continue;
        }
        if words.iter().all(|w| hay.contains(w.as_str())) && seen.insert(n) {
            hits.push(a);
        }
    }
    if hits.is_empty() {
        println!("Nothing found.");
        return Ok(());
    }
    for a in hits {
        let mark = match installed.iter().find(|c| c.name() == a.name()) {
            Some(c) if c.version() == a.version() => "  [installed]".to_string(),
            Some(c) => format!("  [installed: {}]", c.version()),
            None => String::new(),
        };
        if a.c.from_app_sources() {
            let name = a.c.get("App-Name").unwrap_or(a.c.summary());
            println!("{} {} - {name}: {} ({}){mark}", a.name(), a.version(), a.c.get("App-Summary").unwrap_or(""), if a.c.is_mod() { "mod" } else { "app" });
        } else {
            println!("{} {} - {}{mark}", a.name(), a.version(), a.c.summary());
        }
    }
    Ok(())
}

/// rpg show NAME for a package that is not installed (or its candidate)
pub fn show_available(ctx: &Ctx, name: &str) -> Result<bool, String> {
    let av = repo::available(&ctx.db)?;
    let Some(a) = repo::candidate(&av, name) else { return Ok(false) };
    print!("{}", a.c.text());
    println!("Source: {} {}", a.source.base(), a.source.suite);
    Ok(true)
}

pub fn policy(ctx: &Ctx, args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        for s in repo::sources(&ctx.db)? {
            println!("{}", s.text());
        }
        return Ok(());
    }
    let av = repo::available(&ctx.db)?;
    for n in args {
        let inst = ctx.db.installed()?.into_iter().find(|c| c.name() == n);
        let cand = repo::candidate(&av, n);
        if inst.is_none() && cand.is_none() {
            return Err(format!("{n}: not installed, and no source has it"));
        }
        println!("{n}:");
        println!("  Installed: {}", inst.as_ref().map(|c| c.version()).unwrap_or("(none)"));
        println!("  Candidate: {}", cand.map(|c| c.version()).unwrap_or("(none)"));
        if inst.as_ref().and_then(|c| c.get("Hold")) == Some("yes") {
            println!("  Held: rpg upgrade leaves it (rpg unhold {n})");
        }
        if inst.as_ref().and_then(|c| c.get("Auto")) == Some("yes") {
            println!("  Installed for another package (rpg autoremove removes it once nothing needs it)");
        }
        let mut vs: Vec<&Avail> = av.iter().filter(|a| a.name() == n).collect();
        vs.sort_by(|a, b| version::compare(b.version(), a.version()));
        println!("  Versions:");
        let iv = inst.as_ref().map(|c| c.version().to_string());
        let mut shown_installed = false;
        for a in vs {
            let star = iv.as_deref() == Some(a.version());
            shown_installed |= star;
            println!("   {} {}  {} {} {}", if star { "***" } else { "   " }, a.version(), a.source.base(), a.source.suite, a.c.get("Section").unwrap_or(""));
        }
        if let (Some(v), false) = (&iv, shown_installed) {
            println!("   *** {v}  (installed; no source has it)");
        }
    }
    Ok(())
}

pub fn depends(ctx: &Ctx, args: &[String], reverse: bool) -> Result<(), String> {
    let [name] = args else { return Err("depends of one package".into()) };
    let installed = ctx.db.installed()?;
    let av = repo::available(&ctx.db)?;
    if !reverse {
        let c = installed.iter().find(|c| c.name() == name).cloned().or_else(|| repo::candidate(&av, name).map(|a| a.c.clone()));
        let c = c.ok_or(format!("{name}: not installed, and no source has it"))?;
        println!("{} {}:", c.name(), c.version());
        for f in ["Depends", "Conflicts", "Provides"] {
            for cl in c.rels(f) {
                println!("  {f}: {}", cl.iter().map(|r| r.text()).collect::<Vec<_>>().join(" | "));
            }
        }
        return Ok(());
    }
    println!("{name} is needed by:");
    let mut any = false;
    let mut seen = std::collections::BTreeSet::new();
    for c in installed.iter().chain(av.iter().map(|a| &a.c)) {
        if c.rels("Depends").iter().flatten().any(|r| r.name == *name) && seen.insert(c.name().to_string()) {
            let inst = installed.iter().any(|i| i.name() == c.name());
            println!("  {}{}", c.name(), if inst { " (installed)" } else { "" });
            any = true;
        }
    }
    if !any {
        println!("  nothing");
    }
    Ok(())
}

pub fn download(ctx: &Ctx, args: &[String]) -> Result<(), String> {
    let av = need_lists(ctx)?;
    let mut f = fetcher(ctx);
    for n in args {
        let a = repo::candidate(&av, n).ok_or(format!("{n}: no source has it"))?;
        let d = f.get(&a.url()).map_err(|e| format!("{}: {}", a.url(), e.text()))?;
        if d.len() as u64 != a.size || sha256_hex(&d) != a.sha {
            return Err(format!("{n}: the download's SHA-256 differs from the signed index: refused"));
        }
        let base = a.filename.rsplit('/').next().unwrap_or(&a.filename);
        std::fs::write(base, &d).map_err(|e| format!("{base}: {e}"))?;
        println!("{base}: {} {} ({})", a.name(), a.version(), kib(a.size));
    }
    Ok(())
}

pub fn clean(ctx: &Ctx) -> Result<(), String> {
    let d = ctx.db.path("/var/cache/rpg/archives");
    let (mut n, mut size) = (0, 0u64);
    if let Ok(rd) = std::fs::read_dir(&d) {
        for e in rd.flatten() {
            if e.path().extension().is_some_and(|x| x == "rpg") {
                size += e.metadata().map(|m| m.len()).unwrap_or(0);
                if std::fs::remove_file(e.path()).is_ok() {
                    n += 1;
                }
            }
        }
    }
    println!("{n} downloaded packages removed ({}) from {}", kib(size), d.display());
    Ok(())
}

pub fn source(ctx: &Ctx, args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        None | Some("list") => {
            let s = repo::sources(&ctx.db)?;
            if s.is_empty() {
                println!("No sources (rpg source add URL SUITE SECTION).");
            }
            for (i, s) in s.iter().enumerate() {
                println!("{:3}  {}    ({})", i + 1, s.text(), s.file.display());
            }
            Ok(())
        }
        Some("add") => {
            let line = args[1..].join(" ");
            let file = repo::list_file(&ctx.db);
            let s = repo::parse_source(&line, &file)?.ok_or("add what? (rpg source add URL SUITE SECTION...)")?;
            if repo::sources(&ctx.db)?.iter().any(|o| o.base() == s.base() && o.suite == s.suite) {
                return Err(format!("{} {}: already a source", s.base(), s.suite));
            }
            let mut t = std::fs::read_to_string(&file).unwrap_or_default();
            if !t.is_empty() && !t.ends_with('\n') {
                t.push('\n');
            }
            t.push_str(&s.text());
            t.push('\n');
            std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
            crate::db::write_atomic(&file, t.as_bytes(), 0o644)?;
            println!("added: {}; rpg update reads it", s.text());
            Ok(())
        }
        Some("remove") => {
            let n: usize = args.get(1).and_then(|n| n.parse().ok()).ok_or("remove which? (rpg source remove N; rpg source list numbers them)")?;
            let all = repo::sources(&ctx.db)?;
            let s = all.get(n.wrapping_sub(1)).ok_or(format!("there is no source {n}"))?;
            // Its line in its file, as written
            let t = std::fs::read_to_string(&s.file).map_err(|e| format!("{}: {e}", s.file.display()))?;
            let mut done = false;
            let out: Vec<&str> = t
                .lines()
                .filter(|l| {
                    if done {
                        return true;
                    }
                    let same = repo::parse_source(l, &s.file).ok().flatten().is_some_and(|o| o.base() == s.base() && o.suite == s.suite);
                    if same {
                        done = true;
                    }
                    !same
                })
                .collect();
            let mut text = out.join("\n");
            text.push('\n');
            crate::db::write_atomic(&s.file, text.as_bytes(), 0o644)?;
            println!("removed: {}", s.text());
            Ok(())
        }
        Some("edit") => {
            // edit N URL SUITE SECTION...: source N's line replaced, in its
            // own file (Settings > Updates > Sources' Edit)
            let n: usize = args.get(1).and_then(|n| n.parse().ok()).ok_or("edit which? (rpg source edit N URL SUITE SECTION...; rpg source list numbers them)")?;
            let all = repo::sources(&ctx.db)?;
            let s = all.get(n.wrapping_sub(1)).ok_or(format!("there is no source {n}"))?;
            let line = args[2..].join(" ");
            let new = repo::parse_source(&line, &s.file)?.ok_or("edit it to what? (rpg source edit N URL SUITE SECTION...)")?;
            if all.iter().enumerate().any(|(i, o)| i + 1 != n && o.base() == new.base() && o.suite == new.suite) {
                return Err(format!("{} {}: already a source", new.base(), new.suite));
            }
            repo::replace_source(s, &new)?;
            println!("changed: {} -> {}; rpg update reads it", s.text(), new.text());
            Ok(())
        }
        Some(x) => Err(format!("source {x}: list, add, edit or remove")),
    }
}

pub fn key(ctx: &Ctx, args: &[String]) -> Result<(), String> {
    let apps = args.iter().any(|a| a == "--apps");
    let kind = if apps { Kind::App } else { Kind::System };
    let args: Vec<&String> = args.iter().filter(|a| *a != "--apps").collect();
    match args.first().map(|s| s.as_str()) {
        None | Some("list") => {
            for k in [Kind::System, Kind::App] {
                for key in keys::load(&ctx.db, k) {
                    println!("{}  {}  {}{}", key.id(), key.name, key.file.display(), if k == Kind::App { "  (apps)" } else { "" });
                }
            }
            Ok(())
        }
        Some("add") => {
            let f = args.get(1).ok_or("add which key? (rpg key add FILE [NAME])")?;
            let t = std::fs::read_to_string(f.as_str()).map_err(|e| format!("{f}: {e}"))?;
            let (k, n) = keys::parse(&t).map_err(|e| format!("{f}: {e}"))?;
            let name = args.get(2).map(|s| s.to_string()).or(n).unwrap_or_else(|| {
                std::path::Path::new(f.as_str()).file_stem().unwrap_or_default().to_string_lossy().trim_end_matches(".pub").to_string()
            });
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
                return Err(format!("{name:?}: a key's name is letters, digits and - _ ."));
            }
            let dir = keys::dir(&ctx.db, kind);
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let key = keys::Key { name: name.clone(), key: k, file: dir.join(format!("{name}.pub")) };
            if keys::load(&ctx.db, kind).iter().any(|o| o.key == k) {
                return Err(format!("{}: already trusted", key.id()));
            }
            crate::db::write_atomic(&key.file, format!("{}\n", key.line()).as_bytes(), 0o644)?;
            println!("trusted{}: {} {} ({})", if apps { " for apps" } else { "" }, key.id(), name, key.file.display());
            Ok(())
        }
        Some("remove") => {
            let w = args.get(1).ok_or("remove which key? (its ID or name, from rpg key list)")?;
            for k in [Kind::System, Kind::App] {
                for key in keys::load(&ctx.db, k) {
                    if key.id() == **w || key.name == **w {
                        std::fs::remove_file(&key.file).map_err(|e| format!("{}: {e}", key.file.display()))?;
                        println!("no longer trusted: {} {}", key.id(), key.name);
                        return Ok(());
                    }
                }
            }
            Err(format!("{w}: no such key (rpg key list)"))
        }
        // (2026-12-17) a key file's ID and name, trusted or not: what
        // Settings shows before an administrator trusts it
        Some("show") => {
            let f = args.get(1).ok_or("show which key file? (rpg key show FILE)")?;
            let t = std::fs::read_to_string(f.as_str()).map_err(|e| format!("{f}: {e}"))?;
            let (k, n) = keys::parse(&t).map_err(|e| format!("{f}: {e}"))?;
            let key = keys::Key { name: n.unwrap_or_default(), key: k, file: f.as_str().into() };
            let trusted = [Kind::System, Kind::App].iter().any(|kind| keys::load(&ctx.db, *kind).iter().any(|o| o.key == k));
            println!("{} {}{}", key.id(), if key.name.is_empty() { "-" } else { &key.name }, if trusted { " trusted" } else { "" });
            Ok(())
        }
        Some(x) => Err(format!("key {x}: list, show, add or remove")),
    }
}

pub fn index(args: &[String]) -> Result<(), String> {
    let mut o = repo::IndexOpts { suite: "redfox".into(), section: "main".into(), archs: Vec::new(), origin: "Rustux".into(), valid_days: None };
    let mut dir = None;
    let mut apps = false;
    let mut level = crate::app::PLATFORM;
    let mut i = 0;
    while i < args.len() {
        let val = |i: usize| args.get(i + 1).cloned().ok_or(format!("{} needs a value", args[i]));
        match args[i].as_str() {
            "--apps" => {
                apps = true;
                i += 1;
                continue;
            }
            "--platform" => level = val(i)?.parse().ok().filter(|l| *l >= 1).ok_or("--platform: a level, 1 or more")?,
            "--suite" => o.suite = val(i)?,
            "--section" => o.section = val(i)?,
            "--arch" => o.archs.push(val(i)?),
            "--origin" => o.origin = val(i)?,
            "--valid-days" => o.valid_days = Some(val(i)?.parse().ok().filter(|d| *d >= 1).ok_or("--valid-days: a number of days, 1 or more")?),
            d if !d.starts_with('-') && dir.is_none() => {
                dir = Some(d.to_string());
                i += 1;
                continue;
            }
            x => return Err(format!("index: {x}?")),
        }
        i += 2;
    }
    let dir = dir.ok_or("index which repository? (rpg index DIR: DIR/pool/... holds the .rpg files)")?;
    if apps {
        let origin = if o.origin == "Rustux" { "Rustux apps".to_string() } else { o.origin.clone() };
        return repo::index_apps(std::path::Path::new(&dir), level, &origin, o.valid_days);
    }
    repo::index(std::path::Path::new(&dir), &o)
}

/// rpg permissions ID [grant|revoke PERMISSION...] (FoxDen step FD6):
/// what an installed app asks for and what the user who runs this lets it
/// have (~/.config/apps/permissions, what appctl, FoxDen and Settings >
/// Apps read and write). grant and revoke change the user's own line;
/// nothing beyond what the app asks for can be granted. No root needed.
pub fn permissions(ctx: &Ctx, args: &[String]) -> Result<(), String> {
    let id = args.first().ok_or("permissions ID [grant|revoke PERMISSION...]")?;
    let m = std::fs::read_to_string(ctx.db.path(&format!("{}/manifest", crate::app::dir(id))))
        .map_err(|_| format!("{id}: not an installed app (rpg list --apps)"))
        .and_then(|t| crate::app::parse_manifest(&t))?;
    let home = std::env::var("HOME").map_err(|_| "no HOME".to_string())?;
    let file = std::path::Path::new(&home).join(".config/apps/permissions");
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let line = text.lines().filter(|l| !l.trim_start().starts_with('#')).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (k.trim() == id).then(|| v.split_whitespace().filter(|w| *w != "-").map(str::to_string).collect::<Vec<_>>())
    });
    let asked = m.permissions.clone();
    let mut given: Vec<String> = line.clone().unwrap_or_else(|| asked.clone()).into_iter().filter(|p| asked.contains(p) && p != "system").collect();
    match args.get(1).map(String::as_str) {
        None => {
            println!("{id}: asks for: {}", if asked.is_empty() { "nothing".to_string() } else { asked.join(" ") });
            println!("{id}: gets: {}{}", if given.is_empty() { "nothing".to_string() } else { given.join(" ") }, if line.is_some() { " (narrowed in ~/.config/apps/permissions)" } else { "" });
            return Ok(());
        }
        Some(op @ ("grant" | "revoke")) => {
            let ps = &args[2..];
            if ps.is_empty() {
                return Err(format!("permissions {id} {op} PERMISSION..."));
            }
            for p in ps {
                if !asked.contains(p) {
                    return Err(format!("{id} does not ask for {p}: only what it asks for can be granted or revoked ({})", if asked.is_empty() { "it asks for nothing".to_string() } else { asked.join(" ") }));
                }
                if op == "grant" && p == "system" {
                    return Err("system is never given to an app".into());
                }
                if op == "grant" && !given.contains(p) {
                    given.push(p.clone());
                }
                if op == "revoke" {
                    given.retain(|g| g != p);
                }
            }
        }
        Some(x) => return Err(format!("permissions {id} {x}? (grant or revoke)")),
    }
    // Written back: the user's line for it, in asked order
    given.sort_by_key(|p| asked.iter().position(|a| a == p));
    let mut lines: Vec<String> = text.lines().filter(|l| l.split_once(':').map(|(k, _)| k.trim() != id.as_str()).unwrap_or(true)).map(str::to_string).collect();
    lines.push(format!("{id}: {}", if given.is_empty() { "-".to_string() } else { given.join(" ") }));
    std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| format!("{}: {e}", file.display()))?;
    std::fs::write(&file, lines.join("\n") + "\n").map_err(|e| format!("{}: {e}", file.display()))?;
    println!("{id}: gets: {} (from its next start)", if given.is_empty() { "nothing".to_string() } else { given.join(" ") });
    Ok(())
}

/// rpg config [outside admin|anyone] (FoxDen step FD7c):
/// /etc/rpg/install.conf, which the installer service reads. `outside
/// anyone`: anyone may install an app from a package file (not from
/// FoxDen) that asks for neither files:home nor system; `outside admin`
/// (the default): an administrator says so. Changing it is root's (a user
/// goes through the installer service, with an administrator's password)
pub fn config(ctx: &Ctx, args: &[String]) -> Result<(), String> {
    let path = ctx.db.path("/etc/rpg/install.conf");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let get = |k: &str| text.lines().filter_map(|l| l.split('#').next()).find_map(|l| l.trim().strip_prefix(k).filter(|r| r.starts_with(char::is_whitespace)).map(|v| v.trim().to_string()));
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => {
            println!("outside {}", get("outside").filter(|v| v == "anyone").unwrap_or_else(|| "admin".into()));
            Ok(())
        }
        ["outside", v @ ("admin" | "anyone")] => {
            let mut lines: Vec<String> = text.lines().filter(|l| l.split_whitespace().next() != Some("outside")).map(str::to_string).collect();
            if lines.is_empty() {
                lines.push("# Installing apps from outside FoxDen (rpg config; FoxDen step FD7c)".into());
            }
            lines.push(format!("outside {v}"));
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
            }
            crate::db::write_atomic(&path, (lines.join("\n") + "\n").as_bytes(), 0o644)?;
            println!(
                "outside {v}: {}",
                if *v == "anyone" { "anyone may install an app from a package file (sandboxed; files:home and system still need an administrator)" } else { "installing an app from a package file needs an administrator" }
            );
            Ok(())
        }
        _ => Err("config [outside admin|anyone]".into()),
    }
}

/// rpg list --apps --file FILE.rpg (FoxDen step FD7c): a package file's
/// app as list --apps --available shows apps (From: file), so FoxDen can
/// show its page before it is installed; its icon written to
/// ~/.cache/foxden/ID/file-icon when it has one
pub fn list_apps_file(ctx: &Ctx, file: &str) -> Result<(), String> {
    let p = ops::read_file(file)?;
    let m = crate::app::check(&p).map_err(|e| format!("{file}: {e}"))?;
    let mut c = p.control.clone();
    c.set("App-Name", &m.name);
    c.set("App-Summary", &m.summary);
    if !m.categories.is_empty() {
        c.set("Categories", &m.categories.join(" "));
    }
    if !m.permissions.is_empty() {
        c.set("Permissions", &m.permissions.join(" "));
    }
    for (k, v) in [("App-Developer", &m.developer), ("App-Developer-Name", &m.developer_name), ("App-Source", &m.source)] {
        if let Some(v) = v {
            c.set(k, v);
        }
    }
    if let (Some(i), Ok(home)) = (&m.icon, std::env::var("HOME")) {
        if let Some(data) = p.data.get(&format!("{}/{i}", crate::app::dir(&m.id))) {
            let d = std::path::Path::new(&home).join(".cache/foxden").join(&m.id);
            let f = d.join("file-icon");
            if std::fs::create_dir_all(&d).is_ok() && std::fs::write(&f, data).is_ok() {
                c.set("Icon-File", &f.display().to_string());
            }
        }
    }
    c.set("Source", "-");
    c.set("From", "file");
    c.set("Size", &std::fs::metadata(file).map(|x| x.len()).unwrap_or(0).to_string());
    if let Some(i) = ctx.db.installed()?.iter().find(|i| i.name() == m.id) {
        c.set("Installed", i.version());
        if let Some(o) = i.get("Origin") {
            c.set("Installed-From", o);
        }
    }
    print!("{}", c.text());
    Ok(())
}

/// rpg list --apps --available (FoxDen step FD5: what the FoxDen app
/// shows): a stanza per app, the newest an app source has (its index's
/// fields, with Source: its base URL) or, for an app installed from a
/// package file, its installed fields and manifest (Source: -); with
/// Installed: VERSION when installed, Upgradable: yes when a source has
/// newer. Needs no root.
pub fn list_apps_available(ctx: &Ctx) -> Result<(), String> {
    let av: Vec<Avail> = for_installed(ctx, repo::available(&ctx.db)?).into_iter().filter(|a| a.source.kind == Kind::App).collect();
    let installed = ctx.db.installed()?;
    let mut names: Vec<&str> = av.iter().map(|a| a.name()).chain(installed.iter().filter(|c| c.from_app_sources()).map(|c| c.name())).collect();
    names.sort();
    names.dedup();
    let mut out = Vec::new();
    for n in names {
        let inst = installed.iter().find(|c| c.name() == n);
        let mut c = match repo::candidate(&av, n) {
            Some(a) => {
                let mut c = a.c.clone();
                c.set("Source", a.source.base());
                // FoxDen step FD7c: foxden, or the source
                c.set("From", &a.origin());
                c
            }
            None => {
                let i = inst.unwrap();
                let mut c = i.clone();
                for f in ["Status", "Auto", "Hold", "Rolled-Back"] {
                    c.remove(f);
                }
                // A mod (0.2.62, P1): its name from its control file
                if i.is_mod() {
                    c.set("App-Name", i.get("Mod-Name").unwrap_or(n));
                    c.set("App-Summary", i.summary());
                }
                if let Some(m) = std::fs::read_to_string(ctx.db.path(&format!("{}/manifest", crate::app::dir(n)))).ok().and_then(|t| crate::app::parse_manifest(&t).ok()) {
                    c.set("App-Name", &m.name);
                    c.set("App-Summary", &m.summary);
                    if !m.categories.is_empty() {
                        c.set("Categories", &m.categories.join(" "));
                    }
                    if !m.permissions.is_empty() {
                        c.set("Permissions", &m.permissions.join(" "));
                    }
                    // Its developer and source (FoxDen step FD7a)
                    for (k, v) in [("App-Developer", &m.developer), ("App-Developer-Name", &m.developer_name), ("App-Source", &m.source)] {
                        if let Some(v) = v {
                            c.set(k, v);
                        }
                    }
                    // Its icon from its folder
                    if let Some(i) = m.icon {
                        c.set("Icon-File", &ctx.db.path(&format!("{}/{i}", crate::app::dir(n))).display().to_string());
                    }
                }
                c.set("Source", "-");
                c
            }
        };
        if let Some(i) = inst {
            c.set("Installed", i.version());
            // Where the installed one came from (FoxDen step FD7c; none:
            // installed before rpg kept it)
            if let Some(o) = i.get("Origin") {
                c.set("Installed-From", o);
            }
            if version::compare(c.version(), i.version()) == std::cmp::Ordering::Greater {
                c.set("Upgradable", "yes");
            }
        }
        out.push(c.text());
    }
    print!("{}", out.join("\n"));
    Ok(())
}

/// rpg list --upgradable
pub fn list_upgradable(ctx: &Ctx) -> Result<(), String> {
    let av = need_lists(ctx)?;
    let installed = ctx.db.installed()?;
    let up = upgradable(&installed, &av);
    if up.is_empty() {
        println!("Everything installed is up to date.");
    }
    for (c, a) in up {
        println!("{}  {} -> {}{}", c.name(), c.version(), a.version(), if c.get("Hold") == Some("yes") { "  (held)" } else { "" });
    }
    Ok(())
}

/// The pool path a package file belongs at (for the publishing side's
/// scripts): rpg pool-path FILE.rpg [SECTION]
pub fn pool_path(args: &[String]) -> Result<(), String> {
    let f = args.first().ok_or("pool-path FILE.rpg [SECTION]")?;
    let bytes = std::fs::read(f).map_err(|e| format!("{f}: {e}"))?;
    let p = Package::read(&bytes).map_err(|e| format!("{f}: {e}"))?;
    let base = std::path::Path::new(f).file_name().unwrap().to_string_lossy().to_string();
    // An app's or a mod's: pool/L/ID/FILE (an apps repository has no sections)
    if p.control.from_app_sources() {
        println!("{}", repo::app_pool_path(p.control.name(), &base));
        return Ok(());
    }
    println!("{}", repo::pool_path(args.get(1).map(|s| s.as_str()).unwrap_or("main"), p.control.name(), &base));
    Ok(())
}

/// The newest of the versions given, by rpg's own ordering (for the
/// publishing side's scripts: boot-drivers.sh, publish-drivers.sh):
/// rpg newest [--keep N | --all] VERSION...: the newest N (default 1;
/// --all: every one, so the versions in rpg's order), one a line, oldest
/// first; a version given twice counts once (equal ones, as 1.0 and 1.00,
/// both stay, in the order given: a sort, so a list of files loses none)
pub fn newest(args: &[String]) -> Result<(), String> {
    let mut keep = 1usize;
    let mut vs: Vec<&str> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--all" {
            keep = usize::MAX;
        } else if a == "--keep" {
            keep = it.next().and_then(|n| n.parse().ok()).filter(|n| *n > 0).ok_or("--keep N (1 or more)")?;
        } else if version::valid(a) {
            vs.push(a);
        } else {
            return Err(format!("{a}: not a version"));
        }
    }
    if vs.is_empty() {
        return Err("newest of which versions? (rpg newest [--keep N | --all] VERSION...)".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    vs.retain(|v| seen.insert(*v));
    vs.sort_by(|a, b| version::compare(a, b));   // (stable: equal ones as given)
    for v in &vs[vs.len().saturating_sub(keep)..] {
        println!("{v}");
    }
    Ok(())
}

/// rpg list --kind KIND [--available] (FoxDen step FD8): the packages of
/// one kind (service: servers such as nginx; driver), installed, or with
/// --available what the sources have too, as control stanzas with Source,
/// Installed and Upgradable (as list --apps --available)
pub fn list_kind(ctx: &Ctx, kind: &str, available: bool, json: bool) -> Result<(), String> {
    if !crate::control::KINDS.contains(&kind) {
        return Err(format!("{kind}: the kinds are {}", crate::control::KINDS.join(", ")));
    }
    if kind == "app" && available {
        return list_apps_available(ctx);
    }
    let installed = ctx.db.installed()?;
    // (service: Section server too, how server packages are published)
    let of = |c: &Control| if kind == "service" { c.is_service() } else { c.kind() == kind };
    if !available {
        let mut pk: Vec<&Control> = installed.iter().filter(|c| of(c)).collect();
        pk.sort_by(|a, b| a.name().cmp(b.name()));
        if json {
            let items: Vec<String> = pk
                .iter()
                .map(|c| format!("{{\"name\":{},\"version\":{},\"summary\":{}}}", json_q(c.name()), json_q(c.version()), json_q(c.summary())))
                .collect();
            println!("[{}]", items.join(","));
        } else if pk.is_empty() {
            println!("No {kind} packages are installed.");
        } else {
            let w0 = pk.iter().map(|c| c.name().len()).max().unwrap_or(4).max(4);
            let w1 = pk.iter().map(|c| c.version().len()).max().unwrap_or(7).max(7);
            for c in pk {
                println!("{:w0$}  {:w1$}  {}", c.name(), c.version(), c.summary());
            }
        }
        return Ok(());
    }
    let av: Vec<Avail> = for_installed(ctx, repo::available(&ctx.db)?).into_iter().filter(|a| of(&a.c)).collect();
    let mut names: Vec<&str> = av.iter().map(|a| a.name()).chain(installed.iter().filter(|c| of(c)).map(|c| c.name())).collect();
    names.sort();
    names.dedup();
    let mut out = Vec::new();
    for n in names {
        let inst = installed.iter().find(|c| c.name() == n);
        let mut c = match repo::candidate(&av, n) {
            Some(a) => {
                let mut c = a.c.clone();
                c.set("Source", a.source.base());
                c
            }
            None => {
                let mut c = inst.unwrap().clone();
                for f in ["Status", "Auto", "Hold", "Rolled-Back"] {
                    c.remove(f);
                }
                c.set("Source", "-");
                c
            }
        };
        if let Some(i) = inst {
            c.set("Installed", i.version());
            if version::compare(c.version(), i.version()) == std::cmp::Ordering::Greater {
                c.set("Upgradable", "yes");
            }
        }
        out.push(c.text());
    }
    print!("{}", out.join("\n"));
    Ok(())
}

fn json_q(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// rpg service ACTION NAME (FoxDen step FD8): a server package's services
/// (its control's Service-Units) started, stopped, restarted or looked at
/// (svc), its ports (Service-Ports: tcp/80 ...) opened or closed in the
/// firewall (fwctl, then saved). As root; others go through the installer
/// service, which asks an administrator (status is anyone's)
pub fn service(ctx: &Ctx, args: &[String]) -> Result<(), String> {
    let [action, name] = args else {
        return Err("service start|stop|restart|status|open-ports|close-ports NAME".into());
    };
    let installed = ctx.db.installed()?;
    let c = installed.iter().find(|c| c.name() == name.as_str()).ok_or(format!("{name} is not installed"))?;
    if !c.is_service() {
        return Err(format!("{name} is not a server package (Section: server)"));
    }
    let units: Vec<&str> = c.get("Service-Units").unwrap_or("").split_whitespace().collect();
    let ports: Vec<(String, String)> = c
        .get("Service-Ports")
        .unwrap_or("")
        .split_whitespace()
        .filter_map(|p| p.split_once('/').map(|(a, b)| (a.to_string(), b.to_string())))
        .collect();
    let run = |prog: &str, a: &[&str]| -> Result<(), String> {
        let st = std::process::Command::new(prog).args(a).status().map_err(|e| format!("{prog}: {e}"))?;
        if st.success() { Ok(()) } else { Err(format!("{} {} failed", prog.rsplit('/').next().unwrap_or(prog), a.join(" "))) }
    };
    match action.as_str() {
        "status" => {
            if units.is_empty() {
                println!("{name} has no services");
            }
            for u in &units {
                let _ = run("/bin/svc", &["status", u]);
            }
        }
        "start" | "stop" | "restart" => {
            if units.is_empty() {
                return Err(format!("{name} has no services to {action}"));
            }
            for u in &units {
                run("/bin/svc", &[action.as_str(), u])?;
                println!("{u}: {}", match action.as_str() { "start" => "started", "stop" => "stopped", _ => "restarted" });
            }
        }
        "open-ports" | "close-ports" => {
            if ports.is_empty() {
                return Err(format!("{name} serves no ports"));
            }
            for (proto, port) in &ports {
                if action == "open-ports" {
                    run("/bin/fwctl", &["allow", proto, port])?;
                    println!("the firewall lets {proto} port {port} in");
                } else {
                    let _ = run("/bin/fwctl", &["delete", "allow", proto, port]);
                    println!("the firewall no longer lets {proto} port {port} in");
                }
            }
            run("/bin/fwctl", &["save"])?;
        }
        _ => return Err("service start|stop|restart|status|open-ports|close-ports NAME".into()),
    }
    Ok(())
}

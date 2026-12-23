// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Build script for Rustux kernel
//!
//! This build script:
//! 1. Compiles assembly files (context switch)
//! 2. Builds the boot image (bootfs) embedded in the kernel, from
//!    files/test.txt and the programs in userspace/bin/

use std::env;
use std::fs;
use std::path::PathBuf;

/// Fail the build if a `static mut` declaration appears in the kernel
/// sources (see sync::irq for what to use instead). Only files git tracks
/// are checked, so stray copies (e.g. old files a sync tool brought back)
/// cannot break the build; without git, every .rs file under src/ is.
fn forbid_static_mut() {
    let tracked = std::process::Command::new("git")
        .args(["ls-files", "--", "src"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().map(std::path::PathBuf::from).collect::<Vec<_>>());
    let files = match tracked {
        Some(f) if !f.is_empty() => f,
        _ => {
            let mut all = Vec::new();
            walk(std::path::Path::new("src"), &mut all);
            all
        }
    };
    let allowed = asm_allowlist();
    for path in files.iter().filter(|p| p.extension().map_or(false, |x| x == "rs")) {
        println!("cargo:rerun-if-changed={}", path.display());
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let mut asm = 0;
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            // A declaration, not a `&'static mut T` type
            if code.match_indices("static mut ").any(|(i, _)| !code[..i].ends_with('\'')) {
                panic!("{}:{}: `static mut` is not allowed; use IrqMutex, SpinMutex, BootCell, an atomic or per-CPU data", path.display(), n + 1);
            }
            asm += code.matches("asm!").count();
        }
        // Assembly belongs in src/arch (see docs/PORTING.md)
        let name = path.to_string_lossy().replace('\\', "/");
        if name.starts_with("src/arch/") {
            continue;
        }
        let limit = allowed.iter().find(|(p, _)| *p == name).map_or(0, |(_, c)| *c);
        if asm > limit {
            panic!("{}: {} asm!/global_asm! outside src/arch (allowed {}); put the instruction in src/arch/amd64 behind a function in src/arch/cpu.rs", name, asm, limit);
        }
        if asm < limit {
            panic!("{}: {} asm!/global_asm! but src/arch/NOT-YET-MOVED allows {}; lower its number there", name, asm, limit);
        }
    }
}

/// src/arch/NOT-YET-MOVED: `path count ...` lines
fn asm_allowlist() -> Vec<(String, usize)> {
    println!("cargo:rerun-if-changed=src/arch/NOT-YET-MOVED");
    let text = std::fs::read_to_string("src/arch/NOT-YET-MOVED").unwrap_or_default();
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            Some((w.next()?.to_string(), w.next()?.parse().ok()?))
        })
        .collect()
}

fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        if path.is_dir() {
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// "git <hash>, built <date>" for the kernel's version string
fn build_info() -> String {
    let git = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into());
    // Date from the clock, as YYYY-MM-DD (UTC)
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let z = secs / 86400 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("git {}, built {:04}-{:02}-{:02}", git, y, m, d)
}

fn main() {
    forbid_static_mut();
    println!("cargo:rustc-env=RUSTUX_BUILD_INFO={}", build_info());
    println!("cargo:rerun-if-changed=.git/HEAD");
    // Tell cargo to rerun this script if source files change
    println!("cargo:rerun-if-changed=userspace/bin/");
    println!("cargo:rerun-if-changed=files/");

    // Get the output directory
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    // The aarch64 and riscv64 kernels' first user program
    // (src/arch/eltest.c, steps A5b and R5), built with clang; an empty
    // file elsewhere
    eltest(&out_dir);

    // ============================================================================
    // The boot image (bootfs)
    // ============================================================================
    //
    // Layout (docs/FS.md): header { u32 magic 0x52555458 "RUTX", u32 count,
    // u32 table offset (12) }, then `count` entries { u32 name offset,
    // u32 data offset, u32 size, u32 0 }, then each file's NUL-terminated
    // name followed by its data. The kernel only looks up bin/init in it;
    // the filesystem service (fsd) serves it at /boot, with /bin = /boot/bin.

    let image_path = out_dir.join("bootfs.img");

    // Files: everything under files/ at the same path (files/etc/hostname
    // as /boot/etc/hostname, copied to /etc by fsd), and every program in
    // userspace/bin/ (built by userspace/build.sh and committed) as /bin/<name>
    fn walk(dir: &std::path::Path, base: &std::path::Path, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = fs::read_dir(dir).map(|r| r.filter_map(|e| e.ok()).collect()).unwrap_or_default();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            if p.is_dir() {
                walk(&p, base, out);
            } else {
                let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                out.push((p.to_string_lossy().into_owned(), rel));
            }
        }
    }
    let mut files: Vec<(String, String)> = Vec::new();
    walk(std::path::Path::new("files"), std::path::Path::new("files"), &mut files);
    // The build's number (2026-12-03, scripts/release.sh sets RUSTICA_VERSION,
    // BUILDING.md): /etc/os-release names it, so Settings > About and
    // anything else that reads it say which build runs (it said 0.1 for
    // every build). Without it (a development build) the file as it is.
    println!("cargo:rerun-if-env-changed=RUSTICA_VERSION");
    if let Ok(v) = std::env::var("RUSTICA_VERSION") {
        let v = v.trim().to_string();
        if !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '+') {
            let src = fs::read_to_string("files/etc/os-release").expect("files/etc/os-release");
            // the codename as VERSION= writes it: VERSION="0.1 (BlackFox)"
            let name = src
                .lines()
                .find_map(|l| l.strip_prefix("VERSION="))
                .and_then(|l| l.split_once('(').and_then(|(_, r)| r.split_once(')')).map(|(n, _)| n.to_string()))
                .unwrap_or_default();
            let text: String = src
                .lines()
                .map(|l| {
                    if l.starts_with("VERSION=") {
                        format!("VERSION=\"{v} ({name})\"")
                    } else if l.starts_with("VERSION_ID=") {
                        format!("VERSION_ID={v}")
                    } else if l.starts_with("PRETTY_NAME=") {
                        format!("PRETTY_NAME=\"Rustica {v} ({name})\"")
                    } else {
                        l.to_string()
                    }
                })
                .map(|l| l + "\n")
                .collect();
            let gen = out_dir.join("os-release");
            fs::write(&gen, text).expect("os-release");
            for f in files.iter_mut() {
                if f.1 == "etc/os-release" {
                    f.0 = gen.to_string_lossy().into_owned();
                }
            }
        }
    }
    // The source bundle (FoxLabs AI4, LB9 2026-12-11, docs/LAB.md): the
    // drivers' source, their headers and the documentation of this very
    // build, in /usr/src/rustica, for the assistant's read_source tool (the
    // model reads the code that actually runs, not what it remembers)
    for (dir, list, ext) in [
        ("userspace/c-progs", &["ahci", "e1000e", "edu", "hda", "igc", "nvme", "rtl8125", "usb-storage", "virtio-blk", "virtio-gpu", "virtio-net", "ps2kbd", "devmgr", "soundd", "hwinfo"][..], ".c"),
        ("userspace/libc/include/rustux", &["driver", "device", "blockdev", "netdev", "sound", "display", "input"][..], ".h"),
        ("docs", &["DRIVERS", "SOUND", "NETWORK", "LAB", "ARCHITECTURE", "DISPLAY", "INPUT", "USERSPACE", "SERVICES", "BOOT", "FS", "GUI", "SESSION", "USERS"][..], ".md"),
    ] {
        let to = match dir {
            "docs" => "docs",
            "userspace/c-progs" => "drivers",
            _ => "include",
        };
        for n in list {
            let src = format!("{dir}/{n}{ext}");
            if std::path::Path::new(&src).is_file() {
                println!("cargo:rerun-if-changed={src}");
                files.push((src, format!("usr/src/rustica/{to}/{n}{ext}")));
            }
        }
    }
    // The programs for the kernel's architecture: x86-64's committed in
    // userspace/bin/; another's built by `ARCH=aarch64 userspace/build.sh`
    // (or riscv64) into userspace/build/ARCH/bin/ (PORTING.md, A5c; C
    // programs only so far, so no preinstalled apps and no boot manager
    // yet). A riscv64 kernel still builds without them: its image then
    // has the files above only, and no /bin/init (it starts none).
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let x86 = arch == "x86_64";
    let bin_dir = if x86 { "userspace/bin".to_string() } else { format!("userspace/build/{}/bin", arch) };
    let bin_dir = bin_dir.as_str();
    println!("cargo:rerun-if-changed={}", bin_dir);
    let listing = match fs::read_dir(bin_dir) {
        Ok(l) => Some(l),
        Err(_) if arch == "riscv64" => {
            println!("cargo:warning={}/ is missing: a riscv64 kernel without programs (ARCH=riscv64 userspace/build.sh)", bin_dir);
            None
        }
        Err(_) => panic!("{}/ is missing (run userspace/build.sh, with ARCH= for another architecture)", bin_dir),
    };
    let no_programs = listing.is_none();
    let mut programs: Vec<(String, String)> = listing
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (format!("{}/{}", bin_dir, name), format!("bin/{}", name))
        })
        .collect();
    // Scripts (runtests) are the same for every architecture: from
    // userspace/bin/ when the programs come from elsewhere
    if !x86 {
        for e in fs::read_dir("userspace/bin").into_iter().flatten().filter_map(|e| e.ok()) {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = format!("userspace/bin/{}", name);
            let script = fs::read(&path).map(|b| b.starts_with(b"#!")).unwrap_or(false);
            if script && !programs.iter().any(|(_, n)| *n == format!("bin/{}", name)) {
                programs.push((path, format!("bin/{}", name)));
            }
        }
    }
    programs.sort();
    files.extend(programs);
    // The boot manager (step 19), for the installer (step 20), when it has
    // been built first (build.sh does): /usr/lib/rboot/rboot.efi
    let rboot = "rboot/target/x86_64-unknown-uefi/release/rboot.efi";
    println!("cargo:rerun-if-changed={}", rboot);
    if x86 && std::path::Path::new(rboot).is_file() {
        files.push((rboot.to_string(), "usr/lib/rboot/rboot.efi".to_string()));
    }

    // The boot-critical driver packages (FoxLabs AI9, docs/DRIVERS.md
    // "Drivers needed to boot"): RUSTUX_BOOT_DRIVERS names a folder that
    // scripts/boot-drivers.sh filled from the published drivers repository
    // (release.sh does); each NAME/ in it as /boot/drivers/NAME/, which
    // devmgr reads before the root disk is mounted. Unset or empty: none
    println!("cargo:rerun-if-env-changed=RUSTUX_BOOT_DRIVERS");
    if let Ok(dir) = env::var("RUSTUX_BOOT_DRIVERS") {
        let dir = std::path::Path::new(&dir);
        if !dir.as_os_str().is_empty() {
            assert!(dir.is_dir(), "RUSTUX_BOOT_DRIVERS: {} is not a folder", dir.display());
            println!("cargo:rerun-if-changed={}", dir.display());
            let mut own = Vec::new();
            walk(dir, dir, &mut own);
            for (src, rel) in own {
                println!("cargo:rerun-if-changed={}", src);
                files.push((src, format!("drivers/{}", rel)));
            }
        }
    }

    // The apps that come with the system (FoxDen step FD6b): each ID in
    // userspace/apps/preinstalled, its folder (userspace/apps/ID) with its
    // program (userspace/apps/bin/, the manifest's Exec) as
    // /usr/share/rpg/apps/ID/; packagesd makes a package of each one and
    // installs it once
    println!("cargo:rerun-if-changed=userspace/apps");
    println!("cargo:rerun-if-changed=userspace/apps/prebuilt");
    let preinstalled = if x86 { fs::read_to_string("userspace/apps/preinstalled").unwrap_or_default() } else { String::new() };
    for id in preinstalled.lines().map(str::trim) {
        if id.is_empty() || id.starts_with('#') {
            continue;
        }
        let dir = std::path::Path::new("userspace/apps").join(id);
        // A web app (docs/WEBAPPS.md): its folder alone (webapp, icon,
        // bridge; rpg build writes its manifest), no program
        if dir.join("webapp").is_file() {
            let mut own = Vec::new();
            walk(&dir, &dir, &mut own);
            for (src, rel) in own {
                files.push((src, format!("usr/share/rpg/apps/{}/{}", id, rel)));
            }
            continue;
        }
        let manifest = fs::read_to_string(dir.join("manifest")).unwrap_or_else(|e| panic!("userspace/apps/preinstalled: {}: {}", id, e));
        let exec = manifest
            .lines()
            .find_map(|l| l.strip_prefix("Exec:"))
            .and_then(|v| v.split_whitespace().next())
            .unwrap_or_else(|| panic!("{}: no Exec in its manifest", id))
            .to_string();
        let mut own = Vec::new();
        walk(&dir, &dir, &mut own);
        for (src, rel) in own {
            files.push((src, format!("usr/share/rpg/apps/{}/{}", id, rel)));
        }
        let prog = format!("userspace/apps/bin/{}", exec.rsplit('/').next().unwrap());
        println!("cargo:rerun-if-changed={}", prog);
        assert!(
            std::path::Path::new(&prog).is_file(),
            "{}: no program {} (userspace/build-rust.sh makes it; one kept out of git, userspace/apps/prebuilt: scripts/fetch-prebuilt.sh)",
            id,
            prog
        );
        // A program kept out of git must be the build git names (its size;
        // scripts/fetch-prebuilt.sh checks the SHA-256)
        let base = exec.rsplit('/').next().unwrap();
        if let Some(bytes) = fs::read_to_string("userspace/apps/prebuilt").unwrap_or_default().lines().find_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            (w.len() >= 4 && w[0] == base).then(|| w[2].to_string())
        }) {
            let have = fs::metadata(&prog).map(|m| m.len().to_string()).unwrap_or_default();
            assert!(
                have == bytes,
                "{}: {} is {} bytes, userspace/apps/prebuilt names a build of {} (scripts/fetch-prebuilt.sh)",
                id,
                prog,
                have,
                bytes
            );
        }
        // A large program goes in gzipped (2026-12-09: the browser's 100 MB
        // made each image ~190 MB, and three did not fit on a 512 MiB EFI
        // partition during an upgrade): EXEC.gz, which packagesd unpacks
        // when it installs the app
        if fs::metadata(&prog).map(|m| m.len()).unwrap_or(0) > 16 * 1024 * 1024 {
            let gz = out_dir.join(format!("{}.gz", base));
            let out = std::process::Command::new("gzip").args(["-9", "-n", "-c", &prog]).output().expect("gzip (for a large app program)");
            assert!(out.status.success(), "gzip {} failed", prog);
            fs::write(&gz, &out.stdout).expect("cannot write the gzipped program");
            files.push((gz.to_string_lossy().into_owned(), format!("usr/share/rpg/apps/{}/{}.gz", id, exec)));
        } else {
            files.push((prog, format!("usr/share/rpg/apps/{}/{}", id, exec)));
        }
    }

    // userspace/links: more names for multi-call programs ("NAME PROGRAM"),
    // stored as entries that share the program's data
    println!("cargo:rerun-if-changed=userspace/links");
    let mut links: Vec<(String, String)> = Vec::new();
    // (none for a kernel without programs: their targets are missing)
    let link_lines = if no_programs { String::new() } else { fs::read_to_string("userspace/links").unwrap_or_default() };
    for line in link_lines.lines() {
        let mut w = line.split_whitespace();
        if let (Some(name), Some(target)) = (w.next(), w.next()) {
            if !name.starts_with('#') {
                links.push((format!("bin/{}", name), format!("bin/{}", target)));
            }
        }
    }
    // (a missing program's names in one line: riscv64 has no Rust
    // programs until build-rust.sh builds them for it)
    let mut missing: Vec<(String, usize)> = Vec::new();
    links.retain(|(name, target)| {
        if !files.iter().any(|(_, n)| n == target) {
            match missing.iter_mut().find(|(t, _)| t == target) {
                Some(m) => m.1 += 1,
                None => missing.push((target.clone(), 1)),
            }
            return false;
        }
        let ok = !files.iter().any(|(_, n)| n == name);
        if !ok {
            println!("cargo:warning=userspace/links: skipping {} (a program of that name exists)", name);
        }
        ok
    });
    for (target, n) in &missing {
        println!("cargo:warning=userspace/links: {} is missing: its {} names left out", target, n);
    }

    let table = 12usize;
    let count = files.len() + links.len();
    let mut next = table + 16 * count;
    let mut entries = Vec::new();
    let mut body = Vec::new();
    let mut placed: std::collections::HashMap<String, (u32, u32)> = std::collections::HashMap::new();
    for (src, name) in &files {
        let contents = fs::read(src).unwrap_or_else(|e| panic!("cannot read {}: {}", src, e));
        let name_off = next;
        let mut data_off = name_off + name.len() + 1;
        body.extend_from_slice(name.as_bytes());
        body.push(0);
        // Programs start on a page boundary: the loader maps their code
        // straight from the image (docs/FS.md)
        if name.starts_with("bin/") {
            let pad = (4096 - data_off % 4096) % 4096;
            body.resize(body.len() + pad, 0);
            data_off += pad;
        }
        entries.push((name_off as u32, data_off as u32, contents.len() as u32));
        placed.insert(name.clone(), (data_off as u32, contents.len() as u32));
        body.extend_from_slice(&contents);
        next = data_off + contents.len();
    }
    for (name, target) in &links {
        let (data_off, len) = placed[target];
        entries.push((next as u32, data_off, len));
        body.extend_from_slice(name.as_bytes());
        body.push(0);
        next += name.len() + 1;
    }
    let mut image = Vec::with_capacity(next);
    for v in [0x5255_5458u32, count as u32, table as u32] {
        image.extend_from_slice(&v.to_le_bytes());
    }
    for (n, d, len) in &entries {
        for v in [*n, *d, *len, 0] {
            image.extend_from_slice(&v.to_le_bytes());
        }
    }
    image.extend_from_slice(&body);
    // Whole pages: the kernel hands these pages out as they are (main.rs),
    // so the last one must not share kernel data
    image.resize((image.len() + 4095) & !4095, 0);
    fs::write(&image_path, &image).expect("cannot write bootfs.img");
    // What the kernel carries (src/arch/*/kmain.rs include it): the image,
    // or with the split_image feature nothing; the image then goes beside
    // the kernel as system.img, loaded by the kernel from the boot
    // partition with bootfs= (docs/BOOT.md "The boot partition")
    let split = env::var("CARGO_FEATURE_SPLIT_IMAGE").is_ok();
    let embed_path = out_dir.join("bootfs-embed.img");
    let _ = fs::remove_file(&embed_path);   // (it may be a link to the image)
    if split {
        fs::write(&embed_path, b"").expect("cannot write bootfs-embed.img");
        // OUT_DIR is target/<triple>/<profile>/build/rustux-*/out
        if let Some(profile_dir) = out_dir.ancestors().nth(3) {
            fs::write(profile_dir.join("system.img"), &image).expect("cannot write system.img");
        }
    } else {
        // (a second name for the same file: no second copy on the disk)
        if fs::hard_link(&image_path, &embed_path).is_err() {
            fs::copy(&image_path, &embed_path).expect("cannot write bootfs-embed.img");
        }
    }
    println!("cargo:rerun-if-changed=files/");
    println!("cargo:warning=Boot image: {} files, {} links, {} bytes", files.len(), links.len(), image.len());

    // ============================================================================
    // Part 3: Link search path
    // ============================================================================

    println!("cargo:rustc-link-search={}", out_dir.display());
}

/// Build src/arch/eltest.c into OUT_DIR/eltest.elf when the kernel is
/// for aarch64 or riscv64 (clang and ld.lld: a static program without a
/// C library); otherwise leave an empty file there
fn eltest(out_dir: &std::path::Path) {
    println!("cargo:rerun-if-changed=src/arch/eltest.c");
    let out = out_dir.join("eltest.elf");
    let target = env::var("TARGET").unwrap_or_default();
    let arch: &[&str] = if target.starts_with("aarch64") {
        &["--target=aarch64-linux-gnu"]
    } else if target.starts_with("riscv64") {
        &["--target=riscv64-linux-gnu", "-march=rv64gc", "-mabi=lp64d"]
    } else {
        let _ = std::fs::write(&out, b"");
        return;
    };
    let ok = std::process::Command::new("clang")
        .args(arch)
        .args(["-nostdlib", "-static", "-ffreestanding", "-fno-stack-protector", "-O2",
               "-fuse-ld=lld", "-Wl,-e,_start", "-Wl,--no-dynamic-linker", "-o"])
        .arg(&out)
        .arg("src/arch/eltest.c")
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        println!("cargo:warning=clang could not build src/arch/eltest.c: the kernel will have no test program");
        let _ = std::fs::write(&out, b"");
    }
}

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! archives: Rustica's Archive Manager (2026-12-10, AP2): zip and tar
//! archives (plain, gzip `.tar.gz` `.tgz`, xz `.tar.xz` `.txz`, zstd
//! `.tar.zst` `.tzst`) opened, looked through, tested, extracted (all or
//! the files chosen) and made. All in Rust (zip, tar, flate2, lzma-rs,
//! ruzstd). A system program beside Files (it reads and writes wherever
//! the user does), which uses its command line for Extract here and
//! Compress:
//!
//!   archives [FILE]                       the window
//!   archives --list FILE                  the files in it
//!   archives --extract FILE [--to DIR]    extracted (by default beside it:
//!                                         into a folder of its name, unless
//!                                         all of it is in one folder already)
//!   archives --compress OUT FILE...       made (OUT's ending says how:
//!                                         .zip .tar .tar.gz .tar.xz .tar.zst)
//!
//! Names that would land outside the folder extracted into (`..`, `/`)
//! are refused. Each command prints one line ("archives: extracted 12
//! files into /root/x").

use rustica_ui::ui::{Column, Row};
use rustica_ui::{Control, Icon, Request, Ui};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Zip,
    Tar,
    TarGz,
    TarXz,
    TarZst,
}

fn kind_of(name: &str) -> Option<Kind> {
    let n = name.to_ascii_lowercase();
    Some(if n.ends_with(".zip") {
        Kind::Zip
    } else if n.ends_with(".tar.gz") || n.ends_with(".tgz") {
        Kind::TarGz
    } else if n.ends_with(".tar.xz") || n.ends_with(".txz") {
        Kind::TarXz
    } else if n.ends_with(".tar.zst") || n.ends_with(".tzst") {
        Kind::TarZst
    } else if n.ends_with(".tar") {
        Kind::Tar
    } else {
        return None;
    })
}

/// The name without its archive ending ("photos.tar.gz" -> "photos")
fn stem(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    for e in [".tar.gz", ".tar.xz", ".tar.zst", ".tgz", ".txz", ".tzst", ".tar", ".zip"] {
        if n.ends_with(e) {
            return name[..name.len() - e.len()].to_string();
        }
    }
    name.to_string()
}

#[derive(Clone)]
struct Entry {
    name: String,
    size: u64,
    packed: u64,
    dir: bool,
}

/// A name inside an archive as a path that stays inside the folder
fn safe(name: &str) -> Option<PathBuf> {
    let p = Path::new(name);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(x) => out.push(x),
            Component::CurDir => {}
            _ => return None, // .., /, C:
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// A tar archive's bytes, decompressed as its ending says
fn tar_reader(path: &Path, k: Kind) -> Result<Box<dyn Read>, String> {
    let f = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
    Ok(match k {
        Kind::Tar => Box::new(f),
        Kind::TarGz => Box::new(flate2::read::GzDecoder::new(f)),
        Kind::TarZst => Box::new(ruzstd::decoding::StreamingDecoder::new(f).map_err(|e| format!("not zstd: {e}"))?),
        Kind::TarXz => {
            let mut out = Vec::new();
            let mut f = f;
            lzma_rs::xz_decompress(&mut f, &mut out).map_err(|e| format!("not xz: {e:?}"))?;
            Box::new(std::io::Cursor::new(out))
        }
        Kind::Zip => return Err("not a tar archive".into()),
    })
}

fn list(path: &Path) -> Result<Vec<Entry>, String> {
    let k = kind_of(&path.to_string_lossy()).ok_or("not an archive this opens (zip, tar, tar.gz, tar.xz, tar.zst)")?;
    let mut v = Vec::new();
    if k == Kind::Zip {
        let mut z = zip::ZipArchive::new(BufReader::new(File::open(path).map_err(|e| e.to_string())?)).map_err(|e| format!("not a zip file: {e}"))?;
        for i in 0..z.len() {
            let f = z.by_index_raw(i).map_err(|e| e.to_string())?;
            v.push(Entry { name: f.name().to_string(), size: f.size(), packed: f.compressed_size(), dir: f.is_dir() });
        }
    } else {
        let mut a = tar::Archive::new(tar_reader(path, k)?);
        for e in a.entries().map_err(|e| format!("not a tar archive: {e}"))? {
            let e = e.map_err(|e| format!("damaged: {e}"))?;
            let name = e.path().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
            let dir = e.header().entry_type().is_dir();
            let size = e.header().size().unwrap_or(0);
            v.push(Entry { name, size, packed: 0, dir });
        }
    }
    Ok(v)
}

/// Extracted into dest (all, or the names in `only` and what is under
/// them): how many files
fn extract(path: &Path, dest: &Path, only: Option<&[String]>) -> Result<usize, String> {
    let k = kind_of(&path.to_string_lossy()).ok_or("not an archive this opens")?;
    std::fs::create_dir_all(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let wanted = |name: &str| only.is_none_or(|o| o.iter().any(|w| name == w || name.starts_with(&format!("{}/", w.trim_end_matches('/')))));
    let mut n = 0;
    if k == Kind::Zip {
        let mut z = zip::ZipArchive::new(BufReader::new(File::open(path).map_err(|e| e.to_string())?)).map_err(|e| format!("not a zip file: {e}"))?;
        for i in 0..z.len() {
            let mut f = z.by_index(i).map_err(|e| e.to_string())?;
            if !wanted(f.name()) {
                continue;
            }
            let Some(rel) = f.enclosed_name().and_then(|p| safe(&p.to_string_lossy())) else {
                return Err(format!("{}: a name outside the folder (refused)", f.name()));
            };
            let out = dest.join(rel);
            if f.is_dir() {
                std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
                continue;
            }
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
            }
            let mut w = BufWriter::new(File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?);
            std::io::copy(&mut f, &mut w).map_err(|e| format!("{}: {e}", f.name()))?;
            n += 1;
        }
    } else {
        let mut a = tar::Archive::new(tar_reader(path, k)?);
        a.set_preserve_permissions(true);
        for e in a.entries().map_err(|e| format!("not a tar archive: {e}"))? {
            let mut e = e.map_err(|e| format!("damaged: {e}"))?;
            let name = e.path().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
            if !wanted(&name) {
                continue;
            }
            if safe(&name).is_none() {
                return Err(format!("{name}: a name outside the folder (refused)"));
            }
            let file = e.header().entry_type().is_file();
            // (unpack_in refuses what would leave dest)
            if !e.unpack_in(dest).map_err(|err| format!("{name}: {err}"))? {
                return Err(format!("{name}: a name outside the folder (refused)"));
            }
            if file {
                n += 1;
            }
        }
    }
    Ok(n)
}

/// Every file and folder under the inputs, with its name in the archive
fn walk(inputs: &[PathBuf]) -> Vec<(PathBuf, String)> {
    fn add(p: &Path, name: String, out: &mut Vec<(PathBuf, String)>) {
        out.push((p.to_path_buf(), name.clone()));
        if p.is_dir() && !p.is_symlink() {
            if let Ok(rd) = std::fs::read_dir(p) {
                let mut kids: Vec<_> = rd.flatten().collect();
                kids.sort_by_key(|e| e.file_name());
                for e in kids {
                    add(&e.path(), format!("{name}/{}", e.file_name().to_string_lossy()), out);
                }
            }
        }
    }
    let mut out = Vec::new();
    for p in inputs {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
        add(p, name, &mut out);
    }
    out
}

/// Made: how many files went in
fn compress(out: &Path, inputs: &[PathBuf]) -> Result<usize, String> {
    let k = kind_of(&out.to_string_lossy()).ok_or("the name must end in .zip, .tar, .tar.gz, .tar.xz or .tar.zst")?;
    let items = walk(inputs);
    let files = items.iter().filter(|(p, _)| p.is_file()).count();
    let tmp = out.with_extension("part");
    let r = (|| -> Result<(), String> {
        if k == Kind::Zip {
            let mut z = zip::ZipWriter::new(BufWriter::new(File::create(&tmp).map_err(|e| e.to_string())?));
            let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            for (p, name) in &items {
                if p.is_dir() {
                    z.add_directory(name.as_str(), opt).map_err(|e| e.to_string())?;
                } else if p.is_file() {
                    z.start_file(name.as_str(), opt).map_err(|e| e.to_string())?;
                    let mut f = File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
                    std::io::copy(&mut f, &mut z).map_err(|e| e.to_string())?;
                }
            }
            z.finish().map_err(|e| e.to_string())?;
            return Ok(());
        }
        // A tar, then compressed as the ending says
        let build = |w: &mut dyn Write| -> Result<(), String> {
            let mut b = tar::Builder::new(w);
            b.follow_symlinks(false);
            for (p, name) in &items {
                if p.is_dir() {
                    b.append_dir(name, p).map_err(|e| format!("{}: {e}", p.display()))?;
                } else {
                    b.append_path_with_name(p, name).map_err(|e| format!("{}: {e}", p.display()))?;
                }
            }
            b.finish().map_err(|e| e.to_string())
        };
        let mut f = BufWriter::new(File::create(&tmp).map_err(|e| e.to_string())?);
        match k {
            Kind::Tar => build(&mut f)?,
            Kind::TarGz => {
                let mut gz = flate2::write::GzEncoder::new(f, flate2::Compression::default());
                build(&mut gz)?;
                gz.finish().map_err(|e| e.to_string())?;
                return Ok(());
            }
            Kind::TarXz | Kind::TarZst => {
                let mut raw = Vec::new();
                build(&mut raw)?;
                if k == Kind::TarXz {
                    lzma_rs::xz_compress(&mut std::io::Cursor::new(raw), &mut f).map_err(|e| e.to_string())?;
                } else {
                    let z = ruzstd::encoding::compress_to_vec(std::io::Cursor::new(raw), ruzstd::encoding::CompressionLevel::Fastest);
                    f.write_all(&z).map_err(|e| e.to_string())?;
                }
            }
            Kind::Zip => unreachable!(),
        }
        f.flush().map_err(|e| e.to_string())
    })();
    match r {
        Ok(()) => {
            std::fs::rename(&tmp, out).map_err(|e| e.to_string())?;
            Ok(files)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// A name in dir not taken yet: "x", "x (2)", ...
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let mut p = dir.join(name);
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{name} ({n})"));
        n += 1;
    }
    p
}

/// Where "Extract here" puts it: beside the archive, in a folder of its
/// name, unless everything in it is already in one folder
fn default_dest(path: &Path, entries: &[Entry]) -> PathBuf {
    let dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let tops: std::collections::BTreeSet<String> = entries.iter().filter_map(|e| e.name.split('/').find(|s| !s.is_empty() && *s != ".").map(String::from)).collect();
    if tops.len() == 1 {
        let top = tops.iter().next().unwrap();
        let one_folder = entries.iter().any(|e| e.name.trim_start_matches("./").starts_with(&format!("{top}/")));
        if one_folder && !dir.join(top).exists() {
            return dir;
        }
    }
    free_name(&dir, &stem(&path.file_name().unwrap_or_default().to_string_lossy()))
}

fn human(b: u64) -> String {
    match b {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{b} bytes"),
    }
}

// ---- the window ----

struct App {
    path: Option<PathBuf>,
    entries: Vec<Entry>,
    selected: Option<usize>,
    status: String,
    path_text: String,
    chooser: Option<(std::process::Child, PathBuf)>,
}

impl App {
    fn open(&mut self, p: PathBuf) {
        match list(&p) {
            Ok(v) => {
                println!("archives: {} entries in {}", v.len(), p.display());
                self.entries = v;
                self.path_text = p.display().to_string();
                self.path = Some(p);
                self.selected = None;
                self.status.clear();
            }
            Err(e) => self.status = format!("{}: {e}", p.display()),
        }
    }

    fn extract_to_default(&mut self, only: Option<Vec<String>>, ctl: &mut Control) {
        let Some(p) = self.path.clone() else { return };
        let dest = if only.is_some() { free_name(p.parent().unwrap_or(Path::new(".")), &stem(&p.file_name().unwrap_or_default().to_string_lossy())) } else { default_dest(&p, &self.entries) };
        match extract(&p, &dest, only.as_deref()) {
            Ok(n) => {
                println!("archives: extracted {n} files into {}", dest.display());
                self.status = format!("Extracted {n} files into {}", dest.display());
                ctl.requests.push(Request::Notify(format!("Extracted into {}", dest.file_name().unwrap_or_default().to_string_lossy())));
            }
            Err(e) => self.status = format!("Not extracted: {e}"),
        }
    }

    fn frame(&mut self, ui: &mut Ui, ctl: &mut Control) {
        for k in std::mem::take(&mut ui.input.keys) {
            if k.ctrl() && k.usage == 0x14 {
                ctl.quit = true;
            } else if k.ctrl() && k.usage == 0x12 {
                self.choose(); // Ctrl+O
            } else {
                ui.input.keys.push(k);
            }
        }
        // The file chooser's answer
        if let Some((c, out)) = self.chooser.as_mut() {
            if let Ok(Some(_)) = c.try_wait() {
                let picked = std::fs::read_to_string(&*out).unwrap_or_default().trim().to_string();
                let _ = std::fs::remove_file(&*out);
                self.chooser = None;
                if !picked.is_empty() {
                    self.open(PathBuf::from(picked));
                }
            } else {
                ctl.wake_after = Some(Duration::from_millis(300));
            }
        }
        ui.row(|ui| {
            if ui.button("Open…") {
                self.choose();
            }
            let w = ui.u(420.0);
            let (_, enter) = ui.text_field("path", &mut self.path_text, w);
            if enter {
                let p = PathBuf::from(self.path_text.trim());
                self.open(p);
            }
        });
        let Some(path) = self.path.clone() else {
            ui.space(30.0);
            ui.dim_label("Open a zip or tar archive (.zip, .tar, .tar.gz, .tar.xz, .tar.zst): Open…, a path above, or from Files.");
            if !self.status.is_empty() {
                ui.dim_label(&self.status);
            }
            return;
        };
        let files = self.entries.iter().filter(|e| !e.dir).count();
        let total: u64 = self.entries.iter().map(|e| e.size).sum();
        let disk = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        ui.dim_label(&format!("{files} files, {} when extracted; the archive is {}", human(total), human(disk)));
        let rows: Vec<Row> = self
            .entries
            .iter()
            .map(|e| Row {
                icon: if e.dir { Icon::Folder } else { Icon::File },
                cells: vec![e.name.clone(), if e.dir { String::new() } else { human(e.size) }, if e.packed > 0 && !e.dir { human(e.packed) } else { String::new() }],
            })
            .collect();
        let cols = [Column { title: "Name", width: 0.0, right: false }, Column { title: "Size", width: 90.0, right: true }, Column { title: "Packed", width: 90.0, right: true }];
        let h = ui.remaining_height() - ui.row_h() * 2.0 - ui.u(16.0);
        ui.table("entries", &cols, &rows, &mut self.selected, h.max(ui.u(100.0)));
        ui.row(|ui| {
            if ui.primary_button("Extract all") {
                self.extract_to_default(None, ctl);
            }
            let chosen = self.selected.and_then(|i| self.entries.get(i)).map(|e| e.name.clone());
            if let Some(name) = chosen {
                if ui.button("Extract the chosen") {
                    self.extract_to_default(Some(vec![name]), ctl);
                }
            }
            if ui.button("Test") {
                // Every file read through (checksums checked as it goes)
                let dir = std::env::temp_dir().join(format!("archives-test-{}", std::process::id()));
                let r = extract(&path, &dir, None);
                let _ = std::fs::remove_dir_all(&dir);
                self.status = match r {
                    Ok(n) => format!("The archive is whole ({n} files read)"),
                    Err(e) => format!("The archive is damaged: {e}"),
                };
            }
            if ui.button("Show in Files") {
                let _ = std::process::Command::new("/bin/files").arg("--select").arg(&path).spawn();
            }
        });
        if !self.status.is_empty() {
            ui.dim_label(&self.status);
        }
    }

    fn choose(&mut self) {
        if self.chooser.is_some() {
            return;
        }
        let out = std::env::temp_dir().join(format!("archives-chooser-{}", std::process::id()));
        let _ = std::fs::remove_file(&out);
        let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
        let mut cmd = std::process::Command::new("/bin/chooser");
        cmd.args(["open", "--app", "Archive Manager", "--title", "Open an archive", "--patterns", "*.zip *.tar *.tar.gz *.tgz *.tar.xz *.txz *.tar.zst *.tzst"]);
        cmd.arg("--out").arg(&out).arg("--dir").arg(&home);
        match cmd.spawn() {
            Ok(c) => self.chooser = Some((c, out)),
            Err(e) => self.status = format!("Cannot open the file chooser: {e}"),
        }
    }
}

fn fail(e: String) -> ! {
    eprintln!("archives: {e}");
    std::process::exit(1);
}

/// A path given on the command line, made absolute (so "x.zip" extracts
/// beside itself in the current folder)
fn abs(p: &str) -> PathBuf {
    let p = PathBuf::from(p);
    if p.is_absolute() { p } else { std::env::current_dir().map(|d| d.join(&p)).unwrap_or(p) }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--list") => {
            let p = abs(args.get(1).unwrap_or_else(|| fail("--list FILE".into())));
            for e in list(&p).unwrap_or_else(|e| fail(e)) {
                println!("{:>12}  {}", if e.dir { "-".to_string() } else { e.size.to_string() }, e.name);
            }
        }
        Some("--extract") => {
            let p = abs(args.get(1).unwrap_or_else(|| fail("--extract FILE [--to DIR]".into())));
            let dest = match args.iter().position(|a| a == "--to").and_then(|i| args.get(i + 1)) {
                Some(d) => abs(d),
                None => default_dest(&p, &list(&p).unwrap_or_else(|e| fail(e))),
            };
            let n = extract(&p, &dest, None).unwrap_or_else(|e| fail(e));
            println!("archives: extracted {n} files into {}", dest.display());
        }
        Some("--compress") => {
            let out = abs(args.get(1).unwrap_or_else(|| fail("--compress OUT FILE...".into())));
            let inputs: Vec<PathBuf> = args[2..].iter().map(|a| abs(a)).collect();
            if inputs.is_empty() {
                fail("nothing to put in it".into());
            }
            let n = compress(&out, &inputs).unwrap_or_else(|e| fail(e));
            println!("archives: made {} with {n} files", out.display());
        }
        Some("-h") | Some("--help") => {
            println!("usage: archives [FILE] | --list FILE | --extract FILE [--to DIR] | --compress OUT FILE...");
        }
        _ => {
            let mut app = App { path: None, entries: Vec::new(), selected: None, status: String::new(), path_text: String::new(), chooser: None };
            if let Some(f) = args.first() {
                app.open(abs(f));
            }
            if let Err(e) = rustica_ui::run("Archive Manager", 760, 500, None, |ui, ctl| app.frame(ui, ctl)) {
                fail(e);
            }
        }
    }
}

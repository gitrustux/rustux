//! Compile the grammars of ../grammars.list (fetched by
//! ../fetch-grammars.sh into userspace/build/helix-grammars) and make the
//! table src/lib.rs looks them up in. Each grammar is its own archive: their
//! parsers' and scanners' functions are static or named after the grammar.

use std::env;
use std::fmt::Write;
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let list = manifest.join("../grammars.list");
    println!("cargo:rerun-if-changed={}", list.display());
    println!("cargo:rerun-if-env-changed=HELIX_GRAMMARS_DIR");
    let dir = env::var_os("HELIX_GRAMMARS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest.join("../../../build/helix-grammars"));
    let mut names = Vec::new();
    for line in std::fs::read_to_string(&list).unwrap().lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        let (name, repo, rev, sub) = (f[0], f[1], f[2], f[3]);
        let src = dir.join(format!("{}-{}", repo.replace('/', "_"), rev)).join(sub).join("src");
        if !src.join("parser.c").exists() {
            panic!("{}: no {} (run userspace/rust/helix/fetch-grammars.sh)", name, src.join("parser.c").display());
        }
        compile(name, &src);
        names.push(name.to_string());
    }
    let mut out = String::new();
    writeln!(out, "extern \"C\" {{").unwrap();
    for n in &names {
        writeln!(out, "    fn tree_sitter_{}() -> *const core::ffi::c_void;", n.replace('-', "_")).unwrap();
    }
    writeln!(out, "}}\n/// The grammars linked in, by Helix's name\npub const NAMES: &[&str] = &[{}];", names.iter().map(|n| format!("{:?}", n)).collect::<Vec<_>>().join(", ")).unwrap();
    writeln!(out, "fn language(name: &str) -> Option<*const core::ffi::c_void> {{\n    Some(unsafe {{ match name {{").unwrap();
    for n in &names {
        writeln!(out, "        {:?} => tree_sitter_{}(),", n, n.replace('-', "_")).unwrap();
    }
    writeln!(out, "        _ => return None,\n    }} }})\n}}").unwrap();
    std::fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("grammars.rs"), out).unwrap();
}

fn compile(name: &str, src: &Path) {
    let mut b = cc::Build::new();
    b.include(src).std("c11").warnings(false).flag_if_supported("-fvisibility=hidden").opt_level(2);
    // Grammars are large tables: no debug information
    b.debug(false);
    b.file(src.join("parser.c"));
    for s in ["scanner.c"] {
        if src.join(s).exists() {
            b.file(src.join(s));
        }
    }
    if src.join("scanner.cc").exists() {
        panic!("{}: its scanner is C++ (not built yet)", name);
    }
    println!("cargo:rerun-if-changed={}", src.display());
    b.compile(&format!("tree-sitter-{}", name));
}

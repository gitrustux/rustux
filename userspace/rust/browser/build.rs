// The browser links NetSurf's core and its Rustica frontend
// (libnetsurf-rustica.a, made by the netsurf port's recipe) and the
// libraries it needs, as NetSurf's Makefile says
// (netsurf-rustica.ldflags), from the ports' sysroot.
use std::path::PathBuf;

fn main() {
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let lib = dir.join("../../build/sysroot/lib").canonicalize().expect("no ports sysroot: build the ports first");
    let archive = lib.join("libnetsurf-rustica.a");
    let flags = lib.join("netsurf-rustica.ldflags");
    println!("cargo:rerun-if-changed={}", archive.display());
    println!("cargo:rerun-if-changed={}", flags.display());
    println!("cargo:rustc-link-arg={}", archive.display());
    let text = std::fs::read_to_string(&flags).expect("no netsurf-rustica.ldflags");
    for word in text.split_whitespace() {
        if let Some(rest) = word.strip_prefix("-Wl,") {
            for w in rest.split(',') {
                println!("cargo:rustc-link-arg={w}");
            }
        } else if let Some(name) = word.strip_prefix("-l") {
            // only the ports' libraries (iconv and the like are the C
            // library's, as tools/rx-cc has them)
            if lib.join(format!("lib{name}.a")).exists() {
                println!("cargo:rustc-link-arg={word}");
            }
        } else if word.starts_with("-L") {
            println!("cargo:rustc-link-arg={word}");
        }
    }
}

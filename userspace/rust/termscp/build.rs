// termscp's build script, for Rustica (2026-12-10, AP3): the cfg aliases as
// upstream, and fixed build details instead of vergen-git2 (which builds
// libgit2, C)
use cfg_aliases::cfg_aliases;

fn main() {
    cfg_aliases! {
        macos: { target_os = "macos" },
        linux: { target_os = "linux" },
        posix: { target_family = "unix" },
        win: { target_family = "windows" },
        smb: { feature = "smb" },
        smb_unix: { all(unix, feature = "smb") },
        smb_windows: { all(windows, feature = "smb") }
    }
    println!("cargo:rustc-env=VERGEN_BUILD_TIMESTAMP=2026-12-10");
    println!("cargo:rustc-env=VERGEN_GIT_BRANCH=rustica");
    println!("cargo:rustc-env=VERGEN_GIT_SHA=0.19.1-rustica");
}

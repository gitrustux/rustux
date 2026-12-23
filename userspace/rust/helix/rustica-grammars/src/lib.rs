//! Rustica: the tree-sitter grammars linked into hx, as Rustica has no
//! dynamic loading (helix-loader's `get_language` asks here instead of
//! loading `grammars/NAME.so`). Which ones: `../grammars.list`.

use std::ptr::NonNull;

include!(concat!(env!("OUT_DIR"), "/grammars.rs"));

/// Set where the grammars are built in (helix-loader's `--grammar fetch`
/// and `build` say so instead of running git and a C compiler)
pub const RUSTICA: bool = true;

/// The grammar called `name` in languages.toml, if it is linked in
pub fn get(name: &str) -> Option<NonNull<std::ffi::c_void>> {
    language(name).and_then(|p| NonNull::new(p as *mut std::ffi::c_void))
}

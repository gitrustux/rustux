# Helix on Rustica

Helix 25.07.1 (https://github.com/helix-editor/helix, MPL-2.0), ported in
0.2.63 (T2, 2026-12-22) as Rustica's code editor in the terminal: `hx`,
with syntax highlighting built in. Built with `userspace/build-rust.sh
helix` into `bin/hx`; `man hx`. Its runtime (queries, themes, the tutor)
is in `/usr/share/helix/runtime` (`files/usr/share/helix`).

What was copied: the workspace's crates (`helix-*`), `Cargo.toml`,
`Cargo.lock`, `languages.toml`, the themes' TOML files and the licence;
not the book, `contrib`, `xtask`, the tests and benchmarks, the Nix files
or `rust-toolchain.toml` (it pins Rust 1.82, which rustup would install;
the system's toolchain is used).

What was changed from upstream:

- **Grammars linked in.** Helix loads each tree-sitter grammar from a
  shared library (`runtime/grammars/NAME.so`, dlopen); Rustica has no
  dynamic loading. `rustica-grammars` (a crate added to the workspace)
  compiles the grammars of `grammars.list` into hx, and
  `helix-loader/src/grammar.rs`'s `get_language` asks it instead.
  `hx --grammar fetch` and `--grammar build` say the grammars are built
  in. `tree-house-bindings` is patched (`userspace/rust/vendor`): without
  libloading, with `Grammar::from_raw`.
- **Which grammars**: 21, those of `grammars.list` (rust, c, cpp, python,
  javascript, typescript, tsx, json, toml, markdown, markdown_inline,
  bash, html, css, go, lua, make, diff, ini, xml, comment), at the
  commits Helix's `languages.toml` names. `fetch-grammars.sh` (run by
  build-rust.sh, `rustux-build`) fetches GitHub's tarball of each commit,
  checks its sha256 and keeps its C in `userspace/build/helix-grammars`.
  Languages whose grammar is one of these (jsonc, jsx, pkgbuild,
  systemd, ...) are highlighted too. Not yet: **yaml** (its scanner is
  C++). Adding one: a line in `grammars.list` (its tarball's sha256), its
  queries in `files/usr/share/helix/runtime/queries`, and its licence in
  `files/usr/share/helix/grammars-LICENSES.txt`.
- **The runtime's place**: `HELIX_DEFAULT_RUNTIME=/usr/share/helix/runtime`
  at build time (`rustux-build`); `helix-loader/src/lib.rs` no longer
  requires the executable's own path (`current_exe()` is not known on
  Rustica), which it only used for a `runtime` folder beside hx.
- **The version**: `helix-loader/build.rs` no longer asks git for the
  commit (it would be Rustica's): `helix 25.07.1`.
- **No git** (`--no-default-features`, `rustux-build`): no diff gutter
  (gix, gitoxide, left out for now: size and build time).
- A few `allow`s for lints of a newer compiler than Helix 25.07 was
  written for (`mismatched_lifetime_syntaxes`, a struct of helix-lsp-types
  never built), and the arguments unused without git.

The C library gained C11's `static_assert` (`<assert.h>`), which the cpp
grammar's scanner uses.

Colours: Terminal says `COLORTERM=truecolor`, so Helix uses its themes'
own colours; at the console (16 colours) it uses `base16_default`, as
upstream does without true colour.

Language servers and debuggers (rust-analyzer, clangd, lldb-dap, ...)
are not on Rustica; `hx --health` says which are missing. The system
clipboard is Helix's `termcode` provider (OSC 52), which Terminal takes
since 0.2.63 (writing only: a program cannot read the clipboard).

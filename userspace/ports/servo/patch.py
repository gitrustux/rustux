#!/usr/bin/env python3
# Rustux's changes to Servo's crates (2026-12-07, W4; recipe.sh): each
# crate unpacked into OUT/NAME-VERSION, then changed here. Changes are
# written as edits (a file, the text before, the text after), so a new
# crate version that no longer matches fails loudly instead of building
# something half-changed.
import os, sys, shutil

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = sys.argv[1]
MUSL = 'target_env = "musl"'   # Rustux's Rust target (x86_64-unknown-linux-musl)

def edit(crate, path, old, new, count=1):
    p = os.path.join(OUT, crate, path)
    s = open(p).read()
    n = s.count(old)
    if n != count:
        sys.exit(f"servo patch: {crate}/{path}: expected {count} of {old[:60]!r}, found {n}")
    open(p, 'w').write(s.replace(old, new))

def add(crate, path, src):
    shutil.copy(os.path.join(HERE, src), os.path.join(OUT, crate, path))

# servo-fonts: the system's fonts without fontconfig
C = 'servo-fonts-0.8.0'
edit(C, 'Cargo.toml',
     """[target.'cfg(all(any(target_os = "linux", target_os = "freebsd"), not(target_env = "ohos")))'.dependencies.fontconfig_sys]""",
     f"""[target.'cfg(all(any(target_os = "linux", target_os = "freebsd"), not(target_env = "ohos"), not({MUSL})))'.dependencies.fontconfig_sys]""")
edit(C, 'platform/freetype/mod.rs',
     """#[cfg(any(
    all(target_os = "linux", not(target_env = "ohos"), not(ohos_mock)),
    target_os = "freebsd"
))]
pub mod font_list;""",
     f"""#[cfg(any(
    all(target_os = "linux", not(target_env = "ohos"), not(ohos_mock), not({MUSL})),
    target_os = "freebsd"
))]
pub mod font_list;

// Rustux: the font files read directly (no fontconfig)
#[cfg({MUSL})]
#[path = "rustux_font_list.rs"]
pub mod font_list;""")
add(C, 'platform/freetype/rustux_font_list.rs', 'rustux_font_list.rs')

# servo-paint: on WebRender's software GL (SWGL), as Firefox when it
# renders in software: cached pictures cleared with glClear, not with quads
# (which need a depth test SWGL does not have, GL_ALWAYS), and gradients
# not dithered (SWGL's shaders are built without that variant)
C = 'servo-paint-0.8.0'
edit(C, 'painter.rs',
     """                enable_dithering: true,""",
     """                enable_dithering: !webrender_gl
                    .get_string(gleam::gl::RENDERER)
                    .starts_with("Software WebRender"),""")
edit(C, 'painter.rs',
     """                shared_font_namespace: Some(painter_id.into()),
                ..Default::default()""",
     """                shared_font_namespace: Some(painter_id.into()),
                clear_caches_with_quads: !webrender_gl
                    .get_string(gleam::gl::RENDERER)
                    .starts_with("Software WebRender"),
                ..Default::default()""")

print("servo patch: done")

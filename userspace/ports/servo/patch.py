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

# stylo: Servo draws no CSS masks, so an icon drawn as its background
# colour under a mask (Wikipedia's: background-color: currentColor;
# mask-image: url(icon.svg)) was a solid black box. The mask's picture is
# drawn as the background instead (the icon in its own colours) and the
# colour left out. With layout.css.masking.enabled set (sv.rs), which also
# makes @supports (mask-image: ...) true. (2026-12-07; gradient masks
# left alone 2026-12-08)
C = 'stylo-0.23.0'
edit(C, 'style_adjuster.rs',
     """        self.adjust_for_visited(element);""",
     """        self.adjust_for_visited(element);
        #[cfg(feature = "servo")]
        self.adjust_for_mask_image();""")
edit(C, 'style_adjuster.rs',
     """    fn adjust_for_visited<E>(&mut self, element: Option<E>)""",
     """    /// Rustux: a mask drawn as the background picture (Servo draws no masks)
    #[cfg(feature = "servo")]
    fn adjust_for_mask_image(&mut self) {
        use crate::properties::longhands as l;
        use crate::values::computed::Image;
        let svg = self.style.get_svg();
        // (pictures only: a gradient mask fades content out, as YouTube's
        // collapsed description; drawn as a background it was a black band)
        if !svg.mask_image.0.iter().any(|i| matches!(i, Image::Url(..))) {
            return;
        }
        let (image, size, repeat, x, y) = (
            svg.mask_image.0.clone(),
            svg.mask_size.0.clone(),
            svg.mask_repeat.0.clone(),
            svg.mask_position_x.0.clone(),
            svg.mask_position_y.0.clone(),
        );
        self.style.set_background_image(l::background_image::computed_value::List(image));
        self.style.set_background_size(l::background_size::computed_value::List(size));
        self.style.set_background_repeat(l::background_repeat::computed_value::List(repeat));
        self.style.set_background_position_x(l::background_position_x::computed_value::List(x));
        self.style.set_background_position_y(l::background_position_y::computed_value::List(y));
        self.style.set_background_color(crate::values::computed::Color::TRANSPARENT_BLACK);
    }

    fn adjust_for_visited<E>(&mut self, element: Option<E>)""")

# swgl: built as Firefox's release builds build it, with NDEBUG: its
# asserts mark what it does not do (a depth function, a blend mode) and
# go on without it; with them on, one such page ended the browser
# (abort, 2026-12-07)
C = 'swgl-0.70.0'
edit(C, 'build.rs',
     """        .define("_GLIBCXX_USE_CXX11_ABI", Some("0"))""",
     """        .define("_GLIBCXX_USE_CXX11_ABI", Some("0"))
        .define("NDEBUG", None)""")

# servo-layout: a line break opportunity that falls on the bidi controls
# between two text runs was lost. Servo puts isolates (U+2066..U+2069)
# around inline boxes with unicode-bidi: isolate, and the break before the
# next box's text then lies before its isolate, in no text run's range: in
# Wikipedia's lists of languages (li side by side, white-space: nowrap) the
# line never broke and ran off the page. Such a break counts as one at the
# start of the next text run. And an inline box with content gives its
# parent content too, so that after a box ends, the parent's white-space
# decides the break that follows (li:after { content: " · " } inside
# li > a: the li had "no content" and its nowrap stayed) (2026-12-08)
C = 'servo-layout-0.8.0'
edit(C, 'flow/inline/line_breaker.rs',
     """    additional_break_at_start: Option<Utf8CodeUnits>,
}""",
     """    additional_break_at_start: Option<Utf8CodeUnits>,
    /// Rustux: the end of the last range asked for
    last_range_end: Utf8CodeUnits,
}""")
edit(C, 'flow/inline/line_breaker.rs',
     """            additional_break_at_start: None,
        }""",
     """            additional_break_at_start: None,
            last_range_end: Utf8CodeUnits(0),
        }""")
edit(C, 'flow/inline/line_breaker.rs',
     """        let linebreaks_in_range = self.linebreaks_in_range_after_current_offset(text_range);
        self.current_linebreak_offset = linebreaks_in_range.end;""",
     """        self.last_range_end = text_range.end;
        let linebreaks_in_range = self.linebreaks_in_range_after_current_offset(text_range);
        self.current_linebreak_offset = linebreaks_in_range.end;""")
edit(C, 'flow/inline/line_breaker.rs',
     """    pub(crate) fn set_additional_break_at_start(""",
     """    /// Rustux: whether a line break lies between the end of the last range
    /// and `start`, where there are only bidi controls (the isolates and
    /// embeddings around inline boxes): it is a break at `start`
    pub(crate) fn break_in_bidi_controls_before(&self, start: Utf8CodeUnits, text: &str) -> bool {
        let from = self.last_range_end;
        if from >= start || start.0 as usize > text.len() {
            return false;
        }
        let Some(gap) = text.get(from.0 as usize..start.0 as usize) else {
            return false;
        };
        if !gap
            .chars()
            .all(|c| matches!(c, '\\u{200E}' | '\\u{200F}' | '\\u{202A}'..='\\u{202E}' | '\\u{2066}'..='\\u{2069}'))
        {
            return false;
        }
        // (sorted: only those before start looked at)
        self.linebreaks[self.current_linebreak_offset.min(self.linebreaks.len())..]
            .iter()
            .take_while(|b| **b < start)
            .any(|b| *b >= from)
    }

    pub(crate) fn set_additional_break_at_start(""")
edit(C, 'flow/inline/mod.rs',
     """        if inline_box_state.base.has_content.get() {
            self.propagate_current_nesting_level_white_space_style();
        }""",
     """        if inline_box_state.base.has_content.get() {
            self.current_inline_container_state().has_content.set(true);
            self.propagate_current_nesting_level_white_space_style();
        }""")
edit(C, 'flow/inline/shaping_queue.rs',
     """        let mut break_at_start =
            self.line_breaker.take_additional_break_at_start() == Some(range.start);""",
     """        let mut break_at_start =
            self.line_breaker.take_additional_break_at_start() == Some(range.start);
        if self
            .line_breaker
            .break_in_bidi_controls_before(range.start, self.text)
        {
            break_at_start = true;
        }""")

print("servo patch: done")

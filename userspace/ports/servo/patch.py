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

# stylo: container queries (B1c, 2026-12-17). Servo 0.8 has them off: its
# layout never measures a container (query_container_size is todo!()), so
# every @container rule was left out. Google's results lay their columns
# out only in @container srp (...) rules: without them the results ran
# under the fixed rail at the left. Here a container is taken to be as big
# as the viewport (the page's own container, as Google's "srp", nearly
# is); with layout.css.container-queries.enabled set (sv.rs). A smaller
# container (a card) is wrong by that: its wide rules apply.
C = 'stylo-0.23.0'
edit(C, 'device/servo.rs',
     """impl Device {
    /// Trivially construct a new `Device`.
    pub fn new(""",
     """/// Rustux: the last viewport size seen (Au, width << 32 | height), the
/// size of every query container (container_rule.rs)
pub static RUSTUX_VIEWPORT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn rustux_note_viewport(s: Size2D<f32, CSSPixel>) {
    let w = Au::from_f32_px(s.width).0.max(0) as u64;
    let h = Au::from_f32_px(s.height).0.max(0) as u64;
    RUSTUX_VIEWPORT.store(w << 32 | (h & 0xFFFF_FFFF), std::sync::atomic::Ordering::Relaxed);
}

thread_local! {
    static RUSTUX_CURRENT: std::cell::Cell<u64> = std::cell::Cell::new(0);
}

/// Rustux: the document being styled on this thread: its viewport is the
/// size of its query containers (a page's frames each have their own
/// Device: a hidden 0x0 frame must not make Google's results narrow)
pub fn rustux_set_current(d: &Device) {
    let s = d.au_viewport_size();
    let v = (s.width.0.max(0) as u64) << 32 | (s.height.0.max(0) as u64 & 0xFFFF_FFFF);
    RUSTUX_CURRENT.with(|c| c.set(v));
}

/// Rustux: a query container's size: the viewport's (Servo's layout does
/// not measure containers); none for an element not displayed
pub fn rustux_container_size(display: &crate::values::computed::Display) -> UntypedSize2D<Option<Au>> {
    if *display == crate::values::computed::Display::None {
        return UntypedSize2D::new(None, None);
    }
    // the document being styled (its Device, set by rustux_set_current);
    // else the last viewport seen
    let mut v = RUSTUX_CURRENT.with(|c| c.get());
    if v == 0 {
        v = RUSTUX_VIEWPORT.load(std::sync::atomic::Ordering::Relaxed);
    }
    if v == 0 {
        return UntypedSize2D::new(None, None);
    }
    UntypedSize2D::new(Some(Au((v >> 32) as i32)), Some(Au((v & 0xFFFF_FFFF) as i32)))
}

impl Device {
    /// Trivially construct a new `Device`.
    pub fn new(""")
edit(C, 'device/servo.rs',
     """        media_data: MediaData,
    ) -> Device {
        let root_style = RwLock::new(Arc::clone(&default_values));""",
     """        media_data: MediaData,
    ) -> Device {
        rustux_note_viewport(media_data.viewport_size);
        let root_style = RwLock::new(Arc::clone(&default_values));""")
edit(C, 'device/servo.rs',
     """    pub fn set_viewport_size(&mut self, viewport_size: Size2D<f32, CSSPixel>) {
        self.extra.media_data.viewport_size = viewport_size;""",
     """    pub fn set_viewport_size(&mut self, viewport_size: Size2D<f32, CSSPixel>) {
        rustux_note_viewport(viewport_size);
        self.extra.media_data.viewport_size = viewport_size;""")
edit(C, 'stylesheets/container_rule.rs',
     """        let size = potential_container.query_container_size(box_style.get_display());""",
     """        #[cfg(feature = "servo")]
        let size = crate::device::servo::rustux_container_size(box_style.get_display());
        #[cfg(not(feature = "servo"))]
        let size = potential_container.query_container_size(box_style.get_display());""")
edit(C, 'stylesheets/container_rule.rs',
     """        let result = self.find_container(element, originating_element_style);""",
     """        #[cfg(feature = "servo")]
        crate::device::servo::rustux_set_current(stylist.device());
        let result = self.find_container(element, originating_element_style);""")
edit(C, 'values/computed/mod.rs',
     """    pub fn get_container_size_query(&self) -> ContainerSizeQueryResult {""",
     """    pub fn get_container_size_query(&self) -> ContainerSizeQueryResult {
        #[cfg(feature = "servo")]
        crate::device::servo::rustux_set_current(self.device());""")
# (the @container rule itself is parsed for Gecko only)
edit(C, 'stylesheets/rule_parser.rs',
     """            "container" if cfg!(feature = "gecko") => Self::Container,""",
     """            "container" => Self::Container,""")
# (and the container shorthand, which Google's results use for theirs:
# .srp { container: srp / inline-size }; Gecko's only, behind the same
# preference here)
edit(C, 'properties/shorthands.toml',
     """[container]
engine = "gecko"
sub_properties""",
     """[container]
servo_pref = "layout.css.container-queries.enabled"
sub_properties""")
edit(C, 'properties/shorthands.rs',
     """#[cfg(feature = "gecko")]
pub mod container {""",
     """pub mod container {""")
# (and the container query lengths, cqw, cqh, cqi, cqb, cqmin, cqmax:
# Google's results size their columns with 100cqi)
for u, v in [('cqw', 'Cqw'), ('cqh', 'Cqh'), ('cqi', 'Cqi'), ('cqb', 'Cqb'), ('cqmin', 'Cqmin'), ('cqmax', 'Cqmax')]:
    edit(C, 'values/specified/length.rs',
         '            "%s" if !in_page_rule && cfg!(feature = "gecko") => Self::%s,' % (u, v),
         '            "%s" if !in_page_rule => Self::%s,' % (u, v))
edit(C, 'stylesheets/container_rule.rs',
     """        let size = e.query_container_size(box_style.get_display());""",
     """        #[cfg(feature = "servo")]
        let size = crate::device::servo::rustux_container_size(box_style.get_display());
        #[cfg(not(feature = "servo"))]
        let size = e.query_container_size(box_style.get_display());""")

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

# servo-script (2026-12-17, B2): a media element's readyState follows the
# player: PlaybackState::Buffering (the player has no data for the current
# place: an MSE page has not appended it yet) lowers it to
# HAVE_CURRENT_DATA, firing 'waiting'; Playing or Paused raise it again,
# firing 'canplay' and, if playing, 'playing'. Servo kept HAVE_ENOUGH_DATA
# from the first data on, and fired 'waiting' only with an error (a
# condition the wrong way round), so YouTube's player, waiting for those
# events after a seek, took the wait for a stall and made a new player.
C = 'servo-script-0.8.0'
M = 'dom/html/embedded_content/htmlmediaelement.rs'
edit(C, M,
     """                    !self.ended_playback(LoopCondition::Included) &&
                    !self.error.get().is_none() &&""",
     """                    !self.ended_playback(LoopCondition::Included) &&
                    self.error.get().is_none() &&""")
edit(C, M,
     """            PlaybackState::Paused => {
                media_session_playback_state = MediaSessionPlaybackState::Paused;
                if self.ready_state.get() == ReadyState::HaveMetadata {""",
     """            PlaybackState::Paused => {
                media_session_playback_state = MediaSessionPlaybackState::Paused;
                if self.ready_state.get() == ReadyState::HaveMetadata ||
                    self.ready_state.get() == ReadyState::HaveCurrentData
                {""")
edit(C, M,
     """            PlaybackState::Playing => {
                media_session_playback_state = MediaSessionPlaybackState::Playing;
                if self.ready_state.get() == ReadyState::HaveMetadata {""",
     """            PlaybackState::Playing => {
                media_session_playback_state = MediaSessionPlaybackState::Playing;
                if self.ready_state.get() == ReadyState::HaveMetadata ||
                    self.ready_state.get() == ReadyState::HaveCurrentData
                {""")
edit(C, M,
     """            PlaybackState::Buffering => {
                // Do not send the media session playback state change event
                // in this case as a None_ state is expected to clean up the
                // session.
                return;""",
     """            PlaybackState::Buffering => {
                // (Rustux) no data for the current place: HAVE_CURRENT_DATA
                if self.ready_state.get() >= ReadyState::HaveFutureData {
                    self.change_ready_state(cx, ReadyState::HaveCurrentData);
                }
                // Do not send the media session playback state change event
                // in this case as a None_ state is expected to clean up the
                // session.
                return;""")

# servo-net (2026-12-17, B2): the cookies written now and then (at most
# every 15 s, while there are requests), not only as Servo shuts down: a
# browser killed (a restart before B2 closed the windows, a crash) lost
# every cookie set since it started, and YouTube showed its user signed
# out. Written beside and renamed over, so a kill mid-write keeps the old.
C = 'servo-net-0.8.0'
R = 'resource_thread.rs'
edit(C, R,
     """        let mut selector = rx_set.selector();

        loop {""",
     """        let mut selector = rx_set.selector();
        let mut last_cookie_save = std::time::Instant::now();

        loop {""")
edit(C, R,
     """                            if !self.process_msg(msg, group, Arc::clone(&protocols)) {
                                return;
                            }""",
     """                            if !self.process_msg(msg, group, Arc::clone(&protocols)) {
                                return;
                            }
                            if id == public_id &&
                                last_cookie_save.elapsed() >= std::time::Duration::from_secs(15)
                            {
                                last_cookie_save = std::time::Instant::now();
                                if let Some(dir) = self.config_dir.as_deref().filter(|d| d.is_dir()) {
                                    let jar = public_http_state.cookie_jar.read();
                                    servo_base::write_json_to_file(&*jar, dir, "cookie_jar.json.new");
                                    drop(jar);
                                    let _ = std::fs::rename(
                                        dir.join("cookie_jar.json.new"),
                                        dir.join("cookie_jar.json"),
                                    );
                                }
                            }""")

C = 'servo-script-0.8.0'
# servo-script (2026-12-22, G2): a frame's page gets the WebView's user
# scripts and style sheets (UserContentManager) as the top page does. The
# script thread makes a frame's first pipeline itself (an iframe's src
# included, not only about:blank) and gave it no UserContentManager, so no
# frame ever ran the browser's scripts: the tab's Mute did not reach a
# frame's audio (the frame never had mute.js), and a frame's errors were
# not recorded with their stacks. The constellation, which makes a frame's
# later pipelines, already gives the WebView's. The frame's is found as the
# manager whose scripts its parent window has.
edit(C, 'dom/window/window.rs',
     """    pub(crate) fn userscripts(&self) -> &[UserScript] {
        &self.user_scripts
    }""",
     """    pub(crate) fn userscripts(&self) -> &[UserScript] {
        &self.user_scripts
    }

    /// (Rustux) The list itself, shared with its UserContentManager's
    pub(crate) fn userscripts_list(&self) -> &Rc<Vec<UserScript>> {
        &self.user_scripts
    }""")
edit(C, 'event_loop/script_thread.rs',
     """    pub(crate) fn spawn_pipeline(&self, cx: &mut JSContext, new_pipeline_info: NewPipelineInfo) {""",
     """    /// (Rustux) The UserContentManager whose scripts a window has
    pub(crate) fn user_content_manager_of(&self, window: &Window) -> Option<UserContentManagerId> {
        self.user_contents_for_manager_id
            .borrow()
            .iter()
            .find(|(_, contents)| Rc::ptr_eq(&contents.user_scripts, window.userscripts_list()))
            .map(|(id, _)| *id)
    }

    pub(crate) fn spawn_pipeline(&self, cx: &mut JSContext, new_pipeline_info: NewPipelineInfo) {""")
edit(C, 'dom/html/embedded_content/htmliframeelement.rs',
     """                    user_content_manager_id: None,""",
     """                    user_content_manager_id: with_script_thread(|script_thread| {
                        script_thread.user_content_manager_of(&window)
                    }),""")

C = 'servo-script-0.8.0'
# servo-script (2026-12-17, B2): a textarea's rows are lines, not ems (the
# textarea's effective height: rows x line-height). Google's search box
# (rows="1", line-height 22px, 16px font) was 16px tall: its words fell
# 6px below it, cut off at the bottom by its overflow and fading mask.
edit(C, 'dom/element/element.rs',
     """                let value = specified::NoCalcLength::from_em(rows as CSSFloat);""",
     """                let value = specified::NoCalcLength::new(specified::LengthUnit::Lh, rows as CSSFloat);""")

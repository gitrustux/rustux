// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The widgets: an immediate-mode UI. The program describes its window
//! every frame (`ui.button("OK")` draws the button and says whether it was
//! clicked); the toolkit keeps the state that must outlive a frame (text
//! being edited, scroll positions, open tree nodes, the open menu), the
//! focus, and the layout (columns and rows).
//!
//! Keyboard: Tab and Shift+Tab move the focus; Enter or Space presses the
//! focused button; arrows move in lists, trees and tabs; F10 opens the
//! menu bar, Esc closes menus and dialogs. Everything works with the
//! mouse too. Sizes are in units that the scale (1x, 2x) multiplies.

use crate::gfx::{Canvas, Color, Face, Rect};
use std::collections::{HashMap, HashSet};

pub type Id = u64;

/// A colour theme (2026-11-25): the semantic tokens of a theme file,
/// `/usr/share/rustica/themes/NAME.theme` (Rustica, Dracula, Forest,
/// Arctic, Sakura) or a user's own `~/.config/rustica/themes/NAME.theme`,
/// `key=#RRGGBB` lines. Every program draws from these; the compositor
/// reads the same files (compositor.c, themefile.h) and sends a window the
/// theme's colours when it changes (`RX_WINDOW_EV_APPEARANCE`), and the
/// console takes the ANSI colours (`theme --console`).
///
/// Field names and their tokens: background `bg`, surface `surface`,
/// surface_hi `surface-raised`, surface_hover `surface-hover`, border
/// `border`, text `text`, dim `text-muted`, accent `primary`, accent_hover
/// `primary-hover`, secondary `accent`, selection `selection`, good
/// `success`, warning `warning`, danger `danger`, info `info`, taskbar
/// `taskbar`, ansi `ansi0`-`ansi15`. accent_text (text on the primary
/// colour) and highlight (the keyboard focus, primary-hover) are worked out.
#[derive(Clone, Copy)]
pub struct Theme {
    /// Its id: the file's name without .theme
    pub name: &'static str,
    /// What people see (name= in the file)
    pub label: &'static str,
    pub background: Color,
    pub surface: Color,
    pub surface_hi: Color,
    pub surface_hover: Color,
    pub text: Color,
    pub dim: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_text: Color,
    pub selection: Color,
    pub border: Color,
    pub danger: Color,
    pub good: Color,
    pub warning: Color,
    pub info: Color,
    /// The panel
    pub taskbar: Color,
    /// The keyboard focus and other highlights
    pub highlight: Color,
    /// The theme's second colour (its `accent` token: Rustica's fox red)
    pub secondary: Color,
    /// The 16 ANSI colours for terminals (normal, then bright)
    pub ansi: [Color; 16],
    /// The fox (the menu button, FoxDen's icon), from its top-left to its
    /// bottom-right: `fox` and `fox-end` (the same colour: no gradient)
    /// (2026-12-02: the fox follows the theme)
    pub fox: Color,
    pub fox_end: Color,
}

/// The tokens of a theme file, in their order
pub const TOKENS: [&str; 18] = [
    "bg", "surface", "surface-raised", "surface-hover", "border", "text", "text-muted", "primary", "primary-hover",
    "accent", "selection", "success", "warning", "danger", "info", "taskbar", "fox", "fox-end",
];

/// Rustica, the default (also built in, should its file be missing)
pub const RUSTICA: Theme = Theme {
    name: "rustica",
    label: "Rustica",
    background: 0x101010,
    surface: 0x202024,
    surface_hi: 0x2B292B,
    surface_hover: 0x383438,
    text: 0xFFFFFF,
    dim: 0x858585,
    accent: 0xFF6500,
    accent_hover: 0xFF812B,
    accent_text: 0xFFFFFF,
    selection: 0x57230F,
    border: 0x49302A,
    danger: 0xFF3333,
    good: 0x55C878,
    warning: 0xFFB347,
    info: 0x65BDEB,
    taskbar: 0x151416,
    highlight: 0xFF812B,
    secondary: 0xD71920,
    ansi: [
        0x2B292B, 0xFF3333, 0x55C878, 0xFFB347, 0x65BDEB, 0xD96BA0, 0x5FC4C4, 0xE8E2DC, //
        0x858585, 0xFF5A5F, 0x8BE0A4, 0xFFD08A, 0x8FD3F5, 0xF08CC0, 0x8AE0E0, 0xFFFFFF,
    ],
    fox: 0xFF6500,
    fox_end: 0xFF6500,
};

/// Dracula (built in too: the server console's default)
pub const DRACULA: Theme = Theme {
    name: "dracula",
    label: "Dracula",
    background: 0x282A36,
    surface: 0x343746,
    surface_hi: 0x44475A,
    surface_hover: 0x50546A,
    text: 0xF8F8F2,
    dim: 0xA6A9B8,
    accent: 0xBD93F9,
    accent_hover: 0xD0ADFF,
    accent_text: 0x282A36,
    selection: 0x51416F,
    border: 0x6272A4,
    danger: 0xFF5555,
    good: 0x50FA7B,
    warning: 0xF1FA8C,
    info: 0x8BE9FD,
    taskbar: 0x21232E,
    highlight: 0xD0ADFF,
    secondary: 0xFF79C6,
    ansi: [
        0x21222C, 0xFF5555, 0x50FA7B, 0xF1FA8C, 0xBD93F9, 0xFF79C6, 0x8BE9FD, 0xF8F8F2, //
        0x6272A4, 0xFF6E6E, 0x69FF94, 0xFFFFA5, 0xD6ACFF, 0xFF92DF, 0xA4FFFF, 0xFFFFFF,
    ],
    fox: 0xBD93F9,
    fox_end: 0xFF79C6,
};

/// BlackFox, the default since 2026-12-02 (also built in): Dracula's text
/// and purple accent on off-black windows (neutral greys since 2026-12-22,
/// docs/DESIGN.md); its fox from magenta to cyan as the wallpaper's
pub const BLACKFOX: Theme = Theme {
    name: "blackfox",
    label: "BlackFox",
    background: 0x1B1B1F,
    surface: 0x242428,
    surface_hi: 0x2D2D32,
    surface_hover: 0x37373D,
    text: 0xF8F8F2,
    dim: 0xA3A3AD,
    accent: 0xBD93F9,
    accent_hover: 0xD0ADFF,
    accent_text: 0x1B1B1F,
    selection: 0x3D2C63,
    border: 0x3A3A41,
    danger: 0xFF5555,
    good: 0x50FA7B,
    warning: 0xF1FA8C,
    info: 0x8BE9FD,
    taskbar: 0x131316,
    highlight: 0xD0ADFF,
    secondary: 0xFF79C6,
    ansi: [
        0x242428, 0xFF5555, 0x50FA7B, 0xF1FA8C, 0xBD93F9, 0xFF79C6, 0x8BE9FD, 0xF8F8F2, //
        0x6E6A86, 0xFF6E6E, 0x69FF94, 0xFFFFA5, 0xD6ACFF, 0xFF92DF, 0xA4FFFF, 0xFFFFFF,
    ],
    fox: 0xE040FB,
    fox_end: 0x29B6F6,
};

/// The built-in themes (their files are the ones used; these if missing)
pub const THEMES: [Theme; 3] = [BLACKFOX, RUSTICA, DRACULA];

/// The system's themes, in the order Settings shows them
/// (BlackFox, the default, first: 2026-12-02)
pub const SYSTEM_THEMES: [&str; 6] = ["blackfox", "rustica", "dracula", "forest", "arctic", "sakura"];

/// Where the system's theme files are
pub const THEME_DIR: &str = "/usr/share/rustica/themes";

/// a and b mixed (k of b)
pub fn mix(a: Color, b: Color, k: f32) -> Color {
    let ch = |s: u32| -> u32 {
        let (x, y) = ((a >> s & 255) as f32, (b >> s & 255) as f32);
        ((x + (y - x) * k).round() as u32).min(255) << s
    };
    ch(16) | ch(8) | ch(0)
}

/// Relative luminance (WCAG)
pub fn luminance(c: Color) -> f32 {
    let f = |s: u32| {
        let v = (c >> s & 255) as f32 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(16) + 0.7152 * f(8) + 0.0722 * f(0)
}

/// The contrast ratio of two colours (1 to 21)
pub fn contrast(a: Color, b: Color) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// A name a theme may have: lower-case letters, digits and -
pub fn valid_theme_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 15 && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn leak(s: &str) -> &'static str {
    // Theme names are few; each distinct one is kept once
    static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut v = NAMES.lock().unwrap();
    if let Some(n) = v.iter().find(|n| **n == s) {
        return n;
    }
    let n: &'static str = Box::leak(s.to_string().into_boxed_str());
    v.push(n);
    n
}

fn hex(v: &str) -> Option<Color> {
    let v = v.trim().trim_start_matches('#');
    if v.len() != 6 {
        return None;
    }
    u32::from_str_radix(v, 16).ok()
}

impl Theme {
    /// A token's colour
    pub fn get(&self, token: &str) -> Option<Color> {
        Some(match token {
            "bg" => self.background,
            "surface" => self.surface,
            "surface-raised" => self.surface_hi,
            "surface-hover" => self.surface_hover,
            "border" => self.border,
            "text" => self.text,
            "text-muted" => self.dim,
            "primary" => self.accent,
            "primary-hover" => self.accent_hover,
            "accent" => self.secondary,
            "selection" => self.selection,
            "success" => self.good,
            "warning" => self.warning,
            "danger" => self.danger,
            "info" => self.info,
            "taskbar" => self.taskbar,
            "fox" => self.fox,
            "fox-end" => self.fox_end,
            _ => {
                let i: usize = token.strip_prefix("ansi")?.parse().ok()?;
                *self.ansi.get(i)?
            }
        })
    }

    /// Set a token's colour (unknown tokens are ignored); what follows from
    /// it is worked out again
    pub fn set(&mut self, token: &str, c: Color) {
        match token {
            "bg" => self.background = c,
            "surface" => self.surface = c,
            "surface-raised" => self.surface_hi = c,
            "surface-hover" => self.surface_hover = c,
            "border" => self.border = c,
            "text" => self.text = c,
            "text-muted" => self.dim = c,
            "primary" => self.accent = c,
            "primary-hover" => self.accent_hover = c,
            "accent" => self.secondary = c,
            "selection" => self.selection = c,
            "success" => self.good = c,
            "warning" => self.warning = c,
            "danger" => self.danger = c,
            "info" => self.info = c,
            "taskbar" => self.taskbar = c,
            "fox" => self.fox = c,
            "fox-end" => self.fox_end = c,
            _ => {
                if let Some(i) = token.strip_prefix("ansi").and_then(|n| n.parse::<usize>().ok()) {
                    if i < 16 {
                        self.ansi[i] = c;
                    }
                }
            }
        }
        self.derive();
    }

    /// What is worked out from the tokens: the text on the primary colour
    /// (white where it reads well enough, else the background) and the
    /// keyboard focus
    fn derive(&mut self) {
        self.accent_text = if contrast(0xFFFFFF, self.accent) >= 2.9 { 0xFFFFFF } else { self.background };
        self.highlight = self.accent_hover;
    }

    /// A theme from a file's text (`key=#RRGGBB`, `name=`); tokens it does
    /// not have come from Rustica
    pub fn parse(name: &str, text: &str) -> Theme {
        let mut t = RUSTICA;
        t.name = leak(name);
        t.label = t.name;
        let (mut fox, mut fox_end) = (false, false);
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let k = k.trim();
            if k == "name" {
                let v = v.trim();
                if !v.is_empty() {
                    t.label = leak(&v.chars().take(32).collect::<String>());
                }
            } else if let Some(c) = hex(v) {
                t.set(k, c);
                fox |= k == "fox";
                fox_end |= k == "fox-end";
            }
        }
        // A theme from before the fox had colours (a user's own): its
        // primary colour, in one
        if !fox {
            t.fox = t.accent;
        }
        if !fox_end {
            t.fox_end = t.fox;
        }
        t.derive();
        t
    }

    /// The theme as a file's text
    pub fn to_text(&self) -> String {
        let mut s = format!("name={}\n", self.label);
        for k in TOKENS {
            s += &format!("{k}=#{:06X}\n", self.get(k).unwrap_or(0));
        }
        for (i, c) in self.ansi.iter().enumerate() {
            s += &format!("ansi{i}=#{c:06X}\n");
        }
        s
    }
}

/// Where mods are (0.2.62, P1, docs/MODS.md): /mods/ID/, a folder for each
/// slot it fills (themes/, wallpapers/)
pub const MODS_DIR: &str = "/mods";

/// The files in every installed mod's folder for a slot (`themes`,
/// `wallpapers`) whose names end in one of `exts`: (mod ID, file), by ID
/// then name
pub fn mod_files(slot_dir: &str, exts: &[&str]) -> Vec<(String, std::path::PathBuf)> {
    let mut out = Vec::new();
    let Ok(mods) = std::fs::read_dir(MODS_DIR) else { return out };
    let mut ids: Vec<String> = mods.flatten().filter_map(|e| e.file_name().to_str().map(str::to_string)).filter(|n| !n.starts_with('.')).collect();
    ids.sort();
    for id in ids {
        let Ok(files) = std::fs::read_dir(std::path::Path::new(MODS_DIR).join(&id).join(slot_dir)) else { continue };
        let mut f: Vec<std::path::PathBuf> = files
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| exts.iter().any(|x| n.to_ascii_lowercase().ends_with(x))))
            .collect();
        f.sort();
        out.extend(f.into_iter().map(|p| (id.clone(), p)));
    }
    out
}

/// The themes installed mods bring: (theme name, file)
fn mod_themes() -> Vec<(String, std::path::PathBuf)> {
    mod_files("themes", &[".theme"])
        .into_iter()
        .filter_map(|(_, p)| Some((p.file_stem()?.to_str()?.to_string(), p.clone())))
        .filter(|(n, _)| valid_theme_name(n))
        .collect()
}

/// The user's own themes' folder
pub fn user_theme_dir() -> Option<std::path::PathBuf> {
    std::env::var("HOME").ok().map(|h| std::path::Path::new(&h).join(".config/rustica/themes"))
}

/// The theme of that name: the user's own, then the system's, then a
/// mod's, then a built-in one (BlackFox for an unknown name)
pub fn theme_named(name: &str) -> Theme {
    let name = name.trim();
    if valid_theme_name(name) {
        let mut files = Vec::new();
        if let Some(d) = user_theme_dir() {
            files.push(d.join(format!("{name}.theme")));
        }
        files.push(std::path::Path::new(THEME_DIR).join(format!("{name}.theme")));
        files.extend(mod_themes().into_iter().filter(|(n, _)| n == name).map(|(_, p)| p));
        for f in files {
            if let Ok(text) = std::fs::read_to_string(&f) {
                return Theme::parse(name, &text);
            }
        }
    }
    THEMES.iter().copied().find(|t| t.name == name).unwrap_or(BLACKFOX)
}

/// The theme an appearance event names: its colours as sent, else by name
pub fn theme_from_event(name: &str, colors: &str) -> Theme {
    if colors.contains('=') {
        Theme::parse(name, colors)
    } else {
        theme_named(name)
    }
}

/// The themes there are: (id, label, the user's own), the system's first,
/// then the mods' (0.2.62, P1)
pub fn list_themes() -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    for n in SYSTEM_THEMES {
        let t = theme_named(n);
        out.push((n.to_string(), t.label.to_string(), false));
    }
    for (n, _) in mod_themes() {
        if !out.iter().any(|o| o.0 == n) {
            let t = theme_named(&n);
            out.push((n, t.label.to_string(), false));
        }
    }
    if let Some(d) = user_theme_dir() {
        let mut mine: Vec<String> = std::fs::read_dir(d)
            .map(|r| {
                r.flatten()
                    .filter_map(|e| e.file_name().to_str()?.strip_suffix(".theme").map(str::to_string))
                    .filter(|n| valid_theme_name(n))
                    .collect()
            })
            .unwrap_or_default();
        mine.sort();
        for n in mine {
            if let Some(i) = out.iter().position(|o| o.0 == n) {
                // A user's file of a system theme's name: theirs is used
                out[i].2 = true;
                out[i].1 = theme_named(&n).label.to_string();
            } else {
                let t = theme_named(&n);
                out.push((n, t.label.to_string(), true));
            }
        }
    }
    out
}

/// The theme to draw in: RUSTICA_THEME_COLORS (a theme file's text) with
/// RUSTICA_THEME (its name; appctl sets them for sandboxed apps), else
/// theme= in ~/.config/rustica.conf, else in /etc/rustica/appearance, else
/// BlackFox. Windows then hear of changes from the compositor.
pub fn current_theme() -> Theme {
    if let Ok(t) = std::env::var("RUSTICA_THEME") {
        if let Ok(c) = std::env::var("RUSTICA_THEME_COLORS") {
            return Theme::parse(&t, &c.replace(';', "\n"));
        }
        return theme_named(&t);
    }
    let key = |path: String| -> Option<String> {
        let text = std::fs::read_to_string(path).ok()?;
        text.lines().find_map(|l| l.trim().strip_prefix("theme=").map(|v| v.trim().to_string()))
    };
    let user = std::env::var("HOME").ok().and_then(|h| key(format!("{h}/.config/rustica.conf")));
    theme_named(&user.or_else(|| key("/etc/rustica/appearance".into())).unwrap_or_default())
}

// HID usages
pub mod keys {
    pub const ENTER: u32 = 0x28;
    pub const ESC: u32 = 0x29;
    pub const BACKSPACE: u32 = 0x2A;
    pub const TAB: u32 = 0x2B;
    pub const SPACE: u32 = 0x2C;
    pub const F10: u32 = 0x43;
    pub const HOME: u32 = 0x4A;
    pub const PAGE_UP: u32 = 0x4B;
    pub const DELETE: u32 = 0x4C;
    pub const END: u32 = 0x4D;
    pub const PAGE_DOWN: u32 = 0x4E;
    pub const RIGHT: u32 = 0x4F;
    pub const LEFT: u32 = 0x50;
    pub const DOWN: u32 = 0x51;
    pub const UP: u32 = 0x52;
    pub const KP_ENTER: u32 = 0x58;
    pub const A: u32 = 0x04;
    pub const C: u32 = 0x06;
    pub const V: u32 = 0x19;
    pub const X: u32 = 0x1B;
    pub const Y: u32 = 0x1C;
    pub const Z: u32 = 0x1D;
}

/// Key::mods and Input::mods bits (the left and right keys)
pub const MOD_CTRL: u32 = 0x11;
pub const MOD_SHIFT: u32 = 0x22;
pub const MOD_ALT: u32 = 0x44;

/// Small pictures for table rows
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    None,
    Folder,
    File,
    Image,
    Program,
    Drive,
    Trash,
    /// The trash with something in it
    TrashFull,
    Home,
    /// The power symbol (a ring open at the top, a bar through the gap)
    Power,
    /// The Rustica fox (the menu button; /usr/share/rustica/fox.svg)
    Fox,
    /// A wired network (three linked boxes): connected, or dimmed
    Wired(bool),
    /// Wi-Fi: a dot and three arcs, this many of the four lit (0: not
    /// connected, all dimmed)
    Wireless(u8),
    /// A speaker with 0-3 waves for the volume; muted: a cross instead
    Speaker(u8, bool),
    /// A dot of this colour (0.2.61: FoxLabs' outcomes); in a table, the
    /// row's first cell is written in it too
    Dot(Color),
}

/// The fox's outline and eyes, in a 261x254 box
/// (/usr/share/rustica/fox.svg)
pub const FOX_OUTLINE: [(f32, f32); 12] = [
    (38.0, 0.0), (105.0, 51.0), (156.0, 51.0), (223.0, 0.0), (223.0, 98.0), (261.0, 134.0),
    (181.0, 188.0), (140.0, 254.0), (121.0, 254.0), (80.0, 188.0), (0.0, 134.0), (38.0, 98.0),
];
pub const FOX_EYES: [[(f32, f32); 3]; 2] = [[(76.0, 124.0), (108.0, 129.0), (110.0, 156.0)], [(185.0, 124.0), (153.0, 129.0), (151.0, 156.0)]];
/// The Rustica theme's fox (the brand's orange); every theme has its own
/// since 2026-12-02 (`Theme::fox`, `fox_end`)
pub const FOX_COLOR: Color = 0xFF6500;

/// The fox filled into a square of side sz at x, y
pub fn fox_path(x: f32, y: f32, sz: f32) -> Option<tiny_skia::Path> {
    let k = sz / 261.0;
    let oy = y + (sz - 254.0 * k) / 2.0;
    let mut pb = tiny_skia::PathBuilder::new();
    let mut poly = |pts: &[(f32, f32)]| {
        pb.move_to(x + pts[0].0 * k, oy + pts[0].1 * k);
        for p in &pts[1..] {
            pb.line_to(x + p.0 * k, oy + p.1 * k);
        }
        pb.close();
    };
    poly(&FOX_OUTLINE);
    for e in &FOX_EYES {
        poly(e);
    }
    pb.finish()
}

/// A row of a table: its icon and its cells, one per column
#[derive(Clone, Debug)]
pub struct Row {
    pub icon: Icon,
    pub cells: Vec<String>,
}

/// A column of a table: header, width in units (0: what is left), right-aligned
#[derive(Clone, Copy)]
pub struct Column<'a> {
    pub title: &'a str,
    pub width: f32,
    pub right: bool,
}

/// What happened to a table this frame
#[derive(Default, Debug)]
pub struct TableResponse {
    /// The selection changed
    pub changed: bool,
    /// A row was opened: double-click or Enter
    pub activated: Option<usize>,
    /// The right button went down on a row (it is selected)
    pub context: Option<usize>,
    /// Keys the table did not use while it had the focus (Delete, F2, Ctrl+C...)
    pub keys: Vec<Key>,
    /// The pointer is over the table's rows; the row under it, if any
    pub over: bool,
    pub hover: Option<usize>,
    /// A column's title was clicked (0.2.61: System Monitor sorts by it)
    pub header: Option<usize>,
    /// The button went down beside the rows' names or below the rows: a
    /// selection rectangle, not a drag of the row (0.3.0)
    pub marquee: bool,
}

#[derive(Clone, Debug)]
pub struct Key {
    pub usage: u32,
    pub mods: u32,
    pub text: String,
}

impl Key {
    pub fn ctrl(&self) -> bool {
        self.mods & MOD_CTRL != 0
    }
    pub fn shift(&self) -> bool {
        self.mods & MOD_SHIFT != 0
    }
    pub fn alt(&self) -> bool {
        self.mods & MOD_ALT != 0
    }
    /// Text to insert: printable, not a control character or escape sequence
    fn printable(&self) -> Option<&str> {
        if self.ctrl() || self.text.is_empty() || self.text.chars().any(|c| c.is_control()) {
            None
        } else {
            Some(&self.text)
        }
    }
}

/// What a [`Ui::button_ex`] saw
#[derive(Clone, Copy)]
pub struct ButtonResponse {
    pub clicked: bool,
    pub right_clicked: bool,
    pub rect: Rect,
}

/// What happened since the last frame
#[derive(Default, Clone)]
pub struct Input {
    pub mouse: (f32, f32),
    pub down: bool,
    /// The right button went down (this frame)
    pub right_pressed: bool,
    pub right_held: bool,
    pub pressed: bool,
    pub released: bool,
    pub wheel: f32,
    pub keys: Vec<Key>,
    /// The modifier keys held (MOD_*, as Key::mods; from the last key
    /// event)
    pub mods: u32,
    /// The buttons held (bit 0 left, 1 right, 2 middle, 3 back, 4
    /// forward) and those that went down this frame (2026-12-04: the
    /// browser's middle click and back and forward buttons)
    pub buttons: u32,
    pub buttons_pressed: u32,
}

/// The clipboard, from the window system
pub trait Platform {
    fn clipboard_get(&mut self) -> String;
    fn clipboard_set(&mut self, text: &str);
}

#[derive(Default, Clone)]
struct TextState {
    cursor: usize, // chars
    anchor: usize,
    scroll: f32,
    /// Undo and redo (2026-12-09): the text and cursor before each change
    /// (typing within a second is one change), at most UNDO_MAX
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    last_typed: Option<std::time::Instant>,
}

const UNDO_MAX: usize = 100;

/// The right-click menu of text fields (2026-12-09): its items, in order
const TEXT_MENU: [&str; 7] = ["Undo\tCtrl+Z", "Cut\tCtrl+X", "Copy\tCtrl+C", "Paste\tCtrl+V", "Delete\tDel", "-", "Select all\tCtrl+A"];

#[derive(Clone, Copy, PartialEq)]
enum Dir {
    Column,
    Row,
    /// A row that wraps onto more lines when it runs out of width
    Flow,
}

struct Layout {
    dir: Dir,
    x: f32,
    y: f32,
    width: f32, // a column's width
    start_x: f32,
    start_y: f32,
    max: f32, // a row's height, a column's widest
    /// Where the visible space ends for remaining_height (the window's
    /// bottom, or a scroll area's, in this layout's coordinates)
    bottom: f32,
}

struct OpenMenu {
    menu: usize,
    item: usize,
    rect: Rect,
    items: Vec<String>,
}

pub struct TreeNode {
    pub label: String,
    pub children: Vec<TreeNode>,
}

impl TreeNode {
    pub fn leaf(label: &str) -> TreeNode {
        TreeNode { label: label.into(), children: Vec::new() }
    }
    pub fn branch(label: &str, children: Vec<TreeNode>) -> TreeNode {
        TreeNode { label: label.into(), children }
    }
}

pub struct Ui {
    pub canvas: Canvas,
    pub face: Face,
    pub bold: Face,
    pub theme: Theme,
    pub scale: f32,
    pub input: Input,
    platform: Box<dyn Platform>,
    focus: Option<Id>,
    focus_order: Vec<Id>,
    focus_move: i32,
    keyboard_focus: bool, // show the focus ring (the focus came from the keyboard)
    active: Option<Id>,   // the widget the mouse button went down on
    layouts: Vec<Layout>,
    texts: HashMap<Id, TextState>,
    scrolls: HashMap<Id, f32>,
    heights: HashMap<Id, f32>,
    open_nodes: HashSet<Id>,
    selected_node: HashMap<Id, Id>,
    menu: Option<OpenMenu>,
    menu_was_open: bool,
    /// The window can show pop-ups (rustica_window::Popup): a menu that
    /// does not fit the window is drawn into popup_out instead, and may
    /// reach past the window's edges (2026-12-04)
    pub popups: bool,
    /// After end(): the open menu that left the window, where (in window
    /// coordinates) and its picture, for the host to show as a pop-up
    pub popup_out: Option<(Rect, Canvas)>,
    /// The pop-up menu open (open_popup), if the menu is one
    popup_id: Option<Id>,
    popup_pressed: bool,
    /// The pointer when the pop-up last looked (only a move picks a row)
    popup_mouse: (f32, f32),
    /// Tables that take several rows (set_multi), their rows chosen and
    /// the row a Shift+click extends from (2026-12-09)
    multi_on: HashSet<Id>,
    multi: HashMap<Id, (std::collections::BTreeSet<usize>, usize)>,
    /// A table's selection rectangle (0.3.0): the table, where it started
    /// (x, and y in the rows' own coordinates, scrolled or not), the rows
    /// chosen before (kept with Shift, flipped with Ctrl), whether Ctrl,
    /// whether it is drawn yet (the pointer moved)
    table_marquee: Option<(Id, (f32, f32), std::collections::BTreeSet<usize>, bool, bool)>,
    /// A press on one of several chosen rows: that row alone chosen if it
    /// is let go where it went down (else it was a drag of them all)
    table_pending: Option<(Id, usize, (f32, f32))>,
    /// A list's row right-clicked this frame (list_context)
    list_ctx: Option<(Id, usize)>,
    modal: bool,      // a dialog is up: other widgets get no input
    modal_now: bool,
    consumed: HashSet<usize>, // keys used this frame
    id_stack: Vec<Id>,
    pub redraw: bool, // something wants another frame (e.g. a scroll settled)
    last_click: Option<(Id, usize, std::time::Instant)>, // for double-clicks
    /// Around the window's content, in units (12)
    pub padding: f32,
    /// Start each frame transparent and send the alpha (the desktop role)
    pub transparent: bool,
    /// Tab and Shift+Tab move the focus (true); false leaves them in
    /// input.keys (the browser, while its page has the keys)
    pub tab_moves_focus: bool,
}

fn hash(parent: Id, s: &str) -> Id {
    // FNV-1a
    let mut h: u64 = 0xcbf29ce484222325 ^ parent.wrapping_mul(0x100000001b3);
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn char_byte(s: &str, ci: usize) -> usize {
    s.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(s.len())
}

impl Ui {
    pub fn new(face: Face, bold: Face, scale: f32, platform: Box<dyn Platform>) -> Ui {
        Ui {
            canvas: Canvas::new(1, 1),
            face,
            bold,
            theme: current_theme(),
            scale,
            input: Input::default(),
            platform,
            focus: None,
            focus_order: Vec::new(),
            focus_move: 0,
            keyboard_focus: false,
            active: None,
            layouts: Vec::new(),
            texts: HashMap::new(),
            scrolls: HashMap::new(),
            heights: HashMap::new(),
            open_nodes: HashSet::new(),
            selected_node: HashMap::new(),
            menu: None,
            menu_was_open: false,
            popups: false,
            popup_out: None,
            popup_id: None,
            popup_pressed: false,
            popup_mouse: (-1.0, -1.0),
            multi_on: HashSet::new(),
            multi: HashMap::new(),
            table_marquee: None,
            table_pending: None,
            list_ctx: None,
            modal: false,
            modal_now: false,
            consumed: HashSet::new(),
            id_stack: vec![0],
            redraw: false,
            last_click: None,
            padding: 12.0,
            transparent: false,
            tab_moves_focus: true,
        }
    }

    // ---- units ----

    pub fn u(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }
    pub fn font_px(&self) -> f32 {
        15.0 * self.scale
    }
    pub fn line_h(&self) -> f32 {
        (self.face.line(self.font_px()).2).ceil()
    }
    pub fn row_h(&self) -> f32 {
        self.line_h() + self.u(12.0)
    }

    pub fn id(&self, s: &str) -> Id {
        hash(*self.id_stack.last().unwrap(), s)
    }

    pub fn push_id(&mut self, s: &str) {
        let id = self.id(s);
        self.id_stack.push(id);
    }
    pub fn pop_id(&mut self) {
        self.id_stack.pop();
    }

    // ---- frames ----

    /// Start a frame on a canvas of w x h pixels
    pub fn begin(&mut self, w: u32, h: u32) {
        if self.canvas.pixmap.width() != w || self.canvas.pixmap.height() != h {
            self.canvas = Canvas::new(w, h);
        }
        if self.transparent {
            self.canvas.pixmap.fill(tiny_skia::Color::TRANSPARENT);
        } else {
            self.canvas.clear(self.theme.background);
        }
        self.focus_order.clear();
        self.list_ctx = None;
        self.consumed.clear();
        self.modal = self.modal_now;
        self.modal_now = false;
        self.menu_was_open = self.menu.is_some();
        self.redraw = false;
        // Tab and Shift+Tab: move the focus (in end, once the order is known)
        for (i, k) in self.input.keys.iter().enumerate() {
            if k.usage == keys::TAB && !k.ctrl() && !self.menu_was_open && self.tab_moves_focus {
                self.focus_move += if k.shift() { -1 } else { 1 };
                self.consumed.insert(i);
            }
        }
        if self.input.pressed {
            self.keyboard_focus = false;
        }
        let pad = self.u(self.padding);
        self.layouts.clear();
        self.layouts.push(Layout {
            dir: Dir::Column,
            x: pad,
            y: pad,
            width: w as f32 - 2.0 * pad,
            start_x: pad,
            start_y: pad,
            max: 0.0,
            bottom: h as f32,
        });
    }

    /// Finish the frame: the menu's drop-down on top, then the focus moves
    pub fn end(&mut self) {
        self.popup_out = None;
        if let Some(m) = &self.menu {
            let mut rect = m.rect;
            let items = m.items.clone();
            let sel = m.item;
            let s = self.scale;
            let th = self.theme;
            // A menu that leaves the window is a pop-up when the window
            // can have one: drawn into its own picture, square cornered
            let (cw, ch) = (self.canvas.width(), self.canvas.height());
            let out = self.popups && (rect.x < 0.0 || rect.y < 0.0 || rect.right() > cw + 0.5 || rect.bottom() > ch + 0.5);
            let mut main = None;
            if out {
                let r = Rect::new(rect.x.floor(), rect.y.floor(), rect.w.ceil(), rect.h.ceil());
                main = Some((r, std::mem::replace(&mut self.canvas, Canvas::new(r.w as u32, r.h as u32))));
                rect = Rect::new(0.0, 0.0, r.w, r.h);
                self.canvas.clear(th.surface);
                self.canvas.fill_rect(Rect::new(0.0, 0.0, r.w, 1.0), th.border);
                self.canvas.fill_rect(Rect::new(0.0, r.h - 1.0, r.w, 1.0), th.border);
                self.canvas.fill_rect(Rect::new(0.0, 0.0, 1.0, r.h), th.border);
                self.canvas.fill_rect(Rect::new(r.w - 1.0, 0.0, 1.0, r.h), th.border);
            } else {
                self.canvas.fill_rounded(Rect::new(rect.x + 3.0 * s, rect.y + 3.0 * s, rect.w, rect.h), 6.0 * s, 0x16171F);
                self.canvas.fill_rounded(rect, 6.0 * s, th.surface);
                self.canvas.stroke_rounded(rect, 6.0 * s, 1.0, th.border);
            }
            let rows = self.menu_rows(&items);
            for (i, it) in items.iter().enumerate() {
                let (ry, rh) = rows[i];
                let r = Rect::new(rect.x + 4.0 * s, rect.y + 4.0 * s + ry, rect.w - 8.0 * s, rh);
                if it == "-" {
                    self.canvas.fill_rect(Rect::new(r.x + 6.0 * s, (r.y + r.h / 2.0).round(), r.w - 12.0 * s, 1.0), th.border);
                    continue;
                }
                // "\u{2}LABEL": shown dimmed, not chosen; "LABEL\tKEYS":
                // the keys at the right, dimmed (2026-12-04)
                let off = it.starts_with('\u{2}');
                let text = it.trim_start_matches('\u{2}');
                let (label, keys_) = text.split_once('\t').unwrap_or((text, ""));
                if i == sel && !off {
                    self.canvas.fill_rounded(r, 4.0 * s, th.accent);
                }
                let c = if off { mix(th.dim, th.surface, 0.4) } else if i == sel { th.accent_text } else { th.text };
                let px = self.font_px();
                self.draw_text(false, r.x + 10.0 * s, r.y + self.u(6.0), label, px, c);
                if !keys_.is_empty() {
                    let kw = self.face.width(keys_, px * 0.9);
                    let kc = if i == sel && !off { th.accent_text } else { th.dim };
                    self.draw_text(false, r.right() - 10.0 * s - kw, r.y + self.u(7.0), keys_, px * 0.9, kc);
                }
            }
            if let Some((r, canvas)) = main {
                let pic = std::mem::replace(&mut self.canvas, canvas);
                self.popup_out = Some((r, pic));
            }
        }
        if self.focus_move != 0 && !self.focus_order.is_empty() {
            let n = self.focus_order.len() as i32;
            let cur = self.focus.and_then(|f| self.focus_order.iter().position(|&x| x == f));
            let next = match cur {
                Some(i) => (i as i32 + self.focus_move).rem_euclid(n),
                None => {
                    if self.focus_move > 0 {
                        0
                    } else {
                        n - 1
                    }
                }
            };
            self.focus = Some(self.focus_order[next as usize]);
            self.keyboard_focus = true;
            self.redraw = true;
        }
        self.focus_move = 0;
        if !self.input.down {
            self.active = None;
        }
        self.input.pressed = false;
        self.input.right_pressed = false;
        self.input.buttons_pressed = 0;
        self.input.released = false;
        self.input.wheel = 0.0;
        self.input.keys.clear();
    }

    fn draw_text(&mut self, bold: bool, x: f32, y: f32, text: &str, px: f32, c: Color) -> f32 {
        let f = if bold { &mut self.bold } else { &mut self.face };
        let tw = self.canvas.text(f, x, y, text, px, c);
        // The overflow check (RX_UI_CHECK=overflow, G4 2026-12-22): text
        // that starts inside the current layout's column or row and runs
        // past its right edge, or past the window's; text cut on purpose
        // (inside a clip: lists, editors, the browser's page) is not
        if overflow_check() && !self.canvas.clipped() && !text.trim().is_empty() {
            let edge = self.layouts.last().map(|l| l.start_x + l.width).unwrap_or(f32::MAX).min(self.canvas.width());
            let start = self.layouts.last().map(|l| l.start_x).unwrap_or(0.0);
            if x >= start - 0.5 && x < edge && x + tw > edge + 1.0 {
                overflow(&format!("text \"{}\" at x {:.0}-{:.0} past its edge {:.0} by {:.0} px", text.chars().take(60).collect::<String>(), x, x + tw, edge, x + tw - edge));
            }
        }
        tw
    }

    // ---- input helpers ----

    fn blocked(&self) -> bool {
        self.modal || self.menu_was_open
    }

    pub fn hover(&self, r: Rect) -> bool {
        !self.blocked() && r.contains(self.input.mouse.0, self.input.mouse.1)
    }

    /// Keys for the focused widget id (not yet used), consumed
    fn keys_for(&mut self, id: Id) -> Vec<Key> {
        if self.focus != Some(id) || self.blocked() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (i, k) in self.input.keys.iter().enumerate() {
            if !self.consumed.contains(&i) {
                out.push(k.clone());
                self.consumed.insert(i);
            }
        }
        out
    }

    /// A focusable widget: Some(true) if it has the focus
    fn focusable(&mut self, id: Id, r: Rect) -> bool {
        self.focus_order.push(id);
        if self.input.pressed && self.hover(r) {
            self.focus = Some(id);
            self.active = Some(id);
        }
        self.focus == Some(id)
    }

    fn focus_ring(&mut self, r: Rect, focused: bool) {
        if focused && self.keyboard_focus {
            let s = self.scale;
            self.canvas.stroke_rounded(Rect::new(r.x - 2.0 * s, r.y - 2.0 * s, r.w + 4.0 * s, r.h + 4.0 * s), 7.0 * s, 2.0 * s, self.theme.highlight);
        }
    }

    // ---- layout ----

    /// The width left in the current column (or row)
    pub fn available_width(&self) -> f32 {
        let l = self.layouts.last().unwrap();
        match l.dir {
            Dir::Column => l.width,
            Dir::Row | Dir::Flow => l.width - (l.x - l.start_x),
        }
    }

    /// Room for a widget of w x h (w 0: the whole width)
    pub fn alloc(&mut self, w: f32, h: f32) -> Rect {
        let gap = self.u(8.0);
        let l = self.layouts.last_mut().unwrap();
        match l.dir {
            Dir::Column => {
                let w = if w <= 0.0 { l.width } else { w };
                let r = Rect::new(l.x, l.y, w, h);
                l.y += h + gap;
                l.max = l.max.max(w);
                r
            }
            Dir::Row => {
                let w = if w <= 0.0 { (l.width - (l.x - l.start_x)).max(0.0) } else { w };
                let r = Rect::new(l.x, l.y, w, h);
                l.x += w + gap;
                l.max = l.max.max(h);
                r
            }
            Dir::Flow => {
                // On the next line when it does not fit (and is not first)
                if w > 0.0 && l.x > l.start_x && l.x - l.start_x + w > l.width {
                    l.x = l.start_x;
                    l.y += l.max + gap;
                    l.max = 0.0;
                }
                let w = if w <= 0.0 { (l.width - (l.x - l.start_x)).max(0.0) } else { w.min(l.width) };
                let r = Rect::new(l.x, l.y, w, h);
                l.x += w + gap;
                l.max = l.max.max(h);
                r
            }
        }
    }

    /// Widgets side by side
    pub fn row<R>(&mut self, f: impl FnOnce(&mut Ui) -> R) -> R {
        let (x, y, width) = {
            let l = self.layouts.last().unwrap();
            (l.x, l.y, self.available_width())
        };
        let bottom = self.layouts.last().unwrap().bottom;
        self.layouts.push(Layout { dir: Dir::Row, x, y, width, start_x: x, start_y: y, max: 0.0, bottom });
        let r = f(self);
        let l = self.layouts.pop().unwrap();
        self.alloc(l.x - l.start_x - self.u(8.0), l.max);
        r
    }

    /// Widgets side by side, on more lines if they need the room
    /// (2026-12-21, D2: the menu's buttons were cut off at its edge)
    pub fn wrap_row<R>(&mut self, f: impl FnOnce(&mut Ui) -> R) -> R {
        let (x, y, width) = {
            let l = self.layouts.last().unwrap();
            (l.x, l.y, self.available_width())
        };
        let bottom = self.layouts.last().unwrap().bottom;
        self.layouts.push(Layout { dir: Dir::Flow, x, y, width, start_x: x, start_y: y, max: 0.0, bottom });
        let r = f(self);
        let l = self.layouts.pop().unwrap();
        // All of its lines: the whole width once it wrapped
        let used = if l.y > l.start_y { width } else { l.x - l.start_x - self.u(8.0) };
        self.alloc(used, l.y - l.start_y + l.max);
        r
    }

    /// How many lines a wrap_row of these buttons takes here (a window
    /// that sizes what is above them)
    pub fn button_lines(&mut self, labels: &[&str]) -> usize {
        let width = self.available_width();
        let gap = self.u(8.0);
        let px = self.font_px();
        let (mut x, mut lines) = (0.0, 1);
        for l in labels {
            // (as wide as a bold primary button's, the widest)
            let w = self.bold.width(l, px) + self.u(32.0);
            if x > 0.0 && x + w > width {
                lines += 1;
                x = 0.0;
            }
            x += w + gap;
        }
        lines
    }

    /// Widgets side by side in the rectangle r, wherever it is (r.h is
    /// the bottom for remaining_height); the layout after is unchanged
    /// (2026-12-04: the browser places its bars itself)
    pub fn place<R>(&mut self, r: Rect, f: impl FnOnce(&mut Ui) -> R) -> R {
        self.layouts.push(Layout { dir: Dir::Row, x: r.x, y: r.y, width: r.w, start_x: r.x, start_y: r.y, max: 0.0, bottom: r.bottom() });
        let out = f(self);
        self.layouts.pop();
        out
    }

    /// Text drawn at x, y (its top) in colour c: its width
    pub fn text_at(&mut self, x: f32, y: f32, text: &str, c: Color, bold: bool) -> f32 {
        let px = self.font_px();
        self.draw_text(bold, x, y, text, px, c)
    }

    /// Text of a size of its own (px before the scale) at x, y (the top of
    /// its line, as text_at): its width (2026-12-10, the Clock's digits)
    pub fn sized_text_at(&mut self, x: f32, y: f32, text: &str, px: f32, c: Color, bold: bool) -> f32 {
        let px = px * self.scale;
        self.draw_text(bold, x, y, text, px, c)
    }

    /// The width text of that size would take
    pub fn sized_text_width(&mut self, text: &str, px: f32, bold: bool) -> f32 {
        let px = px * self.scale;
        let f = if bold { &mut self.bold } else { &mut self.face };
        f.width(text, px)
    }

    /// Smaller text (0.85 of the font) at x, y: its width
    pub fn small_text_at(&mut self, x: f32, y: f32, text: &str, c: Color) -> f32 {
        let px = self.font_px() * 0.85;
        self.draw_text(false, x, y, text, px, c)
    }

    pub fn small_text_width(&mut self, text: &str) -> f32 {
        let px = self.font_px() * 0.85;
        self.face.width(text, px)
    }

    /// A column of width w (0: what is left) inside a row
    pub fn column<R>(&mut self, w: f32, f: impl FnOnce(&mut Ui) -> R) -> R {
        let (x, y, avail) = {
            let l = self.layouts.last().unwrap();
            (l.x, l.y, self.available_width())
        };
        let width = if w <= 0.0 { avail } else { w };
        let bottom = self.layouts.last().unwrap().bottom;
        self.layouts.push(Layout { dir: Dir::Column, x, y, width, start_x: x, start_y: y, max: 0.0, bottom });
        let r = f(self);
        let l = self.layouts.pop().unwrap();
        let h = (l.y - l.start_y - self.u(8.0)).max(0.0);
        self.alloc(width, h);
        r
    }

    pub fn space(&mut self, h: f32) {
        let h = self.u(h);
        self.alloc(1.0, h);
    }

    /// A card (0.2.61, A2; `docs/DESIGN.md`): the controls `f` adds, with
    /// a title (bold; "" none), on a rounded panel a little lighter than
    /// the window, the width of the column. Its height is the one its
    /// contents took the frame before (one more frame when it changes)
    pub fn group<R>(&mut self, name: &str, title: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
        let id = self.id(name);
        let width = self.available_width();
        let (x, y, bottom) = {
            let l = self.layouts.last().unwrap();
            (l.x, l.y, l.bottom)
        };
        let prev = self.heights.get(&id).copied().unwrap_or(0.0);
        let th = self.theme;
        if prev > 0.0 {
            let r = Rect::new(x, y, width, prev);
            self.canvas.fill_rounded(r, self.u(10.0), mix(th.background, th.surface, 0.6));
            self.canvas.stroke_rounded(r.shrink(0.5), self.u(10.0), 1.0, mix(th.background, th.border, 0.5));
        }
        let pad = self.u(14.0);
        self.layouts.push(Layout { dir: Dir::Column, x: x + pad, y: y + pad, width: (width - 2.0 * pad).max(0.0), start_x: x + pad, start_y: y + pad, max: 0.0, bottom });
        if !title.is_empty() {
            let px = self.font_px() * 1.05;
            let h = (self.bold.line(px).2).ceil();
            let w = self.bold.width(title, px);
            let r = self.alloc(w, h);
            self.draw_text(true, r.x, r.y, title, px, th.text);
        }
        let out = f(self);
        let l = self.layouts.pop().unwrap();
        let total = (l.y - y - self.u(8.0) + pad).max(2.0 * pad);
        if (total - prev).abs() > 0.5 {
            self.heights.insert(id, total);
            self.redraw = true;
        }
        self.alloc(width, total);
        out
    }

    /// Secondary text under a setting (A2): muted and a little smaller,
    /// wrapped to the column
    pub fn note(&mut self, text: &str) {
        let px = self.font_px() * 0.9;
        let w = self.available_width().max(self.u(80.0));
        let mut line = String::new();
        for word in text.split_whitespace() {
            let t = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && self.face.width(&t, px) > w {
                let done = std::mem::replace(&mut line, word.to_string());
                self.dim_label(&done);
            } else {
                line = t;
            }
        }
        if !line.is_empty() {
            self.dim_label(&line);
        }
    }

    // ---- widgets ----

    pub fn label(&mut self, text: &str) {
        let px = self.font_px();
        let w = self.face.width(text, px);
        let h = self.line_h();
        let r = self.alloc(w, h);
        self.draw_text(false, r.x, r.y, text, px, self.theme.text);
    }

    pub fn dim_label(&mut self, text: &str) {
        let px = self.font_px() * 0.9;
        let w = self.face.width(text, px);
        let h = self.line_h();
        let r = self.alloc(w, h);
        self.draw_text(false, r.x, r.y, text, px, self.theme.dim);
    }

    /// One line of a unified diff: added lines in the theme's good colour,
    /// removed ones in its danger colour, hunk headers dim (LB10 2026-12-16,
    /// FoxLabs' change reviews); too long a line is cut to `max_w`
    pub fn diff_line(&mut self, text: &str, max_w: f32) {
        let px = self.font_px() * 0.92;
        let c = if text.starts_with("+++") || text.starts_with("---") || text.starts_with("@@") {
            self.theme.dim
        } else if text.starts_with('+') {
            self.theme.good
        } else if text.starts_with('-') {
            self.theme.danger
        } else {
            self.theme.text
        };
        let mut t = text.replace('\t', "    ");
        while !t.is_empty() && self.face.width(&t, px) > max_w {
            t.pop();
        }
        let h = self.line_h() * 0.92;
        let r = self.alloc(max_w, h);
        self.draw_text(false, r.x, r.y, &t, px, c);
    }

    pub fn heading(&mut self, text: &str) {
        let px = self.font_px() * 1.4;
        let w = self.bold.width(text, px);
        let h = (self.bold.line(px).2).ceil();
        let r = self.alloc(w, h);
        self.draw_text(true, r.x, r.y, text, px, self.theme.text);
    }

    pub fn separator(&mut self) {
        let r = self.alloc(0.0, self.u(1.0));
        self.canvas.fill_rect(r, self.theme.border);
    }

    pub fn image(&mut self, img: &tiny_skia::Pixmap) {
        let r = self.alloc(img.width() as f32, img.height() as f32);
        self.canvas.image(img, r.x, r.y);
    }

    /// A button: true when clicked (or Enter or Space while focused)
    pub fn button(&mut self, label: &str) -> bool {
        let id = self.id(label);
        let px = self.font_px();
        let w = self.face.width(label, px) + self.u(32.0);
        let h = self.row_h();
        let r = self.alloc(w, h);
        let focused = self.focusable(id, r);
        let mut clicked = self.input.released && self.active == Some(id) && self.hover(r);
        for k in self.keys_for(id) {
            if k.usage == keys::ENTER || k.usage == keys::SPACE || k.usage == keys::KP_ENTER {
                clicked = true;
            }
        }
        let hot = self.hover(r);
        let pressed = self.active == Some(id) && self.input.down && hot;
        let th = self.theme;
        let bg = if pressed { th.selection } else if hot { th.surface_hover } else { th.surface };
        self.canvas.fill_rounded(r, self.u(6.0), bg);
        self.canvas.stroke_rounded(r, self.u(6.0), 1.0, if focused { th.accent } else { th.border });
        let tw = self.face.width(label, px);
        self.draw_text(false, r.x + (r.w - tw) / 2.0, r.y + self.u(6.0), label, px, th.text);
        self.focus_ring(r, focused);
        clicked
    }

    /// `text` shortened with an ellipsis to fit `max` pixels
    pub fn elide(&mut self, text: &str, max: f32, bold: bool) -> String {
        let px = self.font_px();
        let wid = |ui: &mut Ui, t: &str| if bold { ui.bold.width(t, px) } else { ui.face.width(t, px) };
        if wid(self, text) <= max {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let mut n = chars.len();
        while n > 0 {
            let t: String = chars[..n].iter().collect::<String>() + "\u{2026}";
            if wid(self, &t) <= max {
                return t;
            }
            n -= 1;
        }
        "\u{2026}".to_string()
    }

    /// A button of a given width (0: its label's; the label is shortened
    /// to fit), plain, in the accent colour (`primary`), or marked as the
    /// current one (`selected`: a highlighted background and an accent
    /// line); its id is `name`. Says whether it was clicked, and whether
    /// the right button went down on it.
    pub fn button_ex(&mut self, name: &str, label: &str, w: f32, primary: bool, selected: bool) -> ButtonResponse {
        let id = self.id(name);
        let px = self.font_px();
        let natural = if primary { self.bold.width(label, px) } else { self.face.width(label, px) } + self.u(32.0);
        let bw = if w > 0.0 { w } else { natural };
        let h = self.row_h();
        let r = self.alloc(bw, h);
        let focused = self.focusable(id, r);
        let mut clicked = self.input.released && self.active == Some(id) && self.hover(r);
        for k in self.keys_for(id) {
            if k.usage == keys::ENTER || k.usage == keys::SPACE || k.usage == keys::KP_ENTER {
                clicked = true;
            }
        }
        let right = self.input.right_pressed && self.hover(r);
        let hot = self.hover(r);
        let th = self.theme;
        let (bg, fg) = if primary {
            (if hot { th.accent_hover } else { th.accent }, th.accent_text)
        } else if selected {
            (if hot { mix(th.selection, 0xFFFFFF, 0.08) } else { th.selection }, th.text)
        } else {
            (if hot { th.surface_hover } else { th.surface }, th.text)
        };
        self.canvas.fill_rounded(r, self.u(6.0), bg);
        if !primary {
            self.canvas.stroke_rounded(r, self.u(6.0), 1.0, if focused { th.accent } else { th.border });
        }
        if selected && !primary {
            let line = Rect::new(r.x + self.u(6.0), r.y + r.h - self.u(3.0), r.w - self.u(12.0), self.u(2.0));
            self.canvas.fill_rect(line, th.accent);
        }
        let shown = self.elide(label, r.w - self.u(16.0), primary);
        let tw = if primary { self.bold.width(&shown, px) } else { self.face.width(&shown, px) };
        self.draw_text(primary, r.x + (r.w - tw) / 2.0, r.y + self.u(6.0), &shown, px, fg);
        self.focus_ring(r, focused);
        ButtonResponse { clicked, right_clicked: right, rect: r }
    }

    /// A button with a picture (an app's icon) left of its label, or alone
    /// and centred when the label is empty (2026-11-27, the panel). `w` 0:
    /// as wide as it needs ([`Ui::icon_button_width`])
    pub fn icon_button(&mut self, name: &str, icon: Option<&tiny_skia::Pixmap>, label: &str, w: f32, selected: bool) -> ButtonResponse {
        let id = self.id(name);
        let px = self.font_px();
        let bw = if w > 0.0 { w } else { self.icon_button_width(icon.is_some(), label) };
        let h = self.row_h();
        let r = self.alloc(bw, h);
        let focused = self.focusable(id, r);
        let mut clicked = self.input.released && self.active == Some(id) && self.hover(r);
        for k in self.keys_for(id) {
            if k.usage == keys::ENTER || k.usage == keys::SPACE || k.usage == keys::KP_ENTER {
                clicked = true;
            }
        }
        let right = self.input.right_pressed && self.hover(r);
        let hot = self.hover(r);
        let th = self.theme;
        let bg = if selected {
            if hot { mix(th.selection, 0xFFFFFF, 0.08) } else { th.selection }
        } else if hot {
            th.surface_hover
        } else {
            th.surface
        };
        self.canvas.fill_rounded(r, self.u(6.0), bg);
        self.canvas.stroke_rounded(r, self.u(6.0), 1.0, if focused { th.accent } else { th.border });
        if selected {
            let line = Rect::new(r.x + self.u(6.0), r.y + r.h - self.u(3.0), r.w - self.u(12.0), self.u(2.0));
            self.canvas.fill_rect(line, th.accent);
        }
        let isz = self.icon_size();
        let pad = self.u(8.0);
        let mut tx = r.x + pad;
        if let Some(img) = icon {
            let ix = if label.is_empty() { r.x + (r.w - isz) / 2.0 } else { r.x + pad };
            self.canvas.image(img, ix, r.y + (r.h - isz) / 2.0);
            tx = ix + isz + self.u(6.0);
        }
        if !label.is_empty() {
            let room = r.x + r.w - pad - tx;
            let shown = self.elide(label, room, false);
            if icon.is_none() {
                // Text alone: centred, as a plain button's
                let tw = self.face.width(&shown, px);
                tx = r.x + (r.w - tw) / 2.0;
            }
            self.draw_text(false, tx, r.y + self.u(6.0), &shown, px, th.text);
        }
        self.focus_ring(r, focused);
        ButtonResponse { clicked, right_clicked: right, rect: r }
    }

    /// The side of an icon in [`Ui::icon_button`], in pixels
    pub fn icon_size(&self) -> f32 {
        (self.row_h() * 0.7).round()
    }

    /// How wide [`Ui::icon_button`] wants to be
    pub fn icon_button_width(&mut self, icon: bool, label: &str) -> f32 {
        let px = self.font_px();
        let pad = self.u(8.0);
        let isz = self.icon_size();
        match (icon, label.is_empty()) {
            (true, true) => self.row_h() * 1.25,
            (true, false) => pad + isz + self.u(6.0) + self.face.width(label, px) + pad + self.u(4.0),
            _ => self.face.width(label, px) + self.u(24.0),
        }
    }

    /// A card: a clickable area of w x h pixels that the caller draws into
    /// (its rect is returned), with the hover and selected borders and the
    /// keyboard focus of a button; its id is `name`
    pub fn card(&mut self, name: &str, w: f32, h: f32, selected: bool) -> ButtonResponse {
        let id = self.id(name);
        let r = self.alloc(w, h);
        let focused = self.focusable(id, r);
        let mut clicked = self.input.released && self.active == Some(id) && self.hover(r);
        for k in self.keys_for(id) {
            if k.usage == keys::ENTER || k.usage == keys::SPACE || k.usage == keys::KP_ENTER {
                clicked = true;
            }
        }
        let right = self.input.right_pressed && self.hover(r);
        let th = self.theme;
        let hot = self.hover(r);
        self.canvas.fill_rounded(r, self.u(8.0), if hot { th.surface_hover } else { th.surface });
        let (bw, bc) = if selected { (2.0 * self.scale, th.accent) } else { (1.0, if hot { th.accent_hover } else { th.border }) };
        self.canvas.stroke_rounded(r, self.u(8.0), bw, bc);
        self.focus_ring(r, focused);
        ButtonResponse { clicked, right_clicked: right, rect: r }
    }

    /// A button in the accent colour
    pub fn primary_button(&mut self, label: &str) -> bool {
        let id = self.id(label);
        let px = self.font_px();
        let w = self.bold.width(label, px) + self.u(32.0);
        let h = self.row_h();
        let r = self.alloc(w, h);
        let focused = self.focusable(id, r);
        let mut clicked = self.input.released && self.active == Some(id) && self.hover(r);
        for k in self.keys_for(id) {
            if k.usage == keys::ENTER || k.usage == keys::SPACE || k.usage == keys::KP_ENTER {
                clicked = true;
            }
        }
        let th = self.theme;
        let bg = if self.hover(r) { th.accent_hover } else { th.accent };
        self.canvas.fill_rounded(r, self.u(6.0), bg);
        let tw = self.bold.width(label, px);
        self.draw_text(true, r.x + (r.w - tw) / 2.0, r.y + self.u(6.0), label, px, th.accent_text);
        self.focus_ring(r, focused);
        clicked
    }

    pub fn checkbox(&mut self, value: &mut bool, label: &str) -> bool {
        let id = self.id(label);
        let px = self.font_px();
        let bx = self.u(18.0);
        let w = bx + self.u(8.0) + self.face.width(label, px);
        let h = self.line_h().max(bx);
        let r = self.alloc(w, h);
        let focused = self.focusable(id, r);
        let mut toggled = self.input.released && self.active == Some(id) && self.hover(r);
        for k in self.keys_for(id) {
            if k.usage == keys::SPACE || k.usage == keys::ENTER {
                toggled = true;
            }
        }
        if toggled {
            *value = !*value;
        }
        let th = self.theme;
        let b = Rect::new(r.x, r.y + (h - bx) / 2.0, bx, bx);
        if *value {
            self.canvas.fill_rounded(b, self.u(4.0), th.accent);
            // A tick
            let s = self.scale;
            let mut pb = tiny_skia::PathBuilder::new();
            pb.move_to(b.x + 4.0 * s, b.y + 9.0 * s);
            pb.line_to(b.x + 7.5 * s, b.y + 12.5 * s);
            pb.line_to(b.x + 14.0 * s, b.y + 5.0 * s);
            pb.line_to(b.x + 15.5 * s, b.y + 6.5 * s);
            pb.line_to(b.x + 7.5 * s, b.y + 15.0 * s);
            pb.line_to(b.x + 2.5 * s, b.y + 10.5 * s);
            pb.close();
            if let Some(p) = pb.finish() {
                self.canvas.fill_path(&p, th.accent_text);
            }
        } else {
            self.canvas.fill_rounded(b, self.u(4.0), th.surface);
            self.canvas.stroke_rounded(b, self.u(4.0), 1.0, th.border);
        }
        self.draw_text(false, b.right() + self.u(8.0), r.y + (h - self.line_h()) / 2.0, label, px, th.text);
        self.focus_ring(r, focused);
        toggled
    }

    /// A slider for a whole number from min to max, `w` wide (0: the
    /// width left): dragged, clicked, the wheel over it, or Left/Right
    /// (Home/End) when it has the focus. True if the value changed.
    pub fn slider(&mut self, name: &str, value: &mut i32, min: i32, max: i32, w: f32) -> bool {
        let id = self.id(name);
        let h = self.line_h().max(self.u(20.0));
        let r = self.alloc(if w <= 0.0 { 0.0 } else { self.u(w) }, h);
        let focused = self.focusable(id, r);
        let old = *value;
        let knob = self.u(16.0);
        let track = Rect::new(r.x + knob / 2.0, r.y + h / 2.0 - self.u(2.0), (r.w - knob).max(1.0), self.u(4.0));
        let span = (max - min).max(1) as f32;
        if self.input.down && self.active == Some(id) {
            let t = ((self.input.mouse.0 - track.x) / track.w).clamp(0.0, 1.0);
            *value = min + (t * span).round() as i32;
        }
        if self.hover(r) && self.input.wheel != 0.0 {
            let step = ((span / 20.0).round() as i32).max(1);
            *value += if self.input.wheel > 0.0 { step } else { -step };
            self.input.wheel = 0.0;
        }
        for k in self.keys_for(id) {
            match k.usage {
                keys::LEFT => *value -= 1,
                keys::RIGHT => *value += 1,
                keys::HOME => *value = min,
                keys::END => *value = max,
                _ => {}
            }
        }
        *value = (*value).clamp(min, max);
        let th = self.theme;
        let t = (*value - min) as f32 / span;
        self.canvas.fill_rounded(track, self.u(2.0), th.border);
        self.canvas.fill_rounded(Rect::new(track.x, track.y, track.w * t, track.h), self.u(2.0), th.accent);
        let k = Rect::new(track.x + track.w * t - knob / 2.0, r.y + (h - knob) / 2.0, knob, knob);
        self.canvas.fill_rounded(k, knob / 2.0, th.accent);
        self.canvas.stroke_rounded(k, knob / 2.0, 1.0, th.surface);
        self.focus_ring(r, focused);
        *value != old
    }

    // ---- text editing ----

    /// Apply editing keys to text; true if it changed
    fn edit(&mut self, st: &mut TextState, text: &mut String, keys: &[Key], multiline: bool) -> (bool, bool) {
        let mut changed = false;
        let mut submitted = false;
        let len = text.chars().count();
        st.cursor = st.cursor.min(len);
        st.anchor = st.anchor.min(len);
        for k in keys {
            // Undo and redo
            if k.ctrl() && (k.usage == keys::Z || k.usage == keys::Y) {
                let redo = k.usage == keys::Y || k.shift();
                let (from, to) = if redo { (&mut st.redo, &mut st.undo) } else { (&mut st.undo, &mut st.redo) };
                if let Some((t, c)) = from.pop() {
                    to.push((text.clone(), st.cursor));
                    *text = t;
                    st.cursor = c.min(text.chars().count());
                    st.anchor = st.cursor;
                    st.last_typed = None;
                    changed = true;
                }
                continue;
            }
            let before = text.clone();
            let before_cursor = st.cursor;
            let n = text.chars().count();
            let (a, b) = (st.cursor.min(st.anchor), st.cursor.max(st.anchor));
            let delete_sel = |text: &mut String, st: &mut TextState| {
                let (a, b) = (st.cursor.min(st.anchor), st.cursor.max(st.anchor));
                let (ba, bb) = (char_byte(text, a), char_byte(text, b));
                text.replace_range(ba..bb, "");
                st.cursor = a;
                st.anchor = a;
            };
            let line_start = |text: &str, c: usize| -> usize {
                let chars: Vec<char> = text.chars().collect();
                let mut i = c;
                while i > 0 && chars[i - 1] != '\n' {
                    i -= 1;
                }
                i
            };
            let line_end = |text: &str, c: usize| -> usize {
                let chars: Vec<char> = text.chars().collect();
                let mut i = c;
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                i
            };
            let mut moved = None;
            match k.usage {
                keys::LEFT => moved = Some(if a != b && !k.shift() { a } else { st.cursor.saturating_sub(1) }),
                keys::RIGHT => moved = Some(if a != b && !k.shift() { b } else { (st.cursor + 1).min(n) }),
                keys::HOME => moved = Some(if multiline { line_start(text, st.cursor) } else { 0 }),
                keys::END => moved = Some(if multiline { line_end(text, st.cursor) } else { n }),
                keys::UP | keys::DOWN if multiline => {
                    let ls = line_start(text, st.cursor);
                    let col = st.cursor - ls;
                    if k.usage == keys::UP {
                        if ls > 0 {
                            let ps = line_start(text, ls - 1);
                            moved = Some((ps + col).min(ls - 1));
                        } else {
                            moved = Some(0);
                        }
                    } else {
                        let le = line_end(text, st.cursor);
                        if le < n {
                            let ne = line_end(text, le + 1);
                            moved = Some((le + 1 + col).min(ne));
                        } else {
                            moved = Some(n);
                        }
                    }
                }
                keys::BACKSPACE => {
                    if a != b {
                        delete_sel(text, st);
                    } else if st.cursor > 0 {
                        let (ba, bb) = (char_byte(text, st.cursor - 1), char_byte(text, st.cursor));
                        text.replace_range(ba..bb, "");
                        st.cursor -= 1;
                        st.anchor = st.cursor;
                    }
                    changed = true;
                }
                keys::DELETE => {
                    if a != b {
                        delete_sel(text, st);
                    } else if st.cursor < n {
                        let (ba, bb) = (char_byte(text, st.cursor), char_byte(text, st.cursor + 1));
                        text.replace_range(ba..bb, "");
                    }
                    changed = true;
                }
                keys::A if k.ctrl() => {
                    st.anchor = 0;
                    st.cursor = n;
                }
                keys::C | keys::X if k.ctrl() => {
                    if a != b {
                        let (ba, bb) = (char_byte(text, a), char_byte(text, b));
                        let sel = text[ba..bb].to_string();
                        self.platform.clipboard_set(&sel);
                        if k.usage == keys::X {
                            delete_sel(text, st);
                            changed = true;
                        }
                    }
                }
                keys::V if k.ctrl() => {
                    let mut clip = self.platform.clipboard_get();
                    if !multiline {
                        clip = clip.replace('\n', " ");
                    }
                    delete_sel(text, st);
                    let bi = char_byte(text, st.cursor);
                    text.insert_str(bi, &clip);
                    st.cursor += clip.chars().count();
                    st.anchor = st.cursor;
                    changed = true;
                }
                keys::ENTER | keys::KP_ENTER => {
                    if multiline {
                        delete_sel(text, st);
                        let bi = char_byte(text, st.cursor);
                        text.insert(bi, '\n');
                        st.cursor += 1;
                        st.anchor = st.cursor;
                        changed = true;
                    } else {
                        submitted = true;
                    }
                }
                _ => {
                    if let Some(t) = k.printable() {
                        delete_sel(text, st);
                        let bi = char_byte(text, st.cursor);
                        text.insert_str(bi, t);
                        st.cursor += t.chars().count();
                        st.anchor = st.cursor;
                        changed = true;
                    }
                }
            }
            if let Some(m) = moved {
                st.cursor = m;
                if !k.shift() {
                    st.anchor = m;
                }
            }
            if *text != before {
                // Typing continues the change before it (within a second)
                let typing = k.printable().is_some() && !k.text.contains(' ');
                let now = std::time::Instant::now();
                let joined = typing && st.last_typed.map(|t| now.duration_since(t).as_millis() < 1000).unwrap_or(false);
                if !joined {
                    st.undo.push((before, before_cursor));
                    if st.undo.len() > UNDO_MAX {
                        st.undo.remove(0);
                    }
                }
                st.last_typed = if typing { Some(now) } else { None };
                st.redo.clear();
            }
        }
        (changed, submitted)
    }

    /// The right-click menu of text field id at r (2026-12-09): opened by a
    /// right click on it (the field takes the focus; a click outside the
    /// selection moves the cursor there), and what is chosen as the
    /// keys that do it. Masked fields (passwords) offer no Cut or Copy.
    fn text_menu(&mut self, name: &str, id: Id, r: Rect, st: &TextState, text: &str, mask: bool) -> Vec<Key> {
        let menu = format!("{}\u{1}menu", name);
        if self.input.right_pressed && self.hover(r) && self.popup_id.is_none() {
            self.focus = Some(id);
            self.keyboard_focus = false;
            let sel = st.cursor != st.anchor;
            let clip = !self.platform.clipboard_get().is_empty();
            let items: Vec<String> = TEXT_MENU
                .iter()
                .enumerate()
                .map(|(i, it)| {
                    let on = match i {
                        0 => !st.undo.is_empty(),
                        1 | 2 => sel && !mask,
                        3 => clip,
                        4 => sel,
                        6 => !text.is_empty(),
                        _ => true,
                    };
                    if on || *it == "-" { it.to_string() } else { format!("\u{2}{}", it) }
                })
                .collect();
            let (mx, my) = self.input.mouse;
            self.open_popup(&menu, mx, my, &items);
            self.input.right_pressed = false;
            return Vec::new();
        }
        let key = |usage: u32, mods: u32| Key { usage, mods, text: String::new() };
        match self.popup(&menu) {
            Some(0) => vec![key(keys::Z, MOD_CTRL)],
            Some(1) => vec![key(keys::X, MOD_CTRL)],
            Some(2) => vec![key(keys::C, MOD_CTRL)],
            Some(3) => vec![key(keys::V, MOD_CTRL)],
            Some(4) => vec![key(keys::DELETE, 0)],
            Some(6) => vec![key(keys::A, MOD_CTRL)],
            _ => Vec::new(),
        }
    }

    /// Whether a right click at the pointer would land on the selection of
    /// text state st (whose cursor position under the pointer is at)
    fn keep_selection(st: &TextState, at: usize) -> bool {
        st.cursor != st.anchor && at >= st.cursor.min(st.anchor) && at <= st.cursor.max(st.anchor)
    }

    /// A one-line text field of width w: (changed, Enter pressed)
    pub fn text_field(&mut self, name: &str, text: &mut String, w: f32) -> (bool, bool) {
        self.text_field_impl(name, text, w, false)
    }

    /// A password field: dots instead of the characters; nothing is copied
    /// from it
    pub fn password_field(&mut self, name: &str, text: &mut String, w: f32) -> (bool, bool) {
        self.text_field_impl(name, text, w, true)
    }

    /// The width of text in the normal font
    pub fn text_width(&mut self, text: &str) -> f32 {
        let px = self.font_px();
        self.face.width(text, px)
    }

    fn text_field_impl(&mut self, name: &str, text: &mut String, w: f32, mask: bool) -> (bool, bool) {
        let id = self.id(name);
        let h = self.row_h();
        let w = if w <= 0.0 { 0.0 } else { self.u(w) };
        let r = self.alloc(w, h);
        let focused = self.focusable(id, r);
        let mut st = self.texts.remove(&id).unwrap_or_default();
        let px = self.font_px();
        let pad = self.u(8.0);
        // The mouse: place the cursor, drag to select
        let shown = |t: &str| -> String { if mask { "\u{2022}".repeat(t.chars().count()) } else { t.to_string() } };
        if self.active == Some(id) && self.input.down && !self.blocked() {
            let disp = shown(text);
            let adv = self.face.advances(&disp, px);
            let mut x = r.x + pad - st.scroll;
            let mut i = 0;
            while i < adv.len() && x + adv[i] / 2.0 < self.input.mouse.0 {
                x += adv[i];
                i += 1;
            }
            st.cursor = i;
            if self.input.pressed {
                st.anchor = i;
            }
        }
        if self.input.right_pressed && self.hover(r) && self.popup_id.is_none() {
            let disp = shown(text);
            let adv = self.face.advances(&disp, px);
            let mut x = r.x + pad - st.scroll;
            let mut i = 0;
            while i < adv.len() && x + adv[i] / 2.0 < self.input.mouse.0 {
                x += adv[i];
                i += 1;
            }
            if !Self::keep_selection(&st, i) {
                st.cursor = i;
                st.anchor = i;
            }
        }
        let menu_keys = self.text_menu(name, id, r, &st, text, mask);
        let mut keys = self.keys_for(id);
        keys.extend(menu_keys);
        if mask {
            keys.retain(|k| !(k.ctrl() && (k.usage == crate::ui::keys::C || k.usage == crate::ui::keys::X)));
        }
        let (changed, submitted) = self.edit(&mut st, text, &keys, false);
        let disp = shown(text);
        let th = self.theme;
        self.canvas.fill_rounded(r, self.u(6.0), th.surface);
        self.canvas.stroke_rounded(r, self.u(6.0), 1.0, if focused { th.accent } else { th.border });
        let adv = self.face.advances(&disp, px);
        let pos = |c: usize| -> f32 { adv[..c.min(adv.len())].iter().sum() };
        // Keep the cursor visible
        let cx = pos(st.cursor);
        let inner = r.w - 2.0 * pad;
        if cx - st.scroll > inner {
            st.scroll = cx - inner;
        }
        if cx < st.scroll {
            st.scroll = cx;
        }
        self.canvas.push_clip(r.shrink(1.0));
        let ty = r.y + self.u(6.0);
        if focused && st.cursor != st.anchor {
            let (a, b) = (st.cursor.min(st.anchor), st.cursor.max(st.anchor));
            self.canvas.fill_rect(Rect::new(r.x + pad + pos(a) - st.scroll, ty, pos(b) - pos(a), self.line_h()), th.selection);
        }
        self.draw_text(false, r.x + pad - st.scroll, ty, &disp, px, th.text);
        if focused {
            self.canvas.fill_rect(Rect::new((r.x + pad + cx - st.scroll).round(), ty, self.u(2.0).max(1.0), self.line_h()), th.accent);
        }
        self.canvas.pop_clip();
        self.focus_ring(r, focused);
        self.texts.insert(id, st);
        (changed, submitted)
    }

    /// The rows a text area shows: (first character, characters) of each,
    /// the text's lines wrapped at `maxw` (at a space when one fits, else
    /// inside the word). Every line has at least one row.
    fn wrap_rows(&mut self, text: &str, px: f32, maxw: f32) -> Vec<(usize, usize)> {
        let mut rows = Vec::new();
        let mut off = 0usize;
        for line in text.split('\n') {
            let chars: Vec<char> = line.chars().collect();
            let adv = self.face.advances(line, px);
            let n = chars.len();
            let mut start = 0usize;
            loop {
                let mut x = 0.0;
                let mut cut = start;
                while cut < n && (cut == start || x + adv[cut] <= maxw) {
                    x += adv[cut];
                    cut += 1;
                }
                if cut >= n {
                    rows.push((off + start, n - start));
                    break;
                }
                // Back to the last space of the row, if there is one
                let end = match (start + 1..cut).rev().find(|&i| chars[i - 1] == ' ') {
                    Some(i) => i,
                    None => cut,
                };
                rows.push((off + start, end - start));
                start = end;
            }
            off += n + 1;
        }
        rows
    }

    /// The row the cursor is on (the end of a wrapped row is the start of
    /// the next one)
    fn row_of(rows: &[(usize, usize)], cursor: usize) -> usize {
        for (k, &(s, n)) in rows.iter().enumerate() {
            let line_end = rows.get(k + 1).map_or(true, |&(s2, _)| s2 != s + n);
            if cursor >= s && (cursor < s + n || (cursor == s + n && line_end)) {
                return k;
            }
        }
        rows.len().saturating_sub(1)
    }

    /// A multi-line text editor field of w x h (w 0: the whole width): changed.
    /// Long lines wrap at the field's width (2026-12-21, D1: FoxLabs'
    /// "Tell us what happened" ran off to the right).
    pub fn text_area(&mut self, name: &str, text: &mut String, w: f32, h: f32) -> bool {
        let id = self.id(name);
        let w = if w <= 0.0 { 0.0 } else { self.u(w) };
        let r = self.alloc(w, self.u(h));
        let focused = self.focusable(id, r);
        let mut st = self.texts.remove(&id).unwrap_or_default();
        let px = self.font_px();
        let lh = self.line_h();
        let pad = self.u(8.0);
        let maxw = (r.w - 2.0 * pad - self.u(4.0)).max(self.u(20.0));
        // The character under the mouse
        let at_mouse = |ui: &mut Self, text: &str, scroll: f32| -> usize {
            let rows = ui.wrap_rows(text, px, maxw);
            let k = (((ui.input.mouse.1 - r.y - pad + scroll) / lh).floor().max(0.0) as usize).min(rows.len() - 1);
            let (s, n) = rows[k];
            let row: String = text.chars().skip(s).take(n).collect();
            let adv = ui.face.advances(&row, px);
            let mut x = r.x + pad;
            let mut col = 0;
            while col < adv.len() && x + adv[col] / 2.0 < ui.input.mouse.0 {
                x += adv[col];
                col += 1;
            }
            s + col
        };
        if self.active == Some(id) && self.input.down && !self.blocked() {
            let c = at_mouse(self, text, st.scroll);
            st.cursor = c;
            if self.input.pressed {
                st.anchor = c;
            }
        }
        if self.input.right_pressed && self.hover(r) && self.popup_id.is_none() {
            let c = at_mouse(self, text, st.scroll);
            if !Self::keep_selection(&st, c) {
                st.cursor = c;
                st.anchor = c;
            }
        }
        let menu_keys = self.text_menu(name, id, r, &st, text, false);
        if self.hover(r) && self.input.wheel != 0.0 {
            st.scroll = (st.scroll - self.input.wheel * lh * 3.0).max(0.0);
            self.input.wheel = 0.0;
        }
        let mut keys = self.keys_for(id);
        keys.extend(menu_keys);
        let had_keys = !keys.is_empty();
        let (changed, _) = self.edit(&mut st, text, &keys, true);
        let rows = self.wrap_rows(text, px, maxw);
        let chars: Vec<char> = text.chars().collect();
        let cl = Self::row_of(&rows, st.cursor);
        let inner_h = r.h - 2.0 * pad;
        let max_scroll = (rows.len() as f32 * lh - inner_h).max(0.0);
        if had_keys {
            let cy = cl as f32 * lh;
            if cy < st.scroll {
                st.scroll = cy;
            }
            if cy + lh > st.scroll + inner_h {
                st.scroll = cy + lh - inner_h;
            }
        }
        st.scroll = st.scroll.min(max_scroll).max(0.0);
        let th = self.theme;
        self.canvas.fill_rounded(r, self.u(6.0), th.surface);
        self.canvas.stroke_rounded(r, self.u(6.0), 1.0, if focused { th.accent } else { th.border });
        self.canvas.push_clip(r.shrink(2.0));
        let (sa, sb) = (st.cursor.min(st.anchor), st.cursor.max(st.anchor));
        for (i, &(start, n)) in rows.iter().enumerate() {
            let y = r.y + pad + i as f32 * lh - st.scroll;
            if y + lh >= r.y && y <= r.bottom() {
                let line: String = chars[start..start + n].iter().collect();
                let adv = self.face.advances(&line, px);
                let pos = |c: usize| -> f32 { adv[..c.min(adv.len())].iter().sum() };
                if focused && sa != sb && sb > start && sa <= start + n {
                    let a = sa.max(start) - start;
                    let b = sb.min(start + n) - start;
                    let extra = if sb > start + n { self.u(6.0) } else { 0.0 };
                    self.canvas.fill_rect(Rect::new(r.x + pad + pos(a), y, pos(b) - pos(a) + extra, lh), th.selection);
                }
                self.draw_text(false, r.x + pad, y, &line, px, th.text);
                if focused && i == cl {
                    let col = st.cursor.saturating_sub(start).min(n);
                    self.canvas.fill_rect(Rect::new((r.x + pad + pos(col)).round(), y, self.u(2.0).max(1.0), lh), th.accent);
                }
            }
        }
        self.canvas.pop_clip();
        self.focus_ring(r, focused);
        self.texts.insert(id, st);
        changed
    }

    // ---- lists ----

    fn scrollbar(&mut self, r: Rect, content: f32, scroll: &mut f32, id: Id) {
        if content <= r.h {
            *scroll = 0.0;
            return;
        }
        let s = self.scale;
        let track = Rect::new(r.right() - 8.0 * s, r.y + 2.0 * s, 6.0 * s, r.h - 4.0 * s);
        let thumb_h = (track.h * r.h / content).max(20.0 * s);
        let max = content - r.h;
        // Drag the thumb
        let bar_id = id ^ 0x5c011;
        if self.input.pressed && self.hover(Rect::new(track.x - 4.0 * s, track.y, track.w + 8.0 * s, track.h)) {
            self.active = Some(bar_id);
        }
        if self.active == Some(bar_id) && self.input.down {
            let t = ((self.input.mouse.1 - track.y - thumb_h / 2.0) / (track.h - thumb_h)).clamp(0.0, 1.0);
            *scroll = t * max;
        }
        let ty = track.y + (track.h - thumb_h) * (*scroll / max);
        self.canvas.fill_rounded(track, 3.0 * s, self.theme.surface);
        self.canvas.fill_rounded(Rect::new(track.x, ty, track.w, thumb_h), 3.0 * s, self.theme.border);
    }

    /// A long list (only the visible rows are drawn): true if the
    /// selection changed (click, arrows, Page Up/Down, Home, End)
    pub fn list(&mut self, name: &str, items: &[String], selected: &mut Option<usize>, h: f32) -> bool {
        let id = self.id(name);
        let r = self.alloc(0.0, self.u(h));
        let focused = self.focusable(id, r);
        let rh = self.line_h() + self.u(8.0);
        let mut scroll = *self.scrolls.get(&id).unwrap_or(&0.0);
        let content = items.len() as f32 * rh;
        let before = *selected;
        if self.hover(r) && self.input.wheel != 0.0 {
            scroll -= self.input.wheel * rh * 3.0;
            self.input.wheel = 0.0;
        }
        let page = ((r.h / rh) as usize).max(1);
        let mut moved = false;
        for k in self.keys_for(id) {
            let n = items.len();
            if n == 0 {
                break;
            }
            let cur = selected.unwrap_or(0);
            let new = match k.usage {
                keys::DOWN => Some(if selected.is_none() { 0 } else { (cur + 1).min(n - 1) }),
                keys::UP => Some(cur.saturating_sub(1)),
                keys::PAGE_DOWN => Some((cur + page).min(n - 1)),
                keys::PAGE_UP => Some(cur.saturating_sub(page)),
                keys::HOME => Some(0),
                keys::END => Some(n - 1),
                _ => None,
            };
            if let Some(v) = new {
                *selected = Some(v);
                moved = true;
            }
        }
        let inner = Rect::new(r.x, r.y, r.w - self.u(12.0), r.h);
        if self.input.pressed && self.hover(inner) {
            let i = ((self.input.mouse.1 - r.y + scroll) / rh) as usize;
            if i < items.len() {
                *selected = Some(i);
            }
        }
        // A right click on a row: list_context(name) says which (the
        // selection stays; 2026-12-09)
        if self.input.right_pressed && self.hover(inner) {
            let i = ((self.input.mouse.1 - r.y + scroll) / rh) as usize;
            if i < items.len() {
                self.list_ctx = Some((id, i));
                self.focus = Some(id);
            }
        }
        if moved {
            if let Some(s) = *selected {
                let y = s as f32 * rh;
                if y < scroll {
                    scroll = y;
                }
                if y + rh > scroll + r.h {
                    scroll = y + rh - r.h;
                }
            }
        }
        scroll = scroll.clamp(0.0, (content - r.h).max(0.0));
        let th = self.theme;
        self.canvas.fill_rounded(r, self.u(6.0), th.surface);
        self.canvas.push_clip(r.shrink(1.0));
        let first = (scroll / rh) as usize;
        let px = self.font_px();
        for i in first..items.len() {
            let y = r.y + i as f32 * rh - scroll;
            if y > r.bottom() {
                break;
            }
            let row = Rect::new(r.x + 2.0, y, inner.w - 4.0, rh);
            if Some(i) == *selected {
                self.canvas.fill_rect(Rect::new(row.x, y.round(), row.w, rh), if focused { th.selection } else { th.surface_hover });
            }
            self.draw_text(false, r.x + self.u(10.0), y + self.u(4.0), &items[i], px, th.text);
        }
        self.canvas.pop_clip();
        self.scrollbar(r, content, &mut scroll, id);
        self.canvas.stroke_rounded(r, self.u(6.0), 1.0, if focused { th.accent } else { th.border });
        self.focus_ring(r, focused);
        self.scrolls.insert(id, scroll);
        *selected != before
    }

    /// The row of list name right-clicked this frame, once
    pub fn list_context(&mut self, name: &str) -> Option<usize> {
        let id = self.id(name);
        match self.list_ctx {
            Some((l, i)) if l == id => {
                self.list_ctx = None;
                Some(i)
            }
            _ => None,
        }
    }

    /// Table name takes several rows (call before table, every frame):
    /// Ctrl+click adds or takes away a row, Shift+click and Shift+arrows a
    /// range, Ctrl+A all; table_selection says which (2026-12-09)
    pub fn set_multi(&mut self, name: &str) {
        let id = self.id(name);
        self.multi_on.insert(id);
    }

    /// The rows chosen in table name, in order (with set_multi: all of
    /// them; otherwise its one selected row)
    pub fn table_selection(&self, name: &str) -> Vec<usize> {
        let id = self.id(name);
        self.multi.get(&id).map(|m| m.0.iter().copied().collect()).unwrap_or_default()
    }

    /// The height left below the current position (down to the padding)
    pub fn remaining_height(&self) -> f32 {
        let l = self.layouts.last().unwrap();
        (l.bottom - l.y - self.u(self.padding)).max(self.u(40.0))
    }

    /// Draw an icon of size `sz` with its top left at x, y
    pub fn icon(&mut self, icon: Icon, x: f32, y: f32, sz: f32) {
        let s = sz / 16.0;
        let r = |dx: f32, dy: f32, w: f32, h: f32| Rect::new((x + dx * s).round(), (y + dy * s).round(), (w * s).round().max(1.0), (h * s).round().max(1.0));
        let th = self.theme;
        // Folders in the theme's own colour
        let (folder, folder_hi) = (th.accent, th.accent_hover);
        match icon {
            Icon::None => {}
            Icon::Dot(c) => {
                let d = (sz * 0.55).round();
                let o = ((sz - d) / 2.0).round();
                self.canvas.fill_rounded(Rect::new((x + o).round(), (y + o).round(), d, d), d / 2.0, c);
            }
            Icon::Folder => {
                self.canvas.fill_rounded(r(1.0, 2.0, 6.0, 3.0), s, folder);
                self.canvas.fill_rounded(r(1.0, 4.0, 14.0, 10.0), 1.5 * s, folder);
                self.canvas.fill_rounded(r(1.0, 6.0, 14.0, 8.0), 1.5 * s, folder_hi);
            }
            Icon::File | Icon::Image | Icon::Program => {
                self.canvas.fill_rounded(r(3.0, 1.0, 10.0, 14.0), 1.5 * s, th.text);
                let c = match icon {
                    Icon::Image => th.ansi[2],
                    Icon::Program => th.ansi[5],
                    _ => th.dim,
                };
                for k in 0..3 {
                    self.canvas.fill_rect(r(5.0, 5.0 + 3.0 * k as f32, 6.0, 1.0), c);
                }
            }
            Icon::Drive => {
                self.canvas.fill_rounded(r(1.0, 4.0, 14.0, 8.0), 2.0 * s, th.ansi[6]);
                self.canvas.fill_rect(r(11.0, 7.0, 2.0, 2.0), th.background);
            }
            Icon::Trash | Icon::TrashFull => {
                self.canvas.fill_rect(r(2.0, 3.0, 12.0, 2.0), th.dim);
                self.canvas.fill_rect(r(6.0, 1.0, 4.0, 2.0), th.dim);
                self.canvas.fill_rounded(r(3.0, 5.0, 10.0, 10.0), 1.5 * s, th.dim);
                if icon == Icon::TrashFull {
                    // Paper showing over the rim
                    self.canvas.fill_rect(r(4.0, 6.0, 8.0, 1.0), th.text);
                    self.canvas.fill_rect(r(5.0, 8.0, 6.0, 1.0), th.text);
                    self.canvas.fill_rect(r(4.0, 10.0, 7.0, 1.0), th.text);
                }
            }
            Icon::Power => {
                let c = th.text;
                // The ring: a stroked circle, then the gap at the top
                let ring = r(2.0, 3.0, 12.0, 12.0);
                self.canvas.stroke_rounded(ring, 6.0 * s, 1.6 * s, c);
                self.canvas.fill_rect(r(6.0, 1.0, 4.0, 5.0), th.surface);
                self.canvas.fill_rect(r(7.25, 1.0, 1.5, 7.0), c);
            }
            Icon::Wired(on) => {
                // (not connected: clearly gray, halfway from the dim text
                // to the background; 2026-12-10)
                let c = if on { th.text } else { mix(th.dim, th.background, 0.5) };
                let w = 1.4;
                // The trunk, and a box on each of its three branches
                self.canvas.fill_rect(r(7.3, 1.5, w, 13.0), c);
                for (bx, by, sx, sy, sw) in [(10.0, 1.0, 8.7, 3.0, 1.3), (10.0, 9.5, 8.7, 11.5, 1.3), (1.0, 5.0, 5.8, 7.5, 1.5)] {
                    self.canvas.stroke_rounded(r(bx, by, 5.0, 5.0), 0.5 * s, w * s, c);
                    self.canvas.fill_rect(r(sx, sy - 0.7, sw, w), c);
                }
            }
            Icon::Speaker(waves, muted) => {
                let c = th.text;
                // The speaker: a small box and its cone
                let mut pb = tiny_skia::PathBuilder::new();
                let p = |dx: f32, dy: f32| (x + dx * s, y + dy * s);
                let pts = [p(1.5, 6.0), p(4.5, 6.0), p(8.5, 2.5), p(8.5, 13.5), p(4.5, 10.0), p(1.5, 10.0)];
                pb.move_to(pts[0].0, pts[0].1);
                for q in &pts[1..] {
                    pb.line_to(q.0, q.1);
                }
                pb.close();
                if let Some(path) = pb.finish() {
                    self.canvas.fill_path(&path, c);
                }
                if muted {
                    // A cross
                    for (a, b) in [((10.5, 5.5), (15.0, 10.5)), ((10.5, 10.5), (15.0, 5.5))] {
                        let mut pb = tiny_skia::PathBuilder::new();
                        let w = 0.8;
                        pb.move_to(x + (a.0 - w) * s, y + a.1 * s);
                        pb.line_to(x + (a.0 + w) * s, y + a.1 * s);
                        pb.line_to(x + (b.0 + w) * s, y + b.1 * s);
                        pb.line_to(x + (b.0 - w) * s, y + b.1 * s);
                        pb.close();
                        if let Some(path) = pb.finish() {
                            self.canvas.fill_path(&path, th.danger);
                        }
                    }
                } else {
                    // The waves: arcs around the cone's mouth
                    let (cx, cy) = (x + 8.0 * s, y + 8.0 * s);
                    let half = 45f32.to_radians();
                    for (k, (r0, r1)) in [(2.4f32, 3.8f32), (4.6, 6.0), (6.8, 8.2)].iter().enumerate() {
                        if k as u8 >= waves {
                            break;
                        }
                        let mut pb = tiny_skia::PathBuilder::new();
                        let n = 12;
                        for i in 0..=n {
                            let a = -half + 2.0 * half * i as f32 / n as f32;
                            let (px, py) = (cx + r1 * s * a.cos(), cy + r1 * s * a.sin());
                            if i == 0 {
                                pb.move_to(px, py);
                            } else {
                                pb.line_to(px, py);
                            }
                        }
                        for i in (0..=n).rev() {
                            let a = -half + 2.0 * half * i as f32 / n as f32;
                            pb.line_to(cx + r0 * s * a.cos(), cy + r0 * s * a.sin());
                        }
                        pb.close();
                        if let Some(path) = pb.finish() {
                            self.canvas.fill_path(&path, c);
                        }
                    }
                }
            }
            Icon::Wireless(level) => {
                let lit = th.text;
                let off = mix(th.dim, th.background, 0.5);
                // A dot at the bottom and three bands around it, 80 degrees wide
                let (cx, cy) = (x + 8.0 * s, y + 14.2 * s);
                let mut pb = tiny_skia::PathBuilder::new();
                pb.push_circle(cx, cy, 1.9 * s);
                if let Some(p) = pb.finish() {
                    self.canvas.fill_path(&p, if level >= 1 { lit } else { off });
                }
                let half = 40f32.to_radians();
                for (k, (r0, r1)) in [(4.0f32, 6.2f32), (7.6, 9.8), (11.2, 13.4)].iter().enumerate() {
                    let mut pb = tiny_skia::PathBuilder::new();
                    let n = 16;
                    for i in 0..=n {
                        let a = -half + 2.0 * half * i as f32 / n as f32;
                        let (px, py) = (cx + r1 * s * a.sin(), cy - r1 * s * a.cos());
                        if i == 0 {
                            pb.move_to(px, py);
                        } else {
                            pb.line_to(px, py);
                        }
                    }
                    for i in (0..=n).rev() {
                        let a = -half + 2.0 * half * i as f32 / n as f32;
                        pb.line_to(cx + r0 * s * a.sin(), cy - r0 * s * a.cos());
                    }
                    pb.close();
                    if let Some(p) = pb.finish() {
                        self.canvas.fill_path(&p, if level as usize >= k + 2 { lit } else { off });
                    }
                }
            }
            Icon::Fox => {
                if let Some(p) = fox_path(x, y, sz) {
                    self.canvas.fill_path_evenodd_gradient(&p, th.fox, th.fox_end);
                }
            }
            Icon::Home => {
                // A roof in steps, the house, its door
                for k in 0..6 {
                    let k = k as f32;
                    self.canvas.fill_rect(r(6.0 - k, 1.0 + k, 4.0 + 2.0 * k, 1.0), th.accent);
                }
                self.canvas.fill_rect(r(3.0, 7.0, 10.0, 8.0), folder_hi);
                self.canvas.fill_rect(r(7.0, 10.0, 2.0, 5.0), th.background);
            }
        }
    }

    /// A table with column headers (only the visible rows are drawn; h 0:
    /// down to the bottom).
    /// Arrows, Page Up/Down, Home and End move the selection; Enter or a
    /// double-click opens a row; the right button selects one and reports
    /// it (a context menu is the program's).
    pub fn table(&mut self, name: &str, columns: &[Column], rows: &[Row], selected: &mut Option<usize>, h: f32) -> TableResponse {
        let id = self.id(name);
        let r = self.alloc(0.0, if h <= 0.0 { self.remaining_height() } else { self.u(h) });
        let focused = self.focusable(id, r);
        let rh = self.line_h() + self.u(8.0);
        let hh = rh; // the header
        let body = Rect::new(r.x, r.y + hh, r.w, r.h - hh);
        let mut scroll = *self.scrolls.get(&id).unwrap_or(&0.0);
        let content = rows.len() as f32 * rh;
        let before = *selected;
        let mut out = TableResponse::default();
        if self.hover(body) && self.input.wheel != 0.0 {
            scroll -= self.input.wheel * rh * 3.0;
            self.input.wheel = 0.0;
        }
        let page = ((body.h / rh) as usize).max(1);
        if self.hover(body) {
            out.over = true;
            let (_, my) = self.input.mouse;
            let i = ((my - body.y + scroll.clamp(0.0, (content - body.h).max(0.0))) / rh).floor();
            if i >= 0.0 && (i as usize) < rows.len() {
                out.hover = Some(i as usize);
            }
        }
        let mut moved = false;
        let multi = self.multi_on.contains(&id);
        // The rows chosen: the selected one at least; none when nothing is
        // selected (the caller cleared it), one when the caller chose a row
        // outside them
        let (mut set, mut anchor) = self.multi.remove(&id).unwrap_or_default();
        set.retain(|&i| i < rows.len());
        match *selected {
            None => set.clear(),
            Some(s) if !set.contains(&s) => {
                set.clear();
                set.insert(s);
                anchor = s;
            }
            _ => {}
        }
        let mut shift_moved = false;
        for k in self.keys_for(id) {
            let n = rows.len();
            let cur = selected.unwrap_or(0);
            if multi && k.ctrl() && k.usage == keys::A && n > 0 {
                set = (0..n).collect();
                if selected.is_none() {
                    *selected = Some(0);
                }
                continue;
            }
            if multi && k.shift() && matches!(k.usage, keys::DOWN | keys::UP | keys::PAGE_DOWN | keys::PAGE_UP | keys::HOME | keys::END) {
                shift_moved = true;
            }
            let new = match k.usage {
                keys::DOWN if n > 0 => Some(if selected.is_none() { 0 } else { (cur + 1).min(n - 1) }),
                keys::UP if n > 0 => Some(cur.saturating_sub(1)),
                keys::PAGE_DOWN if n > 0 => Some((cur + page).min(n - 1)),
                keys::PAGE_UP if n > 0 => Some(cur.saturating_sub(page)),
                keys::HOME if n > 0 => Some(0),
                keys::END if n > 0 => Some(n - 1),
                keys::ENTER | keys::KP_ENTER if selected.is_some() => {
                    out.activated = *selected;
                    None
                }
                _ => {
                    out.keys.push(k);
                    None
                }
            };
            if let Some(v) = new {
                *selected = Some(v);
                moved = true;
            }
        }
        let inner = Rect::new(body.x, body.y, body.w - self.u(12.0), body.h);
        let hit = |ui: &Ui| -> Option<usize> {
            let i = ((ui.input.mouse.1 - body.y + scroll) / rh) as usize;
            (i < rows.len()).then_some(i)
        };
        let ctrl = self.input.mods & MOD_CTRL != 0;
        let shift = self.input.mods & MOD_SHIFT != 0;
        let px = self.font_px();
        let isz = (self.line_h() * 0.9).round();
        // Beside a row's name (past its icon and text) or below the rows: a
        // press there may start a selection rectangle (0.3.0)
        let on_name = |ui: &mut Ui, i: usize| -> bool {
            let name = rows[i].cells.first().map(String::as_str).unwrap_or("");
            let icon = if rows[i].icon != Icon::None { isz + ui.u(8.0) } else { 0.0 };
            ui.input.mouse.0 < r.x + ui.u(10.0) + icon + ui.face.width(name, px) + ui.u(8.0)
        };
        let before_press = set.clone();
        if self.input.pressed && self.hover(inner) && multi {
            let i = hit(self);
            if i.map_or(true, |i| !on_name(self, i)) {
                let (mx, my) = self.input.mouse;
                self.table_marquee = Some((id, (mx, my - body.y + scroll), if ctrl || shift { before_press.clone() } else { Default::default() }, ctrl, false));
            } else {
                self.table_marquee = None;
            }
        }
        if (self.input.pressed || self.input.right_pressed) && self.hover(inner) {
            let i = hit(self);
            if self.input.right_pressed {
                self.focus = Some(id);
                if let Some(i) = i {
                    // On a chosen row the choice stays (the menu is for all)
                    if !set.contains(&i) {
                        set.clear();
                        set.insert(i);
                        anchor = i;
                    }
                    *selected = Some(i);
                    out.context = Some(i);
                }
            } else if multi && ctrl && i.is_some() {
                let i = i.unwrap();
                if !set.remove(&i) {
                    set.insert(i);
                }
                anchor = i;
                *selected = if set.contains(&i) { Some(i) } else { set.iter().next().copied() };
                self.last_click = None;
            } else if multi && (ctrl || shift) && i.is_none() {
                // below the rows with Ctrl or Shift: the choice stays (a
                // rectangle drawn from here adds to it)
            } else if multi && shift && i.is_some() {
                let i = i.unwrap();
                set = (anchor.min(i)..=anchor.max(i)).collect();
                *selected = Some(i);
                self.last_click = None;
            } else {
                *selected = i;
                match i {
                    // one of several chosen: they stay until it is let go
                    // (a drag takes them all)
                    Some(i) if multi && set.len() > 1 && set.contains(&i) && on_name(self, i) => {
                        self.table_pending = Some((id, i, self.input.mouse));
                        anchor = i;
                    }
                    _ => {
                        set.clear();
                        if let Some(i) = i {
                            set.insert(i);
                            anchor = i;
                        }
                    }
                }
                if let Some(i) = i {
                    let now = std::time::Instant::now();
                    if let Some((lid, li, t)) = self.last_click {
                        if lid == id && li == i && now.duration_since(t).as_millis() < 500 {
                            out.activated = Some(i);
                        }
                    }
                    self.last_click = if out.activated.is_some() { None } else { Some((id, i, now)) };
                }
            }
        }
        // The selection rectangle follows the pointer while the button is down
        let six = self.u(6.0);
        if let Some((mid, start, base, flip, shown)) = self.table_marquee.as_mut() {
            if *mid == id {
                let (mx, my) = self.input.mouse;
                let cy = my - body.y + scroll;
                if !*shown && ((mx - start.0).abs() > six || (cy - start.1).abs() > six) {
                    *shown = true;
                    self.last_click = None;
                }
                if *shown {
                    let (y0, y1) = (start.1.min(cy).max(0.0), start.1.max(cy));
                    let hit: std::collections::BTreeSet<usize> = if y1 <= 0.0 {
                        Default::default()
                    } else {
                        ((y0 / rh) as usize..=((y1 / rh) as usize).min(rows.len().saturating_sub(1))).filter(|&k| k < rows.len()).collect()
                    };
                    set = if *flip { base.symmetric_difference(&hit).copied().collect() } else { base.union(&hit).copied().collect() };
                    *selected = hit.iter().next().copied().or_else(|| set.iter().next().copied());
                    if let Some(&f) = hit.iter().next() {
                        anchor = f;
                    }
                }
                out.marquee = true;
            }
        }
        if self.input.released {
            if let Some((pid, i, at)) = self.table_pending.take() {
                let (mx, my) = self.input.mouse;
                if pid == id && (mx - at.0).abs() <= self.u(6.0) && (my - at.1).abs() <= self.u(6.0) && i < rows.len() {
                    set.clear();
                    set.insert(i);
                    anchor = i;
                    *selected = Some(i);
                }
            }
            if self.table_marquee.as_ref().is_some_and(|m| m.0 == id) {
                self.table_marquee = None;
            }
        }
        if moved {
            if let Some(s) = *selected {
                if shift_moved {
                    set = (anchor.min(s)..=anchor.max(s)).collect();
                } else {
                    set.clear();
                    set.insert(s);
                    anchor = s;
                }
                let y = s as f32 * rh;
                if y < scroll {
                    scroll = y;
                }
                if y + rh > scroll + body.h {
                    scroll = y + rh - body.h;
                }
            }
        }
        if !multi {
            set.clear();
            if let Some(s) = *selected {
                set.insert(s);
            }
        }
        scroll = scroll.clamp(0.0, (content - body.h).max(0.0));
        let th = self.theme;
        self.canvas.fill_rounded(r, self.u(6.0), th.surface);
        // Column positions
        let fixed: f32 = columns.iter().map(|c| self.u(c.width)).sum();
        let pad = self.u(10.0);
        let mut xs = Vec::new();
        let mut x = r.x + pad;
        for c in columns {
            let w = if c.width <= 0.0 { (inner.w - fixed - 2.0 * pad).max(self.u(60.0)) } else { self.u(c.width) };
            xs.push((x, w));
            x += w;
        }
        let px = self.font_px();
        let ty_h = self.u(4.0);
        let head = Rect::new(r.x, r.y, r.w, hh);
        let head_click = self.input.pressed && self.hover(head);
        for (k, (c, &(x, w))) in columns.iter().zip(xs.iter()).enumerate() {
            if head_click && self.input.mouse.0 >= x && self.input.mouse.0 < x + w {
                out.header = Some(k);
            }
            let tx = if c.right { x + w - self.u(12.0) - self.face.width(c.title, px * 0.9) } else { x };
            self.canvas.push_clip(Rect::new(x, r.y, w - self.u(8.0), hh));
            self.draw_text(true, tx, r.y + ty_h, c.title, px * 0.9, th.dim);
            self.canvas.pop_clip();
        }
        self.canvas.fill_rect(Rect::new(r.x, (r.y + hh - 1.0).round(), r.w, 1.0), th.border);
        self.canvas.push_clip(body.shrink(1.0));
        let first = (scroll / rh) as usize;
        let isz = (self.line_h() * 0.9).round();
        for i in first..rows.len() {
            let y = body.y + i as f32 * rh - scroll;
            if y > body.bottom() {
                break;
            }
            if Some(i) == *selected || set.contains(&i) {
                self.canvas.fill_rect(Rect::new(r.x + 2.0, y.round(), inner.w - 4.0, rh), if focused { th.selection } else { th.surface_hover });
            }
            for (ci, (cell, &(x, w))) in rows[i].cells.iter().zip(xs.iter()).enumerate() {
                let mut tx = x;
                if ci == 0 && rows[i].icon != Icon::None {
                    self.icon(rows[i].icon, x, y + (rh - isz) / 2.0, isz);
                    tx += isz + self.u(8.0);
                }
                let col = columns.get(ci).copied().unwrap_or(Column { title: "", width: 0.0, right: false });
                if col.right {
                    tx = x + w - self.u(12.0) - self.face.width(cell, px);
                }
                self.canvas.push_clip(Rect::new(x, y, w - self.u(8.0), rh));
                let c = match (ci, rows[i].icon) {
                    (0, Icon::Dot(k)) => k,
                    (0, _) => th.text,
                    _ => th.dim,
                };
                self.draw_text(false, tx, y + self.u(4.0), cell, px, c);
                self.canvas.pop_clip();
            }
        }
        if let Some((mid, start, _, _, true)) = &self.table_marquee {
            if *mid == id {
                let a = (start.0, body.y + start.1 - scroll);
                let m = self.input.mouse;
                self.draw_marquee(a, m);
            }
        }
        self.canvas.pop_clip();
        self.scrollbar(body, content, &mut scroll, id);
        self.canvas.stroke_rounded(r, self.u(6.0), 1.0, if focused { th.accent } else { th.border });
        self.focus_ring(r, focused);
        self.scrolls.insert(id, scroll);
        out.changed = *selected != before;
        self.multi.insert(id, (set, anchor));
        out
    }

    /// Give the keyboard focus to a widget by name only if nothing has it
    pub fn focus_if_none(&mut self, name: &str) {
        if self.focus.is_none() {
            self.focus = Some(self.id(name));
        }
    }

    /// Whether the widget with this name has the focus
    pub fn has_focus(&self, name: &str) -> bool {
        self.focus == Some(self.id(name))
    }

    /// A tree: Right opens a node, Left closes it, a click on the
    /// triangle toggles it. Returns the selected node's labels from the
    /// root when the selection changed.
    pub fn tree(&mut self, name: &str, roots: &[TreeNode], h: f32) -> Option<Vec<String>> {
        let id = self.id(name);
        // The visible rows: (id, depth, path, has children)
        let mut rows: Vec<(Id, usize, Vec<String>, bool)> = Vec::new();
        fn walk(ui: &Ui, nodes: &[TreeNode], parent: Id, depth: usize, path: &mut Vec<String>, rows: &mut Vec<(Id, usize, Vec<String>, bool)>) {
            for n in nodes {
                let nid = hash(parent, &n.label);
                path.push(n.label.clone());
                rows.push((nid, depth, path.clone(), !n.children.is_empty()));
                if ui.open_nodes.contains(&nid) {
                    walk(ui, &n.children, nid, depth + 1, path, rows);
                }
                path.pop();
            }
        }
        walk(self, roots, id, 0, &mut Vec::new(), &mut rows);
        let r = self.alloc(0.0, self.u(h));
        let focused = self.focusable(id, r);
        let rh = self.line_h() + self.u(8.0);
        let indent = self.u(18.0);
        let mut scroll = *self.scrolls.get(&id).unwrap_or(&0.0);
        if self.hover(r) && self.input.wheel != 0.0 {
            scroll -= self.input.wheel * rh * 3.0;
            self.input.wheel = 0.0;
        }
        let sel = self.selected_node.get(&id).copied();
        let mut cur = sel.and_then(|s| rows.iter().position(|row| row.0 == s));
        let before = cur;
        let mut toggled = false;
        for k in self.keys_for(id) {
            if rows.is_empty() {
                break;
            }
            match k.usage {
                keys::DOWN => cur = Some(cur.map_or(0, |c| (c + 1).min(rows.len() - 1))),
                keys::UP => cur = Some(cur.map_or(0, |c| c.saturating_sub(1))),
                keys::RIGHT => {
                    if let Some(c) = cur {
                        if rows[c].3 {
                            self.open_nodes.insert(rows[c].0);
                            toggled = true;
                        }
                    }
                }
                keys::LEFT => {
                    if let Some(c) = cur {
                        if self.open_nodes.remove(&rows[c].0) {
                            toggled = true;
                        }
                    }
                }
                _ => {}
            }
        }
        if self.input.pressed && self.hover(r) {
            let i = ((self.input.mouse.1 - r.y + scroll) / rh) as usize;
            if i < rows.len() {
                let tri_x = r.x + self.u(8.0) + rows[i].1 as f32 * indent;
                if rows[i].3 && self.input.mouse.0 < tri_x + self.u(16.0) {
                    if !self.open_nodes.remove(&rows[i].0) {
                        self.open_nodes.insert(rows[i].0);
                    }
                    toggled = true;
                }
                cur = Some(i);
            }
        }
        if toggled {
            self.redraw = true; // the rows change: draw again with them
        }
        let content = rows.len() as f32 * rh;
        if let Some(c) = cur {
            self.selected_node.insert(id, rows[c].0);
            if cur != before {
                let y = c as f32 * rh;
                if y < scroll {
                    scroll = y;
                }
                if y + rh > scroll + r.h {
                    scroll = y + rh - r.h;
                }
            }
        }
        scroll = scroll.clamp(0.0, (content - r.h).max(0.0));
        let th = self.theme;
        self.canvas.fill_rounded(r, self.u(6.0), th.surface);
        self.canvas.push_clip(r.shrink(1.0));
        let px = self.font_px();
        let s = self.scale;
        for (i, row) in rows.iter().enumerate() {
            let y = r.y + i as f32 * rh - scroll;
            if y + rh < r.y || y > r.bottom() {
                continue;
            }
            if Some(i) == cur {
                self.canvas.fill_rect(Rect::new(r.x + 2.0, y.round(), r.w - self.u(14.0), rh), if focused { th.selection } else { th.surface_hover });
            }
            let x = r.x + self.u(8.0) + row.1 as f32 * indent;
            if row.3 {
                // A triangle: right when closed, down when open
                let mut pb = tiny_skia::PathBuilder::new();
                let (cx, cy) = (x + 6.0 * s, y + rh / 2.0);
                if self.open_nodes.contains(&row.0) {
                    pb.move_to(cx - 5.0 * s, cy - 3.0 * s);
                    pb.line_to(cx + 5.0 * s, cy - 3.0 * s);
                    pb.line_to(cx, cy + 4.0 * s);
                } else {
                    pb.move_to(cx - 3.0 * s, cy - 5.0 * s);
                    pb.line_to(cx + 4.0 * s, cy);
                    pb.line_to(cx - 3.0 * s, cy + 5.0 * s);
                }
                pb.close();
                if let Some(p) = pb.finish() {
                    self.canvas.fill_path(&p, th.dim);
                }
            }
            let label = row.2.last().unwrap().clone();
            self.draw_text(false, x + self.u(18.0), y + self.u(4.0), &label, px, th.text);
        }
        self.canvas.pop_clip();
        self.scrollbar(r, content, &mut scroll, id);
        self.canvas.stroke_rounded(r, self.u(6.0), 1.0, if focused { th.accent } else { th.border });
        self.focus_ring(r, focused);
        self.scrolls.insert(id, scroll);
        if cur != before {
            cur.map(|c| rows[c].2.clone())
        } else {
            None
        }
    }

    /// A scrolled area filling the rest of the window but `reserve` (in
    /// unscaled pixels) below it: a page that scrolls when the window is
    /// smaller than what it shows
    pub fn scroll_page(&mut self, name: &str, reserve: f32, f: impl FnOnce(&mut Ui)) {
        let h = (self.remaining_height() / self.scale - reserve).max(40.0);
        self.scroll_area(name, h, f);
    }

    /// A scrolled area of height h holding what f draws
    /// The scroll area `name` (at this level) at its end when next drawn
    /// (a conversation's newest lines; LB9 2026-12-11)
    pub fn scroll_to_end(&mut self, name: &str) {
        let id = self.id(name);
        self.scrolls.insert(id, f32::MAX);
        self.redraw = true;
    }

    pub fn scroll_area(&mut self, name: &str, h: f32, f: impl FnOnce(&mut Ui)) {
        let id = self.id(name);
        let r = self.alloc(0.0, self.u(h));
        let mut scroll = *self.scrolls.get(&id).unwrap_or(&0.0);
        let content = *self.heights.get(&id).unwrap_or(&0.0);
        scroll = scroll.clamp(0.0, (content - r.h).max(0.0));
        self.canvas.push_clip(r);
        let pad = self.u(4.0);
        self.layouts.push(Layout {
            dir: Dir::Column,
            x: r.x + pad,
            y: r.y + pad - scroll,
            width: r.w - self.u(16.0),
            start_x: r.x + pad,
            start_y: r.y + pad - scroll,
            max: 0.0,
            bottom: r.y + r.h - pad - scroll,
        });
        self.push_id(name);
        f(self);
        self.pop_id();
        let l = self.layouts.pop().unwrap();
        self.canvas.pop_clip();
        let used = l.y - l.start_y + pad;
        if (used - content).abs() > 0.5 {
            self.redraw = true;
        }
        self.heights.insert(id, used);
        // The wheel, unless a list or text area inside took it
        if self.hover(r) && self.input.wheel != 0.0 {
            scroll = (scroll - self.input.wheel * self.line_h() * 3.0).clamp(0.0, (used - r.h).max(0.0));
            self.input.wheel = 0.0;
            self.redraw = true;
        }
        self.scrollbar(r, used, &mut scroll, id);
        self.scrolls.insert(id, scroll);
    }

    /// Tabs: the selected one in *selected; Left and Right when focused
    pub fn tabs(&mut self, name: &str, labels: &[&str], selected: &mut usize) -> bool {
        let id = self.id(name);
        let px = self.font_px();
        let h = self.row_h();
        let r = self.alloc(0.0, h);
        let focused = self.focusable(id, r);
        let before = *selected;
        for k in self.keys_for(id) {
            match k.usage {
                keys::RIGHT => *selected = (*selected + 1).min(labels.len() - 1),
                keys::LEFT => *selected = selected.saturating_sub(1),
                _ => {}
            }
        }
        let th = self.theme;
        let mut x = r.x;
        for (i, l) in labels.iter().enumerate() {
            let w = self.face.width(l, px) + self.u(28.0);
            let t = Rect::new(x, r.y, w, h);
            if self.input.pressed && self.hover(t) {
                *selected = i;
            }
            if i == *selected {
                self.canvas.fill_rounded(Rect::new(t.x, t.y, t.w, t.h + self.u(6.0)), self.u(6.0), th.surface_hi);
            }
            let c = if i == *selected { th.text } else { th.dim };
            self.draw_text(false, x + self.u(14.0), r.y + self.u(6.0), l, px, c);
            if i == *selected {
                self.canvas.fill_rect(Rect::new(t.x + self.u(10.0), t.bottom() - self.u(3.0), t.w - self.u(20.0), self.u(2.0)), th.accent);
            }
            x += w + self.u(4.0);
        }
        self.canvas.fill_rect(Rect::new(r.x, r.bottom(), r.w, 1.0), th.border);
        self.focus_ring(Rect::new(r.x, r.y, x - r.x, h), focused);
        *selected != before
    }

    /// A menu bar: (menu, item) when an item is chosen. F10 opens the
    /// first menu; arrows move; Enter chooses; Esc or a click elsewhere
    /// closes.
    pub fn menu_bar(&mut self, menus: &[(&str, &[&str])]) -> Option<(usize, usize)> {
        let px = self.font_px();
        let h = self.row_h();
        // The bar spans the window, above the padding
        let r = Rect::new(0.0, 0.0, self.canvas.width(), h);
        {
            let top = h + self.u(12.0);
            let l = self.layouts.last_mut().unwrap();
            if l.y < top {
                l.y = top;
                l.start_y = l.y;
            }
        }
        let th = self.theme;
        self.canvas.fill_rect(r, th.surface);
        self.canvas.fill_rect(Rect::new(0.0, h - 1.0, r.w, 1.0), th.border);
        // Title positions
        let mut titles = Vec::new();
        let mut x = self.u(6.0);
        for (t, _) in menus {
            let w = self.face.width(t, px) + self.u(24.0);
            titles.push(Rect::new(x, 0.0, w, h));
            x += w;
        }
        let rh = self.row_h();
        let drop = |ui: &Ui, m: usize| -> Rect {
            let px = ui.font_px();
            let mut w: f32 = 120.0 * ui.scale;
            for it in menus[m].1 {
                w = w.max(ui.face_width_estimate(it, px) + 40.0 * ui.scale);
            }
            Rect::new(titles[m].x, h, w, menus[m].1.len() as f32 * rh + 8.0 * ui.scale)
        };
        let mut chosen = None;
        let mut open = self.menu.as_ref().filter(|m| m.menu != usize::MAX).map(|m| (m.menu, m.item));
        if self.modal || self.popup_id.is_some() {
            open = None;
        }
        // Keys: F10 opens; while open, the menu has them all
        let mut close = false;
        for i in 0..self.input.keys.len() {
            if self.consumed.contains(&i) || self.modal {
                continue;
            }
            let k = self.input.keys[i].clone();
            match open {
                None => {
                    if k.usage == keys::F10 {
                        open = Some((0, 0));
                        self.consumed.insert(i);
                    }
                }
                Some((m, it)) => {
                    self.consumed.insert(i);
                    let n = menus[m].1.len();
                    match k.usage {
                        keys::ESC | keys::F10 => close = true,
                        keys::DOWN => open = Some((m, (it + 1) % n)),
                        keys::UP => open = Some((m, (it + n - 1) % n)),
                        keys::RIGHT => open = Some(((m + 1) % menus.len(), 0)),
                        keys::LEFT => open = Some(((m + menus.len() - 1) % menus.len(), 0)),
                        keys::ENTER | keys::KP_ENTER | keys::SPACE => {
                            chosen = Some((m, it));
                            close = true;
                        }
                        _ => {}
                    }
                }
            }
        }
        // The mouse
        let (mx, my) = self.input.mouse;
        if self.input.pressed && !self.modal {
            let on_title = titles.iter().position(|t| t.contains(mx, my));
            match (open, on_title) {
                (Some((m, _)), Some(t)) if t == m => close = true,
                (_, Some(t)) => open = Some((t, 0)),
                (Some((m, _)), None) => {
                    let d = drop(self, m);
                    if !d.contains(mx, my) {
                        close = true;
                    }
                }
                _ => {}
            }
        }
        if let Some((m, _)) = open {
            let d = drop(self, m);
            if d.contains(mx, my) {
                let i = ((my - d.y - 4.0 * self.scale) / rh).floor().max(0.0) as usize;
                if i < menus[m].1.len() {
                    open = Some((m, i));
                    if self.input.released && self.menu_was_open {
                        chosen = Some((m, i));
                        close = true;
                    }
                }
            }
            // Moving over another title while open switches menus
            if let Some(t) = titles.iter().position(|t| t.contains(mx, my)) {
                if t != m {
                    open = Some((t, 0));
                }
            }
        }
        if close {
            open = None;
        }
        // Draw the titles
        for (i, (t, _)) in menus.iter().enumerate() {
            let tr = titles[i];
            if open.map(|o| o.0) == Some(i) {
                self.canvas.fill_rect(Rect::new(tr.x, tr.y + 2.0, tr.w, tr.h - 3.0), th.surface_hi);
            }
            self.draw_text(false, tr.x + self.u(12.0), self.u(6.0), t, px, th.text);
        }
        if self.popup_id.is_some() {
            return chosen;
        }
        self.menu = open.map(|(m, i)| OpenMenu {
            menu: m,
            item: i,
            rect: drop(self, m),
            items: menus[m].1.iter().map(|s| s.to_string()).collect(),
        });
        if self.menu.is_some() != self.menu_was_open || chosen.is_some() {
            self.redraw = true;
        }
        chosen
    }

    // ---- pop-up menus (2026-12-04, the browser) ----

    /// Open a pop-up menu at x, y (its top left; kept inside the window):
    /// items, "-" for a separator. popup(name) says what is chosen.
    pub fn open_popup(&mut self, name: &str, x: f32, y: f32, items: &[String]) {
        // The right press that opened it is spent (2026-12-22, the
        // browser's tab menu): left in, the menu, opened below the pointer,
        // took it for a press outside itself and closed in the same frame
        self.input.right_pressed = false;
        let px = self.font_px();
        let mut w: f32 = 160.0 * self.scale;
        for it in items {
            let t = it.trim_start_matches('\u{2}');
            let tw = match t.split_once('\t') {
                Some((l, k)) => self.face.width(l, px) + self.face.width(k, px * 0.9) + 48.0 * self.scale,
                None => self.face.width(t, px),
            };
            w = w.max(tw + 40.0 * self.scale);
        }
        let rows = self.menu_rows(items);
        let h = rows.last().map(|r| r.0 + r.1).unwrap_or(0.0) + 8.0 * self.scale;
        let (cw, ch) = (self.canvas.width(), self.canvas.height());
        let (x, y) = if self.popups {
            // It may leave the window: kept inside only when it fits
            let x = if x + w > cw && w <= cw { cw - w } else { x };
            let y = if y + h <= ch {
                y
            } else if y - h >= 0.0 {
                y - h
            } else if h <= ch {
                ch - h
            } else {
                y
            };
            (x, y)
        } else {
            (x.min(cw - w).max(0.0), if y + h > ch { (y - h).max(0.0) } else { y })
        };
        let first = items.iter().position(|i| i != "-" && !i.starts_with('\u{2}')).unwrap_or(0);
        self.menu = Some(OpenMenu { menu: usize::MAX, item: first, rect: Rect::new(x, y, w, h), items: items.to_vec() });
        self.popup_id = Some(self.id(name));
        self.popup_pressed = false;
        self.popup_mouse = self.input.mouse;
        self.redraw = true;
    }

    /// Where each row of a drop-down is (its top and height): separators
    /// half a row
    fn menu_rows(&self, items: &[String]) -> Vec<(f32, f32)> {
        let rh = self.row_h();
        let mut y = 0.0;
        items
            .iter()
            .map(|it| {
                let h = if it == "-" { (rh / 2.0).round() } else { rh };
                let r = (y, h);
                y += h;
                r
            })
            .collect()
    }

    /// Close whatever menu is open (the compositor dismissed its pop-up)
    pub fn close_menu(&mut self) {
        if self.menu.take().is_some() {
            self.popup_id = None;
            self.redraw = true;
        }
    }

    /// Whether the pop-up menu name is open
    pub fn popup_is_open(&self, name: &str) -> bool {
        self.menu.is_some() && self.popup_id == Some(self.id(name))
    }

    /// Run the pop-up menu name (every frame): the item chosen, once.
    /// Arrows move, Enter chooses, Esc or a click outside closes.
    pub fn popup(&mut self, name: &str) -> Option<usize> {
        if !self.popup_is_open(name) || self.modal {
            return None;
        }
        let m = self.menu.as_ref().unwrap();
        let (rect, mut item, n) = (m.rect, m.item, m.items.len());
        let sep: Vec<bool> = m.items.iter().map(|i| i == "-" || i.starts_with('\u{2}')).collect();
        let rows = self.menu_rows(&m.items.clone());
        let mut chosen = None;
        let mut close = false;
        for i in 0..self.input.keys.len() {
            if self.consumed.contains(&i) {
                continue;
            }
            self.consumed.insert(i);
            let k = self.input.keys[i].clone();
            match k.usage {
                keys::ESC => close = true,
                keys::DOWN | keys::UP => {
                    for _ in 0..n {
                        item = if k.usage == keys::DOWN { (item + 1) % n } else { (item + n - 1) % n };
                        if !sep[item] {
                            break;
                        }
                    }
                }
                keys::ENTER | keys::KP_ENTER | keys::SPACE => {
                    chosen = Some(item);
                    close = true;
                }
                _ => {}
            }
        }
        let (mx, my) = self.input.mouse;
        let over = if rect.contains(mx, my) {
            let yy = my - rect.y - 4.0 * self.scale;
            let i = rows.iter().position(|&(ry, rh)| yy >= ry && yy < ry + rh).unwrap_or(n);
            if i < n && !sep[i] { Some(i) } else { None }
        } else {
            None
        };
        // The row under the pointer once it moves (keys choose otherwise)
        let moved = (mx, my) != self.popup_mouse;
        self.popup_mouse = (mx, my);
        if let Some(i) = over.filter(|_| moved) {
            if i != item {
                item = i;
                self.redraw = true;
            }
        }
        if self.input.pressed {
            if rect.contains(mx, my) {
                self.popup_pressed = true;
            } else {
                close = true;
            }
        }
        if self.input.right_pressed && !rect.contains(mx, my) {
            close = true;
        }
        if self.input.released && self.popup_pressed {
            if let Some(i) = over {
                chosen = Some(i);
                close = true;
            }
        }
        if close {
            self.menu = None;
            self.popup_id = None;
            self.redraw = true;
            // the click that closed it does not reach what is under it
            self.input.pressed = false;
            self.input.released = false;
        } else if let Some(m) = self.menu.as_mut() {
            m.item = item;
        }
        chosen
    }

    // ---- for programs that take input themselves (2026-12-04, the
    // browser's page) ----

    /// The keys no widget has taken (and none will: they are taken now),
    /// none while a menu or dialog has them
    pub fn take_keys(&mut self) -> Vec<Key> {
        if self.blocked() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (i, k) in self.input.keys.iter().enumerate() {
            if !self.consumed.contains(&i) {
                out.push(k.clone());
                self.consumed.insert(i);
            }
        }
        out
    }

    /// Key i of input.keys is used (a shortcut): no widget gets it
    pub fn consume_key(&mut self, i: usize) {
        self.consumed.insert(i);
    }

    pub fn key_consumed(&self, i: usize) -> bool {
        self.consumed.contains(&i)
    }

    /// Whether the mouse and keys reach the window's widgets (no menu or
    /// dialog over them)
    pub fn input_free(&self) -> bool {
        !self.blocked()
    }

    /// No widget has the keyboard focus
    pub fn clear_focus(&mut self) {
        if self.focus.is_some() {
            self.focus = None;
            self.redraw = true;
        }
    }

    /// The selection rectangle (marquee) between two points, as the
    /// desktop and the tables draw it (0.3.0)
    pub fn draw_marquee(&mut self, a: (f32, f32), b: (f32, f32)) {
        let r = Rect::new(a.0.min(b.0).round(), a.1.min(b.1).round(), (a.0 - b.0).abs().round().max(1.0), (a.1 - b.1).abs().round().max(1.0));
        let c = self.theme.accent;
        self.canvas.fill_rect_alpha(r, c, 56);
        self.canvas.stroke_rounded(r, 0.0, 1.0, c);
    }

    pub fn clipboard_get(&mut self) -> String {
        self.platform.clipboard_get()
    }

    pub fn clipboard_set(&mut self, text: &str) {
        self.platform.clipboard_set(text);
    }

    /// Select all of text field name's text (the address bar, focused)
    pub fn select_all(&mut self, name: &str, text: &str) {
        let id = self.id(name);
        let st = self.texts.entry(id).or_default();
        st.anchor = 0;
        st.cursor = text.chars().count();
    }

    /// Characters start..end of a text field selected (the cursor at end;
    /// 2026-12-04: a file's name without its extension, for renaming)
    pub fn select_range(&mut self, name: &str, start: usize, end: usize) {
        let id = self.id(name);
        let st = self.texts.entry(id).or_default();
        st.anchor = start;
        st.cursor = end;
    }

    /// A flat button of w x h pixels (no border: a toolbar's) that the
    /// caller draws its picture into; disabled ones take no clicks
    pub fn tool_button(&mut self, name: &str, w: f32, h: f32, enabled: bool) -> ButtonResponse {
        let id = self.id(name);
        let r = self.alloc(w, h);
        let hot = enabled && self.hover(r);
        if enabled && self.input.pressed && hot {
            self.active = Some(id);
        }
        let clicked = enabled && self.input.released && self.active == Some(id) && hot;
        let right = enabled && self.input.right_pressed && hot;
        let th = self.theme;
        if hot {
            let pressed = self.active == Some(id) && self.input.down;
            self.canvas.fill_rounded(r, self.u(6.0), if pressed { th.selection } else { th.surface_hover });
        }
        ButtonResponse { clicked, right_clicked: right, rect: r }
    }

    fn face_width_estimate(&self, text: &str, px: f32) -> f32 {
        // Without the cache (immutable): an average advance
        text.chars().count() as f32 * px * 0.55
    }

    /// A modal dialog over the window (the message may have several lines):
    /// Some(button index) when a button is chosen (Esc: the last one). Call it every frame while it is up,
    /// after the rest of the window.
    pub fn dialog(&mut self, title: &str, message: &str, buttons: &[&str]) -> Option<usize> {
        self.modal_now = true;
        let (w, h) = (self.canvas.width(), self.canvas.height());
        let th = self.theme;
        let s = self.scale;
        // Dim the window behind
        let data = self.canvas.pixmap.data_mut();
        for p in data.chunks_exact_mut(4) {
            p[0] = (p[0] as u32 * 45 / 100) as u8;
            p[1] = (p[1] as u32 * 45 / 100) as u8;
            p[2] = (p[2] as u32 * 45 / 100) as u8;
        }
        let px = self.font_px();
        // (2026-12-22, G4: the box was as wide as the message only, and a
        // long row of buttons, right-aligned from its right edge, ran out
        // of it on the left; FoxLabs' "Clear every report?") Now as wide
        // as the title, the message and the buttons, within the window;
        // where that does not fit, the message wraps by word and the
        // buttons go on more rows
        let gap = 10.0 * s;
        let margin = 24.0 * s;
        let bws: Vec<f32> = buttons.iter().map(|b| self.face.width(b, px) + 32.0 * s).collect();
        let row_w = bws.iter().sum::<f32>() + gap * bws.len().saturating_sub(1) as f32;
        let title_w = self.bold.width(title, px * 1.15);
        let widest = message.split('\n').map(|l| self.face.width(l, px)).fold(0.0, f32::max);
        let dw = (widest.max(title_w).max(row_w) + 2.0 * margin).max(320.0 * s).min(w - 40.0 * s).round();
        let inner = dw - 2.0 * margin;
        let mut lines: Vec<String> = Vec::new();
        for l in message.split('\n') {
            let mut line = String::new();
            for word in l.split(' ') {
                let t = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                if !line.is_empty() && self.face.width(&t, px) > inner {
                    lines.push(std::mem::replace(&mut line, word.to_string()));
                } else {
                    line = t;
                }
            }
            lines.push(line);
        }
        // the buttons' rows, in order, each right-aligned
        let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
        let mut used = 0.0;
        for (i, &bw) in bws.iter().enumerate() {
            let need = if rows.last().unwrap().is_empty() { bw } else { used + gap + bw };
            if !rows.last().unwrap().is_empty() && need > inner {
                rows.push(Vec::new());
                used = bw;
            } else {
                used = need;
            }
            rows.last_mut().unwrap().push(i);
        }
        let lh = self.line_h() + 4.0 * s;
        let bh = self.row_h();
        let dh = 126.0 * s + lines.len() as f32 * lh + (rows.len() - 1) as f32 * (bh + gap);
        let d = Rect::new(((w - dw) / 2.0).round(), ((h - dh) / 2.0).round(), dw, dh);
        self.canvas.fill_rounded(Rect::new(d.x + 4.0 * s, d.y + 6.0 * s, d.w, d.h), 10.0 * s, 0x101118);
        self.canvas.fill_rounded(d, 10.0 * s, th.surface);
        self.canvas.stroke_rounded(d, 10.0 * s, 1.0, th.accent);
        self.draw_text(true, d.x + margin, d.y + 20.0 * s, title, px * 1.15, th.text);
        for (i, l) in lines.iter().enumerate() {
            self.draw_text(false, d.x + margin, d.y + 56.0 * s + i as f32 * lh, l, px, th.dim);
        }
        // The buttons, right-aligned (the last row at the bottom); the
        // first has the focus
        let mut rects = vec![Rect::new(0.0, 0.0, 0.0, 0.0); buttons.len()];
        for (k, row) in rows.iter().enumerate() {
            let y = d.bottom() - bh - 20.0 * s - (rows.len() - 1 - k) as f32 * (bh + gap);
            let mut x = d.right() - margin;
            for &i in row.iter().rev() {
                x -= bws[i];
                rects[i] = Rect::new(x, y, bws[i], bh);
                x -= gap;
            }
        }
        if overflow_check() {
            for (i, r) in rects.iter().enumerate() {
                if r.x < d.x || r.right() > d.right() {
                    overflow(&format!("dialog \"{title}\": button \"{}\" outside the box", buttons[i]));
                }
            }
        }
        let focus_id = hash(0xd1a1, title);
        let mut sel = self.texts.get(&focus_id).map(|t| t.cursor).unwrap_or(0).min(buttons.len() - 1);
        let mut chosen = None;
        for i in 0..self.input.keys.len() {
            if self.consumed.contains(&i) {
                continue;
            }
            self.consumed.insert(i);
            let k = &self.input.keys[i];
            match k.usage {
                keys::TAB | keys::RIGHT => sel = (sel + 1) % buttons.len(),
                keys::LEFT => sel = (sel + buttons.len() - 1) % buttons.len(),
                keys::ENTER | keys::KP_ENTER | keys::SPACE => chosen = Some(sel),
                keys::ESC => chosen = Some(buttons.len() - 1),
                _ => {}
            }
        }
        self.focus_move = 0; // Tab moved the dialog's focus, not the window's
        for (i, r) in rects.iter().enumerate() {
            let hot = r.contains(self.input.mouse.0, self.input.mouse.1);
            if hot && self.input.released {
                chosen = Some(i);
            }
            let primary = i == sel;
            self.canvas.fill_rounded(*r, 6.0 * s, if primary { th.accent } else if hot { th.surface_hi } else { th.background });
            self.canvas.stroke_rounded(*r, 6.0 * s, 1.0, th.border);
            let tw = self.face.width(buttons[i], px);
            let c = if primary { th.accent_text } else { th.text };
            self.draw_text(false, r.x + (r.w - tw) / 2.0, r.y + 6.0 * s, buttons[i], px, c);
        }
        self.texts.insert(focus_id, TextState { cursor: sel, anchor: 0, ..Default::default() });
        if chosen.is_some() {
            self.texts.remove(&focus_id);
            self.redraw = true;
        }
        chosen
    }

    /// A modal dialog with a list to choose from (Files' "Choose another
    /// app…", 2026-12-21): `sel` is the row chosen (arrows, Home, End, a
    /// click, the wheel); Some(Some(row)) when it is taken (Enter, a double
    /// click, the `ok` button), Some(None) when cancelled (Esc, Cancel).
    /// Call it every frame while it is up, after the rest of the window.
    pub fn choose_dialog(&mut self, title: &str, message: &str, items: &[String], sel: &mut usize, ok: &str) -> Option<Option<usize>> {
        self.modal_now = true;
        let (w, h) = (self.canvas.width(), self.canvas.height());
        let th = self.theme;
        let s = self.scale;
        let data = self.canvas.pixmap.data_mut();
        for p in data.chunks_exact_mut(4) {
            p[0] = (p[0] as u32 * 45 / 100) as u8;
            p[1] = (p[1] as u32 * 45 / 100) as u8;
            p[2] = (p[2] as u32 * 45 / 100) as u8;
        }
        let px = self.font_px();
        let mut widest = self.face.width(message, px);
        for l in items {
            widest = widest.max(self.face.width(l, px));
        }
        // (and its title and two buttons: G4, 2026-12-22)
        widest = widest.max(self.bold.width(title, px * 1.15)).max(self.face.width(ok, px) + self.face.width("Cancel", px) + 74.0 * s);
        let dw = (widest + 64.0 * s).max(360.0 * s).min(w - 40.0 * s);
        let rh = self.line_h() + 8.0 * s;
        let room = ((h - 40.0 * s - 170.0 * s) / rh).floor().max(3.0) as usize;
        let shown = items.len().clamp(1, room.min(8));
        let dh = 150.0 * s + shown as f32 * rh;
        let d = Rect::new(((w - dw) / 2.0).round(), ((h - dh) / 2.0).round(), dw.round(), dh);
        self.canvas.fill_rounded(Rect::new(d.x + 4.0 * s, d.y + 6.0 * s, d.w, d.h), 10.0 * s, 0x101118);
        self.canvas.fill_rounded(d, 10.0 * s, th.surface);
        self.canvas.stroke_rounded(d, 10.0 * s, 1.0, th.accent);
        self.draw_text(true, d.x + 24.0 * s, d.y + 20.0 * s, title, px * 1.15, th.text);
        self.draw_text(false, d.x + 24.0 * s, d.y + 52.0 * s, message, px, th.dim);
        let n = items.len();
        if n > 0 {
            *sel = (*sel).min(n - 1);
        }
        let state_id = hash(0xc4005e, title);
        let mut top = self.texts.get(&state_id).map(|t| t.anchor).unwrap_or(0);
        let mut chosen = None;
        for i in 0..self.input.keys.len() {
            if self.consumed.contains(&i) {
                continue;
            }
            self.consumed.insert(i);
            let k = &self.input.keys[i];
            match k.usage {
                keys::UP => *sel = sel.saturating_sub(1),
                keys::DOWN if n > 0 => *sel = (*sel + 1).min(n - 1),
                keys::PAGE_UP => *sel = sel.saturating_sub(shown),
                keys::PAGE_DOWN if n > 0 => *sel = (*sel + shown).min(n - 1),
                keys::HOME => *sel = 0,
                keys::END => *sel = n.saturating_sub(1),
                keys::ENTER | keys::KP_ENTER if n > 0 => chosen = Some(Some(*sel)),
                keys::ESC => chosen = Some(None),
                _ => {}
            }
        }
        self.focus_move = 0;
        let list = Rect::new(d.x + 16.0 * s, d.y + 80.0 * s, d.w - 32.0 * s, shown as f32 * rh);
        let (mx, my) = self.input.mouse;
        if list.contains(mx, my) && self.input.wheel != 0.0 {
            let step = if self.input.wheel > 0.0 { -1 } else { 1 };
            top = (top as i64 + step).clamp(0, n.saturating_sub(shown) as i64) as usize;
        }
        if *sel < top {
            top = *sel;
        } else if *sel >= top + shown {
            top = *sel + 1 - shown;
        }
        self.canvas.fill_rounded(list, 6.0 * s, th.background);
        self.canvas.stroke_rounded(list, 6.0 * s, 1.0, th.border);
        for (row, i) in (top..n.min(top + shown)).enumerate() {
            let r = Rect::new(list.x + 2.0 * s, list.y + row as f32 * rh, list.w - 4.0 * s, rh);
            if r.contains(mx, my) && self.input.pressed {
                let id = hash(state_id, "row");
                let now = std::time::Instant::now();
                let again = matches!(self.last_click, Some((l, j, t)) if l == id && j == i && now.duration_since(t).as_millis() < 500);
                *sel = i;
                if again {
                    chosen = Some(Some(i));
                    self.last_click = None;
                } else {
                    self.last_click = Some((id, i, now));
                }
            }
            if i == *sel {
                self.canvas.fill_rounded(r, 4.0 * s, th.selection);
            }
            self.draw_text(false, r.x + 10.0 * s, r.y + 4.0 * s, &items[i], px, th.text);
        }
        // The buttons, right-aligned: ok (when there is a row), Cancel
        let buttons = [ok, "Cancel"];
        let bh = self.row_h();
        let mut x = d.right() - 24.0 * s;
        let mut rects = Vec::new();
        for b in buttons.iter().rev() {
            let bw = self.face.width(b, px) + 32.0 * s;
            x -= bw;
            rects.push(Rect::new(x, d.bottom() - bh - 20.0 * s, bw, bh));
            x -= 10.0 * s;
        }
        rects.reverse();
        for (i, r) in rects.iter().enumerate() {
            let hot = r.contains(mx, my);
            if hot && self.input.released && (i == 1 || n > 0) {
                chosen = Some(if i == 0 { Some(*sel) } else { None });
            }
            let primary = i == 0 && n > 0;
            self.canvas.fill_rounded(*r, 6.0 * s, if primary { th.accent } else if hot { th.surface_hi } else { th.background });
            self.canvas.stroke_rounded(*r, 6.0 * s, 1.0, th.border);
            let tw = self.face.width(buttons[i], px);
            let c = if primary { th.accent_text } else { th.text };
            self.draw_text(false, r.x + (r.w - tw) / 2.0, r.y + 6.0 * s, buttons[i], px, c);
        }
        if chosen.is_some() {
            self.texts.remove(&state_id);
            self.redraw = true;
        } else {
            self.texts.insert(state_id, TextState { anchor: top, ..Default::default() });
        }
        chosen
    }

    /// Give the focus to a widget by name (e.g. the first field)
    pub fn set_focus(&mut self, name: &str) {
        self.focus = Some(self.id(name));
    }
}

/// Whether the overflow check is on (RX_UI_CHECK=overflow in the
/// environment: G4, 2026-12-22, `run-ui-overflow-test.sh`)
pub fn overflow_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("RX_UI_CHECK").is_ok_and(|v| v.split(',').any(|w| w == "overflow")))
}

/// One overflow found, said once per program on its standard error
/// ("ui: overflow: PROGRAM: WHAT")
fn overflow(what: &str) {
    use std::sync::Mutex;
    static SEEN: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let h = hash(0x0f10, what);
    let mut seen = SEEN.lock().unwrap();
    if seen.contains(&h) || seen.len() > 200 {
        return;
    }
    seen.push(h);
    let prog = std::env::args().next().unwrap_or_default();
    let prog = prog.rsplit('/').next().unwrap_or("?").to_string();
    eprintln!("ui: overflow: {prog}: {what}");
}

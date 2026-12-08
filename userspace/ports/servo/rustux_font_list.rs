/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! The system's fonts on Rustux (Rustica, 2026-12-07): Rustux has no
//! fontconfig, so the font files under /usr/share/fonts (and the user's
//! ~/.local/share/fonts) are read once with skrifa: each face's family
//! (the typographic family when it has one), weight, width and style.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use fonts_traits::{FontTemplate, FontTemplateDescriptor, LocalFontIdentifier};
use log::debug;
use read_fonts::{FileRef, FontRef};
use skrifa::attribute::Style;
use skrifa::string::StringId;
use skrifa::MetadataProvider;
use style::Atom;
use style::values::computed::font::GenericFontFamily;
use style::values::computed::{FontStyle, FontWeight, FontWidth};

use crate::platform::add_noto_fallback_families;
use crate::{
    EmojiPresentationPreference, FallbackFontSelectionOptions, FontIdentifier,
    LowercaseFontFamilyName,
};

struct Face {
    family: String,
    path: String,
    index: u16,
    weight: f32,
    width: f32,
    style: Style,
}

static FACES: LazyLock<Vec<Face>> = LazyLock::new(scan);

fn font_files(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() && depth < 4 {
            font_files(&p, out, depth + 1);
        } else if matches!(p.extension().and_then(|x| x.to_str()).map(|x| x.to_ascii_lowercase()).as_deref(), Some("ttf" | "otf" | "ttc" | "otc")) {
            out.push(p);
        }
    }
}

fn family_of(font: &FontRef) -> Option<String> {
    for id in [StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME] {
        if let Some(s) = font.localized_strings(id).english_or_first() {
            let s = s.to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

fn scan() -> Vec<Face> {
    let mut files = Vec::new();
    font_files(Path::new("/usr/share/fonts"), &mut files, 0);
    // (fonts from packages: fonts-cjk)
    font_files(Path::new("/opt/share/fonts"), &mut files, 0);
    if let Ok(home) = std::env::var("HOME") {
        font_files(&Path::new(&home).join(".local/share/fonts"), &mut files, 0);
    }
    files.sort();
    let mut faces = Vec::new();
    for path in files {
        let Ok(data) = std::fs::read(&path) else { continue };
        let Some(path_str) = path.to_str() else { continue };
        let fonts: Vec<FontRef> = match FileRef::new(&data) {
            Ok(FileRef::Font(f)) => vec![f],
            Ok(FileRef::Collection(c)) => c.iter().flatten().collect(),
            Err(_) => continue,
        };
        for (i, font) in fonts.iter().enumerate() {
            let Some(family) = family_of(font) else { continue };
            let a = font.attributes();
            debug!("font: {family} in {path_str} ({i})");
            faces.push(Face {
                family,
                path: path_str.to_string(),
                index: i as u16,
                weight: a.weight.value(),
                width: a.stretch.percentage(),
                style: a.style,
            });
        }
    }
    faces
}

pub(crate) fn for_each_available_family<F>(mut callback: F)
where
    F: FnMut(&str),
{
    let mut seen: Vec<&str> = Vec::new();
    for f in FACES.iter() {
        if !seen.contains(&f.family.as_str()) {
            seen.push(&f.family);
            callback(&f.family);
        }
    }
}

pub(crate) fn for_each_variation<F>(family_name: &str, mut callback: F)
where
    F: FnMut(FontTemplate),
{
    for f in FACES.iter().filter(|f| f.family.eq_ignore_ascii_case(family_name)) {
        let style = match f.style {
            Style::Normal => FontStyle::NORMAL,
            Style::Italic => FontStyle::ITALIC,
            Style::Oblique(angle) => FontStyle::oblique(angle.unwrap_or(14.0)),
        };
        let descriptor = FontTemplateDescriptor::new(
            FontWeight::from_float(f.weight),
            FontWidth::from_percentage(f.width),
            style,
        );
        let id = LocalFontIdentifier {
            path: Atom::from(f.path.as_str()),
            face_index: f.index,
            named_instance_index: 0,
        };
        callback(FontTemplate::new(FontIdentifier::Local(id), descriptor, None));
    }
}

pub fn fallback_font_families(options: FallbackFontSelectionOptions) -> Vec<&'static str> {
    let mut families = Vec::new();
    if options.presentation_preference == EmojiPresentationPreference::Emoji {
        families.push("Noto Color Emoji");
    }
    add_noto_fallback_families(options, &mut families);
    families.push("Noto Sans");
    families.push("Noto Serif");
    families.push("Inter");
    families.push("Noto Sans Mono");
    families.push("DejaVu Sans");
    families
}

pub(crate) fn default_system_generic_font_family(generic: GenericFontFamily) -> LowercaseFontFamilyName {
    // Rustica's fonts (files/usr/share/fonts): Noto Serif, Noto Sans,
    // Noto Sans Mono, Inter for the interface
    match generic {
        GenericFontFamily::None | GenericFontFamily::Serif => "Noto Serif",
        GenericFontFamily::SansSerif => "Noto Sans",
        GenericFontFamily::Monospace => "Noto Sans Mono",
        GenericFontFamily::Cursive | GenericFontFamily::Fantasy => "Noto Serif",
        GenericFontFamily::SystemUi => "Inter",
    }
    .into()
}

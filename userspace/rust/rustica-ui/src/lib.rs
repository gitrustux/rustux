// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! rustica-ui: Rustica's toolkit prototype (DESKTOP.md step F5,
//! docs/GUI.md). Our own small toolkit: 2D drawing with tiny-skia, text
//! with fontdue and the Inter font, PNG and JPEG images, and
//! immediate-mode widgets (buttons, text fields, a text editor field,
//! lists, trees, scroll areas, tabs, menus, dialogs) with keyboard
//! navigation, the Rustica and Dracula themes and integer scaling, in a window of the
//! compositor (rustica-window).
//!
//! ```no_run
//! rustica_ui::run("Hello", 300, 120, None, |ui, ctl| {
//!     ui.label("Hello, Rustica");
//!     if ui.button("Quit") { ctl.quit = true; }
//! }).unwrap();
//! ```

pub mod app;
/// Dates and times in the user's formats (the panel, Settings, Files)
pub mod clock;
pub mod gfx;
pub mod lab;
/// The network's state, for the panel and Settings (network step D6)
pub mod net;
pub mod sound;
pub mod ui;

pub use app::{run, Control, PopupHost, Request};
pub use rustica_window;
pub use tiny_skia;
pub use ui::{contrast, current_theme, list_themes, mod_files, MODS_DIR, theme_from_event, theme_named, user_theme_dir, valid_theme_name, ButtonResponse, Column, Icon, Key, Row, TableResponse, Theme, TreeNode, Ui, BLACKFOX, DRACULA, RUSTICA, SYSTEM_THEMES, THEMES, TOKENS};

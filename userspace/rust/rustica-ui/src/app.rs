// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Running a window: events from the compositor become the UI's input,
//! the program's frame function describes the window, and the result is
//! copied into the window's buffer and committed. A frame is drawn after
//! each mouse button change or key (so none is lost) and once more after
//! the rest of the waiting events.

use crate::gfx::Face;
use crate::ui::{Input, Key, Platform, Ui};
use rustica_window::{Event, Window};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

pub const FONT: &str = "/usr/share/fonts/inter/Inter-Regular.ttf";
pub const FONT_BOLD: &str = "/usr/share/fonts/inter/Inter-SemiBold.ttf";

struct Clipboard(Rc<RefCell<Window>>);

impl Platform for Clipboard {
    fn clipboard_get(&mut self) -> String {
        self.0.borrow_mut().clipboard().unwrap_or_default()
    }
    fn clipboard_set(&mut self, text: &str) {
        self.0.borrow_mut().set_clipboard(text);
    }
}

/// Shows the menu a frame drew outside the window (Ui::popup_out) as the
/// window's pop-up, and hides it when the menu closes (2026-12-04). A loop
/// calls show after each frame it commits; on Event::PopupDismiss it calls
/// dismissed and closes the menu (Ui::close_menu).
#[derive(Default)]
pub struct PopupHost {
    shown: Option<(rustica_window::Popup, (i32, i32, u32, u32))>,
}

impl PopupHost {
    pub fn show(&mut self, ui: &mut Ui, win: &mut Window) {
        match ui.popup_out.take() {
            Some((r, pic)) => {
                let place = (r.x as i32, r.y as i32, pic.pixmap.width(), pic.pixmap.height());
                let (old, at) = match self.shown.take() {
                    Some((p, at)) => (Some(p), Some(at)),
                    None => (None, None),
                };
                // Shown again only when it moved or changed size; else the
                // new picture is committed
                let p = if at == Some(place) {
                    old.ok_or(())
                } else {
                    win.popup_show(old, place.0, place.1, place.2, place.3).map_err(|_| ())
                };
                if let Ok(mut p) = p {
                    pic.copy_to(p.pixels());
                    win.popup_commit(&mut p);
                    self.shown = Some((p, place));
                }
            }
            None => self.hide(win),
        }
    }

    pub fn hide(&mut self, win: &mut Window) {
        if let Some((p, _)) = self.shown.take() {
            win.popup_hide(p);
        }
    }

    /// The compositor hid it (a press elsewhere, the window minimised)
    pub fn dismissed(&mut self, ui: &mut Ui, win: &mut Window) {
        self.hide(win);
        ui.close_menu();
    }
}

/// Something for the window system, asked for by the frame function
pub enum Request {
    /// Become the panel (rustica_window::ROLE_PANEL)
    SetRole(u32),
    /// (The panel) its edge, thickness and auto-hide
    SetPanel { edge: u32, size: i32, autohide: bool },
    /// Drag these paths (a line each) while the left button is held
    StartDrag(String),
    /// (The panel) activate a window
    Activate(i32),
    /// (The panel) ask a window to close
    Close(i32),
    /// (The panel) show a workspace, or (true) move the focused window there
    Workspace(u32, bool),
    /// (The panel) the overview opened (1), closed (0) or toggled (2)
    Overview(u32),
    Lock,
    Notify(String),
    Fullscreen(bool),
    /// The window's title (sent only when it changes)
    Title(String),
    /// The pointer's shape over the window (sent only when it changes;
    /// 2026-12-04, the browser)
    Cursor(rustica_window::Cursor),
    /// The window's smallest size, in units (2026-12-22: a web app's
    /// Window-Min-Size); the compositor keeps to it
    MinSize(u32, u32),
}

/// What the frame function asks for, and what it is told
#[derive(Default)]
pub struct Control {
    /// End the program after this frame
    pub quit: bool,
    /// Draw a frame again after this long even without input (a clock)
    pub wake_after: Option<Duration>,
    /// Requests, carried out after the frame
    pub requests: Vec<Request>,
    /// Events other than input since the last frame (window lists, focus,
    /// state); the frame function takes what it wants
    pub events: Vec<Event>,
    /// Wakes the loop from another thread (a frame is drawn)
    pub waker: Option<rustica_window::Waker>,
    /// Called when wake_after ends with no input: true draws a frame,
    /// false waits again (2026-12-04: the browser runs NetSurf's timers
    /// here and draws only when a page changed)
    pub tick: Option<Box<dyn FnMut(&mut Control) -> bool>>,
}

/// The scale: RUSTICA_SCALE=2 doubles everything; else the user's
/// setting (scale= in ~/.config/rustica.conf, which Settings writes); 1
/// otherwise
pub fn scale_from_env() -> f32 {
    let conf = || -> Option<String> {
        let home = std::env::var("HOME").ok()?;
        let text = std::fs::read_to_string(format!("{home}/.config/rustica.conf")).ok()?;
        text.lines().find_map(|l| l.trim().strip_prefix("scale=").map(|v| v.trim().to_string()))
    };
    match std::env::var("RUSTICA_SCALE").ok().or_else(conf).and_then(|s| s.parse::<f32>().ok()) {
        Some(s) if (1.0..=4.0).contains(&s) => s.round(),
        _ => 1.0,
    }
}

/// Open a window of w x h units and run frame until it asks to quit or
/// the window is closed. Without a position, RUSTICA_WINDOW_AT=X,Y (for
/// scripts and tests) gives one, else the compositor chooses.
pub fn run(title: &str, w: u32, h: u32, at: Option<(i32, i32)>, mut frame: impl FnMut(&mut Ui, &mut Control)) -> Result<(), String> {
    let scale = scale_from_env();
    let at = at.or_else(|| {
        let v = std::env::var("RUSTICA_WINDOW_AT").ok()?;
        let (x, y) = v.split_once(',')?;
        Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
    });
    let face = Face::load(FONT)?;
    let bold = Face::load(FONT_BOLD)?;
    let win = Window::new(title, (w as f32 * scale) as u32, (h as f32 * scale) as u32, at).map_err(|e| format!("no window: {e}"))?;
    let win = Rc::new(RefCell::new(win));
    let mut ui = Ui::new(face, bold, scale, Box::new(Clipboard(win.clone())));
    ui.popups = true;
    let mut popup = PopupHost::default();
    let mut ctl = Control::default();
    let mut shown_title = title.to_string();
    let mut shown_cursor = rustica_window::Cursor::Arrow;
    ctl.waker = Some(win.borrow().waker());
    let mut draw = |ui: &mut Ui, ctl: &mut Control, commit: bool| {
        loop {
            let (ww, wh) = {
                let w = win.borrow();
                (w.width(), w.height())
            };
            ui.begin(ww, wh);
            frame(ui, ctl);
            ui.end();
            // A frame that changed what is shown (a menu opened, the focus
            // moved) runs again so the picture is current
            if !ui.redraw || ctl.quit {
                break;
            }
        }
        for r in ctl.requests.drain(..) {
            let mut w = win.borrow_mut();
            match r {
                Request::SetRole(role) => w.set_role(role),
                Request::SetPanel { edge, size, autohide } => w.set_panel(edge, size, autohide),
                Request::StartDrag(t) => w.drag_start(&t),
                Request::Activate(id) => w.activate(id),
                Request::Workspace(n, mv) => w.workspace(n, mv),
                Request::Overview(how) => w.overview(how),
                Request::Close(id) => w.close_other(id),
                Request::Lock => w.lock(),
                Request::Notify(t) => w.notify(&t),
                Request::Fullscreen(on) => w.set_fullscreen(on),
                Request::MinSize(mw, mh) => w.set_min_size((mw as f32 * scale) as u32, (mh as f32 * scale) as u32),
                Request::Title(t) => {
                    if t != shown_title {
                        w.set_title(&t);
                        shown_title = t;
                    }
                }
                Request::Cursor(c) => {
                    if c != shown_cursor {
                        w.set_cursor(c);
                        shown_cursor = c;
                    }
                }
            }
        }
        ctl.events.clear();
        if commit {
            let mut w = win.borrow_mut();
            if ui.transparent {
                ui.canvas.copy_to_alpha(w.pixels());
            } else {
                ui.canvas.copy_to(w.pixels());
            }
            w.commit(&[]);
            popup.show(ui, &mut w);
        }
    };
    draw(&mut ui, &mut ctl, true);
    loop {
        if ctl.quit {
            return Ok(());
        }
        // Wait for an event (or the frame function's wake-up), then take
        // all that are waiting
        let wake = ctl.wake_after;
        let first = win.borrow_mut().next_event(wake);
        let Some(first) = first else {
            if wake.is_some() && win.borrow().is_alive() {
                let mut tick = ctl.tick.take();
                let go = tick.as_mut().map(|t| t(&mut ctl)).unwrap_or(true);
                if ctl.tick.is_none() {
                    ctl.tick = tick;
                }
                if go {
                    draw(&mut ui, &mut ctl, true);
                }
                continue;
            }
            return Ok(()); // the compositor is gone
        };
        let mut ev = Some(first);
        let mut dirty = false;
        while let Some(e) = ev.take() {
            let mut now = false;
            match e {
                Event::Frame => {}
                Event::Configure { width, height } => {
                    if win.borrow_mut().resize(width, height).is_ok() {
                        dirty = true;
                    }
                }
                Event::Pointer { x, y, buttons, wheel, flags } => {
                    let inp: &mut Input = &mut ui.input;
                    inp.mouse = (x as f32, y as f32);
                    if flags & rustica_window::PTR_LEAVE != 0 {
                        inp.mouse = (-1.0, -1.0);
                    }
                    // Ctrl or Shift held while another window has the keyboard
                    if flags & rustica_window::PTR_MODS != 0 {
                        inp.mods = (flags >> 16) & 0xFF;
                    }
                    if buttons & 2 != 0 && !inp.right_held {
                        inp.right_pressed = true;
                        now = true;
                    }
                    inp.right_held = buttons & 2 != 0;
                    if buttons & !inp.buttons & !3 != 0 {
                        now = true;
                    }
                    inp.buttons_pressed |= buttons & !inp.buttons;
                    inp.buttons = buttons;
                    let down = buttons & 1 != 0;
                    if down != inp.down {
                        inp.down = down;
                        if down {
                            inp.pressed = true;
                        } else {
                            inp.released = true;
                        }
                        now = true;
                    }
                    inp.wheel += wheel as f32;
                    dirty = true;
                }
                Event::Key { usage, mods, pressed: true, text, .. } => {
                    ui.input.mods = mods;
                    ui.input.keys.push(Key { usage, mods, text });
                    now = true;
                }
                Event::Key { mods, .. } => ui.input.mods = mods,
                Event::Focus(_) | Event::State { .. } => {
                    ctl.events.push(e);
                    dirty = true;
                }
                Event::WindowInfo { .. } | Event::Workspace { .. } => {
                    ctl.events.push(e);
                    dirty = true;
                }
                Event::Wake => dirty = true,
                Event::Appearance { ref theme, ref colors } => {
                    ui.theme = crate::ui::theme_from_event(theme, colors);
                    ctl.events.push(e);
                    dirty = true;
                }
                Event::Drop { x, y, .. } => {
                    // Where it was dropped is where the pointer is
                    ui.input.mouse = (x as f32, y as f32);
                    ctl.events.push(e);
                    now = true;
                }
                Event::Desktop(_) => {
                    ctl.events.push(e);
                    dirty = true;
                }
                Event::PopupDismiss => {
                    ui.close_menu();
                    dirty = true;
                }
                Event::CloseRequest => return Ok(()),
            }
            if now {
                draw(&mut ui, &mut ctl, false);
                dirty = true;
                if ctl.quit {
                    return Ok(());
                }
            }
            ev = win.borrow_mut().next_event(Some(Duration::ZERO));
        }
        if dirty {
            draw(&mut ui, &mut ctl, true);
        }
    }
}

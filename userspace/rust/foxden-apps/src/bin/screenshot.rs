// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! screenshot: Rustica's Screenshot, an app that comes with the system
//! (2026-12-10, AP1; org.rustica.screenshot): the whole screen, a window
//! or an area, after a delay if wanted, saved as a PNG in
//! `~/Pictures/Screenshots` (its one permission is `files:pictures`).
//! The compositor takes the picture (RX_WINDOW_SCREENSHOT): the app
//! never sees the screen otherwise, and its own window is left out.
//!
//! `screenshot --now` (what Print Screen starts, through the panel): the
//! whole screen at once, saved, a notification, no window.

use rustica_ui::rustica_window as rw;
use rustica_ui::tiny_skia::{Pixmap, PixmapPaint, Transform};
use rustica_ui::{Control, Request, Ui};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Shot = Result<Option<(u32, u32, Vec<u32>)>, String>;

extern "C" {
    fn rx_portal_launch(path: *const u8) -> i32;
    fn rx_portal_reveal(path: *const u8) -> i32;
}

fn pictures() -> String {
    let d = format!("{}/Pictures/Screenshots", std::env::var("HOME").unwrap_or_default());
    let _ = std::fs::create_dir_all(&d);
    d
}

/// 0x00RRGGBB pixels as an opaque pixmap
fn pixmap(w: u32, h: u32, px: &[u32]) -> Option<Pixmap> {
    let mut p = Pixmap::new(w, h)?;
    for (d, s) in p.data_mut().chunks_exact_mut(4).zip(px) {
        d.copy_from_slice(&[(s >> 16) as u8, (s >> 8) as u8, *s as u8, 255]);
    }
    Some(p)
}

/// Saved as "Screenshot 2026-12-10 14-05-33.png": its path
fn save(p: &Pixmap) -> Result<String, String> {
    let tm = rustica_ui::clock::local(rustica_ui::clock::now());
    let base = format!(
        "{}/Screenshot {}-{:02}-{:02} {:02}-{:02}-{:02}",
        pictures(),
        tm.year + 1900,
        tm.mon + 1,
        tm.mday,
        tm.hour,
        tm.min,
        tm.sec
    );
    let mut path = format!("{base}.png");
    let mut n = 2;
    while std::path::Path::new(&path).exists() {
        path = format!("{base} ({n}).png");
        n += 1;
    }
    let data = p.encode_png().map_err(|e| e.to_string())?;
    std::fs::write(&path, data).map_err(|e| format!("{path}: {e}"))?;
    Ok(path)
}

fn shown_path(p: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    p.strip_prefix(&format!("{home}/")).unwrap_or(p).to_string()
}

struct App {
    mode: u32,
    delay: i32,
    running: Option<Arc<Mutex<Option<Shot>>>>,
    picture: Option<Pixmap>,
    preview: Option<Pixmap>,
    saved: Option<String>,
    status: String,
}

impl App {
    fn take(&mut self, ctl: &mut Control) {
        let slot = Arc::new(Mutex::new(None));
        let (mode, delay) = (self.mode, self.delay as u32 * 1000);
        let s2 = slot.clone();
        let waker = ctl.waker.clone();
        std::thread::spawn(move || {
            let app = std::env::var("APP_ID").unwrap_or_else(|_| "org.rustica.screenshot".into());
            let r = rw::screenshot(mode, delay, Some(&app)).map_err(|e| e.to_string());
            *s2.lock().unwrap() = Some(r);
            if let Some(w) = waker {
                w.wake();
            }
        });
        self.running = Some(slot);
        self.status = match (self.mode, self.delay) {
            (rw::SHOT_WINDOW, _) => "Click the window to take (Esc cancels)".into(),
            (rw::SHOT_AREA, _) => "Drag over the area to take (Esc cancels)".into(),
            (_, 0) => "Taking it…".into(),
            (_, d) => format!("Taking it in {d} s…"),
        };
    }

    fn got(&mut self, r: Shot, ui: &mut Ui) {
        match r {
            Ok(Some((w, h, px))) => {
                let Some(p) = pixmap(w, h, &px) else {
                    self.status = "The picture could not be made".into();
                    return;
                };
                match save(&p) {
                    Ok(path) => {
                        println!("screenshot: {w}x{h} saved to {path}");
                        self.status = format!("Saved to {}", shown_path(&path));
                        self.saved = Some(path);
                    }
                    Err(e) => self.status = format!("Not saved: {e}"),
                }
                // The preview: as wide as the window, at most 280 high
                let maxw = ui.available_width().max(100.0);
                let maxh = ui.u(280.0);
                let k = (maxw / w as f32).min(maxh / h as f32).min(1.0);
                let (pw, ph) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
                if let Some(mut pv) = Pixmap::new(pw, ph) {
                    let paint = PixmapPaint { quality: rustica_ui::tiny_skia::FilterQuality::Bilinear, ..Default::default() };
                    pv.draw_pixmap(0, 0, p.as_ref(), &paint, Transform::from_scale(k, k), None);
                    self.preview = Some(pv);
                }
                self.picture = Some(p);
            }
            Ok(None) => self.status = "Cancelled".into(),
            Err(e) => self.status = format!("No screenshot: {e}"),
        }
    }

    fn frame(&mut self, ui: &mut Ui, ctl: &mut Control) {
        for k in std::mem::take(&mut ui.input.keys) {
            if k.ctrl() && k.usage == 0x14 {
                ctl.quit = true;
            } else {
                ui.input.keys.push(k);
            }
        }
        if let Some(slot) = &self.running {
            let r = slot.lock().unwrap().take();
            match r {
                Some(r) => {
                    self.running = None;
                    self.got(r, ui);
                }
                None => ctl.wake_after = Some(Duration::from_millis(200)),
            }
        }
        ui.heading("Screenshot");
        ui.row(|ui| {
            ui.label("Take:");
            for (m, name) in [(rw::SHOT_SCREEN, "The whole screen"), (rw::SHOT_WINDOW, "A window"), (rw::SHOT_AREA, "An area")] {
                let mut on = self.mode == m;
                ui.push_id(name);
                if ui.checkbox(&mut on, name) {
                    self.mode = m;
                }
                ui.pop_id();
            }
        });
        ui.row(|ui| {
            ui.label("Delay:");
            let w = ui.u(180.0);
            ui.slider("delay", &mut self.delay, 0, 10, w);
            ui.dim_label(&if self.delay == 0 { "none".to_string() } else { format!("{} s", self.delay) });
        });
        ui.row(|ui| {
            let busy = self.running.is_some();
            if !busy && ui.primary_button("Take screenshot") {
                self.take(ctl);
            }
            if busy {
                ui.dim_label("…");
            }
        });
        if !self.status.is_empty() {
            ui.dim_label(&self.status);
        }
        if let Some(pv) = &self.preview {
            ui.space(4.0);
            ui.image(pv);
            ui.space(4.0);
            let saved = self.saved.clone();
            ui.row(|ui| {
                if let Some(path) = &saved {
                    let c = std::ffi::CString::new(path.as_str()).unwrap_or_default();
                    if ui.button("Open") {
                        unsafe { rx_portal_launch(c.as_ptr() as *const u8) };
                    }
                    if ui.button("Show in Files") {
                        unsafe { rx_portal_reveal(c.as_ptr() as *const u8) };
                    }
                    if ui.button("Copy the path") {
                        ui.clipboard_set(path);
                        ctl.requests.push(Request::Notify("The screenshot's path is on the clipboard".into()));
                    }
                    if ui.button("Delete") {
                        let _ = std::fs::remove_file(path);
                        self.saved = None;
                        self.preview = None;
                        self.picture = None;
                        self.status = "Deleted".into();
                    }
                }
            });
        } else {
            ui.space(8.0);
            ui.dim_label("Screenshots are saved in Pictures/Screenshots.");
            ui.dim_label("Print Screen takes the whole screen at once.");
        }
    }
}

fn main() {
    if std::env::args().any(|a| a == "--now") {
        let r = match rw::screenshot(rw::SHOT_SCREEN, 0, None) {
            Ok(Some((w, h, px))) => pixmap(w, h, &px).ok_or_else(|| "no memory".to_string()).and_then(|p| save(&p)),
            Ok(None) => Err("cancelled".into()),
            Err(e) => Err(e.to_string()),
        };
        match r {
            Ok(path) => {
                println!("screenshot: saved to {path}");
                let _ = rw::notify(&format!("Screenshot saved to {}", shown_path(&path)));
            }
            Err(e) => {
                eprintln!("screenshot: {e}");
                let _ = rw::notify(&format!("No screenshot: {e}"));
                std::process::exit(1);
            }
        }
        return;
    }
    let mut app = App { mode: rw::SHOT_SCREEN, delay: 0, running: None, picture: None, preview: None, saved: None, status: String::new() };
    if let Err(e) = rustica_ui::run("Screenshot", 600, 470, None, |ui, ctl| app.frame(ui, ctl)) {
        eprintln!("screenshot: {e}");
        std::process::exit(1);
    }
}

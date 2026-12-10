// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! docview: Rustica's Document Viewer, an app that comes with the system
//! (2026-12-10, AP3; org.rustica.documents): PDF files, a page at a time,
//! fitted to the window's width or whole, zoomed, gone through with the
//! keys, the wheel or a page number. Pages are drawn by hayro (a PDF
//! renderer in Rust, Apache-2.0/MIT, on the CPU), with its stand-ins for
//! the 14 standard PDF fonts. It asks for no permissions: it is opened
//! with a file (Files' Open, `appctl open`) or picks one through the file
//! chooser.
//!
//! `docview [FILE.pdf] [--page N]`. At start it prints one line
//! ("docview: 12 pages in FILE"); each page drawn is logged with how long
//! it took ("docview: page 3 drawn, 1275x1650 in 180 ms").

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::{render, RenderCache, RenderSettings};
use rustica_ui::{Control, Ui};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

extern "C" {
    fn rx_portal_open(title: *const u8, patterns: *const u8, name: *mut u8, cap: usize) -> i32;
}

#[derive(Clone, Copy, PartialEq)]
enum Fit {
    Width,
    Page,
    /// A scale of its own (1.0: 72 points an inch at the desktop's scale)
    Zoom(f32),
}

struct Doc {
    name: String,
    pdf: Pdf,
    pages: usize,
}

struct App {
    doc: Option<Doc>,
    page: usize,
    fit: Fit,
    /// Where the page's top is scrolled to (pixels)
    scroll: f32,
    /// Drawn pages: (page, scale in thousandths) -> (w, h, 0x00RRGGBB)
    cache: HashMap<(usize, u32), (usize, usize, Vec<u32>)>,
    page_text: String,
    status: String,
    retitle: bool,
}

fn open(path: &str) -> Result<Doc, String> {
    let data = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let pdf = Pdf::new(Arc::new(data)).map_err(|e| format!("not a PDF this opens ({e:?})"))?;
    let pages = pdf.pages().len();
    if pages == 0 {
        return Err("the PDF has no pages".into());
    }
    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string());
    Ok(Doc { name, pdf, pages })
}

impl App {
    /// The scale that draws the page as the fit says, in a view of w x h
    fn scale(&self, ui: &Ui, w: f32, h: f32) -> f32 {
        let Some(d) = &self.doc else { return 1.0 };
        let (pw, ph) = d.pdf.pages()[self.page].render_dimensions();
        let margin = ui.u(16.0);
        match self.fit {
            Fit::Width => ((w - margin) / pw.max(1.0)).max(0.1),
            Fit::Page => ((w - margin) / pw.max(1.0)).min((h - margin) / ph.max(1.0)).max(0.1),
            Fit::Zoom(z) => z * ui.scale,
        }
    }

    fn draw_page(&mut self, page: usize, scale: f32) -> Option<&(usize, usize, Vec<u32>)> {
        let key = (page, (scale * 1000.0) as u32);
        if !self.cache.contains_key(&key) {
            let d = self.doc.as_ref()?;
            let t = Instant::now();
            let pages = d.pdf.pages();
            let p = &pages[page];
            let cache = RenderCache::new();
            let settings = RenderSettings { x_scale: scale, y_scale: scale, ..Default::default() };
            let px = render(p, &cache, &InterpreterSettings::default(), &settings);
            let (w, h) = (px.width() as usize, px.height() as usize);
            let rgba = px.data_as_u8_slice();
            let out: Vec<u32> = rgba.chunks_exact(4).map(|c| {
                // premultiplied over white
                let a = c[3] as u32;
                let f = |v: u8| (v as u32 + (255 - a)).min(255);
                f(c[0]) << 16 | f(c[1]) << 8 | f(c[2])
            }).collect();
            println!("docview: page {} drawn, {w}x{h} in {} ms", page + 1, t.elapsed().as_millis());
            // At most a few pages kept
            if self.cache.len() >= 6 {
                let far = *self.cache.keys().max_by_key(|(p, _)| (*p as i64 - page as i64).abs()).unwrap();
                self.cache.remove(&far);
            }
            self.cache.insert(key, (w, h, out));
        }
        self.cache.get(&key)
    }

    fn go(&mut self, page: usize) {
        if let Some(d) = &self.doc {
            let p = page.min(d.pages - 1);
            if p != self.page {
                self.page = p;
                self.scroll = 0.0;
            }
            self.page_text = (self.page + 1).to_string();
        }
    }

    fn choose(&mut self) {
        let mut name = vec![0u8; 4096];
        let fd = unsafe { rx_portal_open(b"Open a document\0".as_ptr(), b"*.pdf\0".as_ptr(), name.as_mut_ptr(), name.len()) };
        if fd < 0 {
            return; // cancelled
        }
        let n = name.iter().position(|&c| c == 0).unwrap_or(0);
        let shown = String::from_utf8_lossy(&name[..n]).to_string();
        // (the chooser gives an open descriptor: read here, opened from memory)
        use std::io::Read;
        use std::os::fd::FromRawFd;
        let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
        let mut data = Vec::new();
        if f.read_to_end(&mut data).is_err() {
            self.status = "The file could not be read".into();
            return;
        }
        match Pdf::new(Arc::new(data)) {
            Ok(pdf) if pdf.pages().len() > 0 => {
                let pages = pdf.pages().len();
                let name = std::path::Path::new(&shown).file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or(shown);
                println!("docview: {pages} pages in {name}");
                self.doc = Some(Doc { name, pdf, pages });
                self.cache.clear();
                self.page = 0;
                self.scroll = 0.0;
                self.page_text = "1".into();
                self.status.clear();
                self.retitle = true;
            }
            _ => self.status = "That is not a PDF this opens".into(),
        }
    }

    fn frame(&mut self, ui: &mut Ui, ctl: &mut Control) {
        use rustica_ui::ui::keys;
        let mut wheel = std::mem::take(&mut ui.input.wheel);
        for k in std::mem::take(&mut ui.input.keys) {
            let typing = ui.has_focus("page");
            if k.ctrl() && k.usage == 0x14 {
                ctl.quit = true;
            } else if k.ctrl() && k.usage == 0x12 {
                self.choose();
            } else if k.usage == keys::PAGE_DOWN || (k.usage == keys::RIGHT && !typing) {
                self.go(self.page + 1);
            } else if k.usage == keys::PAGE_UP || (k.usage == keys::LEFT && !typing) {
                self.go(self.page.saturating_sub(1));
            } else if k.usage == keys::HOME && !typing {
                self.go(0);
            } else if k.usage == keys::END && !typing {
                self.go(usize::MAX);
            } else if k.usage == keys::DOWN && !typing {
                wheel -= 1.0;
            } else if k.usage == keys::UP && !typing {
                wheel += 1.0;
            } else if (k.ctrl() && (k.text == "=" || k.text == "+")) || (!typing && k.text == "+") {
                self.zoom_by(ui, 1.25);
            } else if (k.ctrl() && k.text == "-") || (!typing && k.text == "-") {
                self.zoom_by(ui, 0.8);
            } else if k.ctrl() && k.text == "0" {
                self.fit = Fit::Width;
            } else {
                ui.input.keys.push(k);
            }
        }
        ui.row(|ui| {
            if ui.button("Open…") {
                self.choose();
            }
            let pages = self.doc.as_ref().map(|d| d.pages).unwrap_or(0);
            if pages > 0 {
                if ui.button("Previous") {
                    self.go(self.page.saturating_sub(1));
                }
                let w = ui.u(48.0);
                let (_, enter) = ui.text_field("page", &mut self.page_text, w);
                if enter {
                    if let Ok(n) = self.page_text.trim().parse::<usize>() {
                        self.go(n.max(1) - 1);
                    }
                }
                // centred on the buttons' line (a label in a row sits at its top)
                let of = format!("of {pages}");
                let ow = ui.text_width(&of);
                ui.column(ow, |ui| {
                    ui.space(6.0);
                    ui.dim_label(&of);
                });
                if ui.button("Next") {
                    self.go(self.page + 1);
                }
                ui.space(0.0);
                if ui.button("Fit width") {
                    self.fit = Fit::Width;
                }
                if ui.button("Whole page") {
                    self.fit = Fit::Page;
                }
                if ui.button("−") {
                    self.zoom_by(ui, 0.8);
                }
                if ui.button("+") {
                    self.zoom_by(ui, 1.25);
                }
            }
        });
        if std::mem::take(&mut self.retitle) {
            if let Some(d) = &self.doc {
                ctl.requests.push(rustica_ui::Request::Title(format!("{} — Document Viewer", d.name)));
            }
        }
        let Some(name) = self.doc.as_ref().map(|d| d.name.clone()) else {
            ui.space(40.0);
            ui.dim_label("Open a PDF: Open… (Ctrl+O), or from Files.");
            if !self.status.is_empty() {
                ui.dim_label(&self.status);
            }
            return;
        };
        let _ = name;
        // The page, in what is left of the window
        let w = ui.available_width();
        let h = ui.remaining_height();
        let area = ui.alloc(w, h);
        let th = ui.theme;
        ui.canvas.fill_rect(area, th.surface);
        let scale = self.scale(ui, area.w, area.h);
        let page = self.page;
        let Some((pw, ph, px)) = self.draw_page(page, scale).map(|(a, b, c)| (*a, *b, c.clone())) else { return };
        // Scrolling down a page taller than the view; past its end, the next
        let room = (ph as f32 - area.h + ui.u(16.0)).max(0.0);
        if wheel != 0.0 {
            let step = ui.u(80.0);
            let s = self.scroll - wheel * step;
            if s > room + 1.0 && self.page + 1 < self.doc.as_ref().map(|d| d.pages).unwrap_or(0) {
                self.go(self.page + 1);
                ctl.wake_after = Some(Duration::from_millis(10));
            } else if s < -1.0 && self.page > 0 && self.scroll <= 0.0 {
                self.go(self.page - 1);
                ctl.wake_after = Some(Duration::from_millis(10));
            } else {
                self.scroll = s.clamp(0.0, room);
            }
        }
        self.scroll = self.scroll.clamp(0.0, room);
        let x = (area.x + ((area.w - pw as f32) / 2.0).max(ui.u(8.0))) as i32;
        let y0 = (area.y + ui.u(8.0) - self.scroll) as i32;
        // Only the rows inside the area
        let top = (area.y as i32 - y0).max(0) as usize;
        let bottom = ((area.y + area.h) as i32 - y0).clamp(0, ph as i32) as usize;
        if bottom > top {
            let vw = pw.min((area.x + area.w) as usize - x.max(0) as usize);
            ui.canvas.blit_xrgb(&px[top * pw..], pw, vw, bottom - top, x, y0 + top as i32);
        }
    }

    fn zoom_by(&mut self, ui: &Ui, k: f32) {
        let cur = match self.fit {
            Fit::Zoom(z) => z,
            _ => {
                // what fit width draws now, as a zoom
                let w = ui.available_width();
                let h = ui.remaining_height();
                self.scale(ui, w, h) / ui.scale
            }
        };
        self.fit = Fit::Zoom((cur * k).clamp(0.25, 6.0));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let page = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).and_then(|p| p.parse::<usize>().ok()).unwrap_or(1).max(1) - 1;
    let file = args.iter().enumerate().find(|(i, a)| !a.starts_with("--") && (*i == 0 || args[i - 1] != "--page")).map(|(_, a)| a.clone());
    let mut app = App { doc: None, page: 0, fit: Fit::Width, scroll: 0.0, cache: HashMap::new(), page_text: "1".into(), status: String::new(), retitle: false };
    if let Some(f) = file {
        match open(&f) {
            Ok(d) => {
                println!("docview: {} pages in {}", d.pages, d.name);
                app.doc = Some(d);
                app.go(page);
            }
            Err(e) => {
                eprintln!("docview: {e}");
                app.status = e;
            }
        }
    }
    let title = app.doc.as_ref().map(|d| format!("{} — Document Viewer", d.name)).unwrap_or_else(|| "Document Viewer".into());
    if let Err(e) = rustica_ui::run(&title, 760, 640, None, |ui, ctl| app.frame(ui, ctl)) {
        eprintln!("docview: {e}");
        std::process::exit(1);
    }
}

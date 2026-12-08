// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! (Shared with rust/servotest, which includes this file.)
//!
//! A RenderingContext for Servo on SWGL, WebRender's own software
//! OpenGL (2026-12-07, W4): Rustux has no GPU driver and no OpenGL, so
//! WebRender draws with SWGL's rasterizer (its shaders compiled to C++)
//! into memory, and the program copies the picture to its window.

use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::{c_void, CStr};
use std::rc::Rc;
use std::sync::Arc;

use dpi::PhysicalSize;
use gleam::gl::{self, Gl};
use servo::{DeviceIntRect, RenderingContext, RgbaImage};

pub struct SwglRenderingContext {
    ctx: swgl::Context,
    gl: Rc<dyn Gl>,
    size: Cell<PhysicalSize<u32>>,
    // The default framebuffer's memory (BGRA, top row first is SWGL's
    // bottom row: OpenGL counts rows from the bottom)
    buffer: RefCell<Vec<u32>>,
    glow: OnceCell<Arc<glow::Context>>,
}

impl SwglRenderingContext {
    pub fn new(size: PhysicalSize<u32>) -> Self {
        let ctx = swgl::Context::create();
        ctx.make_current();
        let this = SwglRenderingContext {
            ctx,
            gl: Rc::new(ctx),
            size: Cell::new(size),
            buffer: RefCell::new(Vec::new()),
            glow: OnceCell::new(),
        };
        this.attach(size);
        this
    }

    fn attach(&self, size: PhysicalSize<u32>) {
        let (w, h) = (size.width.max(1) as i32, size.height.max(1) as i32);
        let mut buf = self.buffer.borrow_mut();
        buf.clear();
        buf.resize((w * h) as usize, 0);
        self.ctx.make_current();
        self.ctx.init_default_framebuffer(0, 0, w, h, w * 4, buf.as_mut_ptr() as *mut c_void);
    }

    /// The last frame as rows of 0x00RRGGBB, top row first (what a
    /// Rustica window takes)
    pub fn copy_frame(&self, out: &mut [u32], out_stride: usize) {
        let size = self.size.get();
        let (w, h) = (size.width as usize, size.height as usize);
        let buf = self.buffer.borrow();
        for y in 0..h.min(out.len() / out_stride.max(1)) {
            let src = &buf[(h - 1 - y) * w..(h - y) * w];
            let dst = &mut out[y * out_stride..y * out_stride + w.min(out_stride)];
            for (d, s) in dst.iter_mut().zip(src.iter()) {
                // SWGL's BGRA8 in memory is 0xAARRGGBB as a little-endian
                // u32, premultiplied: over white, as a page's background is
                // (WebRender leaves what nothing covers transparent: a text
                // file's page below its text)
                let a = s >> 24;
                *d = if a == 255 {
                    s & 0x00FF_FFFF
                } else {
                    let k = 255 - a;
                    let ch = |sh: u32| (((s >> sh) & 0xff) + k).min(255) << sh;
                    ch(16) | ch(8) | ch(0)
                };
            }
        }
    }
}

impl Drop for SwglRenderingContext {
    fn drop(&mut self) {
        self.ctx.destroy();
    }
}

// glow wants function pointers by name: SWGL's C functions are exported
// without the "gl" prefix. Only what glow asks for at start is given; a
// WebGL canvas (which would need more) is not offered on Rustux yet.
extern "C" {
    fn GetString(name: u32) -> *const u8;
    fn GetIntegerv(pname: u32, params: *mut i32);
    fn GetError() -> u32;
}

fn swgl_proc(name: &CStr) -> *const c_void {
    match name.to_bytes() {
        b"glGetString" => GetString as *const c_void,
        b"glGetIntegerv" => GetIntegerv as *const c_void,
        b"glGetError" => GetError as *const c_void,
        _ => std::ptr::null(),
    }
}

impl RenderingContext for SwglRenderingContext {
    fn prepare_for_rendering(&self) {
        self.ctx.make_current();
        self.gl.bind_framebuffer(gl::FRAMEBUFFER, 0);
        // WebRender leaves its scissor set from the last frame:
        // Servo's clear before each frame then cleared only that rectangle,
        // and what a page leaves transparent kept the last page's pixels
        // (2026-12-07). The whole picture cleared here, white as Servo's
        // background.
        let size = self.size.get();
        self.gl.disable(gl::SCISSOR_TEST);
        self.gl.viewport(0, 0, size.width as i32, size.height as i32);
        self.gl.clear_color(1.0, 1.0, 1.0, 1.0);
        self.gl.clear(gl::COLOR_BUFFER_BIT);
    }

    fn read_to_image(&self, rect: DeviceIntRect) -> Option<RgbaImage> {
        self.ctx.make_current();
        self.gl.bind_framebuffer(gl::FRAMEBUFFER, 0);
        let mut pixels = self.gl.read_pixels(rect.min.x, rect.min.y, rect.width(), rect.height(), gl::RGBA, gl::UNSIGNED_BYTE);
        let (w, h) = (rect.width().max(0) as usize, rect.height().max(0) as usize);
        let stride = w * 4;
        for y in 0..h / 2 {
            let (top, bottom) = pixels.split_at_mut((h - y - 1) * stride);
            top[y * stride..(y + 1) * stride].swap_with_slice(&mut bottom[..stride]);
        }
        RgbaImage::from_raw(w as u32, h as u32, pixels)
    }

    fn size(&self) -> PhysicalSize<u32> {
        self.size.get()
    }

    fn resize(&self, size: PhysicalSize<u32>) {
        if size == self.size.get() || size.width == 0 || size.height == 0 {
            return;
        }
        self.size.set(size);
        self.attach(size);
    }

    fn present(&self) {
        // One buffer: the frame is in memory as soon as WebRender is done
        self.ctx.make_current();
        let _ = self.ctx.get_color_buffer(0, true);
    }

    fn make_current(&self) -> Result<(), servo_surfman_error::Error> {
        self.ctx.make_current();
        Ok(())
    }

    fn gleam_gl_api(&self) -> Rc<dyn Gl> {
        self.gl.clone()
    }

    fn glow_gl_api(&self) -> Arc<glow::Context> {
        self.glow
            .get_or_init(|| Arc::new(unsafe { glow::Context::from_loader_function_cstr(swgl_proc) }))
            .clone()
    }
}

// (the trait's error type is surfman's)
mod servo_surfman_error {
    pub use surfman::Error;
}

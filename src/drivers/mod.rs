// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The few drivers inside the kernel: USB keyboards (the keyboard has to
//! work before any user program does), the display console, and the
//! IOMMU. Everything else is a user-mode driver (docs/DRIVERS.md).

/// USB keyboards' key events to init (the kernel's input channel)
pub mod keyboard;

/// Display drivers (framebuffer, console)
pub mod display;

/// USB host (xHCI), hubs and HID boot keyboards
pub mod usb;

pub mod iommu;

// Re-exports
pub use display::{Framebuffer, Color, PixelFormat, init as display_init, write_str as display_write};

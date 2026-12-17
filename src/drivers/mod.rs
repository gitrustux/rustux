// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Device Drivers
//!
//! This module contains device drivers for the Rustux kernel.
//! Drivers are organized by device type and architecture.

/// UART (serial) drivers
pub mod uart;

/// PS/2 keyboard driver
pub mod keyboard;

/// Display drivers (framebuffer, console)
pub mod display;

/// USB host (xHCI), hubs and HID boot keyboards
pub mod usb;

pub mod iommu;

// Re-exports
pub use uart::{Uart16550, COM1_PORT, COM2_PORT, COM3_PORT, COM4_PORT, init_com1, with_com1};
pub use keyboard::{KeyEvent, ModifierState, SpecialKey};
pub use display::{Framebuffer, Color, PixelFormat, init as display_init, write_str as display_write};

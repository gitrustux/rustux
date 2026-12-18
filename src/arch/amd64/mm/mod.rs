// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! x86_64 memory management

pub mod constants;
pub mod kernel_map;

// Re-export the constants
pub use constants::*;

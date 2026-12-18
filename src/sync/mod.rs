// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Kernel Synchronization Primitives
//!
//! This module provides core synchronization primitives for the Rustux kernel.
//! These are designed for kernel-internal use and provide proper locking,
//! waiting, and signaling mechanisms.
//!
//! # Primitives
//!
//! - **SpinMutex**: Spin-based mutual exclusion lock for short critical sections
//! - **IrqMutex**: a spin lock taken with interrupts disabled
//! - **BootCell**: data written once during boot, before other CPUs run
//!
//! Threads that wait (on objects, channels, sockets) block through the
//! scheduler (process::run), not here. See docs/CONCURRENCY.md.

pub mod spinlock;
pub mod irq;

// Re-exports
pub use spinlock::{SpinMutex, SpinMutexGuard};
pub use irq::{BootCell, IrqMutex, IrqMutexGuard, irq_restore, irq_save};

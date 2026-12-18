// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! x86_64 (amd64) architecture-specific code
//!
//! This module contains all x86_64-specific implementations,
//! including the APIC (Local APIC + I/O APIC) interrupt controller.

// APIC and interrupt controller
pub mod apic;
pub mod cpu;
pub mod context;

// Descriptor tables (GDT, IDT)
pub mod idt;
pub mod msi;
pub mod descriptor;
pub mod percpu;
pub mod smp;
pub mod platform;

// Memory management
pub mod mm;
pub mod mmu;

// System initialization
pub mod init;

pub mod tsc;
pub mod ioport;

// The first entry of a forked thread (process_fork)
pub mod fork;

// Exceptions a program handles itself (W6)
pub mod uexc;


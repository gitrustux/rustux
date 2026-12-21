// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Between CPUs (docs/PORTING.md): waking idle CPUs, flushing other CPUs'
//! TLBs after a mapping changed; and ACPI tables by signature.

#[cfg(target_arch = "x86_64")]
pub(crate) use super::amd64::smp::{find_table, find_table_nth};
#[cfg(target_arch = "x86_64")]
pub use super::amd64::smp::{acpi_rsdp, tlb_shootdown, wake_cpus};
#[cfg(target_arch = "aarch64")]
pub use super::arm64::smp::{acpi_rsdp, find_table, find_table_nth, tlb_shootdown, wake_cpus};
#[cfg(target_arch = "riscv64")]
pub use super::riscv64::smp::{acpi_rsdp, find_table, find_table_nth, tlb_shootdown, wake_cpus};

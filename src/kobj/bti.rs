// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Bus transaction initiators and pinned memory (Zircon's BTI and PMT).
//!
//! A **BTI** stands for one device's view of memory when it does DMA. A
//! driver gets one from the device manager and uses it to:
//! - allocate contiguous buffers (`vmo_create_contiguous`), and
//! - **pin** pages of a VMO (`bti_pin`), which returns the addresses the
//!   device must use and keeps the pages in place until `pmt_unpin`.
//!
//! The device addresses are the physical addresses. A **confined** BTI
//! (AI7b, `drivers/iommu.rs`) also maps each pinned page in the IOMMU's
//! tables for its device, and only those: its DMA reaches nothing else.

use super::{SignalState, Vmo};
use crate::sync::SpinMutex;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

pub struct Bti {
    pub signals: SignalState,
    /// Which device (the device manager uses bus:device.function)
    pub bti_id: u64,
    /// PMTs not unpinned yet
    pub pinned: AtomicUsize,
    /// Their bytes (the Lab watchdog's DMA counts, AI7, 2026-12-23)
    pub pinned_bytes: AtomicU64,
    /// Its device's DMA goes through the IOMMU (only pinned pages)
    pub confined: bool,
    gen: u64,
}

impl Bti {
    pub fn new(bti_id: u64) -> Arc<Self> {
        Arc::new(Self { signals: SignalState::new(0), bti_id, pinned: AtomicUsize::new(0), pinned_bytes: AtomicU64::new(0), confined: false, gen: 0 })
    }

    pub fn new_confined(bti_id: u64, gen: u64) -> Arc<Self> {
        Arc::new(Self { signals: SignalState::new(0), bti_id, pinned: AtomicUsize::new(0), pinned_bytes: AtomicU64::new(0), confined: true, gen })
    }

    fn rid(&self) -> u16 {
        self.bti_id as u16
    }
}

impl Drop for Bti {
    /// The last handle of a confined BTI (its driver ended): the device
    /// is blocked until it gets a driver again
    fn drop(&mut self) {
        if self.confined {
            crate::drivers::iommu::block(self.rid(), self.gen);
        }
    }
}

/// Pinned pages: holding the VMO keeps its pages (VMO pages never move or
/// get decommitted while it lives)
pub struct Pmt {
    pub signals: SignalState,
    bti: Arc<Bti>,
    vmo: SpinMutex<Option<Arc<Vmo>>>,
    pub offset: u64,
    pub size: u64,
    /// The pages mapped for a confined BTI
    mapped: alloc::vec::Vec<u64>,
}

impl Pmt {
    /// `pages`: the physical pages pinned; on a confined BTI they are
    /// mapped for the device (None: the IOMMU could not)
    pub fn new(bti: Arc<Bti>, vmo: Arc<Vmo>, offset: u64, size: u64, pages: &[u64], write: bool) -> Option<Arc<Self>> {
        let mut mapped = alloc::vec::Vec::new();
        if bti.confined {
            if !crate::drivers::iommu::map(bti.rid(), pages, write) {
                crate::drivers::iommu::unmap(bti.rid(), pages);
                return None;
            }
            mapped = pages.to_vec();
        }
        bti.pinned.fetch_add(1, Ordering::AcqRel);
        bti.pinned_bytes.fetch_add(size, Ordering::AcqRel);
        Some(Arc::new(Self { signals: SignalState::new(0), bti, vmo: SpinMutex::new(Some(vmo)), offset, size, mapped }))
    }

    /// Release the pages (also done when the last handle goes): first out
    /// of the device's view, then free to move on
    pub fn unpin(&self) {
        if let Some(vmo) = self.vmo.lock().take() {
            if self.bti.confined {
                crate::drivers::iommu::unmap(self.bti.rid(), &self.mapped);
            }
            vmo.unpin();
            self.bti.pinned.fetch_sub(1, Ordering::AcqRel);
            self.bti.pinned_bytes.fetch_sub(self.size, Ordering::AcqRel);
        }
    }
}

impl Drop for Pmt {
    fn drop(&mut self) {
        self.unpin();
    }
}

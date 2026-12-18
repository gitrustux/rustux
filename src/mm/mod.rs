// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Memory Management
//!
//! This module provides memory management services for the kernel,
//! including physical memory allocation and heap allocation.
//!
//! # Modules
//!
//! - [`pmm`] - Physical Memory Manager for allocating physical pages
//! - [`allocator`] - Heap allocator for dynamic memory allocation
//!
//! # Usage
//!
//! ```rust
//! use rustux::mm::*;
//!
//! // Allocate a physical page
//! let page = pmm::pmm_alloc_page(0)?;
//!
//! // Allocate from heap (requires allocator initialization)
//! let ptr = unsafe { allocator::allocate(1024, 8) };
//! ```
//!
//! # Initialization
//!
//! The boot code records the free regions of the UEFI memory map
//! ([`pmm::note_usable_memory`]), builds the arenas from them
//! ([`pmm::pmm_init_from_memory_map`]), then hands the heap a region taken
//! from the page allocator.
//!
//! The heap allocator must be initialized with a memory region:
//!
//! ```rust
//! use rustux::mm::allocator::*;
//!
//! unsafe {
//!     allocator::init(heap_start_addr, heap_size);
//! }
//! ```

pub mod pmm;
pub mod dma;
pub mod allocator;

// Re-export PAGE_SIZE explicitly from page_tables to avoid ambiguity
pub use crate::arch::types::PAGE_SIZE;

// Re-export commonly used types and functions from pmm
pub use pmm::{
    // Page constants
    PAGE_SIZE_SHIFT,
    PAGE_MASK,
    // Page state and arena types
    PageState,
    ArenaInfo,
    Page,
    // Arena flags
    ARENA_FLAG_LOW_MEM,
    ARENA_FLAG_HIGH_MEM,
    ARENA_FLAG_KERNEL,
    ARENA_FLAG_USER,
    PMM_ALLOC_FLAG_ANY,
    PMM_ALLOC_FLAG_LOW_MEM,
    PMM_ALLOC_FLAG_KERNEL,
    PMM_ALLOC_FLAG_USER,
    // PMM functions
    pmm_alloc_page,
    pmm_alloc_kernel_page,
    pmm_alloc_user_page,
    pmm_alloc_contiguous,
    pmm_free_page,
    pmm_free_contiguous,
    pmm_count_free_pages,
    pmm_count_total_pages,
    pmm_init_from_memory_map,
    note_usable_memory,
    pmm_arena_count,
    // Convenience wrappers
    alloc_page,
    free_page,
    paddr_to_vaddr,
};

// Re-export commonly used types and functions from allocator
pub use allocator::{
    init as heap_init,
    init_aligned as heap_init_aligned,
    heap_usage,
    heap_size,
    DEFAULT_HEAP_SIZE,
};

/// Memory management error type
pub type Result<T> = crate::arch::types::RxResult<T>;

/// Memory management status type
pub type Status = crate::arch::types::RxStatus;

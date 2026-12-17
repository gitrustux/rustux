// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Types every architecture shares (moved from src/arch/amd64/mm for the
//! aarch64 port, which keeps their old paths): physical and virtual
//! addresses, the page size (4 KiB on both), and the kernel's status codes.

#![allow(non_camel_case_types)]

/// A physical address
pub type PAddr = u64;

/// A kernel virtual address
pub type VAddr = usize;

/// The page size (4 KiB granule on x86-64 and aarch64)
pub const PAGE_SIZE: usize = 1 << 12;

/// Status return type
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RxStatus {
    /// Operation completed successfully
    OK = 0,
    /// Invalid argument
    ERR_INVALID_ARGS = 1,
    /// No memory available
    ERR_NO_MEMORY = 2,
    /// Not implemented
    ERR_NOT_IMPLEMENTED = 3,
    /// Access denied
    ERR_ACCESS_DENIED = 4,
    /// Resource not found
    ERR_NOT_FOUND = 5,
    /// Resource busy
    ERR_BUSY = 6,
    /// IO Error
    ERR_IO = 7,
    /// Internal error
    ERR_INTERNAL = 8,
    /// Not supported
    ERR_NOT_SUPPORTED = 9,
    /// Handle does not name an object in this process
    ERR_BAD_HANDLE = 10,
    /// Handle names an object of the wrong type
    ERR_WRONG_TYPE = 11,
    /// Deadline passed
    ERR_TIMED_OUT = 12,
    /// Nothing available yet (e.g. channel empty)
    ERR_SHOULD_WAIT = 13,
    /// The other end was closed
    ERR_PEER_CLOSED = 14,
    /// Buffer too small for the result
    ERR_BUFFER_TOO_SMALL = 15,
    /// Argument out of range
    ERR_OUT_OF_RANGE = 16,
    /// Operation not valid in the object's current state
    ERR_BAD_STATE = 17,

    /// Something is already there (e.g. a mapping at a specific address)
    ERR_ALREADY_EXISTS = 18,

    /// The operation was cancelled (e.g. the object was destroyed)
    ERR_CANCELED = 19,

    /// A limited system resource is used up (e.g. free MSI vectors)
    ERR_NO_RESOURCES = 20,

    /// The device refused the request (a USB endpoint stalled)
    ERR_IO_REFUSED = 21,
}

/// Result type using RxStatus
pub type RxResult<T> = Result<T, RxStatus>;

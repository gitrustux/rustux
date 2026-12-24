// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Checked access to user memory from syscalls.
//!
//! Every page of a user buffer is checked against the current address
//! space (present, user-accessible, writable when written) before the
//! kernel touches it, so a bad pointer gives the program an error instead
//! of a kernel page fault. A page of a mapping not touched yet (demand
//! paging) is committed and mapped here first.
//!
//! The copy itself goes through [`copy`], whose page faults the exception
//! handlers turn into a failed call ([`fixup`]): another thread of the
//! program may unmap or protect the buffer between the check and the copy,
//! and a fault in kernel mode would otherwise stop the machine (the 0.3.0
//! race search). Kernel code never touches user memory any other way.

use crate::arch::mmu as kernel_map;
use crate::arch::types::RxStatus;
pub use crate::arch::usercopy::{copy, fixup};

fn current_pml4() -> u64 {
    crate::arch::cpu::page_table_root()
}

/// Check `len` bytes at `addr` in the current user address space
pub fn check(addr: usize, len: usize, write: bool) -> Result<(), RxStatus> {
    if len == 0 {
        return Ok(());
    }
    let end = addr.checked_add(len).ok_or(RxStatus::ERR_INVALID_ARGS)?;
    if addr == 0 || end as u64 > kernel_map::USER_TOP {
        return Err(RxStatus::ERR_INVALID_ARGS);
    }
    let pml4 = current_pml4();
    let mut page = addr & !0xFFF;
    while page < end {
        if !unsafe { kernel_map::user_access_ok(pml4, page as u64, write) } {
            // Not there yet (demand paging): commit and map it as a touch
            // would, then look again
            let p = super::object::current_process().map_err(|_| RxStatus::ERR_INVALID_ARGS)?;
            if p.aspace.fault_in(page as u64, write, false).is_err()
                || !unsafe { kernel_map::user_access_ok(pml4, page as u64, write) }
            {
                return Err(RxStatus::ERR_INVALID_ARGS);
            }
        }
        page += 0x1000;
    }
    Ok(())
}

pub fn write_u32(addr: usize, v: u32) -> Result<(), RxStatus> {
    check(addr, 4, true)?;
    unsafe { copy(addr as *mut u8, v.to_le_bytes().as_ptr(), 4) }
}

pub fn write_u64(addr: usize, v: u64) -> Result<(), RxStatus> {
    write_bytes(addr, &v.to_le_bytes())
}

pub fn read_u32(addr: usize) -> Result<u32, RxStatus> {
    check(addr, 4, false)?;
    let mut b = [0u8; 4];
    unsafe { copy(b.as_mut_ptr(), addr as *const u8, 4)? };
    Ok(u32::from_le_bytes(b))
}

/// Copy `len` bytes from user memory
pub fn read_bytes(addr: usize, len: usize) -> Result<alloc::vec::Vec<u8>, RxStatus> {
    check(addr, len, false)?;
    let mut v = alloc::vec![0u8; len];
    unsafe { copy(v.as_mut_ptr(), addr as *const u8, len)? };
    Ok(v)
}

/// Copy `data` to user memory
pub fn write_bytes(addr: usize, data: &[u8]) -> Result<(), RxStatus> {
    check(addr, data.len(), true)?;
    unsafe { copy(addr as *mut u8, data.as_ptr(), data.len()) }
}

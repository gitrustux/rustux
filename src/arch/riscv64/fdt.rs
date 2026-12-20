// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! The flattened device tree (DTB) the firmware gives in UEFI's
//! configuration table: how riscv64 machines describe their CPUs, the
//! timebase, memory and devices. Kept as a copy made before
//! ExitBootServices (the firmware's memory may be reused after), read
//! with a small walker: properties by node path.

use crate::sync::BootCell;

/// The copy (QEMU's `virt` tree is about 8 KiB; boards' are larger)
const MAX_DTB: usize = 128 << 10;

#[repr(C, align(8))]
struct Buf([u8; MAX_DTB]);

static DTB: BootCell<(Buf, usize)> = BootCell::new((Buf([0; MAX_DTB]), 0));

const MAGIC: u32 = 0xd00d_feed;
const BEGIN_NODE: u32 = 1;
const END_NODE: u32 = 2;
const PROP: u32 = 3;
const NOP: u32 = 4;
const END: u32 = 9;

fn be32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

/// Copy the tree at physical address `p` (the firmware's identity map is
/// still on); false if it is not a device tree or too large
///
/// # Safety
/// Before ExitBootServices, with `p` from the configuration table.
pub unsafe fn keep(p: u64) -> bool {
    if p == 0 {
        return false;
    }
    let head = core::slice::from_raw_parts(p as *const u8, 8);
    if be32(head, 0) != Some(MAGIC) {
        return false;
    }
    let size = be32(head, 4).unwrap_or(0) as usize;
    if size < 40 || size > MAX_DTB {
        return false;
    }
    let d = DTB.boot_mut();
    d.0 .0[..size].copy_from_slice(core::slice::from_raw_parts(p as *const u8, size));
    d.1 = size;
    true
}

/// The kept tree's bytes (empty if none)
pub fn bytes() -> &'static [u8] {
    let d = DTB.get();
    &d.0 .0[..d.1]
}

/// Every property: `f(path, name, value)`, with `path` the node names from
/// the root (unit addresses included: "cpus", "cpu@0"); `f` returns true
/// to stop
pub fn walk(mut f: impl FnMut(&[&str], &str, &[u8]) -> bool) {
    let b = bytes();
    if b.len() < 40 {
        return;
    }
    let (Some(off_struct), Some(off_strings)) = (be32(b, 8), be32(b, 12)) else { return };
    let (off_struct, off_strings) = (off_struct as usize, off_strings as usize);
    let mut path: [&str; 16] = [""; 16];
    let mut depth = 0usize;
    let mut at = off_struct;
    while let Some(tok) = be32(b, at) {
        at += 4;
        match tok {
            BEGIN_NODE => {
                let start = at;
                while at < b.len() && b[at] != 0 {
                    at += 1;
                }
                let name = core::str::from_utf8(&b[start..at]).unwrap_or("");
                at = (at + 1 + 3) & !3;
                if depth < path.len() {
                    path[depth] = name;
                }
                depth += 1;
            }
            END_NODE => depth = depth.saturating_sub(1),
            PROP => {
                let (Some(len), Some(nameoff)) = (be32(b, at), be32(b, at + 4)) else { return };
                at += 8;
                let Some(value) = b.get(at..at + len as usize) else { return };
                at = (at + len as usize + 3) & !3;
                let s = off_strings + nameoff as usize;
                let mut e = s;
                while e < b.len() && b[e] != 0 {
                    e += 1;
                }
                let name = core::str::from_utf8(b.get(s..e).unwrap_or(&[])).unwrap_or("");
                // the root's own name is ""; paths start below it
                let p = &path[1.min(depth)..depth.min(path.len())];
                if f(p, name, value) {
                    return;
                }
            }
            NOP => {}
            END => return,
            _ => return,
        }
    }
}

/// Whether a node's name is `want`, with or without its unit address
fn name_is(name: &str, want: &str) -> bool {
    name == want || name.split('@').next() == Some(want)
}

/// The value of property `prop` of the node at `path` (names as
/// `name_is` matches them; the first match)
pub fn prop(path: &[&str], prop: &str) -> Option<&'static [u8]> {
    let mut found = None;
    walk(|p, name, value| {
        if name == prop && p.len() == path.len() && p.iter().zip(path).all(|(a, b)| name_is(a, b)) {
            // (the walker's buffer is the kept tree: 'static)
            found = Some(unsafe { core::slice::from_raw_parts(value.as_ptr(), value.len()) });
            return true;
        }
        false
    });
    found
}

/// A property's value as a number (one or two cells)
pub fn number(v: &[u8]) -> Option<u64> {
    match v.len() {
        4 => be32(v, 0).map(u64::from),
        8 => Some((be32(v, 0)? as u64) << 32 | be32(v, 4)? as u64),
        _ => None,
    }
}

/// The harts the tree lists as CPUs that are not disabled: (count, the
/// first few hart IDs)
pub fn harts() -> (usize, [u64; super::percpu::MAX_CPUS]) {
    struct Cpus {
        ids: [u64; super::percpu::MAX_CPUS],
        n: usize,
        /// the node being read: its name, and (reg, is a cpu, okay)
        node: [u8; 32],
        node_len: usize,
        cur: Option<(u64, bool, bool)>,
    }
    impl Cpus {
        fn finish(&mut self) {
            if let Some((reg, true, true)) = self.cur.take() {
                if self.n < self.ids.len() {
                    self.ids[self.n] = reg;
                }
                self.n += 1;
            }
        }
    }
    let mut c = Cpus { ids: [u64::MAX; super::percpu::MAX_CPUS], n: 0, node: [0; 32], node_len: 0, cur: None };
    walk(|p, name, value| {
        // a property of a node /cpus/cpu@N
        if p.len() == 2 && name_is(p[0], "cpus") && name_is(p[1], "cpu") {
            let node = &p[1].as_bytes()[..p[1].len().min(32)];
            if c.cur.is_none() || c.node[..c.node_len] != *node {
                c.finish();
                c.node_len = node.len();
                c.node[..node.len()].copy_from_slice(node);
                c.cur = Some((u64::MAX, false, true));
            }
            if let Some(cur) = c.cur.as_mut() {
                match name {
                    "reg" => cur.0 = number(value).unwrap_or(u64::MAX),
                    "device_type" => cur.1 = value.starts_with(b"cpu"),
                    "status" => cur.2 = value.starts_with(b"okay") || value.starts_with(b"ok"),
                    _ => {}
                }
            }
        }
        false
    });
    c.finish();
    (c.n, c.ids)
}

/// Whether an ISA string ("rv64imafdc_zicsr_svpbmt") names a
/// multi-letter extension (the words after the first `_`)
pub fn isa_string_has(isa: &[u8], ext: &str) -> bool {
    isa.split(|&b| b == b'_').skip(1).any(|w| {
        let w = w.split(|&b| b == 0).next().unwrap_or(w);
        w.eq_ignore_ascii_case(ext.as_bytes())
    })
}

/// Whether every hart the tree lists has the extension `ext` (in its
/// `riscv,isa-extensions` list or its `riscv,isa` string); false
/// without a tree
pub fn isa_has(ext: &str) -> bool {
    struct S {
        node: [u8; 32],
        len: usize,
        any: bool,
        has: bool,
        cpus: usize,
        with: usize,
    }
    impl S {
        fn finish(&mut self) {
            if self.any {
                self.cpus += 1;
                self.with += self.has as usize;
            }
            self.any = false;
            self.has = false;
        }
    }
    let mut s = S { node: [0; 32], len: 0, any: false, has: false, cpus: 0, with: 0 };
    walk(|p, name, value| {
        if p.len() == 2 && name_is(p[0], "cpus") && name_is(p[1], "cpu") {
            let node = &p[1].as_bytes()[..p[1].len().min(32)];
            if s.node[..s.len] != *node {
                s.finish();
                s.node[..node.len()].copy_from_slice(node);
                s.len = node.len();
            }
            if name == "riscv,isa" {
                s.any = true;
                s.has |= isa_string_has(value, ext);
            } else if name == "riscv,isa-extensions" {
                s.any = true;
                s.has |= value.split(|&b| b == 0).any(|w| w.eq_ignore_ascii_case(ext.as_bytes()));
            }
        }
        false
    });
    s.finish();
    s.cpus > 0 && s.with == s.cpus
}

/// A node's path (names from below the root, unit addresses included)
pub struct Node {
    names: [[u8; 48]; 6],
    lens: [usize; 6],
    depth: usize,
}

impl Node {
    /// The node at this path (up to 6 levels, names up to 48 bytes)
    fn of(p: &[&str]) -> Node {
        let mut n = Node { names: [[0; 48]; 6], lens: [0; 6], depth: p.len().min(6) };
        for (i, s) in p.iter().take(6).enumerate() {
            let l = s.len().min(48);
            n.names[i][..l].copy_from_slice(&s.as_bytes()[..l]);
            n.lens[i] = l;
        }
        n
    }

    fn matches(&self, p: &[&str]) -> bool {
        p.len() == self.depth && p.iter().enumerate().all(|(i, n)| n.as_bytes() == &self.names[i][..self.lens[i]])
    }

    fn is_parent_of(&self, p: &[&str]) -> bool {
        p.len() + 1 == self.depth && p.iter().enumerate().all(|(i, n)| n.as_bytes() == &self.names[i][..self.lens[i]])
    }

    /// A property of this node
    pub fn prop(&self, prop: &str) -> Option<&'static [u8]> {
        let mut found = None;
        walk(|p, name, value| {
            if name == prop && self.matches(p) {
                found = Some(unsafe { core::slice::from_raw_parts(value.as_ptr(), value.len()) });
                return true;
            }
            false
        });
        found
    }

    /// A property of the node's parent (the root's own: "")
    fn parent_prop(&self, prop: &str) -> Option<&'static [u8]> {
        let mut found = None;
        walk(|p, name, value| {
            if name == prop && self.is_parent_of(p) {
                found = Some(unsafe { core::slice::from_raw_parts(value.as_ptr(), value.len()) });
                return true;
            }
            false
        });
        found
    }

    /// The first (address, size) of `reg`, by the parent's
    /// #address-cells and #size-cells (2 and 1 if it gives none)
    pub fn reg(&self) -> Option<(u64, u64)> {
        let ac = self.parent_prop("#address-cells").and_then(number).unwrap_or(2) as usize;
        let sc = self.parent_prop("#size-cells").and_then(number).unwrap_or(1) as usize;
        let r = self.prop("reg")?;
        let cells = |at: usize, n: usize| -> Option<u64> {
            let mut v = 0u64;
            for i in 0..n {
                v = (v << 32) | be32(r, (at + i) * 4)? as u64;
            }
            Some(v)
        };
        Some((cells(0, ac)?, cells(ac, sc)?))
    }
}

/// The first node (that is not disabled) whose `compatible` names one
/// of `compat`
pub fn find_compatible(compat: &[&str]) -> Option<Node> {
    let mut found: Option<Node> = None;
    walk(|p, name, value| {
        if name == "compatible" && p.len() <= 6 && value.split(|&b| b == 0).any(|w| compat.iter().any(|c| c.as_bytes() == w)) {
            let n = Node::of(p);
            let disabled = n.prop("status").is_some_and(|s| s.starts_with(b"disabled"));
            if !disabled {
                found = Some(n);
                return true;
            }
        }
        false
    });
    found
}

/// The hart whose interrupt controller (`/cpus/cpu@N/interrupt-controller`)
/// has this phandle
pub fn hart_of_intc(phandle: u32) -> Option<u64> {
    let mut cpu: Option<&str> = None;
    walk(|p, name, value| {
        if p.len() == 3 && name_is(p[0], "cpus") && name_is(p[1], "cpu") && name_is(p[2], "interrupt-controller") && name == "phandle" && be32(value, 0) == Some(phandle) {
            cpu = Some(unsafe { core::str::from_utf8_unchecked(core::slice::from_raw_parts(p[1].as_ptr(), p[1].len())) });
            return true;
        }
        false
    });
    let cpu = cpu?;
    prop(&["cpus", cpu], "reg").and_then(number)
}

/// The node whose `phandle` is this (an interrupt parent, say)
pub fn node_with_phandle(phandle: u32) -> Option<Node> {
    let mut found: Option<Node> = None;
    walk(|p, name, value| {
        if (name == "phandle" || name == "linux,phandle") && p.len() <= 6 && be32(value, 0) == Some(phandle) {
            found = Some(Node::of(p));
            return true;
        }
        false
    });
    found
}

/// Cell `i` (big-endian 32 bits) of a property's value
pub fn cell(v: &[u8], i: usize) -> Option<u32> {
    be32(v, i * 4)
}

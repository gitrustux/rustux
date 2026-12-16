// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! edu-rs: the `edu` driver (QEMU's teaching device, -device edu) written
//! on rustica-driver: the crate's proof (AI5, LB10 2026-12-16). It makes
//! the C `edu`'s checks with the crate's types (no root resource; the
//! identification, liveness and factorial registers; an MSI; DMA to the
//! device and back) and answers /svc/edu as the C driver does, so
//! `edutest` reads either. Not in /etc/drivers: `devctl bind ADDRESS
//! /bin/edu-rs` runs it in place of `edu`, `devctl restore` puts it back.

use rustica_driver::{dma_barrier, rx, status, Device, Interrupt, Mmio, IRQ_MSI};
use std::time::Duration;

struct Edu {
    regs: Mmio,
    irq: Interrupt,
    bti: rustica_driver::Bti,
}

struct Report {
    text: String,
    passed: u32,
    failed: u32,
}

impl Report {
    fn check(&mut self, ok: bool, what: &str) {
        self.text.push_str(&format!("  {} {what}\n", if ok { "ok  " } else { "FAIL" }));
        if ok {
            self.passed += 1;
        } else {
            self.failed += 1;
        }
    }
}

impl Edu {
    /// One DMA transfer and its interrupt (0x80 source, 0x88 destination,
    /// 0x90 count, 0x98 command: start, to RAM, interrupt when done)
    fn dma(&self, src: u64, dst: u64, count: u64, to_ram: bool) -> bool {
        self.regs.write64(0x80, src);
        self.regs.write64(0x88, dst);
        self.regs.write64(0x90, count);
        dma_barrier();
        self.regs.write64(0x98, 1 | if to_ram { 2 } else { 0 } | 4);
        let got = self.irq.wait(Duration::from_secs(2)).unwrap_or(false);
        let st = self.regs.read32(0x24);
        self.regs.write32(0x64, st);
        let mut k = 0;
        while self.regs.read64(0x98) & 1 != 0 && k < 100_000 {
            k += 1;
        }
        dma_barrier();
        got && st & 0x100 != 0
    }

    fn checks(&self) -> Report {
        let mut r = Report { text: String::new(), passed: 0, failed: 0 };
        r.check(!Device::holds_root_resource(), "the driver holds no root resource");
        let id = self.regs.read32(0x00);
        r.check(id & 0xFFFF == 0x00ED, &format!("identification register reads {id:#010x} (edu {}.{})", id >> 24, (id >> 16) & 0xFF));
        self.regs.write32(0x04, 0x1234_5678);
        r.check(self.regs.read32(0x04) == !0x1234_5678u32, "liveness register inverts what is written");
        self.regs.write32(0x08, 10);
        let done = self.regs.wait32(0x20, 1, 0, Duration::from_millis(500));
        r.check(done && self.regs.read32(0x08) == 3_628_800, "factorial unit: 10! = 3628800");
        // an MSI the device raises on request (0x60), acknowledged at 0x64
        self.regs.write32(0x60, 0x5A);
        let got = self.irq.wait(Duration::from_secs(2)).unwrap_or(false);
        let st = self.regs.read32(0x24);
        self.regs.write32(0x64, st);
        r.check(got && st & 0x5A == 0x5A, "MSI raised by the device arrives (Interrupt::wait)");
        // DMA both ways through one contiguous buffer
        match self.bti.dma_alloc(8192, true) {
            Err(e) => r.check(false, &format!("DMA buffer: {e}")),
            Ok(mut b) => {
                let pa = b.pa();
                {
                    let s = b.slice();
                    for (k, x) in s[..4096].iter_mut().enumerate() {
                        *x = (k * 7 + 3) as u8;
                    }
                    s[4096..].fill(0);
                }
                r.check(pa != 0, "contiguous DMA buffer allocated (DmaBuf)");
                let a = self.dma(pa, 0x40000, 4096, false);
                let c = self.dma(0x40000, pa + 4096, 4096, true);
                let s = b.slice();
                r.check(a && c && s[..4096] == s[4096..], "DMA to the device and back (4 KiB)");
            }
        }
        r.text.push_str(&format!("edu-rs: {} passed, {} failed\n", r.passed, r.failed));
        r
    }
}

fn main() {
    let where_ = std::env::args().nth(1).unwrap_or_else(|| "?".into());
    let dev = match Device::take() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("edu-rs: {e}");
            std::process::exit(2);
        }
    };
    let setup = (|| -> rustica_driver::Result<Edu> {
        let regs = dev.map_bar(0)?;
        let irq = dev.interrupt(IRQ_MSI, 0)?;
        let bti = dev.bti()?;
        dev.bus_master(true)?;
        Ok(Edu { regs, irq, bti })
    })();
    let edu = match setup {
        Ok(e) => e,
        Err(e) => {
            println!("edu-rs {where_}: status: error {e}");
            std::process::exit(1);
        }
    };
    let info = dev.info().ok();
    let first = edu.checks();
    if first.failed > 0 {
        eprint!("{}", first.text);
    }
    let Some(listener) = rx::publish("/svc/edu") else {
        println!("edu-rs {where_}: status: error /svc/edu could not be published");
        std::process::exit(1);
    };
    println!("edu-rs {where_}: {} ({})", info.map(|i| format!("{:04x}:{:04x} at {}", i.vendor, i.device, i.address())).unwrap_or_default(), if first.failed == 0 { "all checks pass" } else { "checks fail" });
    status(&format!("ready (Rust, rustica-driver) {} checks pass", first.passed));
    // /svc/edu: each message on a connection runs the checks again; the
    // reply is the failures' count (i32) and the report, as from the C edu
    let mut clients: Vec<rx::Handle> = Vec::new();
    loop {
        let mut items: Vec<rx::WaitItem> = vec![rx::WaitItem { handle: listener, waitfor: rx::CHANNEL_READABLE, pending: 0 }];
        items.extend(clients.iter().map(|&c| rx::WaitItem { handle: c, waitfor: rx::CHANNEL_READABLE | rx::PEER_CLOSED, pending: 0 }));
        rx::wait_many(&mut items, rx::TIME_INFINITE);
        for k in (0..clients.len()).rev() {
            let p = items[1 + k].pending;
            if p == 0 {
                continue;
            }
            let c = clients[k];
            let mut buf = [0u8; 64];
            match rx::channel_read(c, &mut buf, None) {
                Ok(_) => {
                    let r = edu.checks();
                    let mut out = (r.failed as i32).to_le_bytes().to_vec();
                    out.extend_from_slice(r.text.as_bytes());
                    rx::channel_write(c, &out, &[]);
                }
                Err(rx::ERR_SHOULD_WAIT) => {}
                Err(_) => {
                    rx::close(c);
                    clients.remove(k);
                }
            }
        }
        if items[0].pending != 0 {
            for h in rx::accept_all(listener) {
                if clients.len() < 16 {
                    clients.push(h);
                } else {
                    rx::close(h);
                }
            }
        }
    }
}

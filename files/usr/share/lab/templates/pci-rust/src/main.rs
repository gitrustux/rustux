// A Rustica PCI driver (FoxLabs template, AI5). MIT licence: write it from
// the device's documentation (register descriptions); other drivers, Linux
// included, are a reference for behaviour, never a source of code.
//
// devmgr starts it with the device channel; it maps BAR 0, takes an
// interrupt and a BTI, sets the device up, says "status: ready ..." and
// serves the device. Every wait has a time limit: a lost interrupt or a
// stuck device ends in "status: error ...", never a hang.

use rustica_driver::{status, Device, IRQ_ANY};
use std::time::Duration;

fn main() {
    let dev = match Device::take() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("DRIVER: {e}");
            std::process::exit(2);
        }
    };
    let info = dev.info().expect("the device's description");
    let regs = match dev.map_bar(0) {
        Ok(r) => r,
        Err(e) => {
            status(&format!("error {e}"));
            std::process::exit(1);
        }
    };
    let irq = dev.interrupt(IRQ_ANY, 0).ok();
    let _bti = dev.bti().ok();
    let _ = dev.bus_master(true);
    println!("DRIVER {}: {:04x}:{:04x}, BAR 0 {} bytes, {}", info.address(), info.vendor, info.device, regs.len(), if irq.is_some() { "an interrupt" } else { "no interrupt" });

    // TODO: reset the device and wait for it (regs.wait32(OFFSET, MASK, WANT, limit))
    // TODO: set it up (DMA rings from _bti.dma_alloc, then dma_barrier())
    status("ready");

    loop {
        match &irq {
            Some(i) => match i.wait(Duration::from_secs(5)) {
                Ok(true) => { /* TODO: read and acknowledge the device's cause */ }
                Ok(false) => {}
                Err(e) => {
                    status(&format!("error interrupt: {e}"));
                    std::process::exit(1);
                }
            },
            None => std::thread::sleep(Duration::from_secs(5)),
        }
    }
}

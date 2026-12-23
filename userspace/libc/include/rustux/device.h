// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// The device manager's protocols (step 12, docs/DRIVERS.md).
//
// devmgr finds the PCI devices, starts a driver for each device listed in
// /etc/drivers, and gives the driver one channel: the **device channel**.
// Through it, and only through it, the driver gets its device's
// resources: configuration space, BARs (a VMO for memory, an I/O port
// resource for ports), interrupts (MSI or MSI-X) and a BTI for DMA. The
// driver never holds the root resource.
//
// Other programs talk to devmgr through the service /svc/devmgr: listing
// PCI devices (lspci) and block devices (lsblk), publishing a block device
// (drivers), and connecting to one.
//
// Both protocols: request { u32 txid; u32 op; } then the op's fields;
// reply { u32 txid; i32 status; } then the reply's fields. status is 0 or
// a negative errno.

#ifndef RUSTUX_DEVICE_H
#define RUSTUX_DEVICE_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#include <rustux/block.h>
#include <stdint.h>

typedef struct {
    uint32_t txid;
    uint32_t op;
} rx_dev_hdr_t;

typedef struct {
    uint32_t txid;
    int32_t status;
} rx_dev_reply_t;

// ---- PCI device description ----

#define RX_PCI_BAR_NONE 0u
#define RX_PCI_BAR_MEM  1u
#define RX_PCI_BAR_IO   2u
#define RX_PCI_BAR_64BIT    1u   // flags
#define RX_PCI_BAR_PREFETCH 2u

typedef struct {
    uint64_t address;   // physical address, or first port
    uint64_t size;      // 0 if not sized (devices in use by the kernel)
    uint32_t type;      // RX_PCI_BAR_*
    uint32_t flags;
} rx_pci_bar_t;

#define RX_PCI_CAP_MSI  0x05u
#define RX_PCI_CAP_PCIE 0x10u
#define RX_PCI_CAP_MSIX 0x11u

typedef struct {
    uint16_t segment;
    uint8_t bus, dev, func, pad0;
    uint16_t vendor, device;
    uint16_t subsystem_vendor, subsystem;
    uint8_t class_code, subclass, prog_if, revision;
    uint8_t header_type;
    uint8_t irq_line, irq_pin;  // legacy INTx: line (firmware's PIC number) and pin (1 = INTA)
    uint8_t msi;                // MSI capability offset (0 if none)
    uint8_t msix;               // MSI-X capability offset (0 if none)
    uint8_t pcie;               // PCI Express capability offset (0 if none)
    uint16_t msix_count;        // MSI-X table size
    uint16_t msi_count;         // MSI vectors the device can request
    uint16_t command, status;
    rx_pci_bar_t bars[6];
    char driver[32];            // program bound to it ("" if none)
    uint64_t driver_koid;       // its process (0 if not running)
    uint32_t restarts;          // times its driver was restarted
    uint32_t flags;             // RX_PCI_FLAG_*
} rx_pci_info_t;

#define RX_PCI_FLAG_KERNEL 1u   // used by the kernel itself (USB keyboard): left alone
#define RX_PCI_FLAG_ECAM   2u   // configuration space through ECAM (else ports 0xCF8/0xCFC)

// ---- the device channel (driver <-> devmgr) ----

// Reply: rx_pci_info_t
#define RX_DEV_OP_GET_INFO     1
// Request: u16 offset, u16 width (1, 2 or 4). Reply: u32 value
#define RX_DEV_OP_CONFIG_READ  2
// Request: u16 offset, u16 width, u32 value. BARs, the expansion ROM and
// the MSI/MSI-X capabilities are devmgr's (EPERM).
#define RX_DEV_OP_CONFIG_WRITE 3
// Request: u32 index. Reply: rx_pci_bar_t and one handle: a VMO over the
// BAR (memory; uncached) or an I/O port resource (rx_ioports_request).
// Turns on memory or I/O decoding.
#define RX_DEV_OP_GET_BAR      4
// Request: u32 mode (RX_DEV_IRQ_*), u32 index. Reply: u32 mode used and
// one handle: an interrupt object. devmgr programs the device (MSI:
// index 0 only; MSI-X: index < msix_count) and turns off INTx. INTx
// (index 0; the device's pin) where the kernel has no MSI (riscv64 with
// the PLIC alone): level-triggered, so the kernel holds the line back
// from its firing until rx_interrupt_ack, and the driver quiets its
// device (reads or clears its interrupt status) before it acks
// (rx_drv_wait_irq_unacked, then rx_interrupt_ack).
#define RX_DEV_OP_GET_INTERRUPT 5
// Reply: one handle: a BTI for this device (DMA)
#define RX_DEV_OP_GET_BTI      6
// Request: u32 enable. Bus mastering (needed for DMA and MSI)
#define RX_DEV_OP_BUS_MASTER   7

#define RX_DEV_IRQ_ANY  0u   // MSI-X if the device has it, else MSI
#define RX_DEV_IRQ_MSI  1u
#define RX_DEV_IRQ_MSIX 2u
#define RX_DEV_IRQ_INTX 3u
// With ANY, MSI or MSIX: INTx when that is not to be had (only for a
// driver that quiets its device before it acks)
#define RX_DEV_IRQ_OR_INTX 0x100u

// ---- /svc/devmgr ----

// Reply: u32 count, then count rx_pci_info_t
#define RX_DM_OP_LIST_PCI      1
// Reply: u32 count, then count rx_block_info_t
#define RX_DM_OP_LIST_BLOCK    2
// Request: device name; one handle: the server end of a new connection,
// passed on to the block device's server (as fsd does for services)
#define RX_DM_OP_CONNECT_BLOCK 3
// Request: rx_block_info_t (name: a prefix such as "ram"); one handle: a
// channel on which connection requests (rx_svc_connect_t) will arrive.
// Reply: rx_block_info_t with the name given (ram0, ram1, ...). The device
// goes away when that channel's other end is closed.
#define RX_DM_OP_PUBLISH_BLOCK 4

// ---- drivers' state, events, binding (2026-12-10, FoxLabs AI0; docs/LAB.md) ----
//
// A device is named by its "where": a PCI address ("00:1f.3"), a USB
// device ("usb:3", rx_usb_list's id) or "display" (the boot framebuffer's
// /bin/display). Looking is anyone's; changing is root's.

#define RX_DRV_NONE     0   // no driver configured
#define RX_DRV_RUNNING  1
#define RX_DRV_GAVE_UP  2   // ended 5 times in a row within 5 s each: not restarted
#define RX_DRV_UNBOUND  3   // stopped by hand (devctl unbind)
#define RX_DRV_STOPPED  4   // ended, restart pending or could not start

#define RX_DRV_FLAG_BY_HAND   1u   // bound by hand (devctl bind)
#define RX_DRV_FLAG_OVERRIDE  2u   // from a later drivers file with "override"
#define RX_DRV_FLAG_DISPLAY   4u   // serves the screen
#define RX_DRV_FLAG_KERNEL    8u   // the kernel's own device (left alone)
#define RX_DRV_FLAG_PACKAGE  16u   // from /drivers/ID (a driver package)
#define RX_DRV_FLAG_FALLBACK 32u   // a driver package's driver kept failing: the next one instead (FoxLabs AI9)

typedef struct {
    char where[24];
    char driver[32];        // its name ("" if none)
    char program[160];      // the program's path, whole (devmgr refuses a longer one)
    char source[160];       // the file that named it, whole ("/etc/drivers", "/etc/drivers.d/x.conf",
                            // "/drivers/x/drivers.conf", "/boot/drivers/x/drivers.conf", "bound by hand")
    uint64_t koid;          // its process (0 if not running)
    int64_t started;        // UTC ns of its last start (0 if never)
    int64_t last_code;      // how it last ended
    uint32_t state;         // RX_DRV_*
    uint32_t flags;         // RX_DRV_FLAG_*
    uint32_t restarts;
    uint32_t endings;       // times it ended (any reason)
    uint16_t vendor, device;    // PCI or USB IDs (0 for display)
    uint8_t class_code, subclass, prog_if, bus;   // bus: 0 PCI, 1 USB, 2 display
    char status[96];        // its last "status: ..." line, without "status: "
} rx_drv_state_t;

// Reply: u32 count, then count rx_drv_state_t (every PCI device, every
// USB device with a driver, the display)
#define RX_DM_OP_DRIVER_STATE  5
#define RX_DRV_PATH_MAX       160   // program and source, with their NUL (2026-12-23: 96 and 48 before)

typedef struct {
    uint64_t seq;           // from 1, never reused while devmgr runs
    int64_t time;           // UTC ns
    char where[24];
    char driver[32];
    char text[120];
} rx_hw_event_t;

// Request: u64 after (0: from the oldest kept). Reply: u32 count, then up
// to 256 rx_hw_event_t with seq > after, oldest first (ask again with the
// last seq for more). devmgr keeps the last 500.
#define RX_DM_OP_EVENTS        6
// Request: where. Reply: the driver's last 20 lines, '\n'-separated
#define RX_DM_OP_DRIVER_LINES  7
// Request: where. Stop its driver and leave the device idle (MSI and bus
// mastering off) until bind or restore. Root's. Not for the display or
// the kernel's devices (EBUSY).
#define RX_DM_OP_UNBIND        8
// Request: where, '\0', program path. Start that program for the device
// (its driver stopped first). The program must be root's and not
// writable by others. Root's.
#define RX_DM_OP_BIND          9
// Request: where. Back to the configured driver (the drivers files read
// again), restarted even if it had given up. Root's.
#define RX_DM_OP_RESTORE      10
// Read the drivers files again and start drivers for devices that have
// none running (not those unbound by hand). Reply: u32 drivers started.
// Root's. (A driver package installed: rpg asks this.)
#define RX_DM_OP_RESCAN       11
// Reply: u32 count, then count rx_usb_dev_t (<rustux/syscalls.h>):
// every USB device the kernel enumerated
#define RX_DM_OP_LIST_USB     12

// Request: rx_dm_dump_req_t, then n rx_dm_reg_t (at most 256). Reply: u32
// cfg_len, u32 n, n rx_dm_regval_t, then cfg_len bytes of the device's
// configuration space (4096 with ECAM, else 256). The registers are read
// from the device's memory BARs while its driver runs (devctl dump,
// diagreport --registers: FoxLabs AI2b, R1), so a caller asks only for
// registers whose reading changes nothing (/usr/share/hwdb/regs). Root's.
#define RX_DM_OP_DUMP         13

typedef struct {
    char where[24];
    uint32_t n;
} rx_dm_dump_req_t;

typedef struct {
    uint8_t bar;            // 0-5, a memory BAR
    uint8_t width;          // 8, 16 or 32
    uint16_t reserved;
    uint32_t offset;
} rx_dm_reg_t;

typedef struct {
    int32_t status;         // 0, or -ENOENT (no such BAR), -ERANGE (past its end),
                            // -ENODEV (memory decoding off), -ENOTSUP (an I/O BAR)
    uint32_t reserved;
    uint64_t value;
} rx_dm_regval_t;

#include <rustux/syscalls.h>
#include <stddef.h>

// One request and its reply (both protocols above): sends `req` (len
// bytes, after the header) and handle `h` (0: none; consumed), waits for
// the reply, copies at most `cap` bytes of its fields to `out` (*outlen:
// how many) and its handle to *hout (if any; else 0). Returns the reply's
// status (0 or a negative errno); -EPIPE if the server has gone.
int rx_dev_call(rx_handle_t ch, uint32_t op, const void *req, size_t len, rx_handle_t h,
                void *out, size_t cap, size_t *outlen, rx_handle_t *hout);

// Connect to /svc/devmgr (0 or a negative errno)
int rx_devmgr_connect(rx_handle_t *out);

// A connection to block device `name` (ram0, ...) through devmgr
int rx_block_open(const char *name, rx_handle_t *out);
// One block request: data (WRITE) goes out, data (READ, GET_INFO,
// ATTACH_VMO) comes back into `out`. Returns 0 or a negative errno.
int rx_block_call(rx_handle_t ch, rx_block_req_t *req, const void *data, size_t len, rx_handle_t h,
                  void *out, size_t cap, size_t *outlen);

// Conveniences (step 13). rx_block_list: every block device devmgr knows,
// in *out (free() it); the count or a negative errno. rx_block_read and
// rx_block_write take any count of blocks (split into RX_BLOCK_MAX_IO
// requests). rx_block_simple: a request without data (FLUSH, RESCAN).
int rx_block_list(rx_block_info_t **out);
int rx_block_info(rx_handle_t ch, rx_block_info_t *info);
int rx_block_read(rx_handle_t ch, uint32_t block_size, uint64_t block, uint32_t count, void *buf);
int rx_block_write(rx_handle_t ch, uint32_t block_size, uint64_t block, uint32_t count, const void *buf);
int rx_block_simple(rx_handle_t ch, uint32_t op);

#ifdef __cplusplus
}
#endif

#endif

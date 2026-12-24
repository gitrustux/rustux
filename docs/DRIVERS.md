# Drivers in Userspace: devmgr, PCI and Block Devices

Step 12 moves device drivers out of the kernel, as in Fuchsia. The kernel
keeps only what must be privileged: mapping device memory, routing
interrupts, and handing out DMA addresses. A **device manager** (`devmgr`)
finds the PCI devices and starts one driver process per device; a driver
gets its own device's resources and nothing else.

The kernel still drives two things itself: the screen (UEFI frame buffer)
and the USB controller (xHCI): keyboards, and since step 13 the transport
of USB mass storage, whose SCSI driver is in userspace (`usb-storage`,
below). devmgr leaves display and USB controllers alone.

## Pieces

| Piece | Where | What |
|-------|-------|------|
| Kernel calls | `docs/SYSCALL.md` ("Drivers") | physical and contiguous VMOs, cache policy, BTIs and pinning, MSI interrupt objects, I/O port resources, ACPI tables |
| `devmgr` | `userspace/c-progs/devmgr.c` | PCI bus driver and device manager; serves `/svc/devmgr` |
| `/etc/drivers` | `files/etc/drivers` | which program drives which device |
| Device channel | `<rustux/device.h>` | a driver's only way to its device |
| Block protocol | `<rustux/block.h>` | what disk drivers serve and filesystems use |
| Services | `<rustux/service.h>`, `docs/FS.md` | `/svc/NAME`: a program's own protocol reached by path |
| `edu` | `userspace/c-progs/edu.c` | test driver for QEMU's `edu` device |
| `ramdisk` | `userspace/c-progs/ramdisk.c` | a block device in memory |
| Driver helpers | `<rustux/driver.h>` | config space, BARs, interrupts, DMA buffers in plain calls (step 13) |
| Disk serving | `<rustux/blockdev.h>` | the block protocol, partitions and rescans for every disk driver (step 13) |
| Partition tables | `<rustux/gpt.h>`, `<rustux/fsprobe.h>` | GPT read/write, MBR read, filesystem signatures (step 13) |
| `virtio-blk`, `nvme`, `usb-storage` | `userspace/c-progs/` | disk drivers (step 13) |
| `lspci`, `lsblk`, `blkid`, `fdisk`, `gpt`, `blk` | `userspace/c-progs/` | listings and tools (`docs/COMMANDS.md`) |
| Tests | `drvtest`, `edutest`, `blktest`, `/usr/share/tests/devices.sh`, `partitions.sh`, `disks.sh` | `docs/TESTS.md` |

## Start-up

1. `init` starts `fsd`, then `devmgr` with a copy of the root resource
   (nobody else gets it; since step 17 the shell gets no resource at all:
   power-off and reboot are requests to init's `/svc/system`).
2. `devmgr` reads the ACPI MCFG table (`acpi_table_read`) and maps the PCI
   configuration space (ECAM) as an uncached physical VMO, one 1 MiB bus
   window at a time. Without MCFG it uses ports 0xCF8/0xCFC
   (`ioports_request`).
3. It walks bus 0 and every bus behind a PCI-to-PCI bridge, and records
   each function: IDs, class, subsystem, BARs, capabilities (MSI, MSI-X,
   PCI Express), legacy interrupt pin and line.
4. BARs are sized (written with all ones, decoding off meanwhile) except on
   devices the kernel uses (display, USB) and bridges; lspci shows those
   without a size.
5. It checks that the kernel refuses a device-memory VMO over RAM (with
   the address of a buffer it just pinned); a warning is printed if not.
6. It publishes `/svc/devmgr` and starts the drivers named in
   `/etc/drivers`. It prints nothing unless something goes wrong.
   A driver's standard output and error (2026-11-26) are a debug log
   handle made with `RX_LOG_FLAG_RING`: what it prints goes into the
   kernel log, so `dmesg` and the system log (`logs -k`) have it (`logs |
   grep igc`); its standard input is devmgr's. Since 0.3.0 it is not on
   the screen (`RX_LOG_WRITE_NO_SCREEN`: the laptop's igc wrote "no link
   yet" over the installer's questions); `drivers=screen` on the kernel
   command line puts it there too, as before. devmgr's own lines (a
   driver that ended and is restarted) are still on the screen.

Who may use a disk (step 17): devmgr connects a client to a block device
(`CONNECT_BLOCK`) only if the request's sender is root or in group `disk`
(gid 6): others get "Permission denied" (so `blkid`, `mkfs`, `fsck` and
`blk` are root's, and `mount` is root's anyway). Publishing a block device
(drivers, `ramdisk`) is root's. Listing devices is anyone's.

`init` restarts `devmgr` if it ends (three times at most).

## /etc/drivers

```
# VENDOR:DEVICE         PROGRAM
1234:11e8   /bin/edu
1af4:1001   /bin/virtio-blk
1af4:1042   /bin/virtio-blk
# class=CC[:SS[:PI]]    PROGRAM
class=01:08:02  /bin/nvme
# usb=CLASS[:SUBCLASS[:PROTOCOL]]  PROGRAM   (USB devices the kernel set up)
usb=08:06:50    /bin/usb-storage
# a third word "display": the driver serves the screen (step F8)
1af4:1050   /bin/virtio-gpu   display
# network cards (NETWORK.md step D1): frames to netd, docs/NETWORK.md
1af4:1000   /bin/virtio-net
1af4:1041   /bin/virtio-net
8086:10d3   /bin/e1000e        (and the I217/I218/I219 IDs, step D4)
8086:15f3   /bin/igc           (and the I225/I226/E3100 IDs and QEMU's igb)
```

The first matching line for a device wins. Devices the kernel uses are
never matched (display controllers, except virtio's since step F8, and
xHCI). A driver marked `display` also gets the UEFI framebuffer if there
is one (its VMO as `PA_USER1`, the claim as `PA_USER2`, the geometry as
arguments after the address, as `/bin/display` gets them), and devmgr
then does not start `/bin/display`, unless that driver keeps failing
(`DISPLAY.md`). The driver is started with the device's address as its
argument (`edu 00:03.0`), standard output and error into a pipe to devmgr
(FoxLabs AI0, 2026-12-10: devmgr forwards every line to the kernel log, so
`dmesg` and `logs -k` have them as before, but not the screen since 0.3.0
unless `drivers=screen`, and keeps the last 20; the
environment has `RX_STDOUT_LINES=1`, so the C library sends stdout a line
at a time), the namespace, and one handle, `PA_USER0`: the device channel.

**More drivers files** (FoxLabs AI0): after `/etc/drivers` devmgr reads
`/etc/drivers.d/*.conf` and then each driver package's
`/drivers/ID/drivers.conf` (`Kind: driver` packages, installed by rpg),
each in name order, same format. For a device the first matching line of
`/etc/drivers` wins; a later file's line wins only if it says `override`
(a third word, beside `display`), or if nothing earlier names the
device. A program outside `/bin` must be root's and not writable by
others, or it is not used. Packages are on the root disk, mounted after
devmgr starts: the `drivers` unit runs `devctl rescan` once the
filesystems are mounted, and rpg does after installing a driver package
(an `override` of a driver already running takes over with `devctl
restore ADDRESS` or at the next start). Driver packages, their repository,
rollback and the fallback: "Driver packages" below.

**The status line** (FoxLabs AI0): a driver prints one line saying its
state whenever it changes: `status: WORDS` (after its own `name ADDRESS: `
prefix, as `rtl8125 07:00.0: status: ready link=1000M`). The first word
is `ready`, `starting` or `error`; the rest is the driver's (`link=1000M`,
`no-link`, `codec=...`, `stuck (tx)`). devmgr keeps the last one (devctl,
lspci -k, hwinfo) and makes an event of each change. e1000e, igc,
rtl8125, virtio-net, hda and edu print one.

## Driver packages (FoxLabs AI9, 0.2.62)

A driver package is `Kind: driver`: devmgr's lines in
`/drivers/NAME/drivers.conf` (NAME the package's name) and the programs
they name, under `/drivers/NAME/`. rpg (`drvpkg.rs`, at `rpg build`,
`rpg install` and `rpg index`) refuses one with a file elsewhere, a link,
a script, anything set-user or that others may change, or a drivers.conf
line naming a program the package does not have. The hardware database is
the one exception: the package `hwdb` holds `/var/lib/hwdb/rustica.tsv`
only (hwinfo and lspci read it after the image's
`/usr/share/hwdb/rustica.tsv`, its lines winning).

**Where they come from.** Their own repository, beside the system's:
`https://rustux.com/download/drivers`, read through
`/etc/rpg/sources.list.d/drivers.list`, signed by the archive key. Apart
because rpg before 2026-12-09 refused a whole index holding a kind it did
not know (`publish-repo.sh` still publishes only system and app kinds);
those systems have no line for this one. Its suites are the channels'
(`testing`, every driver package published; `blackfox`, the stable one's),
and the channel switch (Settings, FoxDen, `updates set channel`) moves its
line with sources.list's.

**Publishing** (on the build machine):

```sh
scripts/fetch-drivers.sh --arch x86_64 --arch aarch64 CHECKOUT OUT/     # a gitrustux/drivers checkout
scripts/publish-drivers.sh --key KEY --add OUT/ html/download/drivers   # into testing
scripts/publish-drivers.sh --key KEY --promote NAME=VERSION html/download/drivers   # into stable
```

The drivers repository's layout (`fetch-drivers.sh` says it whole):
`drivers/NAME/RPG/control` (`Architecture: any` is made for each
`--arch`), `drivers/NAME/drivers.conf`, `drivers/NAME/files/` (copied as
they are), an optional `drivers/NAME/build.sh` (run with `ARCH`, `RUSTUX`
and `DEST` set), and `hwdb/rustica.tsv` (with `hwdb/VERSION`, or dated by
its last commit). `publish-drivers.sh` keeps each package's newest three
versions per suite (`--keep`; newest by `rpg newest` on the versions in
the packages' control files, since 2026-12-23: before, `sort -V` on the
file names, which leave the epoch out), refuses a version published with other
contents and anything not `Kind: driver`, writes indexes for every
architecture (empty ones too), checks them as a client would and only
then replaces the old ones. `release.sh` runs it with nothing to add, so
that the repository exists (signed, empty) before an image with the line
goes out.

**Rollback.** rpg keeps a driver package's file at each install
(`/var/lib/rpg/drivers/NAME/current.rpg`, and the one before it as
`previous.rpg`, each with where it came from). `rpg rollback NAME`
installs the one before again and holds it, so that `rpg upgrade` leaves
it; installing another version by name (FoxDen's Update) ends that hold,
and `rpg unhold` does too (a hold of `rpg hold`'s own stays). Run by an
administrator who is not root, it goes through the installer service
(`rollback NAME`). FoxDen > Drivers has Install, Update, Roll back and
Remove for each driver package.

**devmgr's fallback** (with AI7's rule): a driver from a package that
ends 5 times in a row within 5 s each is not given up on at once: the
device's next line from another file (the image's `/etc/drivers`, or
another package's) runs instead, an event says so (`gave up: ... falling
back to /bin/e1000e (/etc/drivers)`), and `devctl ADDRESS` shows `(a
fallback: ...)`. It stays so while the failing program's file is the same
(inode, size and time): `devctl rescan` after a new version or a rollback
replaced it tries the package's driver again; `devctl restore` does at
once. With no other line, it gives up as before.

**Drivers needed to boot** are in the image: devmgr starts before the
root disk is mounted, and packages are on it, so a disk controller's or
the display's driver from a package alone would start only after the
disks it needs (the `drivers` unit's `devctl rescan`). A driver package
can take over a device the image already drives (`override`); when it
fails, the fallback above brings the image's back.

Since 2026-12-23 a driver package marked `Boot: yes` in its control file
(the system disk's controller, the display) also goes into the next
image built: `release.sh` runs `scripts/boot-drivers.sh` for each
architecture before its kernels, which takes the newest version (by
`rpg newest`) of each such package from the drivers repository's testing suite (as a client
reads it: `Release.sig` with the archive key, an expired `Valid-Until`
refused, the index's and the package file's SHA-256; the image is
published to testing first and promoted with what it carries), and
build.rs puts it in the boot image (`RUSTUX_BOOT_DRIVERS`) as
`/boot/drivers/NAME/`: the package's `/drivers/NAME/` with its
drivers.conf naming `/boot/drivers/NAME/...` and its `VERSION`. It is
the system's, read-only and signed with it. devmgr reads these after the
packages' files:

- not installed as a package: the image's copy drives the device from
  the start (`devctl ADDRESS`: "a driver package, the image's copy");
  `devctl` shows the program's and the file's paths whole (up to 159
  bytes, `RX_DRV_PATH_MAX`, since 2026-12-23: before, 95 and 47, cut
  short); devmgr leaves out a line whose program path is longer, and a
  drivers file whose own path is, saying so, rather than cut it;
- installed, the same version (`/drivers/NAME/VERSION`, which
  fetch-drivers.sh writes in every package): the package's lines are not
  read, and the driver keeps running (no restart of the system disk's
  driver for the same program);
- installed, another version (an update, or a rollback): the package's
  lines win and the image's copy is only a fallback: devmgr's fallback
  above takes it first (what the system booted with), before the
  image's `/etc/drivers` line;
- removed: the image's copy again.

A repository with no indexes yet, or no package marked: the image as
before. `scripts/run-boot-drivers-test.sh` checks it in QEMU,
`run-drivers-publish-test.sh` the script.

## The device channel

Requests and replies are `{ u32 txid; u32 op; }` / `{ u32 txid; i32
status; }` followed by fields (`<rustux/device.h>`); `rx_dev_call()` in
the C library does one round trip.

| Op | Request | Reply |
|----|---------|-------|
| `GET_INFO` 1 | — | `rx_pci_info_t` |
| `CONFIG_READ` 2 | `u16 offset, u16 width` | `u32 value` |
| `CONFIG_WRITE` 3 | `u16 offset, u16 width, u32 value` | — (EPERM for BARs, the ROM, MSI and MSI-X: devmgr's) |
| `GET_BAR` 4 | `u32 index` | `rx_pci_bar_t` + a handle: memory BAR: a physical VMO (uncached), I/O BAR: an IOPORT resource for `ioports_request`; decoding is turned on |
| `GET_INTERRUPT` 5 | `u32 mode, u32 index` | `u32 mode used` + an interrupt object |
| `GET_BTI` 6 | — | a BTI for DMA |
| `BUS_MASTER` 7 | `u32 enable` | — |

Interrupts: `RX_DEV_IRQ_MSI` (index 0), `RX_DEV_IRQ_MSIX` (index below
the table size) or `RX_DEV_IRQ_ANY` (MSI-X if the device has it). devmgr
takes a free MSI vector from the kernel (`interrupt_create` with
`RX_INTERRUPT_MSI`), writes its address and data into the device's MSI
capability or MSI-X table entry, enables it, turns on bus mastering and
turns off INTx. Legacy INTx (`RX_DEV_IRQ_INTX`, index 0) only where the
kernel has no MSI, which so far is riscv64 with the PLIC alone (QEMU's
`virt` without the AIA): the kernel finds the device's pin in the device
tree's `interrupt-map` (`interrupt_create` with `RX_INTERRUPT_PCI_INTX`)
and devmgr turns MSI and MSI-X off and INTx on. Elsewhere which IOAPIC
input a pin is wired to is in the ACPI namespace (`_PRT`), which needs
an AML interpreter, and the devices that matter (NVMe, xHCI, virtio,
network) all have MSI or MSI-X. INTx is level-triggered and often
shared (every device behind a board's PCIe root port is on one line):
when the line fires, the kernel turns off the pin of each device
asserting it (PCI 2.3's Interrupt Status and Interrupt Disable bits)
and triggers only their objects; `interrupt_ack` turns the pin on
again. So a driver that is idle holds up no other on its line. (A
device without Interrupt Status: the line is masked until every object
on it has been acked.) A driver quiets its device (virtio: reads the ISR register; AHCI: clears the
ports' `PxIS`, then `IS`; NVMe: rings the completion queue's head
doorbell) before it acks (`rx_drv_wait_irq_unacked`, then
`rx_interrupt_ack`). A driver says it does by adding
`RX_DEV_IRQ_OR_INTX` to the mode: INTx when the MSI or MSI-X it asks for
is not to be had (virtio-blk, virtio-net, nvme and ahci do).

When a driver ends, devmgr turns off the device's MSI, MSI-X and bus
mastering, closes the channel and starts the driver again. After five
endings within 5 seconds of starting, in a row, it gives up and says so.
`lspci -k` shows the driver's process and whether it was restarted.

### What a driver does

```c
rx_handle_t dev = rx_take_startup_handle(RX_PA_USER0), vmo, irq, bti;
rx_pci_bar_t bar;
uint32_t idx = 0, mode[2] = { RX_DEV_IRQ_ANY, 0 }, used;
rx_dev_call(dev, RX_DEV_OP_GET_BAR, &idx, 4, 0, &bar, sizeof bar, 0, &vmo);
rx_vmar_map(rx_vmar_root, RX_VM_PERM_READ | RX_VM_PERM_WRITE, 0, vmo, 0, len, &regs);
rx_dev_call(dev, RX_DEV_OP_GET_INTERRUPT, mode, 8, 0, &used, 4, 0, &irq);
rx_dev_call(dev, RX_DEV_OP_GET_BTI, 0, 0, 0, 0, 0, 0, &bti);
// DMA buffer: contiguous memory, its device address from bti_pin
rx_vmo_create_contiguous(bti, 8192, 0, &buf);
rx_bti_pin(bti, RX_BTI_PERM_READ | RX_BTI_PERM_WRITE | RX_BTI_CONTIGUOUS, buf, 0, 8192, &dev_addr, &pmt);
for (;;) { rx_interrupt_wait(irq, 0); /* talk to the device */ rx_interrupt_ack(irq); }
```

`edu.c` is a complete example.

## DMA

A **BTI** (bus transaction initiator) stands for one device's view of
memory. With it a driver allocates contiguous buffers
(`vmo_create_contiguous`, optionally below 4 GiB) and pins any VMO
(`bti_pin`), which returns the address of each page as the device must
use it and keeps the pages in place until `pmt_unpin` (or until the PMT
handle is closed, for example when the driver dies). These are the
physical addresses. When the device is confined by the IOMMU (AI7b, a
driver bound by hand while the IOMMU is on, or every driver with
`iommu=on`: `LAB.md`), pinning also maps
the pages in the device's own translation tables, at the same addresses,
and unpinning takes them out: DMA anywhere else is refused. A driver that
DMAs only to what it pinned, and only while pinned, needs no change.
(`iommu=on`, 0.3.0: devmgr asks every driver's BTI confined; off by
default. The devices the kernel drives itself, such as xHCI, stay
untranslated.)

## /svc/devmgr

| Op | Request | Reply |
|----|---------|-------|
| `LIST_PCI` 1 | — | `u32 count`, `rx_pci_info_t[count]` |
| `LIST_BLOCK` 2 | — | `u32 count`, `rx_block_info_t[count]` |
| `CONNECT_BLOCK` 3 | name; a handle: the server end of a new connection | — (ENOENT: no such device) |
| `PUBLISH_BLOCK` 4 | `rx_block_info_t`; a handle: a channel for connection requests | `rx_block_info_t` with the name given: `#` in the name becomes the first free number (`ram#` → `ram0`), `@` the first free letter (`vd@` → `vda`); a name without either is used as it is (`vda1`), `EEXIST` if taken |

| `DRIVER_STATE` 5 | — | `u32 count`, `rx_drv_state_t[count]`: every PCI device, each USB device with a driver, the display: its driver, program, the file that named it, state (none, running, gave up, unbound, stopped), restarts, endings, last exit code, start time, status line |
| `EVENTS` 6 | `u64 after` | `u32 count`, up to 256 `rx_hw_event_t` after that sequence number, oldest first (devmgr keeps 500): drivers started, ended, restarted, given up, bound and unbound by hand, status changes, USB devices appearing and going |
| `DRIVER_LINES` 7 | where | the driver's last 20 lines |
| `UNBIND` 8 | where | — root's: the driver stopped, the device left idle (MSI and bus mastering off) until `BIND` or `RESTORE`; `EBUSY` for the display's and the kernel's devices |
| `BIND` 9 | where, `\0`, program | — root's: that program started as the device's driver (the running one stopped first); `EACCES` if the program is not root's or others may change it |
| `RESTORE` 10 | where | — root's: the drivers files read again and the configured driver started (also after it gave up) |
| `RESCAN` 11 | — | `u32` drivers started: the drivers files read again, drivers started for devices with none running (not those unbound or bound by hand) |
| `LIST_USB` 12 | — | `u32 count`, `rx_usb_dev_t[count]`: every USB device the kernel enumerated (`usb_devices`, syscall 0x9D) |
| `DUMP` 13 | `rx_dm_dump_req_t` (where, `n`), `rx_dm_reg_t[n]` (BAR, width, offset; at most 256) | root's: `u32 cfg_len`, `u32 n`, `rx_dm_regval_t[n]` (status, value), the configuration space (4096 bytes with ECAM, else 256). devmgr reads the registers itself, through a read-only mapping of the BAR, while the driver runs; a register's status `-ENOTSUP` for an I/O BAR, `-ENODEV` when its memory decoding is off, `-ERANGE` past the BAR (`devctl dump`, `docs/LAB.md` "Register dumps") |

"where" is a PCI address (`00:1f.3`), `usb:ID` (a USB storage device's
id) or `display`. Looking is anyone's (`devctl`, `lsusb`, `hwinfo`);
changing is root's. FoxLabs' plan (`LABS.md` AI0) and `docs/LAB.md`.

A published block device is removed when its server's channel closes
(the server ended). Connections are passed to the server as
`rx_svc_connect_t` messages carrying the handle, as `fsd` does for
services.

## Block devices

The block protocol (`<rustux/block.h>`): requests are `rx_block_req_t {
txid, op, block, count, vmoid, vmo_offset }`, replies `{ txid, status }`.

| Op | What |
|----|------|
| `GET_INFO` 1 | `rx_block_info_t`: name, block count, block size (power of two, at least 512), flags (read-only, removable), driver, model |
| `READ` 2 / `WRITE` 3 | `count` blocks from `block`, data in the message (at most 32 KiB) |
| `FLUSH` 4 | everything written is on the medium |
| `ATTACH_VMO` 5 | a VMO handle; reply: `u32 vmoid` |
| `READ_VMO` 6 / `WRITE_VMO` 7 | `count` blocks between the device and the attached VMO at `vmo_offset` (any size) |
| `DETACH_VMO` 8 | forget a vmoid |
| `RESCAN` 9 | read the partition table again: partitions that are the same as before (number, place, type, GUID, label) stay, open or not; the others are replaced, added or removed (whole disks; `EBUSY`, and nothing changes, when one that changes or goes is open; B5, 2026-12-18: before, any open partition refused it) |

`rx_block_info_t` also carries partition data (step 13): flags
`PARTITION`, `GPT`, `MBR`; `label`, `type_guid`, `guid` (a disk's: the
GPT disk GUID), `parent`, `start` (first block on the parent), `number`.

Errors: `ERANGE` past the end, `EROFS` writing a read-only device,
`EINVAL` for bad fields. `rx_block_open(name)` and `rx_block_call()` in the
C library are the client side. `ramdisk SIZE &` serves one from memory;
the disk drivers of step 13 serve the same protocol.

## Disk drivers (step 13)

A disk driver supplies three functions over whole blocks, `read`,
`write` (NULL: read-only) and `flush`, and `<rustux/blockdev.h>` does the
rest: it reads the partition table, publishes the disk and one device
per partition, serves the block protocol to every client (requests on a
partition are moved by its start and checked against its end), splits
large transfers to the driver's limit, and re-reads the table on
`RESCAN`. One request at a time; the driver copies between the caller's
buffer and its DMA buffer.

```c
rx_block_info_t info = { .name = "vd@", .block_count = n, .block_size = 512 };
rx_blockdev_ops_t ops = { rd, wr, fl };
rx_blockdev_publish(&ops, 0, &info, max_blocks, 0);   // info.name is now "vda"
return rx_blockdev_run();
```

`<rustux/driver.h>` wraps the device channel (`rx_drv_cfg_read`,
`rx_drv_find_cap`, `rx_drv_map_bar`, `rx_drv_interrupt`, `rx_drv_bti`),
waits for an interrupt with a time limit (`rx_drv_wait_irq`, built on
the new deadline of `interrupt_wait`) and allocates pinned, contiguous
DMA buffers (`rx_dma_alloc`).

| Driver | Devices | Notes |
|--------|---------|-------|
| `virtio-blk` | `1af4:1001`, `1af4:1042`: QEMU, KVM, cloud servers | virtio 1.0 (the capabilities' configuration structures), one split virtqueue, MSI-X vector 0 (INTx without MSI: riscv64; polling if the device has neither or no interrupt comes within 10 s); `vda`, `vdb`, ...; read-only if the device says so; flush when offered |
| `usb-storage` | USB class 8, bulk-only (`usb=08:06:50`) | see "USB storage"; `sda`, `sdb`, ...; removable flag from INQUIRY, read-only when the write-protect switch is on |
| `nvme` | class `01:08:02` | **write-locked** (step 20): every write refused unless `nvme=rw` is on the kernel command line (the entry of a Rustica installed on it) or root sends `RX_BLOCK_OP_ALLOW_WRITE` (the installer, after the user confirmed: INSTALL.md); then write and flush commands, never write-zeroes, format or sanitize; one admin and one I/O queue pair on MSI-X (MSI; INTx without MSI: riscv64; or polling), PRP lists for transfers over 8 KiB, the controller's transfer limit (MDTS), 512-byte and 4 KiB blocks, the first active namespace: `nvme0n1` |

### USB hubs: devices plugged in and out behind them (0.2.62, S4)

The kernel's xHCI code (`src/drivers/usb/device.rs`) enumerated the
devices behind a hub once, when the hub came; a KVM switch (a hub with
the keyboard and mouse behind it) moved away and back left them gone.
Now each hub's status-change endpoint (its interrupt IN endpoint, one bit
a port) is configured with the hub's slot context and read through the
same event ring as the keyboards (no polling of our own; if the endpoint
cannot be configured the hub works as before, with a line in the log).
A change bit makes the kernel read the port's status, clear its change
bits (connection, enable, suspend, over-current, reset), release the
slots of everything behind that port (deeper hubs included) and, after
the debounce, enumerate what is there now; the log says
`hub on port N, its port P: connected` (or `disconnected`) with the count
of devices. A keyboard whose interrupt endpoint stops (a halted endpoint,
a transfer error) is brought back: `Reset Endpoint` when halted, its ring
reset, `Set TR Dequeue Pointer`, `CLEAR_FEATURE(ENDPOINT_HALT)`, up to
five times 200 ms apart, and a hub's endpoint the same way.

Tested in QEMU (`scripts/run-usb-hub-test.sh`: a `usb-hub` at boot, a
`usb-kbd` added behind it through the monitor and typed on, removed, added
on another of its ports). Not tested: a halted endpoint (QEMU does not
halt one); the PC's KVM switch (the owner's).

### USB storage

The USB controller stays with the kernel, which already enumerates every
device for the keyboards (hubs and KVM switches included). For a
mass-storage interface with the bulk-only protocol it sets the
configuration and both bulk endpoints up and keeps the device in a table;
`SYSCALL.md` ("USB mass storage") has the five calls. devmgr asks for the
list every second (`usb_list`, with the root resource), so sticks plugged
in later are found; for a new device it opens a handle (`usb_open`) and
starts the driver named by the `usb=` line in `/etc/drivers` with it.
When the device disappears devmgr stops its driver, which removes its
block devices; a stick plugged in again is a new device.

`usb-storage` speaks Bulk-Only Transport (a 31-byte command block, the
data, a 13-byte status block) and SCSI: INQUIRY, TEST UNIT READY, READ
CAPACITY (10 and 16), READ and WRITE (10, or 16 beyond 2 TiB blocks),
MODE SENSE (write protection), SYNCHRONIZE CACHE, REQUEST SENSE. A stall
is cleared and the status read; a bad status block, a phase error or a
time-out leads to a reset recovery (Bulk-Only Reset and both endpoints
cleared) and the command is tried again, up to three times. LUN 0 only.

Time-outs (step 15): 10 s for the command block, 30 s for the data and
the status (as Linux's SCSI disks), since a stick may stall while it
erases flash. A command that times out twice (with a reset recovery
between) is split: from then on commands move at most 16 KiB, after
another such failure 4 KiB (some sticks cope with short writes only);
if even that fails, the driver has the kernel reset the stick's port
(`usb_reset`) and ends; the stick is enumerated again and served by a new
driver (its block devices come back, mounted filesystems on it get
I/O errors).

Events the controller posts while the kernel waits for one transfer
(keyboard reports, port changes) are kept for the keyboard loop, so
typing during disk transfers is not lost.

Events are read cycle bit first (`EventRing::pop`): the TRB's control
word on its own, then a fence, then the whole TRB. Reading the 16 bytes
at once could take the parameter from the ring's previous lap and the
cycle bit from this one while the controller was writing the event; the
transfer's waiter then saw an "old" event of its endpoint, dropped it,
and timed out with the endpoint's dequeue pointer past its TRB and no
event ("bulk transfer timed out ... (past our TRB)", with a tablet
sending reports; found in package step E1's regression, 2026-11-18).

### AHCI (SATA) (2026-12-11, LB6)

`ahci` (`c-progs/ahci.c`) drives AHCI controllers (`class=01:06:01`):
QEMU's ich9-ahci (always there on q35) and the desktop PC's two AMD
controllers (1022:43f6). It takes the controller from the firmware (BIOS
handoff), turns AHCI mode on and goes through the implemented ports: a
link that is up (SStatus DET 3, after spin-up and a COMRESET if needed),
the port stopped, its command list, received FISes and one command table
in a page, then started; the device's signature says what it is. ATA
disks are identified (IDENTIFY DEVICE: model, LBA48, size, 512-byte or
4 KiB logical sectors, DMA) and served as **`sata0`, `sata1`...**, with
their partitions (`sata0p1`); `sda` stays the USB sticks'. ATAPI (CD and
DVD drives) and port multipliers are named and left alone.

One command at a time in slot 0 for every port: READ/WRITE DMA EXT
(READ/WRITE DMA without LBA48), FLUSH CACHE EXT, through one 128 KiB
buffer (one PRD entry), DMA below 4 GiB when the controller lacks 64-bit
addressing. The controller's interrupt (MSI if it has it; INTx without MSI:
riscv64, the ports' `PxIS` and then `IS` cleared before the ack) ends
the wait, polling otherwise. Its time limits are by the clock (a 1 ms
sleep lasts a whole tick on riscv64: counting sleeps made probing an
empty port take ten times as long). A task-file error stops and starts the port again
(and the request fails with EIO); a time-out (30 s, 60 s for a flush)
resets the port. Disks on AHCI are writable (only NVMe disks are
write-locked, step 20). `<rustux/blockdev.h>` serves several disks from
one process for it.

Its status line: `status: ready N disks`, or `ready no-disks`. Tested in
QEMU (`scripts/run-ahci-test.sh`); QEMU's AHCI disks have 512-byte
logical sectors only, so 4 KiB ones are untested. On riscv64 on INTx
by `scripts/run-riscv64-test.sh`.

### Partitions

GPT (UEFI specification, chapter 5) is read from the primary header, or
from the backup at the end of the disk if the primary is damaged (both
header and entry CRCs are checked); entries outside the disk are
ignored. Without a GPT, the four primary MBR entries are used (extended
partitions are listed, not followed). Partitions are named after the
disk: `vda1`, `nvme0n1p2` (with `p` after a digit), numbered by their
GPT entry. `gpt` writes the backup copy first, then the primary, then the
protective MBR, so a crash leaves one good copy.

Filesystems are recognised by signature (`<rustux/fsprobe.h>`: vfat,
exfat, ntfs, BitLocker, ext2/3/4, swap, iso9660) for `blkid` and
`lsblk -f`; mounting them starts in step 14.

Block devices are not files in `/dev` yet: `blk read` and `blk write`
reach them from the shell.

## Sound (phase S)

`hda` (Intel High Definition Audio, every HD Audio controller and its
codecs) gives its stream's ring buffer to the sound service, soundd,
through `/svc/sounddev` (`<rustux/sound.h>`), as network drivers give
their frames to netd: `SOUND.md`.

## Rust drivers (AI5, 2026-12-16)

New drivers may be written in Rust on the **`rustica-driver`** crate
(`userspace/rust/rustica-driver`), which wraps `<rustux/driver.h>` in safe
types; existing C drivers stay in C.

| Type | What it does |
|---|---|
| `Device::take()` | the device channel devmgr gave (an error when not started by devmgr) |
| `Device::info()`, `cfg_read8/16/32`, `cfg_write`, `find_cap` | the PCI description and configuration space |
| `Device::map_bar(i)` → `Mmio` | a memory BAR, uncached; `read32`/`write32` (8, 16, 64 too) by offset, always volatile, bounds- and alignment-checked; `wait32(off, mask, want, limit)` polls with a time limit |
| `Device::interrupt(IRQ_ANY/MSI/MSIX, i)` → `Interrupt` | `wait(limit)`: `Ok(true)` fired and acknowledged, `Ok(false)` time-out; no wait without a limit |
| `Device::bti()` → `Bti`, `dma_alloc(size, low)` → `DmaBuf` | contiguous, zeroed, pinned memory: `pa()` for the device, `slice()` and `read32`/`write32` for the driver |
| `dma_barrier()` | between filling DMA memory and telling the device (and after the device wrote, before reading); where DMA is not coherent (some RISC-V and ARM systems) cache maintenance joins it here, so drivers written on the crate need no change |
| `status(line)` | the status line devmgr keeps (`status: ready ...`, `status: error ...`) |

`edu-rs` is its proof: QEMU's edu device driven as the C `edu` does it
(identification, liveness, factorial, an MSI, DMA both ways), its report on
`/svc/edu`. It is not in `/etc/drivers`: `devctl bind ADDRESS /bin/edu-rs`
runs it in place of `edu`, `devctl restore` puts `edu` back
(`scripts/run-lb10-test.sh`). Not yet: netd's and soundd's device protocols
(with the first Rust network candidate, AI6). FoxLabs' template `pci-rust`
(`/usr/share/lab/templates`) starts a new driver on the crate.

## Testing

```sh
qemu-system-x86_64 ... -device edu,dma_mask=0xffffffff
```

The `edu` device's DMA engine accepts only addresses under its DMA mask,
28 bits by default; QEMU stops with an error if a buffer lies above it, so
the tests raise the mask to 4 GiB (buffers come from below 4 GiB).

| Program | Checks |
|---------|--------|
| `edutest` | asks the `edu` driver to run its checks: no root resource, identification and liveness registers through the BAR VMO, the factorial unit, an MSI raised by the device, DMA both ways with a contiguous buffer and with pinned pages, the BTI's pinned count, a fork with a page pinned (11 checks) |
| `blktest` | block protocol against RAM disks it starts: info, read/write, range and size errors, flush, VMO transfers, read-only devices, removal (16 checks) |
| `drvtest` | every driver call refused without the root resource, the USB calls included (17 checks) |
| `devices.sh` | in `runtests`: lspci, lspci --json, blktest, ramdisk + lsblk, edutest when an edu device is present |
| `partitions.sh` | in `runtests`: GPT create, add, label, remove, destroy on RAM disks of 512-byte and 4 KiB blocks; writes through a partition read back through the disk; lsblk, blkid, fdisk -l (any machine) |
| `disks.sh` | in `runtests`: with the test disk attached as virtio-blk, NVMe and a USB stick (the build's command tests do this), its partitions, the NTFS signature, a new partition written and read back (virtio, USB), NVMe writes refused; prints nothing without those disks |

`scripts/make-test-disk.py make DISK.img` builds the test disk: 64 MiB,
GPT, shaped like a Windows laptop's (EFI System on FAT, Microsoft
reserved, Microsoft basic data with an NTFS boot sector) plus an ext4
Linux partition and free space. `check DISK.img` verifies a GPT with its
own code (both copies, CRCs) after Rustux wrote to it. Attach disks with
`snapshot=on` when the image must stay as it is: OVMF writes an `NvVars`
file to the EFI partition of any writable disk at every boot.

## Not yet

- The xHCI driver in userspace (it stays in the kernel; storage uses its
  bulk transfers); USB Attached SCSI (UAS), several LUNs, USB 3 hubs
  (a USB 3 stick behind a USB 3 hub is not found yet; on a root port or
  a USB 2 hub it is)
- On AHCI: several commands at once (NCQ), CD and DVD drives, port
  multipliers, hot plug
- NVMe writes (step 20), several I/O queues, more than one namespace
- Several requests in flight per disk
- INTx through the IOAPIC (needs `_PRT` from the ACPI namespace)
- An IOMMU (VT-d / AMD-Vi): DMA addresses are physical
- Write-combining mappings (needs the PAT)
- Hot-plug, power management, PCI segments other than 0
- The kernel's xHCI driver as a userspace driver (with USB storage, step 13)

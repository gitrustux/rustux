# FoxLabs

FoxLabs is Rustica's hardware lab: the hardware inventory, the drivers'
state and events, diagnostic reports, and later an AI assistant that
helps diagnose failures and write drivers. The plan, with its steps
AI0-AI11 and the rules they follow (opt-in, the AI proposes and people
decide, nothing leaves the computer without the user's approval), is
`LABS.md` in the project's planning documents. This file describes what
is built, step by step.

## AI0: driver plumbing (2026-12-10, `_stepLB1`)

devmgr (`docs/DRIVERS.md`) now keeps what a lab needs to know about each
driver, and lets root change which program drives a device without a
restart.

- **Each driver's output** comes through a pipe to devmgr instead of a
  debug log handle. devmgr forwards every line to the kernel log (so
  `dmesg` and `logs -k` have them, as before) and keeps the last 20
  (`devctl lines WHERE`). Drivers get `RX_STDOUT_LINES=1` in their
  environment, so the C library sends their stdout a line at a time into
  the pipe (it would otherwise be fully buffered).
- **The status line**: a driver prints `status: ready link=1000M`,
  `status: ready no-link`, `status: error stuck (tx)`... whenever its
  state changes; devmgr keeps the last one and makes an event of each
  change. e1000e, igc, rtl8125 (its watchdog says `error stuck`),
  virtio-net, hda and edu print one.
- **State**: running, stopped, gave up (five quick endings in a row),
  unbound (by hand), none; restarts, endings, the last exit code, when it
  started, the program and the file that named it. `DRIVER_STATE` on
  `/svc/devmgr`; `devctl`, `lspci -k`.
- **Events**: the last 500 hardware events (a driver started, ended,
  restarted, gave up, bound or unbound by hand, a status line changed, a
  USB device appeared or went away, a rescan): `devctl events`,
  `hwinfo --events`.
- **Binding by hand** (root): `devctl unbind WHERE` stops a device's
  driver and leaves the device idle (no MSI, no bus mastering);
  `devctl bind WHERE PROGRAM` runs another program as its driver (a test
  build; it must be root's and not writable by others); `devctl restore
  WHERE` goes back to the configured driver, also after it gave up. The
  display's driver and the kernel's own devices are refused.
- **Drivers outside the image**: after `/etc/drivers`, devmgr reads
  `/etc/drivers.d/*.conf` and every driver package's
  `/drivers/ID/drivers.conf`. A later file's line takes a device that an
  earlier file names only with `override`. `devctl rescan` reads the files
  again and starts drivers for devices that have none; the `drivers` unit
  (`/usr/lib/svc/drivers.svc`) does it once the filesystems are mounted,
  and rpg does after installing a `Kind: driver` package.
- **Every USB device**: the kernel's xHCI driver now remembers every
  device it enumerated, driven or not (hubs, keyboards, pointers,
  storage, the rest, and those whose setup failed), with its port path,
  speed, IDs and classes: the `usb_devices` syscall (0x9D), devmgr's
  `LIST_USB`, `lsusb` and `lsusb -t`.

Not yet: binding USB devices by hand, a function-level reset between
drivers (AI7), and the plan's `hwdiag` service: devmgr keeps the drivers'
states and the events itself, and `hwinfo` puts the rest together.

## AI1: the hardware inventory (2026-12-10, `_stepLB1`)

- **The hardware database**, `/usr/share/hwdb/rustica.tsv` (in this
  repository, `files/usr/share/hwdb/`), tab-separated: an ID, a name, a
  family, the support level (`full`, `partial`, `none`, `untested`), what
  works, what is missing, the machines it was tested on. IDs: `VVVV:DDDD`
  (PCI), `VVVV:*:CC[:SS]` (a vendor's devices of a class, e.g. every
  NVIDIA GPU), `driver=NAME` (what a driver supports in general),
  `class=CC[:SS[:PI]]`, `usb=VVVV:PPPP`, `usbclass=CC[:SS[:PP]]`. The most
  specific line wins. It starts with every driver in `/etc/drivers`, the
  two test machines' devices (the RTL8126, the E3100, the Radeon RX 9070
  XT, the laptop's Intel and NVIDIA GPUs, both Wi-Fi chips, the card
  reader), QEMU's devices and class rules. `/var/lib/hwdb/rustica.tsv`,
  if present, is read after it (downloaded updates, AI10).
- **`hwinfo`**: every device with its driver, state, status line and
  support level, what works and what is missing; the processor (CPUID),
  memory, disks, network cards (netd's links), sound (soundd's status).
  `--unsupported` (what has no driver, part of one, or a driver that gave
  up), `--device WHERE` (with the driver's last lines), `--events`,
  `--json` (what FoxLabs reads).

Not yet: the firmware's vendor and the SMBIOS names, the ACPI devices
(an AML interpreter, phase P), the compatibility report in Settings and
the installer (with the FoxLabs app, `_stepLB2`).

## Tests

`scripts/run-lb1-test.sh` (`docs/TESTS.md`).

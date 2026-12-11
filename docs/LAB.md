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

## The FoxLabs app and the beaker (2026-12-10, `_stepLB2`)

`/bin/foxlabs` (`rustica-apps`, `man foxlabs`), in the menu as FoxLabs and
on the panel as a beaker right of the menu button (the `foxlabs` applet;
a panel that still has the old default start zone gets it, a changed one
keeps its own, and Settings > Panel lists it). A system program, like
the Log Viewer: it reads the devices and starts the browser, and it asks
for the administrator's password (sudo, remembered) to change a driver.
No AI yet: it works from the system's own evidence, which is what the
assistant (AI3, AI4) will read.

- **Overview**: what needs attention (a driver that gave up, was
  restarted three times or more, says `status: error`, was stopped by
  hand; a device that matters with no driver), the computer, counts by
  support level.
- **Hardware**: `hwinfo --json` as a table; a device's details and its
  driver's last lines (`hwinfo --device`); Restart its driver (`devctl
  restore`) and Stop its driver (`devctl unbind`) for PCI devices.
- **Events**: devmgr's events, kept up to date.
- **GPU**, for the GPU work to come: how the screen is drawn now (the
  firmware's framebuffer, or virtio-gpu), each GPU with what works and
  what is missing and the way to a driver for its maker, and a GPU report
  (`~/Diagnostics/gpu-report-DATE.txt`: hwinfo, `lspci -vv`, the display's
  driver and lines, the kernel's lines about the screen).
- **Browser**, for the browser's open cases (YouTube, Rumble, Google): the
  site suite. Each address of a list (`~/.config/foxlabs/sites.txt`; a
  default list of the sites the owner uses) is opened with `appctl run
  org.rustica.browser --private URL`, one after another, each for at most
  the seconds chosen: the time to the browser's `loaded` line, its Servo
  warnings and errors, crashes (panics, `page crashed`), media lines, and a
  screenshot six seconds after loading (the compositor's
  `RX_WINDOW_SCREENSHOT`, FoxLabs' own window left out). Then its process
  is ended and the next one starts. The report
  (`~/Diagnostics/browser-suite-DATE/report.txt`, with each site's log
  `NN.log` and screenshot `NN.png`) is the same each time, to compare
  browser builds or to send.
- **Reports**: a hardware report (`~/Diagnostics/hardware-DATE/`: hwinfo
  as text and JSON, the drivers, events and each driver's last lines,
  `lspci -vv -nn -k`, `lsusb -t`, `dmesg`, the system).
- **Redaction** in every report: MAC addresses keep their maker's half
  (`52:54:00:xx:xx:xx`), public IPv4 addresses become `PUBLIC-IP` (private
  ones stay: they say how the network is set up), the host name and the
  user's name are replaced. The review screen and reports by topic are
  AI2.
- **The beaker's dot**: the panel asks `devctl status --json` every 15 s;
  a driver that gave up, was restarted three times or more, or says
  `status: error` puts a red dot on the beaker ("panel: FoxLabs needs
  attention" in its output), gone when all is well again.
- `foxlabs --report hardware|gpu` saves a report without a window (its
  path printed); `foxlabs --run-suite --sites FILE --secs N` runs the
  suite at start.

Not yet: Settings > About > Hardware (FoxLabs' Overview is the report
for now), IPv6 addresses in the redaction, the suite's own pass/fail
rules per site (it measures; comparing two runs is by eye).

## LB3: the laptop's findings (2026-12-10, `_stepLB3`)

What the laptop's first reports showed, and what came of it:

- **The screen's mode**: its firmware left the graphics output at
  1024x768 though it offers five modes. The kernel now picks the screen's
  own mode from its EDID at boot (`docs/BOOT.md`, `video=`).
- **The hardware database** knows the laptop's devices: the NVIDIA GPU
  (10de:1f14, TU106: a Turing RTX 20 mobile; on this Optimus laptop it has
  no screen of its own, the Intel GPU drives the panel, so the laptop's
  first GPU driver is Intel's), its HDMI audio and USB-C controllers, the
  Comet Lake chipset's Serial IO I2C (the touchpad's, behind ACPI), the
  Management Engine, the SPI flash, the thermal controllers, Thunderbolt
  3, the Dell dock's hubs and controller, the headset, the webcam,
  Bluetooth. NVIDIA's and AMD's HDMI audio controllers get rules of their
  own (hda's general line said "Intel").
- **hwinfo**: a device named by a general rule (its maker's class, its
  driver, its class) shows its own IDs ("NVMe disk (1b36:0010)"); a USB
  device whose class is 0x00 or 0xEF (composite: webcams, headsets) is
  looked up by its first interface's class; the table fits the
  terminal's width (the MISSING column cut at the edge; `--json` has it
  all).
- **Status lines** from nvme (`ready namespace=1 ... read-only`) and
  usb-storage (`ready MODEL rw`); both print nothing else when all is well.

## AI2: diagnostic reports and their review (2026-12-10, `_stepLB4`)

A report by topic, its private values replaced, read by the user before
it goes anywhere. The same code (`rustica_apps::diag`, std only, its
unit tests run on the host with `rustc --test src/diag.rs`) makes it for
`diagreport` and for FoxLabs' Reports tab.

- **Topics**: all, audio, network, usb, display, storage, boot, browser
  (LB6; not in "all"); or one
  device (`--device 00:1f.3`, `usb:ID`, `display`). Each folder
  `~/Diagnostics/rustica-diag-DATE-N/` has `manifest.json`,
  `description.txt` (what the user wrote), `system/` (uname, os-release,
  the command line, uptime, memory), `hardware/` (hwinfo, lsusb --json,
  lspci -vv, the device's details), `drivers/` (devctl status --json,
  events, the topic's drivers' last lines), `logs/` (the kernel's lines
  for the topic, the system log's for its units; `boot` and `all` add the
  previous boot's warnings), `services/` (the topic's own state: soundctl;
  ip addr/route, `ip -6 route`, netcfg, resolv.conf, ss; lsusb -t; devctl
  status/lines display; lsblk -f, df, fstab, mtab; bootctl, efibootmgr,
  svc list, logs --list-boots) and `tests/` (network: ping the router,
  `host rustux.com`, ping 1.1.1.1).
- **Redaction**: each value by the same placeholder in every file. MAC
  addresses keep their maker's half (`52:54:00:mac1`); public IPv4
  addresses (`public-ip1`), every IPv6 address but ::1 (`ipv6-1`,
  `link-ipv6-1`), the host name (`host1`), the names of people's accounts
  (uid 1000 and up, and whoever runs it: `user1`, also in `/home/user1`)
  and e-mail addresses (`email1`) are replaced; private IPv4 addresses
  stay (they say how the network is set up). The manifest records the
  kinds and how many, never the values. The values are kept apart, in
  `~/.cache/foxlabs/NAME.redactions` (0600), for the review screen.
- **The system log** is root's and adm's: read directly by root,
  otherwise only with the administrator's password (FoxLabs' "Include the
  system log" and its password field; `diagreport --admin-stdin`). Without
  it sudo is not tried at all (no failed attempt is counted) and the
  manifest's notes say the log needs the administrator.
- **The review** (FoxLabs): the report's files, a file's lines, a line
  chosen shows what was replaced in it ("host1 = ..." from the private
  map, on the screen only); Remove this line (or Delete), Remove this
  file, Save the report (the manifest rewritten with what was removed,
  then `tar -czf` into `rustica-diag-DATE-N.tar.gz` beside the folder),
  Discard (the folder and its private map).
- **Report a bug** on Overview opens the Reports tab; "What happened?" is
  the bug report. A device whose driver gave up, keeps restarting or says
  it is in error gets "Make a report about it": its topic and device
  chosen, what happened written in.
- **The panel** notifies once ("FoxLabs: a driver gave up or keeps
  failing...") when the beaker's dot turns on.

## Sending a report (AI8-lite, 2026-12-10, `_stepLB5`)

A reviewed report goes to Rustica's developers only when the user sends
it, never in the background.

- **FoxLabs > Reports > Saved reports**: the packed reports in
  `~/Diagnostics`, sent or not (with the receipt). **Send to Rustica's
  developers...** asks first: the file, its size, where it goes, how long
  it is kept, that a delete link comes back. **Copy the delete link** for
  one already sent.
- **`diagreport --send FILE.tar.gz`** says the same and asks (`--yes`
  does not); **`diagreport --sent`** lists what was sent.
- Where: `url=` in `/etc/foxlabs/upload.conf`
  (`https://rustux.com/rustica/diag/upload.php`); by `curl`, the body the
  `.tar.gz` (`Content-Type: application/gzip`, `X-Rustica-Version`), at
  most 8 MB. The receipt and delete link are kept in
  `~/Diagnostics/sent.tsv` (0600).
- **rustux.com's inbox** (`web/diag/`, installed by the handoff into
  `html/rustica/diag/`; `index.html` says what is kept): `upload.php`
  takes only a gzip'd tar whose files all sit in one `rustica-diag-*`
  folder with a `manifest.json` of format 1 (no links or special files;
  at most 200 MB unpacked), so it cannot be used to keep other files;
  stores it outside the web root in `/var/www/rustux.com/diag-inbox`
  (0700, the PHP user's) as `DATE-RANDOM.tar.gz` with a record (when, size,
  SHA-256, folder, topic, device, version, the delete token's SHA-256),
  never the sender's address: 10 reports a day from one address, counted
  by a salted hash whose salt changes daily; 2 GB in all; reports removed
  after 180 days. `delete.php?id=...&token=...` shows a page with a button
  (a link preview deletes nothing); POST deletes.
- Reading them on the server: `ls /var/www/rustux.com/diag-inbox`, each
  `.json` beside its `.tar.gz` (`tar -tzf`, `tar -xzf`).

## The PC's first reports (2026-12-11, `_stepLB6`)

Two reports sent from the desktop PC (0.2.35) showed:

- **A redaction bug**: USB places (`usb@1-4.2`) were taken for e-mail
  addresses. An e-mail's domain must now end in letters (`.org`).
- **Too much replaced**: public DNS servers (1.1.1.1, 1.0.0.1, 8.8.8.8,
  8.8.4.4, 9.9.9.9, 149.112.112.112, OpenDNS's) stay; they say nothing
  of the user.
- **Noise**: Google's ad scripts' "unreachable code" warnings filled most
  of the browser's log. A system log's message (numbers aside) is kept
  its first 3 times; the rest are counted at the end ("N more").
- **`logs --list-boots` and `lsblk -f`** need the administrator: run
  through sudo with the password given (`boots.txt` said "Permission
  denied").
- **A Browser topic** (FoxLabs > Reports > Browser, `diagreport
  browser`): the browser's lines of the desktop session's log, its
  package (`rpg show`), its threads (`threads netsurf`: where a stuck
  page waits), the default apps, the last site suite's report.
- The review screen says that nothing leaves the computer unless Send is
  chosen; the hardware database knows the PC's devices (the SATA, IOMMU,
  SMBus and PSP functions, its three NVMe disks, the Qualcomm Bluetooth,
  the USB audio devices, the WD disk) and that the KVM's keyboards were
  tried on both machines.
- **The seek hang** (`BROWSER.md` "Seeking where nothing is held yet"):
  not reproduced in QEMU; the browser logs what it needs.

With it, the PC's missing **AHCI driver** (`DRIVERS.md` "AHCI").

## Crash reports, the log without a password (2026-12-11, `_stepLB7`)

- **Crash reports**: the panel runs `diagreport --crash-scan` every 30 s.
  It finds what crashed this boot: a program killed by a fault (the
  kernel's `[FAULT] ... program=NAME` in `dmesg`), a Rust program's
  `panicked at` and the browser's "restored N tabs after a crash" (in the
  system log, when the user may read it). Each crash has a signature (the
  program, what happened, where: numbers left out); the first of a
  signature in a boot becomes a crash report, the others are counted
  (`/tmp/foxlabs-crashes-UID`, gone at the next boot). A crash report is
  `~/Diagnostics/rustica-diag-crash-DATE-N.tar.gz` (packed at once):
  `crash.txt` (the program, what, the signature, the count, its lines),
  the system summary, `hwinfo`, the kernel's last 200 lines, the
  program's lines in the system log; redacted as every report, the crash
  in `manifest.json`. A driver that gave up is not a crash report (the
  Overview offers its own).
- **Told, sent by a click**: a notification ("Web Browser crashed (page
  fault). FoxLabs made a crash report: click the beaker to send it."), the
  beaker's dot while one is neither sent nor set aside; FoxLabs > Reports
  > Saved reports: Send, **Review** (unpacked and opened in the review;
  Save packs it again), **Don't send** (`~/Diagnostics/.crashes-not-sent`).
- **"Send crash reports without asking"** (FoxLabs > Reports > Settings,
  off by default; `send_crashes=yes` in `~/.config/foxlabs/settings`):
  crash reports go at once, with no description and nobody reviewing
  them; the notification gives the receipt.
- **"Let my reports include the system log without asking"**: adds the
  user to group `adm` (which may read `/var/log/system.log`), with the
  administrator's password once (`sudo -S usermod -a -G adm USER`); from
  the next login reports have the log with no password. Off again: out of
  `adm`. Being in `adm` shows the whole log, other users' lines too.
- **The GPU report** (FoxLabs > GPU) is in every Everything and Display
  report (`hardware/gpu.txt`; `foxlabs --report gpu --stdout`). The
  separate "Save a hardware report" is gone: Everything has all of it
  and can be sent.
- **rustux.com**: a crash report's record has the crash (program, what,
  signature, count); `scripts/diag-inbox.sh` lists the inbox and groups
  the crash reports by signature, the most frequent first.

Next: AI3-AI4 (labd and the assistant), which will read the same reports.

## Tests

`scripts/run-lb1-test.sh`, `scripts/run-lb2-test.sh`,
`scripts/run-lb3-test.sh`, `scripts/run-lb4-test.sh`,
`scripts/run-lb4-review-test.sh` and `scripts/run-lb5-test.sh`
(`docs/TESTS.md`).

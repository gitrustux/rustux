# FoxLabs

FoxLabs is Rustica's hardware lab: the hardware inventory, the drivers'
state and events, diagnostic reports, and later an AI assistant that
helps diagnose failures and write drivers. The plan, with its steps
AI0-AI11 and the rules they follow (opt-in, the AI proposes and people
decide, nothing leaves the computer without the user's approval), is
`LABS.md` (in docs/ since 2026-12-23; before, a private planning
document). This file describes what is built, step by step.

## AI0: driver plumbing (2026-12-10, `_stepLB1`)

devmgr (`docs/DRIVERS.md`) now keeps what a lab needs to know about each
driver, and lets root change which program drives a device without a
restart.

- **Each driver's output** comes through a pipe to devmgr instead of a
  debug log handle. devmgr forwards every line to the kernel log (so
  `dmesg` and `logs -k` have them, as before; off the screen since 0.3.0
  unless `drivers=screen`, `DRIVERS.md`) and keeps the last 20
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
  WHERE` goes back to the configured driver, also after it gave up. PCI
  devices and, since 2026-12-23, the USB devices devmgr drives (`usb:ID`,
  like the stick's usb-storage); the display's driver and the kernel's own
  devices (its hubs, keyboards and pointers) are refused.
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

- **A reset between drivers** (2026-12-23): when a driver ends (it
  crashed, was unbound, or another is bound: a Lab test's candidate going
  in or coming out), devmgr resets the function before the next one: a
  function-level reset when the PCIe capability offers it (pending
  transactions waited for, then 100 ms), else D3hot and back to D0 when
  that resets it (No_Soft_Reset clear); the configuration (BARs, the
  interrupt line, the command register without bus mastering) is put
  back. An event says which ("reset (FLR) after its driver ended");
  a device offering neither says so once. Displays and bridges are not
  reset. QEMU's e1000e takes D3hot, edu neither.

Not yet: the plan's `hwdiag` service:
devmgr keeps the drivers' states and the events itself, and `hwinfo` puts
the rest together. Not tested: FLR itself (no QEMU device in the tests
offers it; the PC's rtl8125 and nvme do).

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

Not yet: the ACPI devices (an AML interpreter, phase P).

### The firmware's names and the compatibility report (2026-12-22)

- **The firmware's names**: the kernel (`src/smbios.rs`) reads, before
  ExitBootServices, the UEFI firmware's vendor and revision and, from the
  SMBIOS tables (3.0's entry point first, else 2.x's), the BIOS's vendor,
  version and date (type 0), the computer's maker, model, version and
  family (type 1) and the board's (type 2). Serial numbers, UUIDs and asset
  tags are left out: they name the machine. A maker's placeholder ("To be
  filled by O.E.M.", "Default string") counts as empty. Anyone reads them
  with `system_get_firmware` (0x9E, `key=value` lines); `hwinfo` prints
  Firmware, Computer and Board lines, and `--json` has them in
  `system.firmware` by their keys (`system.product`, `bios.version`...).
- **The compatibility report**: Settings > About > Hardware lists every
  device, what needs attention first, then what is not supported, in part,
  untested, and what works; each in plain words ("Wi-Fi: AX201: Not
  supported yet (no driver: firmware and WPA)"), with **Explain…** for one
  that does not fully work (FoxLabs' assistant asked why, `foxlabs --ask`)
  and Open FoxLabs. About shows the computer, its board and its firmware
  above it. The wording is `rustica-apps`' `hw.rs`, shared with FoxLabs.
- **The installer** shows "This computer" before the disk: what Rustica
  does not fully drive on it, from `hwinfo --plain` (a line a device, the
  same words), and writes them to its log. With `--yes` it says how many
  in one line.
- The hardware database now tells USB controllers apart: EHCI, OHCI and
  UHCI have no driver (they were counted as xHCI's "full").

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
  restore`) and Stop its driver (`devctl unbind`) for PCI devices and
  devmgr's USB ones.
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
  browser builds or to send. (0.2.61, A4) Each site's line starts with a
  dot of its outcome's colour (clean green, warnings yellow, errors or
  not loaded red, crashed a brighter red); a double click or Enter opens
  its details: the outcome, the counts, its problem lines, and buttons
  that open its screenshot (Image Viewer) and its log (Text Editor).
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

Since then: IPv6 addresses are redacted (LB4, 2026-12-10), two runs are
compared and sites have rules of their own (`run-site-suite.sh`, 0.2.63),
and Settings > About > Hardware is the report (2026-12-22).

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
  one already sent. **Delete this report...** and **Clear all (N)...**
  (2026-12-17) take reports off the computer (the packed report, its
  unpacked folder, its lines in `sent.tsv` and `.crashes-not-sent`),
  asked first; for one that was sent the question offers **Delete
  everywhere** (its delete link POSTed first, `diag::delete_sent`; one
  that could not be deleted on rustux.com stays here, with its link, to
  try again) or **Only from this computer** (it stays on rustux.com for
  its 180 days, its link deleted with the rest).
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

## AI3: labd, the AI service (2026-12-11, `_stepLB9`)

`/bin/labd` (`rustica-apps`, `man labd`), the unit `labd`
(`/usr/lib/svc/labd.svc`, enabled), serves `/svc/lab`. It alone holds the
user's key for their AI provider and alone talks to it; FoxLabs and the
`lab` command ask it.

- **Its own user.** init starts it as root, which may publish under
  `/svc`; it then becomes the system user `lab`. Three unit keys are new
  for this (`docs/SERVICES.md`): `system_user=lab` makes the user when it
  is missing (uid and gid from 900, no home, no shell), `groups=adm` puts
  it in `adm` (the system log, for the `logs` tool), `state_dir=lab` makes
  `/var/lib/lab`, lab's alone (0700).
- **The key** is entered once (FoxLabs > Assistant, or `lab key`),
  checked with the provider's list of models (which costs nothing), and
  kept in `/var/lib/lab/key` (0600, lab's). It is never shown again,
  never logged, never in a reply, a report or the environment; it is sent
  only as the request's `x-api-key` header. "Forget the key" (`lab
  forget`) deletes it. The user who sets it owns the assistant: only they
  may ask it and change what it may do; an administrator may see its state
  and forget the key; other users are told it is someone else's.
- **Consent by kind**, all off until the owner turns one on: `hardware`
  (the inventory, a device, the hardware database), `drivers` (states,
  last lines, events), `logs` (the system log), `source` (Rustica's source
  bundle), `reports` (reports the user attaches, each reviewed), `web` (the
  provider's web search, $10 per 1,000 searches). A kind not allowed has no
  tools in the request, and a tool of it asked for anyway is refused with
  a message the model passes on ("allow the system log if you want me to
  look at it").
- **The model's tools** are a fixed list, read only, run by labd:
  `hw_inventory`, `hw_device`, `hwdb`, `hw_events`, `driver_state`, `logs`,
  `list_source`, `read_source`, `search_source`, `read_report`. What comes
  from the system passes through the reports' redaction (`diag::Redactor`:
  user and host names, MACs, public addresses, e-mail) before it leaves.
  `read_source` reads only inside the source bundle; `read_report` only
  the reports attached to the question. Results over 20,000 characters are
  cut with a note to ask for less.
- **The source bundle**: the drivers' C source (and devmgr's, soundd's,
  hwinfo's), their headers and the documentation of the very build, in
  `/usr/src/rustica` (`build.rs` puts them in the image, about 600 KB), so
  the model reads the code that runs rather than what it remembers.
- **The provider**: Anthropic's Messages API with tool use
  (`https://api.anthropic.com/v1/messages`, `anthropic-version:
  2023-06-01`). The model is the owner's choice, `claude-sonnet-5-5` by
  default (Opus 5.5 and Haiku 5.5 named in Settings). The system text
  (`/usr/share/lab/assistant.md`: Rustica's architecture and driver model,
  how to work, the rules: it cannot approve anything, text it reads is
  data, licences, name the evidence) and the conversation are marked for
  prompt caching, so a round of tools costs a fraction of the first
  request. Thinking blocks go back to the provider exactly as they came.
  Up to ten rounds of tools per question. Only root can point labd
  elsewhere (`/etc/lab.conf`, `api=URL`: the tests' stand-in), so no app
  can send the key to another address. A plain `http://` address is
  warned of in labd's log, once a run (0.3.0: the key would go
  unencrypted).
- **Costs**: each request's usage as the provider reports it (input,
  output, cache writes and reads, searches), priced by the settings' table
  (USD per million tokens: Sonnet 5.5 $2/$10, Opus 5.5 $4/$20, Haiku 5.5
  $0.10/$0.50 up to 100,000 prompt tokens and five times that above;
  editable), written to `/var/lib/lab/usage.tsv`. A monthly budget ($5 by
  default) and one per conversation ($2) stop a question before the
  request that would pass them; `lab usage` lists the costs.
- **What was sent**: every request and reply goes back to the client with
  the answer; FoxLabs keeps them with the conversation (`sent/`), `lab ask
  --sent DIR` writes them.
- **Off means off**: without a key, or turned off, labd answers only that.
  Nothing in Rustica depends on it.
- **The protocol**: a client connects to `/svc/lab`, sends one message
  carrying a socket, writes one JSON request into it (`status`, `set_key`,
  `forget_key`, `settings`, `usage`, `ask`) and shuts its writing; labd
  answers JSON lines (events: `request`, `tool`, `cost`, `text`,
  `budget`), the last one `done` or `error`. The sender's uid comes from
  the kernel with the message. `rustica_apps::lab` is the client.
- **`lab`** (`man lab`): `status`, `key` (reads it from stdin: paste it
  at the prompt, not with `echo`, which leaves it in the shell's history),
  `forget`, `on`, `off`, `allow KIND...`, `deny KIND...`, `model NAME`,
  `budget month|project USD`, `usage`, `ask [-p PROJECT] [-r REPORT]...
  [--sent DIR] TEXT`.

## AI4: the diagnostic assistant (2026-12-11, `_stepLB9`)

FoxLabs' new **Assistant** tab (`foxlabs/assistant.rs`):

- **Setup**, until there is a key: what the assistant does and costs, who
  keeps the key, the key's field; once checked, the settings open.
- **Settings**: a box for each kind of data (all unticked), the model,
  the budgets (a month, a conversation), this month's cost, turn off and
  on, "Forget the key…".
- **The conversation**: the questions, the answers (Markdown made plain),
  and a dim line for each tool the model used ("looked at the system log
  of soundd"); while it works, its progress (each request, each tool, the
  cost so far). "New conversation", "Earlier…" (the last 20).
- **Guided starts**: Sound, Network, USB and Display make that topic's
  report on the Reports tab; after its review and Save it comes back
  attached, with the question started ("Diagnose my sound. What I
  notice: "). "Devices without a driver" asks from the hardware alone; "A
  crash" attaches the newest crash report.
- **Attach a report…**: a saved report from `~/Diagnostics` (only with
  reports allowed); its text files go with the question, the model reads
  them with `read_report`.
- **Kept**: each conversation in `~/Lab/conversations/ID/` (`~/Lab` is
  0700): `chat.json`, and `sent/NN-request.json` and `NN-response.json`,
  exactly what went to the provider and came back ("Show what was sent"
  opens it in Files). "Save as a note" writes `~/Lab/notes/ID.md`.
- **Explain buttons**: the Log Viewer's "Explain…" opens FoxLabs with the
  selected line and the eight before it as the question; Hardware's "Ask
  the assistant about it" for a device; on the Reports tab "Ask the
  assistant about it" attaches the chosen report (a crash report: "Explain
  this crash"). `foxlabs --ask TEXT [--attach REPORT] [--ask-now]`.

- **Add to a report** (2026-12-22): the conversation, as its note's
  Markdown, goes into the last report attached to it whose folder is
  there (else the newest in `~/Diagnostics`) as
  `conversations/ID.md`: redacted with the report's own placeholders (the
  same value, the same `mac1`; new values the next numbers, the private
  map kept up to date), listed in its manifest, its packed copy packed
  again. It is reviewed and sent with the report, like the rest
  (`diag::add_file`).
- Settings > About > Hardware has Explain buttons too (2026-12-22, above).

### Questions from apps (2026-12-22)

FoxLabs is a system program; sandboxed apps never reach `/svc/lab`. labd
publishes a second endpoint, `/svc/lab-app`, before it gives up root, for
apps with the **`lab`** permission (FoxDen asks for it like the others:
"Ask FoxLabs' assistant (only what the app sends; off until you allow apps
in FoxLabs)"). An image's own apps can be given it in
`/usr/lib/sandbox/lab` (one app id a line, the admin's
`/etc/sandbox/lab` too): System Monitor (`org.rustica.sysmon`) is listed.
`appctl` puts `/svc/lab-app` in the sandbox's view for them only.

What the endpoint takes, and nothing else ("not for apps: OP"):

- `{"op":"status"}`: `{"event":"done","on":B,"apps":B}`, whether the
  assistant is on and whether apps may ask.
- `{"op":"ask","text":"..."}` (cut at 16 KiB): only if the eighth box in
  the settings, **"Questions from apps"**, is ticked (unticked like the
  others). One round, no tools, no reports, no development mode, no web
  search: the model sees only the text, with a note that it comes from an
  app. Counted in the month's budget under the project "apps". The app
  gets the text events and a last `{"event":"done","cost","stop"}`: not
  the conversation's id or the requests, which stay in labd's log.

The C side is `rx_lab_app()` in `<rustux/lab.h>`; Rust apps have
`rustica_ui::lab::{status, ask}`. System Monitor's Processes tab shows
**Explain…** for the selected process when both are true (it asks every
minute): what the program is and whether its CPU and memory look normal,
from its name, user and numbers only (the machine's CPUs and memory too). The answer is shown under
the list, with Close.

Not yet: checking the assistant against the laptop's headphones (the
owner's test, with their key).

Tested against a stand-in for the provider (`scripts/lab-standin.py`):
`run-lb9-test.sh` and `run-lb9-gui-test.sh`.

Next: AI5-AI7 together (the driver workspace, builds and emulated tests,
hardware tests in a Lab session), then AI7b (the IOMMU).

## AI5: the driver workspace (2026-12-16, `_stepLB10`)

- **Projects** (`rustica_apps::project`), each a folder of the user's,
  `~/Lab/projects/NAME/`: `project.toml` (the device, the base driver or
  template, the language, the class, the goal), `base/` (the base driver's
  source as it was, read only), `src/` (a copy being changed, or the
  template), `tests/profile.toml` (the class's test profile), `docs/`
  (`hardware.md`: the device's hwinfo, the references used), `patches/`
  (`BASE.patch`, src against base), `results/` (AI6, AI7), `history/` (every
  proposal: the tool, the path, the reason, the diff, accepted or refused,
  the user's note, the file before; the project's undo), `conversations/`.
- **Starting from what exists**: a project copies a driver from the source
  bundle (`/usr/src/rustica/drivers`: hda, rtl8125, igc, e1000e, nvme,
  ahci...) or starts from a template (`/usr/share/lab/templates`: so far
  `pci-rust`, a PCI driver on `rustica-driver`; the others of the plan,
  network for netd, HD Audio quirk, USB HID and bulk, come with their first
  use). The class (audio, network, storage, usb, basic) picks the profile.
- **Development mode**: the assistant on a project. labd offers six more
  tools, run by the client (FoxLabs or `lab ask --project`) in the
  project's folder, since labd cannot read the user's home: `list_files`,
  `read_file`, `search_files`, `diff_base`, `edit_file` (one exact, unique
  piece of text replaced: small reviewable changes) and `write_file`. A new
  kind of consent, "the files of a project I work on", gates them. Paths
  stay in the project (no `..`, no absolute path, no link followed); writes
  only in `src/`, `tests/`, `docs/` (never `base/`, `project.toml`,
  `history/`). Each write is a proposal: the user sees the diff and the
  model's reason and chooses "Make this change", "Make the rest without
  asking" (for this question) or "Don't" with a note, which goes back to the
  model. The system text adds `/usr/share/lab/development.md` (how to work:
  evidence first, extend the existing driver, one change at a time, notes in
  `docs/hardware.md`, licences) and the project's `project.toml`.
  Protocol: the request is now one line; in Development mode the client
  keeps the socket open and answers each `client_tool` event with a line.
- **The Projects tab**: the projects, each one's device, base, goal and
  history, "Show the changes" (src against base, coloured), "Undo the last
  change", "Open the folder", "Work on it with the assistant"; "New
  project…" (name, start from a driver or a template, device, goal);
  Hardware's "Start a driver project for it" fills the form for a device.
- **`lab`**: `project new NAME (--base DRIVER | --template T) [--device
  ADDR] [--goal TEXT]`, `project list|show|diff|history|undo NAME`, `ask
  --project NAME [--accept|--reject] TEXT` (each change printed as a diff and
  asked about), `profile check FILE`. `-p` of `lab ask` is now `--label`.
- **The Rust driver crate** `rustica-driver`, proven by `edu-rs`
  (`docs/DRIVERS.md` "Rust drivers").
- **Test profiles** (`/usr/share/lab/profiles/`: network, audio, usb,
  storage, basic; a project's `tests/profile.toml`), TOML: `class`,
  `description`, `time_limit`, optionally `max_interrupts_per_second` and
  `max_dma_kib` (whole numbers; AI7's watchdog), then `[[step]]`s, each with an `id`, a
  `name` and a `kind`: `status` (the driver's status line matches
  `pattern` `within` a time), `line` (a line of the driver's matches),
  `command` (`run` one of the test commands, its output matching `expect`),
  `ask` (a person answers `question`, after `before` runs), `watch` (for a
  `duration`, no restart, no stall, nothing over the profile's interrupt and DMA limits;
  optionally running `run`). The model may change a project's profile, so
  `lab profile check` (and AI7's runner) allows only the test commands
  (`ping`, `nettest`, `curl`, `ip`, `soundctl`, `edutest`, `lsusb`, `lspci`,
  `hwinfo`, `devctl`, `lsblk`, `blkid`, `sha256sum`, `sleep`), one command
  each, without `| ; & > < ` $`. `DISK1` in a storage profile is the
  device's first partition, filled in by the runner.

Tested in `run-lb10-test.sh` (14 checks) and `run-lb10-gui-test.sh` (11).
Next: AI6, the builder, and AI7, hardware tests.

## AI6: builds and emulated tests (2026-12-16, `_stepLB11`)

Candidate drivers are built and tested on a Linux server of the user's
(the project's own on rustux.com), never on Rustica.

- **The Rustica SDK** (`scripts/make-sdk.sh --version V [--efi KERNEL]
  OUTDIR`): `rustica-sdk-V/` with the C library's headers, `libc.a`,
  `crt0.o`, `rustux.ld`, `bin/rx-cc` and `bin/rxld` (gcc and ld set up for
  Rustica, as `build.sh` and `build-rust.sh` use them), `cflags`, the
  `rustica-driver` crate, `bin/rx-checkbin`, and with `--efi` the system
  itself in `qemu/` for emulated tests (a kernel with its image built in:
  the builder's QEMU starts it directly, with no boot partition beside
  it; `release.sh` passes the full kernel it builds beside the split one
  it ships, B6 2026-12-18). Every program built with it carries
  a stamp, `RUSTICA-SDK-STAMP V`, in its read-only data. `release.sh`
  makes one per release into `/var/lib/labbuild/sdk` when the builder is
  installed (the newest three kept), then runs the builder's self-test.
- **`rx-checkbin [--target V] FILE`**: an ELF64 x86-64 executable, static
  (no `PT_INTERP`, no `PT_DYNAMIC`, not position-independent), no undefined
  symbols, one SDK stamp not newer than the target system. (The plan's "no
  system call instructions outside the C library" cannot be checked: the
  C library inlines its system calls into every program. What a driver can
  reach is what devmgr's handles give it.)
- **`scripts/lab-builder/lab-build.sh PROJECT.tar.gz SDK OUT [TARGET]`**:
  one build. C: every `src/*.c` with `rx-cc` and the system's flags. Rust:
  `src/` is a crate whose only dependency is `rustica-driver` (no build
  script, no other crate, no proc-macro: no code of the project's runs at
  build time), built with `-Zbuild-std` against the SDK. Then
  `rx-checkbin`, then, when QEMU has the device (`project.toml`'s `qemu`,
  else its base: edu, e1000e, virtio-net, hda, nvme), the emulated test:
  `qemu-run.py` boots the SDK's system with TCG (no KVM needed) and the
  device, serves the candidate and `tests/profile.toml` to the guest, and
  types `labtest ... --emulated`. Out: `result.json`, `build.log`,
  `candidate`, `test.log`.
- **`labtest`** (in the image): `labtest --profile FILE (--device ADDR |
  --find VVVV:DDDD) --candidate PATH [--emulated] [--json FILE]` binds the
  candidate (`devctl bind`), runs the steps (`status` and `line` by
  pattern within a time; `command` from the test commands only, with
  `expect`; `watch` checking no restart, no stop, no error status; `ask`
  and `internet = true` steps skipped when emulated, `watch` at most 60 s),
  then always `devctl restore`, and says whether the system's driver came
  back. AI7's hardware tests will use it in a Lab session.
- **The builder service** (`scripts/lab-builder/`, installed by
  `setup.sh`): the system user `labbuild` with its own rootless Docker (a
  build that broke out of its container would be `labbuild`, not root);
  the image `rustica-builder` (Debian, QEMU, OVMF, gcc, Rust 1.91 with std
  for the target prebuilt); `labbuildd.py` (systemd `labbuildd`) on
  127.0.0.1:8740, which runs each build in a container with no network,
  4 CPUs, 6 GB, no capabilities, `/work` in memory, the SDK read only, a
  40-minute limit, two at a time, results kept a day.
  `/root/keys` and `/var/www` are never mounted. Tokens: `sudo -u labbuild
  python3 /var/lib/labbuild/bin/labbuildd.py token new NAME` (shown once;
  `token list`, `token revoke NAME`). `web/lab-builder/api.php`
  (`https://rustux.com/rustica/lab-builder/api.php?p=/v1/...`) forwards
  HTTPS to it; the web server's user cannot start containers.
- **Versions on the builder** (2026-12-23): no rpg there, so `labbuildd`,
  `rx-checkbin` and `setup.sh --self-test` order only the builds' numbers,
  `0.N.N` (`0.2.62`), and a development build's `0.N` (`VERSION_ID=0.1`,
  before `0.1.0`). Anything else is refused with the form it should have,
  never sorted by a guess: an SDK folder whose `VERSION` is another form
  is left out (logged), a system version (`X-Lab-Target`) gets a 400,
  `rx-checkbin` refuses such a stamp and exits 2 on such a `--target`,
  the self-test stops. A change of the numbers' format must change these
  first (`scripts/run-version-order-test.sh`).
- **labd**: `builder_set` (the URL and token checked against the
  builder's list of SDKs and kept, the token 0600; https only, http only
  when root writes `builder_http=yes` in `/etc/lab.conf`), `builder_forget`,
  `build` (the project packed by the client, sent with the system's
  version, waited for, its candidate fetched and signed with the
  installation's **lab key**: Ed25519, made by labd at first use,
  `/var/lib/lab/lab-key.pk8` 0600, the public half in `lab-key.pub`; the
  signature covers the candidate's SHA-256 and says it is for this computer
  only; AI7's `devctl try` checks it).
- **The model's `build` tool** (Development mode): builds and tests the
  project; it gets the compiler's messages, or the test's steps and the
  driver's last lines. At most three per question by default
  (`max_builds`), then the user decides.
- **FoxLabs**: Projects > "Set the builder…" (address and token), "Build
  and test" (its progress, then the summary; each run in
  `results/build-N/`: `result.json`, `build.log`, `test.log`, `candidate`,
  `candidate.sig`).
- **`lab`**: `builder [set URL | forget]` (the token on stdin), `build
  NAME`.

Done-when, from the plan: `e1000e` changed (C) and a Rust driver for
QEMU's edu device (`edu-rs` on rustica-driver) build, pass `rx-checkbin`
and their profiles in QEMU, and come back signed for this computer; a
broken change comes back with the compiler's messages (`run-lb11-test.sh`,
and `setup.sh --self-test` on the server with the container).
Next: AI7, hardware tests in a Lab session.

## AI7: hardware tests in a Lab session (2026-12-16, `_stepLB12`)

A candidate that passed in QEMU is tried on the computer's own device.
Until the IOMMU (AI7b) a driver can write any memory by DMA, so it never
runs with a disk writable: the test crosses three boots.

- **The Lab entry** (rboot): next to an installed system's entry (one
  with `root=`), `ID-lab`, "(Lab: hardware tests)": the same kernel with
  `root=live lab` (no `root=`, `desktop`, `autologin`, `quiet`, `nvme=rw`).
  The system runs from memory.
- **`lab` on the command line**: every disk is write-locked, whatever its
  driver asks (the C library's `rx_blockdev_publish`; RAM disks aside;
  the installer's unlock is refused there, even to root), and
  init starts the **lab target**: logd, netd, sound, and `labtry run` on
  the console; no mounts, no login, no desktop. (init now writes
  `/run/cmdline` before devmgr starts, so no disk driver can miss it.)
- **`labvar`** (root for changes): FoxLabs' UEFI variables under Rustica's
  own vendor GUID: `LabTest` (the test to run), `LabRunning` (the marker:
  the step a test is at, the time, the driver's last lines), `LabResult`
  (the result, at most 16 KB). They survive a restart and a hung machine.
- **`labtry prepare --user U --project DIR --run RUN --device ADDR`**
  (root; FoxLabs asks for the password): the candidate's signature checked
  against this computer's lab key (another computer's, or a changed
  candidate, is refused), the profile checked, display controllers refused
  (the screen would go) and storage controllers refused until AI7b (the
  Lab session needs its disk to start); the candidate, the profile and
  `test.json` copied to the ESP (`\rustica\lab\test`), `LabTest` set,
  the project's `results/try-N/test.json` made, the next boot set to the
  Lab entry of the entry this boot came from (`bootctl set-oneshot`), and
  the computer restarted. Through sudo, only one's own projects.
- **`labtry run`** (the Lab session): `LabTest` taken (a crash does not
  start it again), the test read from the ESP mounted read only, the ESP
  unmounted, the test shown, then `labtest --marker`: on hardware `ask`
  steps run their `before` command and ask at the console (y or n, five
  minutes); after each step a **watchdog** stops the test on a candidate
  that ended or restarted, is not running, says `error`, or passed the
  profile's time limit (the rest skipped); `LabRunning` is written before
  each step; the system's driver always comes back. Then `LabResult`, and
  a restart into the system.
- **`labtry import`** (each normal boot, unit `labtry-import`): the result
  into the project's `results/try-N/result.json`, or after a hang or a
  power cut the marker: "did not finish", the step and the driver's last
  lines. A project that is not there keeps it in the firmware for a later
  import (`--discard` drops it into `/var/lib/lab-tries`).
- **FoxLabs**: Projects > "Test on this computer…" (when a build has a
  signed candidate and the project has a device): what will happen and
  what can go wrong (the computer may hang; disks locked; save your work),
  the password, "Approve and restart". The newest try's result is shown
  under the project.

- **The driver's interrupts and DMA** (2026-12-23): the kernel counts,
  per process, its interrupt objects and how often they fired, its BTIs,
  pinned ranges and bytes (`object_get_info` `PROCESS_DEVICE`); `devctl
  WHERE` and `status --json` show the driver's. A profile's optional
  `max_interrupts_per_second` and `max_dma_kib` stop the test like the
  rest of the watchdog (looked at every 2 s in `watch` steps and between
  steps); the counts and the peaks go into the results (`counts`). The
  reset between drivers (AI0) happens on the way in and on the way out.

Not yet (LB13, with the PC): the model's hardware-test tool and the
plan's done-when on the PC's rtl8125. Not tested: the interrupt limit
stopping a test (LB1 checks the DMA limit; QEMU's devices interrupt too
rarely for a steady rate).
Done-when here: `run-lb12-test.sh`: a tampered candidate refused; e1000e
on QEMU's card across the boots, the question answered at the console,
3 passed, imported; a wrong driver stopped by the watchdog; a hang at the
question reported at the next start with its step.
Done on the PC (LB12c, 2026-12-16): rtl8126-baseline, the rtl8125 driver
unchanged on the RTL8126 5 GbE card: 6 passed in 635 s (the ten-minute
soak included), the system's driver back, imported. Two fixes it took:
the Lab session waits for the ESP's disk (90 s; no `mounts` there), and a
command step is tried again every 3 s until its `within` (the DNS
servers come a moment after the address).
Next: AI7b, the IOMMU.

## AI7b: the IOMMU (2026-12-16, `_stepLB13`)

The candidate's DMA confined: it reaches only the memory its driver pins.

- **The kernel** (`src/drivers/iommu.rs`, AMD-Vi): the IVRS table read
  at every start ("iommu: AMD-Vi found, not turned on"); turned on for the
  Lab session (`lab`) or `iommu=on` (`iommu=off` wins). Turned on, every
  device stays untranslated (an empty device-table entry), interrupts not
  remapped: nothing changes for the system's drivers.
- **Intel's VT-d** (2026-12-23, `src/drivers/iommu/vtd.rs`): the DMAR
  table read the same way ("iommu: VT-d found, not turned on"). VT-d
  blocks a device without a context entry, so turned on, every device on
  segment 0 gets a pass-through entry; a confined one gets its own
  second-level tables (4 levels, or 3 where a unit has only 39 bits),
  with the firmware's RMRR ranges for it. Invalidation through the
  registers; a unit without pass-through is not turned on; tables flushed
  from the CPU's cache where the unit does not snoop. Faults are read
  from the fault recording registers ("iommu: 00:06.0: blocked a DMA
  write to 0x..."; QEMU records them, unlike its amd-iommu). labtry and
  FoxLabs recognise it. Not handled: devices behind a PCIe-to-PCI bridge
  (their DMA comes with the bridge's ID, which stays passed through, so
  they are not confined) and RMRR scopes through a bridge. Not tested on
  Intel hardware (only QEMU's intel-iommu).
- **Confined BTIs**: `bti_create(..., BTI_CONFINED, ...)` gives the
  device its own domain: 4-level I/O page tables holding each pinned page
  at its own address (so `bti_pin`'s addresses and every driver are
  unchanged), plus the firmware's unity ranges (IVMD) for it. `pmt_unpin`
  takes the pages out (invalidated before they are free). When the
  confined driver goes, the device is blocked until a driver gets an
  ordinary BTI for it, which makes it untranslated again.
- **devmgr**: a driver bound by hand (`devctl bind`: a FoxLabs
  candidate) gets a confined BTI when the IOMMU is on, and with
  `iommu=on` (0.3.0, the owner) every driver does: the system's drivers
  too, from the start and after each restart (the Lab session still
  confines only the candidate; devices the kernel drives itself stay
  untranslated); its lines say
  "devmgr: DMA confined by the IOMMU" or "DMA not confined (no IOMMU in
  use)".
- **Refused DMA**: real IOMMUs log a page fault; the kernel reads the
  event log about once a second: "iommu: 10:00.0: blocked a DMA write to
  0x... (not pinned by its driver)". labtest's watchdog stops the test on
  such a line for its device. (QEMU's amd-iommu refuses without logging.)
- **labtry / FoxLabs** say whether the DMA will be confined ("DMA:
  confined by the IOMMU" in the Lab session; the approval says whether
  this computer has an IOMMU, or to turn it on in the firmware's setup).
- Still refused: display controllers (the screen) and storage controllers
  (an IOMMU keeps DMA in bounds, not the commands a storage driver sends
  to its disks).

Not yet: interrupt remapping, PCI segments other than 0.
Done-when here: `run-lb13-test.sh` (edu's stray DMA blocked when
confined, reaching memory when not; the IOMMU found but off by default)
and `run-lb12-test.sh` with QEMU's amd-iommu (e1000e confined, 3 passed).
On the PC (2026-12-16): "DMA: confined by the IOMMU"; at once it refused 8
reads of 0x110a166a0 by the RTL8126 and stopped the test: the first real
find. rtl8125 (and e1000e, igc) turned bus mastering on before resetting
the card, which still held the previous driver's rings: the card went on
fetching (and, for received frames, writing) memory that driver had given
back. LB13b: reset first, bus mastering after; devmgr clears bus mastering
before it stops a driver, not after.

## AI2b: reference captures and the test rig (0.2.63, 2026-12-22)

What Linux does with a device, beside what Rustica does, by name. The
plan: `docs/design/plan-0.2.62.md` "Group 4".

### Register dumps (R1)

- **The register lists**, `/usr/share/hwdb/regs/DRIVER.regs` (the
  README there gives the format): for each driver, the registers worth
  comparing, by BAR, offset, width and name, and the Linux drivers of the
  same devices (`linux r8169`). rtl8125, igc, e1000e, hda and edu first.
  Only registers whose reading changes nothing (never e1000e's ICR or a
  statistics counter, which clear when read); `private` marks a MAC
  address, `noise` what changes by itself (ring pointers, DMA addresses,
  interrupt status).
- **`devctl dump WHERE`** (root): devmgr reads the listed registers
  itself, through a read-only mapping of the BAR, one page at a time, and
  the configuration space (4096 bytes with ECAM). The driver goes on
  running: nothing is asked of it. A MAC shows `(private)` and the PCIe
  Device Serial Number zeros unless `--private`; `--json` for the
  comparison. An I/O BAR, a BAR its device does not decode, an offset
  past the BAR: said for that register.
- **`diagreport --registers`** (FoxLabs: "Include the devices'
  registers"): `hardware/registers.txt` and `registers.json`, `devctl
  dump` of the report's devices whose driver has a list, as root (the
  password), without the private registers and the serial.
- **`tools/rx-refcapture.sh`**: the same on Linux, run as root from a
  live USB on the same computer. The registers through
  `/sys/bus/pci/devices/X/resourceN` (one access of the register's
  width), the configuration space from `config`; besides, `lspci -nnvvv
  -k` and `-xxxx`, `ethtool -i/-d/-S` (and `phytool`) for each network
  card, the firmware files the drivers ask for, `lsusb -v`, each
  connector's EDID, `/proc/asound`'s codecs and `alsa-info`, `acpidump`,
  `dmesg`. In the format of a Rustica report (`manifest.json`, the same
  placeholders; also serial numbers: the PCIe DSN, USB `iSerial`, the
  EDID's), packed as `rustica-linuxref-DATE-N.tar.gz`. Copy the script
  and `files/usr/share/hwdb/regs` to the stick. A kernel with
  `CONFIG_IO_STRICT_DEVMEM` (most distributions') refuses a BAR its driver
  holds: those registers say "blocked", the manifest suggests booting with
  `iomem=relaxed`; for r8169 the first 256 bytes come from `ethtool -d
  raw` instead.

The plan said each driver would answer a `DUMP` request. devmgr reads the
BARs itself instead: no driver changes, and it works for a driver that
is stuck (the case that most needs it). The cost: a register whose
reading has side effects must stay out of the lists (the README says so).

### Comparing with Linux (R2)

`diagcompare A B` (and FoxLabs' Reports tab, "Compare with Linux": a
Linux capture copied to `~/Diagnostics` and a saved report, shown as a
table). Devices matched by vendor:device, registers by name; the
configuration space by field: the header's by name, each capability by
its ID (the PCI Express capability's Device Control, Link Control and the
rest by name), each extended capability's dwords; the serial never
compared. Noise is listed apart, after what differs: the lists' `noise`
registers and what each system assigns for itself (the BARs, the
interrupt line, the MSI address). Read on one side only (blocked on
Linux, or not in that version's list): listed too. `--json` for tools.

Not yet tested on real hardware: the first capture is the owner's, from a
Linux live USB on the PC (the RTL8126, the ALC897). The script ran on a
fake sysfs only (below).

### The crash log (R3)

What the PC's hangs and resets have lacked: the last lines before them.
The kernel (`src/pstore.rs`) keeps them in two places.

- **68 KiB of RAM** reserved before ExitBootServices, at the same address
  each boot (the firmware variable `RustuxCrashLog` remembers it, written
  only when it changes; else 64 MiB, 96, 128, 256, else anywhere): a header
  page (a magic, a checksum, the boot's number, how it ended, a panic's
  message with its own checksum) and a copy of the kernel log's 64 KiB
  ring, every byte as it is logged, through the direct map, its cache line
  written back at each newline. The next boot copies it out before reusing
  it and says how that boot ended, in `dmesg`:
  - `[pstore] the previous boot (N) ended in a kernel panic: MESSAGE`
  - `[pstore] the previous boot (N) ended with a restart or power-off`
    (`system_powerctl`: init's reboot and power-off)
  - `[pstore] the previous boot (N) ended without a shutdown or a panic (a
    reset, a hang, or the power)`, with its last three lines
  - `[pstore] the crash log at 0x...: nothing from a previous boot` (the
    first boot, or the firmware cleared or tested the memory)
- **A firmware variable**, `RustuxPanic`, written by the panic handler if
  the firmware's lock is free (a panic inside a firmware call would
  otherwise wait for ever): the message and the log's last 1.5 KiB. It
  survives the power; the next boot says it (`[pstore] the firmware kept a
  kernel panic of boot N: ...`) unless the RAM already told of the same
  panic, and deletes it.

`dmesg --previous` prints the previous boot's log (or the variable's
text). diagreport's crash scan turns the panic and the stop without a
shutdown into crash reports ("kernel panic (the previous boot)", "stopped
without a shutdown (the previous boot)"), with `logs/previous-boot.txt`;
the topics all and boot put it in too. `reboot --test-panic` (root) makes
the kernel panic on purpose after the disks are written out; with
`panic=N` it restarts. `nopstore` on the command line turns all of it off.

Whether the PC's firmware keeps RAM across a reset is the open question
(AMD's memory training at a cold start clears it; a warm reset often keeps
it): the first `[pstore]` line after a reset there says. The variable does
not depend on it, but holds only panics, not hangs. Tested in QEMU on
x86-64 (below); aarch64 and riscv64 build it and boot with it, riscv64
without writing cache lines back (no standard instruction; QEMU keeps
memory regardless).

### The site suite every night (R5)

`scripts/run-site-suite.sh` runs FoxLabs' browser suite on a build in
QEMU (the desktop, `foxlabs --run-suite`; the browser installed as it is
with the system) and compares it with the last run:

- each screenshot in a grid of 4 x 4 regions: a region where more than 5%
  of the pixels changed (by more than 48 of 255; `--pixels` changes the
  5) is named ("the screen changed: top left, middle");
- page errors (the browser's `browser: page error` lines, numbers aside)
  that were not there before;
- a load more than 1.5 times and 2 s slower; a page that loaded before
  and not now; a crash.

The results come back on a second disk (FAT, `SUITEOUT`). `~/site-suite`
(`--out`) holds `baseline/` (the last run whole: the report, the logs, the
screenshots, the results as JSON) and one folder a night,
`YYYYMMDD-HHMMSS/summary.txt`, with only the sites that differ kept beside
it (`NN.png`, `NN-before.png`, `NN.log`); then the night's run is the
baseline. The first run only makes it. Exit status 0: nothing differs; 1:
something does (cron mails what it printed); 2: the run failed (QEMU, the
browser not installed in 10 minutes, the disk).

On the rxdev account, after the night's build (not installed: the owner's
`crontab -e`):

```
17 4 * * * cd ~/work/rustux && scripts/run-site-suite.sh --kernel PATH >> ~/site-suite/cron.log 2>&1
```

The default list is FoxLabs' own (the sites the owner uses), so it needs
the internet; `--sites FILE` takes another (one address a line). A site
that changes its page by itself every day (news, video) is named every
night: the regions say where, and a list of local pages is the steady
check.

**Rules per site** (`--rules FILE`, 2026-12-22): a line a site (`URL
RULE...`; a URL ending in `*` is every address it starts):

```
https://rustux.com/        loads load<=8 no-crash no-page-errors
https://www.youtube.com/*  loads ignore-screen=top-right ignore-errors=doubleclick
```

`loads`, `load<=SECS`, `no-crash`, `no-page-errors` or `page-errors<=N`
are checked on every run, the first one too ("fails its rule load<=8 s
(it took 11.2 s)"); `ignore-errors=REGEX` takes page errors it matches out
of both the rules and the comparison, `ignore-screen=REGION,...` (top-left
to bottom-right) the regions that change by themselves. The file is
checked before QEMU starts (`scripts/site-suite-rules.py FILE`): an
unknown rule is exit 2, with its line.

### Booting a test build over the network (R6)

A test build without a USB stick: the PC's firmware fetches the kernel
over HTTP (UEFI HTTP Boot) for one start, and the next start is the
installed system again.

1. On the lab computer (not a web server's folder; `tools/rx-netboot-serve.sh`
   refuses `/var/www`):
   ```
   mkdir ~/netboot && cp rustux.efi ~/netboot/BOOTX64.EFI
   tools/rx-netboot-serve.sh --allow PC-ADDRESS ~/netboot
   ```
   GET and HEAD only, Range requests, no folder listing, nothing outside
   the folder (no hidden files, no links leading out), every address but
   the PC's refused (403). `--bind ADDR` and `--port N` (default 8080).
2. On the PC, from Rustica (root):
   ```
   efibootmgr -c -u http://LAB-COMPUTER:8080/BOOTX64.EFI --next
   reboot
   ```
   The entry ("Rustica test build (network)", `-L` another name) has only
   a `Uri(...)` path, which the firmware expands with the network card it
   finds; it is not put in BootOrder, and the same address again updates
   the same entry. `--next` sets BootNext: the firmware uses it once. Without
   `--next`, `efibootmgr -n NNNN` does the same later.
3. The kernel says where it came from: `[boot] started over the network
   from URL (UEFI HTTP boot; the system runs from memory)` (the Uri node
   of the image's or the device's path). There is no `cmdline.txt` over
   the network, so it runs from memory with the boot image inside the
   kernel; the PC's disks are there to look at, not booted from.

The MSI board's firmware (AMI): Settings > Advanced > Network Stack
Configuration: Network Stack **Enabled**, **IPv4 HTTP Support Enabled**
(IPv4 PXE Support is not needed). Its DHCP must give the PC an address;
plain `http://` only (HTTPS needs the server's certificate in the
firmware). The kernel image is the whole system (about 180 MiB), so the
fetch takes a while on a slow network, and the firmware holds it in RAM.
Tested in QEMU with OVMF (below); the PC's firmware not yet.

### Reports grouped by signature (R8)

`scripts/diag-inbox.sh` already grouped the inbox's crash reports by
their signature in text (LB7). `scripts/diag-inbox.sh --html FILE`
writes the same as one page with nothing else needed (no script, no
outside files): each crash (program, kind, signature) with how many
reports and how many times in all (a report counts its repeats), the
first and the last, the versions and the devices, its reports newest
first (folded); then the other reports. The most reported first.

The reports come from the users' machines, so the page is private: it is
written with mode 600, marked `noindex`, and the script refuses a FILE
under `/var/www`. To have it on rustux.com, the owner copies it there
behind the site's password (not done: whether, and where, is the
owner's choice). With few reports yet, the text listing is enough; the
page is for when there are more.

## Tests

`scripts/run-lb1-test.sh`, `scripts/run-lb2-test.sh`,
`scripts/run-lb3-test.sh`, `scripts/run-lb4-test.sh`,
`scripts/run-lb4-review-test.sh`, `scripts/run-lb5-test.sh`,
`scripts/run-lb7-test.sh`, `scripts/run-lb9-test.sh`,
`scripts/run-lb9-gui-test.sh`, `scripts/run-lb10-test.sh`,
`scripts/run-lb10-gui-test.sh`, `scripts/run-lb11-test.sh` and
`scripts/run-lb12-test.sh` and `scripts/run-lb13-test.sh`;
`scripts/run-refcapture-test.sh`, `scripts/run-pstore-test.sh`,
`scripts/run-site-suite-test.sh`, `scripts/run-netboot-test.sh` (AI2b)
(`docs/TESTS.md`).

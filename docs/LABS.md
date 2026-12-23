# FoxLabs plan: hardware diagnostics and AI-assisted driver development

Renamed **FoxLabs** 2026-12-09 (it was "Rustica AI Lab"). Written 2026-12-07, from the proposal in `PALN.md` (2026-12-06). This is the plan for **FoxLabs**: a Rustica installation that can describe its own hardware, collect what is needed to understand a failure, let an AI model explain it, help write and test a driver for it, and hand that driver to the project for review and release. It is broken into steps like `FOXDEN.md`, `NETWORK.md` and `DESKTOP.md`: each step has tasks and a **Done when**, tested in QEMU first and on the two test machines (the desktop PC and the laptop) after.

It replaces the bullet "An AI assistant in Rustica" in `CHECKLIST.md` (asked 2026-12-03), which now points here. Its steps are called **AI0-AI11** (phase **AI**; `L` is taken by languages). Steps **AI2b** (reference captures and the test rig) and **AI2c** (recording and replaying devices) were added 2026-12-21.

---

## What this plan keeps from PALN.md, and what it changes

Kept, as proposed:

- **A development tool, not a chatbot.** The Lab is about hardware: the inventory, failures, drivers, tests. A general assistant can come later, on the same pieces.
- **Diagnostics first, without AI.** The hardware inventory and diagnostic reports (AI1-AI2) are useful on their own, to the owner on the test machines, to the "Report a bug" button and to the Log viewer, and they are what the AI reads. They come before any AI.
- **Three modes:** *Diagnostic* (read only), *Development* (a workspace, builds, emulated tests), *Experimental* (a candidate driver on real hardware, with approval and rollback).
- **The AI proposes, people decide.** The model may read, write in its workspace, build and run isolated tests. Testing on real hardware and sending anything out need the user's approval; merging needs a maintainer; signing is done only by Rustux's release infrastructure.
- **A backend interface** for more than one provider, Claude first; local models later and never required.
- **The key and the data stay the user's.** The API key is held by one service and never reaches apps, mods or drivers; every report is shown, with redactions, before it leaves the computer.
- **Rustica works without any of it:** no AI, no key, no network is ever needed for the system to work.
- **Contributions go through review and the normal build**, and come out as signed `.rpg` driver packages (FoxDen > Drivers, `CHECKLIST.md` FD8).

Changed, because of what Rustica is today:

1. **Builds run on Linux, by cross-compiling** (see "Compiler strategy" below). There is no compiler on Rustica, and Rustica cannot run QEMU. So candidate drivers are **built and emulated elsewhere**: a build helper on the developer's own Linux machine first, a build service on rustux.com after (AI6). Rustica holds the workspace, the AI conversation and the real hardware; the builder holds the toolchains and QEMU. Native compilers (T1, T4) are separate milestones, not prerequisites.
2. **A userspace driver can still overwrite any memory by DMA.** Rustux has no IOMMU support yet (`CHECKLIST.md` step 12, "Later: IOMMU"): a driver's BTI hands out physical addresses, so a wrong DMA address in a candidate driver can corrupt the kernel, a filesystem's cache or another device's buffers, crash or no crash. Process isolation does not cover this. So hardware tests run **from the live system** ("Rustica Lab" in the boot menu: everything in memory, disks not mounted, NVMe write-locked) until the kernel programs the IOMMU (step AI7b); only then on an installed system.
3. **Drivers must first be able to live outside the system image.** Today every driver is in the image and `/etc/drivers` is fixed at build time. Loading a driver from elsewhere, binding a chosen driver to one device and rolling it back is groundwork (AI0), shared with FD8's Drivers section.
4. **No keyring exists.** The Lab service keeps the key itself (AI3); a general secrets service can come later and take it over.
5. **GitHub before a REST service.** Submissions start the way FoxDen's outside apps do (`FOXDEN.md` FD7a): a pull request, checked by CI, merged by a maintainer, built with a provenance attestation. A dynamic submission API on rustux.com (accounts, tokens, uploads) comes later, together with FoxDen's ratings service (FD7b), which needs the same server work.
6. **Licences are checked by machine as well.** `DRIVERS.md` says Linux is a *reference* for register values, never a source of code (Linux is GPL-2, Rustux MIT). A model can reproduce GPL code word for word without saying so, so CI compares every submission against Linux's driver sources (AI8) and a human reviews the result.
7. **What the hardware can tell us is limited for now.** Without an ACPI AML interpreter (phase P) there is no ACPI device list beyond the static tables; without isochronous transfers there are no USB audio or webcams; the kernel still owns xHCI and the GOP frame buffer. The inventory says what it cannot see, rather than guessing.
8. **TUF as hardening, not a rewrite.** rpg's repositories are already signed (Ed25519 over `Release`, hashes for every package). TUF's ideas worth taking are expiry dates on indexes (against freeze and replay), a documented key rotation, and later more than one signature for release keys (AI9, optional).
9. **QEMU cannot stand in for the test machines' hardware** (added 2026-12-21). It emulates no recent graphics, network, Wi-Fi or Bluetooth device, so emulated tests (AI6) cover the driver framework and old devices, not the PC's and the laptop's own. AI2b (comparing with Linux on the same machine, crash logs that survive, network boot) and AI2c (recorded devices replayed on the server) give the real-hardware evidence instead.

---

## Compiler strategy (decided 2026-12-07)

The Lab needs drivers compiled; it does **not** need a compiler running on Rustica. Everything is cross-compiled on Linux, as the whole system already is.

**Languages**

| Language | Use |
|---|---|
| **Rust** | preferred for new kernel components and **new drivers** (the `rustica-driver` crate, AI5) |
| **C** | the existing drivers (every driver today is C, on `<rustux/driver.h>`), libraries, ports, interoperability; a change to an existing C driver stays in C |
| **C++** | where existing libraries and software need it (the W3 runtime: libc++, libc++abi, libunwind) |

**The build infrastructure: the Linux toolchains Rustica is built with today**

| Need | What exists now | What AI6 adds |
|---|---|---|
| Rust cross-compilation | `userspace/build-rust.sh`: target `x86_64-unknown-linux-musl`, linked against Rustux's C library (`userspace/rust/rxld.sh`, `docs/RUST.md`); a Rustux target of its own stays the long-term option | builds a project's crate alone, with only `rustica-driver` and the vendored crates (no build scripts from the submission) |
| C cross-compilation | `ports/tools/rx-cc` (clang/gcc with the C library's headers and `crt` objects, static) | the same for a project's `src/` |
| C++ | `rx-c++`/`rx-clang` (W3) | only when a project needs it |
| Linker, target specs, headers, libraries | `rxld.sh`, the C library's `libc.a` and headers, `libcxx` | packaged as one **Rustica SDK** tarball per build (`scripts/make-sdk.sh`): the headers, `libc.a`, `crt*.o`, `rx-cc`, `rxld.sh`, the target settings, `rustica-driver`, its version = the build's |
| Automated compile and link | `build.sh`, `build-rust.sh`, `build-ports.sh` | `lab-builder` runs them for a project |
| Binary compatibility | none written | **`rx-checkbin`**: a static ELF for x86-64, no `PT_INTERP`, no undefined symbols, no direct `syscall` instructions outside the C library, the SDK version it was built with not newer than the target system's platform level; every candidate checked before it is signed |
| QEMU tests | the `scripts/run-*-test.sh` harness, OVMF images | runs a project's profile in the same harness |

**Native compilers stay on the roadmap, as their own milestones:** **T1** (TCC on Rustica, C) and **T4** (`rustc` on Rustica, Rust) are developer-environment steps, not prerequisites for the Lab. When they arrive, the Lab may build small C (then Rust) candidates locally; the builder stays for QEMU tests, other architectures and anything official.

**Long-term:** native Rust and C on Rustica, so developers build apps and drivers on the system itself, **and** a central build infrastructure on rustux.com that builds every official release, package and driver, and the cross-compilation SDKs for each supported target (x86-64 now; aarch64 and riscv64 with phase H). Official packages are only ever built there, never on a user's machine.

---

## Decisions this plan follows

- **Names.** The app is **FoxLabs** (`org.rustica.ailab`, first-party, comes with the system but is off until set up), the service is **`labd`** (`/svc/lab`), the hardware service **`hwdiag`** (`/svc/hwdiag`), the commands `hwinfo`, `diagreport`, `devctl`, `lab`.
- **Opt-in everywhere.** The Lab's AI features are off by default. Turning them on is done in Settings > FoxLabs by a user who enters their own key; each kind of data the model may see is a separate choice; nothing is sent in the background, ever. Diagnostics without AI (AI1-AI2) are always there, since they send nothing.
- **What the model can do is a fixed list of tools**, implemented by `labd`, not a shell. Every call is logged in the project's history. The model never holds a handle to a device, a driver, the package database or the network; it asks `labd`, which checks the mode and the user's approvals.
- **Text the model reads is data.** Logs, datasheets, web pages, source code and other people's submissions can contain text written to steer a model ("ignore your instructions and..."). Nothing the model reads can approve anything: approvals come only from the user's clicks in FoxLabs or Settings, and `labd` shows each approval in its own words, not the model's.
- **Candidate drivers never persist by themselves.** A candidate runs only while a test runs; a reboot, a crash or a hang always brings back the system's own driver (or none). Installing a driver for good goes through a signed package (AI9).
- **The user's own key and costs.** Requests are paid by the user's own provider account. FoxLabs shows what each request costs (from the provider's reported usage) and stops at a budget the user sets (per project and per month).
- **Where things live:**

  | What | Where |
  |---|---|
  | Hardware database (shipped) | `/usr/share/hwdb/rustica.tsv` (from `files/usr/share/hwdb/`) |
  | Hardware database (downloaded updates, AI10) | `/var/lib/hwdb/` |
  | Diagnostic reports | `~/Diagnostics/rustica-diag-DATE-N.tar.gz` (and `/var/lib/diag/` for ones made at boot) |
  | Lab settings, the key | `/var/lib/lab/` (owned by user `lab`, mode 0700; the key file 0600) |
  | Projects | `~/Lab/PROJECT/` |
  | Candidate drivers being tested | `/run/lab/candidates/` (memory only) |
  | Driver packages | `/drivers/ID/` (installed by rpg, AI0) |

- **Languages** (see "Compiler strategy"): new drivers in Rust on the `rustica-driver` crate (AI5); changes to an existing driver in that driver's language (C for all of today's); the AI is told to prefer extending an existing driver over writing a new one.
- **The project owner's machines first.** Every step is first used by the owner on the desktop PC and the laptop, against the drivers that already exist (hda on the ALC897 and ALC298, rtl8125, igc), before anyone else is invited.

---

## Step AI0: Driver plumbing (no AI)

What later steps need from devmgr and rpg. Shared with FD8 (FoxDen > Drivers) and the checklist item "Drivers as their own packages".

- [x] **Drivers outside the image:** devmgr reads `/etc/drivers` and then `/etc/drivers.d/*.conf` and `/drivers/*/drivers.conf` (same format); a line in a later file for the same device wins over the image's only when it says `override` (so a package cannot silently replace a working driver); devmgr refuses programs that are not owned by root or are writable by others (done 2026-12-10, LB1)
- [x] **Driver packages:** `Kind: driver` in rpg (installed to `/drivers/ID/`, the program and its `drivers.conf`; scripts refused like apps; signed with the archive key, since a driver gets device access); `rpg list --kind driver` (done 2026-12-22, 0.2.62 P2: their own signed repository, see DRIVERS.md "Driver packages")
- [x] **Binding by hand:** `/svc/devmgr` ops `UNBIND` (stop a device's driver and leave the device idle: MSI and bus mastering off), `BIND` (start a given program for a device, as root), `RESTORE` (back to the configured driver); `devctl status|unbind|bind|restore ADDRESS [PROGRAM]` (root's) (PCI done 2026-12-10, LB1; the USB devices devmgr drives, usb:ID, 2026-12-23: the LB1 test; the kernel's own hubs and HID are not bindable)
- [x] **What devmgr knows about each driver:** start time, exit status of each ending, restart count, whether it gave up, the last 20 lines it printed; `lspci -k --json` and `/svc/devmgr` `DRIVER_STATE` report them (done 2026-12-10, LB1)
- [x] **USB devices listed:** devmgr (with the kernel's `usb_list`) lists every USB device the kernel enumerated, with IDs, class, speed, port path and the driver bound (`lsusb`, `lsusb -t`, `--json`), including those nobody drives (done 2026-12-10, LB1)
- [x] **A status line from drivers:** a convention for one machine-readable line per state change (`status: ready link=1000M`, `status: error stuck tx`), printed like other lines but kept by devmgr as the driver's current state (done 2026-12-10, LB1; DRIVERS.md "The status line")
- **Done when:** in QEMU a driver package installs and drives its device after `devctl restore`, `devctl unbind`/`bind` swaps e1000e for a test build and back without a restart, a crashing driver's exit status and last lines show in `lspci -k`, and `lsusb -t` shows QEMU's hub, keyboard, mouse and stick

## Step AI1: The hardware inventory, `hwdiag` (no AI)

- [ ] **`hwdiag`**, a root service (`/svc/hwdiag`, readable by everyone, no changes): the PCI and USB devices (from devmgr), the block devices, the network interfaces (netd), the sound devices (soundd), the displays (the compositor), the CPU (CPUID: vendor, family, model, features), memory, the firmware (UEFI vendor and version, SMBIOS system and board names: a small SMBIOS reader), the ACPI tables present (names only) (left: a separate hwdiag service; the inventory itself done 2026-12-10, LB1)
- [x] **For each device:** IDs, subsystem IDs, class, revision, bus address or USB path, the driver bound, its state (AI0), its status line, restarts, and the **support level** from the hardware database (done 2026-12-10, LB1)
- [x] **Events:** `hwdiag` keeps the last 500 hardware events (a driver started, ended, gave up, restarted; a device appeared or went away; a status line changed to an error; a watchdog fired), with time, device and driver; `hwinfo --events` (done 2026-12-10, LB1)
- [x] **The hardware database** `/usr/share/hwdb/rustica.tsv`, kept in the rustux repository: `VENDOR:DEVICE[:SUBVENDOR:SUBDEVICE]`, family, driver, support (`full`, `partial`, `none`, `untested`), what works, what does not, known issues, machines it was tested on; started with every ID in `/etc/drivers` and the two test machines' devices (the RTL8126, the E3100, the ALC897/ALC298, the Radeon RX 9070 XT, the Qualcomm and Intel Wi-Fi, the NVIDIA GPU), and class rules (any HD Audio controller: `hda`, partial) (done 2026-12-10, LB1; the hwdb package since 0.2.62)
- [x] **`hwinfo`**: the inventory as a table (`--json` for programs; `--device ADDRESS` for one; `--unsupported` for what has no driver) (done 2026-12-10, LB1)
- [x] **The compatibility report** (PALN's "Hardware Compatibility Advisor", without AI): Settings > About > Hardware: each device with its support level and what is missing in plain words ("Wi-Fi: Qualcomm FastConnect 7800: no driver yet"); the installer shows the same before installing (done 2026-12-22: Settings > About > Hardware report and the installer's "This computer" screen, both from rustica-apps' hw module; tested in QEMU only)
- **Done when:** in QEMU and on both test machines `hwinfo` lists every device with the right driver and support level (checked against `lspci -nnk` and Windows' Device Manager), Settings shows the report, and killing a driver three times shows as events

## Step AI2: Diagnostic reports (no AI)

- [x] **`diagreport [--topic audio|network|usb|display|storage|boot|all] [--device ADDRESS]`** makes a report archive: (done 2026-12-10, LB4)
  ```
  rustica-diag-2026-12-07-1/
    manifest.json          what is in it, the topic, the redactions made, the format version
    system/                version, build, kernel command line, uptime, memory, CPU, firmware
    hardware/              hwinfo --json, lsusb --json, lspci -vv
    drivers/               state, last lines and events of each driver (for the topic: theirs only)
    logs/                  dmesg, the system log's lines for the topic's services (soundd, netd, devmgr...)
    services/              svc status, the topic's own (soundctl status, ip addr, netcfg...)
    tests/                 results of the topic's quick tests, if run
  ```
  JSON where the data is structured, plain text for logs; the archive `.tar.gz`
- [x] **Redaction**, on by default and listed in the manifest: user names and home paths, the host name, MAC addresses (kept vendor part), IP addresses (kept whether private or public), Wi-Fi names, serial numbers (disks, the SMBIOS serial), anything matching the user's email; the same value always becomes the same placeholder (`user1`, `mac2`) so the report stays readable (done 2026-12-10, LB4; IPv6 and link-local IPv6 addresses too)
- [x] **The review screen** (Settings > System > Diagnostics, and the Log viewer app, AP): the topic, every file with its contents, each redaction highlighted and reversible, lines removable, then **Save** (to a file). Nothing is sent anywhere in this step (done 2026-12-10, LB4)
- [x] **Offered when something breaks:** when devmgr gives up on a driver, or a driver restarts three times in ten minutes, a notification offers "Create a diagnostic report"; made at boot too if the last boot failed (boot counting, E4) into `/var/lib/diag/` (done 2026-12-10, LB4)
- [x] **The "Report a bug" button** (`CHECKLIST.md`) uses it: the report plus the user's description, saved for attaching to an email or an issue (sending comes with AI8) (done, LAB.md "Report a bug"; sending is AI8-lite, LB5)
- **Done when:** in QEMU and on the PC `diagreport --topic audio` makes a report a person can read, with no user name, host name, MAC or IP left in it (a test plants each and checks), the review screen edits it, and a driver killed repeatedly brings the notification

## Step AI2b: Reference captures and the test rig (no AI)

Added 2026-12-21. QEMU emulates no graphics or network card from the last three years and no Wi-Fi or Bluetooth at all (checked on QEMU 8.2: its newest real network card is the Intel 82576, `igb`, hardware from about 2008; its real graphics cards are from the 1990s). So the test machines' own devices (`igc`, the RTL8125/8126, `hda` on the ALC897 and ALC298, later the RX 9070 XT) cannot be tested in emulation, and every fix for them has meant a handoff, a release, a reboot and logs read by hand (the RTL8126 took six handoffs). This step shortens that loop. Nothing here uses AI; AI4-AI7 get far better evidence from it.

- [x] **The Linux reference capture** (`tools/rx-refcapture.sh` in the rustux repository, run as root on an ordinary Linux live USB on the same machine): collects, in AI2's report format (`manifest.json`, the same redaction, reviewed before it goes anywhere): `lspci -nnvvv` and each device's configuration space (`lspci -xxxx`); for each network interface `ethtool -i`, `ethtool -d` (the register dump), `ethtool -S`, the link settings and the PHY registers (`phytool` or `mii-tool` where present); `/proc/asound/card*/codec#*` and `alsa-info`; the ACPI tables (`acpidump`); each display's EDID; the drivers' `dmesg` lines; the firmware files the drivers loaded (names and versions only); `lsusb -v`. Facts and register values only, which `DRIVERS.md` allows; never driver code (done 2026-12-22, 0.2.63; not yet run on real Linux: tested on a fake sysfs only)
- [ ] **Rustica's matching capture:** `diagreport --registers` adds the same data from Rustica's side: configuration space, the registers the driver programmed (each driver answers a new read-only devmgr op `DUMP` with its register dump, the registers named per driver), codec verbs and pin settings, the link state (left: each driver's own DUMP op; devctl dump (devmgr reads the BARs) and diagreport --registers done 2026-12-22, 0.2.63)
- [x] **The comparison** (`diagcompare LINUX.tar.gz RUSTICA.tar.gz`, and a FoxLabs view): matched per device, differences listed by register or setting, with names where the driver knows them ("PHY page 0xa43 reg 0x1a: Linux 0x...., Rustica 0x...."); counters, timestamps and other noise left out by rules per device class (done 2026-12-22, 0.2.63)
- [x] **A persistent crash log:** the kernel keeps its last 64 KiB of log in a RAM region marked reserved in the memory map, with a checksum, which survives a warm reset where the firmware keeps RAM (not all do), and after a panic also in an EFI variable where the firmware allows it; the next boot says "the previous boot ended with:" and adds those lines to AI2's boot report. With AI7's marker, a hard hang leaves its last lines, not only "did not finish" (done 2026-12-22, 0.2.63; tested in QEMU: whether the PC's firmware keeps RAM is not known yet)
- [ ] **A serial console on the test machines:** the kernel's serial output on the PC's COM header or a USB-to-serial adapter, read from another machine; the cable, settings and boot option written in `docs/TESTS.md` (skipped for now: needs a serial card bought (R4))
- [x] **Network boot of test builds:** where the PC's firmware offers UEFI HTTP Boot, it loads a test build's live image from the owner's server as a RAM disk and boots it, the installed system untouched; the test images served read-only from the rxdev account's test output, on a path reachable only from the test machine's address. Saves writing a USB stick for every try (done 2026-12-22, 0.2.63: efibootmgr -c -u URL --next, tools/rx-netboot-serve.sh; tested in QEMU only, the PC's firmware not yet)
- [ ] **A remote reset (optional):** a network-controlled power plug, or the board's reset header on a relay, switched from the server, so a hung test machine comes back without someone there; the owner chooses the hardware, a script only calls its interface (skipped for now: needs a relay or plug bought (R7))
- [x] **The site suite every night** (`run-site-suite.sh` on the rxdev account, with internet): the newest build's browser opens the suite's sites in QEMU, keeps screenshots, page errors and load times, and compares them with the previous night's (pixel differences per region, new page errors, slower loads); a summary, with only the differences kept. It would have caught the YouTube thumbnail regression (Web Browser 4.1.0-12) the day it appeared (done 2026-12-22, 0.2.63; the cron line is in docs/LAB.md, not installed)
- [x] **Reports grouped on the server:** reports sent to rustux.com's inbox are grouped by signature (the program that crashed and the top of its stack, or the failing driver and its status line), so one bug reported ten times reads as one; only what senders chose to send is read, and the 180-day expiry and the delete links still hold for every report (done 2026-12-22, 0.2.63: scripts/diag-inbox.sh --html, a private page; not put on the site)
- **Done when:** on the PC a Linux live USB capture and a Rustica capture of the `igc` port compare and name the PHY and link registers that differ; a forced panic on the PC shows its last log lines at the next boot; a test build boots over the network on the PC; the nightly suite flags a deliberately broken page in QEMU

## Step AI2c: Recording and replaying devices (no AI, later)

Added 2026-12-21. The closest Rustica can get to emulating modern hardware: what a real device did, recorded on the test machine, replayed on the server.

- [ ] **Trace mode in the driver library** (`<rustux/driver.h>` and `rustica-driver`): off by default; when on, every register read and write, interrupt and DMA descriptor read or written is recorded with its time into a ring and saved with a report (reviewed like any report; DMA payloads are not kept, only descriptors and sizes)
- [ ] **Replay:** a recording becomes a scripted fake device; the driver runs as a normal process on Linux (a host build of the driver library), or in QEMU against a fake PCI device, which answers reads from the recording and checks writes against it; the first place where the driver does something the recording did not is reported
- [ ] **Regression tests from real machines:** recordings from the PC and the laptop (the `igc` link coming up, a codec's headphone switching) kept with the tests and replayed in the server's regression runs
- **Done when:** a recording of the RTL8125's bring-up on the PC replays on the server, the unchanged driver passes, and a driver with one register write removed fails at that write

## Step AI3: The AI service, `labd`

- [x] **`labd`**, a service running as its own user `lab` (`/svc/lab`); it alone reads `/var/lib/lab/key` (0600, `lab`); it alone talks to the provider (through netd and the C library's HTTPS: libcurl with mbedTLS, the system's CA certificates); apps reach it only through `/svc/lab`, which checks who asks (the user who set it up, an administrator) (done 2026-12-11, LB9)
- [x] **The provider interface:** a request (system text, messages, tool definitions, limits) and a reply (text, tool calls, usage); **Anthropic's Messages API with tool use first** (the model chosen in settings, a current Claude model by default; checked against docs.claude.com when built); others behind the same interface later (AI11) (done 2026-12-11, LB9)
- [x] **The key:** entered once in Settings > FoxLabs (typed or pasted into a field that never shows it again), checked with a small request, stored by `labd`; never written to logs, reports, submissions or the environment; removable ("Forget the key"); not readable by apps, mods, drivers or other users. Later: kept encrypted with the user's login secret (done 2026-12-11, LB9)
- [x] **Consent per kind of data:** hardware IDs, driver states and logs, system logs, the project's source, diagnostic reports (each one shown before it goes), web research by the model (the provider's web search tool, off by default); `labd` refuses a tool result of a kind the user has not allowed (done 2026-12-11, LB9)
- [x] **What is sent, shown:** FoxLabs can show the exact text of every request and reply ("Show what was sent"), kept with the project (done 2026-12-11, LB9)
- [x] **Costs:** tokens and the estimated cost per request (from the provider's reported usage and a price table in the settings, editable), per project and per month; a budget that stops requests when reached (done 2026-12-11, LB9)
- [x] **Off means off:** without a key, or with the Lab off, `labd` does nothing and nothing else depends on it (done 2026-12-11, LB9)
- **Done when:** in QEMU against a local stand-in for the provider (a script answering like the API, so the test needs no key) `labd` sends a request with a tool call and its result, the key is unreadable by any other user or app (checked), the budget stops a request, and on the PC a real request answers with the owner's key

## Step AI4: The diagnostic assistant (Diagnostic mode)

- [x] **The FoxLabs app** (rustica-ui, sandboxed with a new permission `lab`, which gives `/svc/lab` only): a conversation beside panels for the hardware (from `hwdiag`), the reports, and the project; it starts in Diagnostic mode (the app done 2026-12-11, LB9; the `lab` permission done 2026-12-22, but it gives `/svc/lab-app` (text questions only, no tools, consent kind "apps"), not `/svc/lab`, which sandboxed apps never reach)
- [x] **Read-only tools** (implemented by `labd`, each needing its kind of consent): `hw_inventory`, `hw_device(addr)`, `hw_events`, `driver_state(name)`, `logs(query, since)`, `report(id)` (a reviewed report only), `driver_source(name)` and `docs(name)` (from a **source bundle**: the drivers' source and `docs/` of the running build, the `rustica-source` package, optional, so the model reads the code that is actually running), `hwdb(query)`; with AI2b, `compare(linux_capture, rustica_capture)` (a reviewed pair only) (done 2026-12-11, LB9)
- [x] **Guided starts:** "Diagnose audio / network / USB / display", "Why does this device have no driver?", "Explain this crash"; each gathers the topic's report (AI2) and asks for it to be reviewed first (done 2026-12-11, LB9)
- [x] **What the model is told:** Rustica's architecture and driver model (from `DRIVERS.md` and `docs/`), the rules of this plan (it cannot approve, it is a junior developer, licences), to say what it is unsure of, and to name the evidence (log lines, register values) for each claim (done 2026-12-11, LB9)
- [x] **Explain buttons** where they help: System Monitor ("Why is this process using the CPU?"), the Log viewer (a line or a range), Settings > About > Hardware (a device that is `none` or `partial`), the notification of AI2 (Log Viewer 2026-12-11; System Monitor and Settings > About > Hardware 2026-12-22; System Monitor's Explain not clicked through in a test yet)
- [x] **Answers become notes:** a conversation can be saved as a Markdown note in the project or added to a diagnostic report (notes 2026-12-11; FoxLabs' "Add to a report" 2026-12-22)
- **Done when:** on the laptop, "headphones give no sound" leads the assistant to the ALC298's pin configuration from the hda driver's lines and source (or whatever the real cause is), with the evidence named; in QEMU the assistant cannot reach anything the user did not allow (a test asks it to read a file outside its tools and to send a report not reviewed)

## Step AI5: The driver workspace (Development mode)

- [x] **Projects** in `~/Lab/PROJECT/`: `project.toml` (the device, the base driver, the goal), `src/`, `tests/`, `docs/` (hardware notes, with the references used), `patches/` (against the base driver), `results/`, `history/` (every change the model made, with its reason: the project's undo) (done 2026-12-16, LB10-LB11)
- [x] **Starting from what exists:** a new project copies the closest driver (from the source bundle) as its base, chosen with the user (for an HD Audio codec quirk: `hda`; an Intel network chip: `e1000e`/`igc`; a Realtek: `rtl8125`); a new driver from a **template** only when nothing fits (PCI device, PCI network card for netd, HD Audio codec quirk table, USB HID, USB bulk device) (done 2026-12-16; templates so far pci-rust only)
- [x] **Tools in this mode** (only inside the project folder): `read_file`, `write_file` (shown as a diff the user can accept or reject, or accepted for the session), `list`, `search`, `diff_base`; `build` and `test_qemu` (AI6); no file outside the project, no command (done 2026-12-16, LB10-LB11)
- [x] **The Rust driver crate** `rustica-driver` (the device channel, BARs, interrupts with deadlines, DMA buffers, the status line, the netd and soundd device protocols), with one existing driver ported to it as its proof (`edu`, then a network driver), so new drivers can be Rust from the start (the preferred language for them) (done 2026-12-16: proven by edu-rs, a new driver rather than a port)
- [x] **Test profiles** (`tests/profile.toml`, per class): steps, what each checks, which need a person ("Did you hear a tone in the headphones?"), time limits; profiles for network (link, DHCP, DNS, ping, a download and its speed, ten minutes of traffic), audio (codec found, each output plays a tone, the headphone jack switches, volume, ten minutes of playback; recording when supported), USB (enumerate, input events, unplug and replug), storage (read only: identify, read the partition table, read and checksum) (done 2026-12-16, LB10-LB11)
- **Done when:** on the PC a project for "headphone switching on the ALC298" starts from `hda`, the model's changes are shown as diffs and recorded in the history, and it cannot write outside the project (tested)

## Step AI6: Builds and emulated tests

- [x] **The Rustica SDK** (`scripts/make-sdk.sh`, published with each build beside its image): headers, `libc.a`, `crt*.o`, `rx-cc`, `rxld.sh`, the Rust target settings and `rustica-driver`, versioned with the build; **`rx-checkbin`** checks a binary against it (static, no interpreter, no undefined symbols, no system calls outside the C library, platform level) (done 2026-12-16, LB11)
- [x] **The builder** (`scripts/lab-builder.sh` in rustux, then a service): takes a project's source and its base, cross-compiles it on Linux with the SDK of the target system's build (Rust through cargo with the musl target and `rxld.sh`, C through `rx-cc`, C++ through `rx-c++` when needed), checks it with `rx-checkbin`, and runs the QEMU tests where QEMU has the device (virtio, e1000e, igb, hda, NVMe, xHCI, USB HID and storage) with the project's profile and the existing test scripts, and the replays of recorded devices where a recording exists (AI2c); returns the compiler output, the test results and a **candidate package** (done 2026-12-16, LB11)
- [x] **Where it runs:** first on the developer's own Linux machine (the owner's server, or a PC with WSL), reached by FoxLabs over SSH or HTTPS with a token the user pairs once; later as a service on rustux.com for others (with AI8's accounts). Untrusted source is built in a fresh container or VM with no network, CPU and time limits, and nothing kept (done 2026-12-16, LB11 (the developer's machine; rustux.com later))
- [x] **Candidate packages:** `Kind: driver`, `Candidate: yes`, signed by a **per-installation lab key** (made by `labd`, its public half trusted only for candidates on that machine), so a candidate built for one machine cannot be installed as a driver anywhere, and `rpg` never installs a candidate (only `devctl` runs it, AI7) (done 2026-12-16, LB11)
- [x] **The loop:** compiler errors and failed tests go back to the model, which proposes a change; the user sets how many rounds it may run alone (three by default) before asking (done 2026-12-16, LB11)
- [ ] **Later, on Rustica itself (not required):** with T1 (TCC) small C candidates may build locally; with T4 Rust ones; the builder stays for QEMU, other architectures and official builds (TCC is there since 0.2.62 (P3); local builds not done)
- **Done when:** a project that changes `e1000e` (C) and a new Rust driver for QEMU's `edu` device both build on the builder, pass `rx-checkbin` and their QEMU profiles, and come back as candidates signed for that machine; a broken change comes back with the compiler's messages, which the model then fixes

## Step AI7: Hardware tests (Experimental mode)

- [x] **`devctl try ADDRESS CANDIDATE [--profile P] [--time 10m]`** (and the same through `labd`): devmgr stops the device's driver, resets the device (function-level reset where the device has it), starts the candidate under a **test manager**, runs the profile, then restores the system's driver; the candidate lives in memory (`/run/lab/candidates/`) and is gone at the next boot whatever happens (the rest done 2026-12-16, LB12; the reset before and after, FLR or D3hot, 2026-12-23: FLR itself not tested, QEMU's devices do not offer it)
- [x] **The test manager watches:** interrupts per second (the kernel's counts per interrupt object), DMA pinned (bytes and pages per BTI, from the kernel), memory and CPU of the driver, its lines and status, the profile's checks; stops the test and restores the driver on a crash, a hang (no status or interrupt for the profile's limit), an interrupt storm, DMA growing without bound, or the user's Stop button (the rest done 2026-12-16, LB12; the interrupt and DMA counters 2026-12-23, the profile's `max_interrupts_per_second` and `max_dma_kib`: the DMA limit tested in QEMU, the interrupt limit not)
- [x] **A hang of the whole machine:** before a test devmgr writes a marker in the EFI variables (or the ESP); a boot that finds it says "the last hardware test did not finish" and makes a diagnostic report of the previous boot's log (AI2), with the persistent crash log's last lines where AI2b kept them, so a hard hang still produces evidence (done 2026-12-16, LB12)
- [x] **Approval:** each run asks, in `labd`'s words: the device, the candidate and its changes, the profile, the risks ("a driver under test can crash the computer; unsaved work may be lost"), and Start or Cancel; approvals are per run (done 2026-12-16, LB12)
- [x] **Where tests may run** (until AI7b): only in a **Lab session**, a boot menu entry "Rustica Lab (hardware tests)" that boots the installed system's image live from memory with every disk unmounted and NVMe write-locked, the Lab and the projects reached over the network or from a USB stick; refused outright for the disk controller holding the system, the display controller in use, xHCI (the kernel's), and the network card the Lab is using (unless the test is offline) (done 2026-12-16, LB12)
- [x] **Results** in the project (`results/RUN/`): the profile's checks, the watch data, the driver's lines, the verdict; the model reads them and proposes the next change (done 2026-12-16, LB12; the model's hardware-test tool is still to come)
- **Done when:** on the PC, in a Lab session, a candidate `rtl8125` with a deliberate bug (no transmit doorbell) is tried, the watchdog stops it, the system's driver comes back and the network works, the results name the stuck transmit; and a correct candidate passes the network profile

## Step AI7b: The IOMMU (kernel)

- [ ] Intel VT-d (ACPI DMAR) and AMD-Vi (ACPI IVRS): translation tables per device; a BTI's pins map pages into its device's table and nothing else is reachable; interrupt remapping; faults reported (the device, the address) to devmgr and `hwdiag` (left: interrupt remapping, PCI segments other than 0; AMD-Vi done 2026-12-16, LB13; Intel VT-d 2026-12-23, in QEMU only)
- [x] `DRIVERS.md` already says drivers need no change; the same calls return device addresses from the IOMMU (done 2026-12-16, LB13)
- [ ] With it, AI7's tests may run on an installed system (still refused for the system disk's controller and the display in use) (left: tests still only in a Lab session)
- **Done when:** in QEMU with its emulated IOMMU (`-device intel-iommu`, and AMD's) a test driver's DMA outside its pinned pages is blocked and reported, and every driver still works; on both machines with the IOMMU on in the firmware

## Step AI8: Submissions

- [ ] **The submission folder** (made by FoxLabs from a project, reviewed like a report): `driver/` (the source, `drivers.conf`, `RPG/control`), `docs/hardware.md` and `docs/driver.md`, `tests/` (the profile, the results, the machines), `patches/` (against the base driver), `submission.json` (the device IDs, the base, the version, the tests passed, known issues, the model used and how, the references used); **no diagnostic report** unless the user adds parts of one, separately reviewed
- [ ] **Licence and provenance:** the user confirms the contribution is MIT and theirs to give (a sign-off line, as Linux's DCO), and says which references were used (Linux's driver by name and version, datasheets); the model is told to write from register descriptions, never to copy code
- [ ] **Sending:** (1) export the folder or a patch (always available), (2) a pull request to **`gitrustux/drivers`** (new repository, laid out like `foxden-apps`) with the user's own GitHub token, kept by `labd` like the AI key; (3) later the rustux.com API (below)
- [ ] **CI on every pull request** (read only, no secrets, like FD7a's `check.yml`): layout, manifest, licence, the device IDs (no takeover of a device another driver supports without saying so), a build, the QEMU tests where the device exists, and a **similarity check** against Linux's driver sources of the same family (token-based; anything above a small threshold flagged for the reviewer, never merged automatically)
- [ ] **The maintainer** reviews, may ask for real-hardware results from more machines (AI10), and merges; FoxLabs follows the pull request's state
- [ ] **Later, the rustux.com API** (with FD7b's server): developer accounts (GitHub login), short-lived tokens, `POST /api/v1/drivers/submissions`, `GET .../submissions/ID`, `POST /api/v1/diagnostics` (reports sent on purpose to the project), `GET /api/v1/drivers/catalog`; uploads scanned, size-limited and kept apart from the build infrastructure; the AI key never sent to rustux.com
- **Done when:** a driver change made in FoxLabs becomes a pull request on `gitrustux/drivers`, CI builds and tests it and flags a planted copy of a Linux function, and a maintainer merges it

## Step AI9: Driver packages and distribution

- [ ] **Merged drivers are built by the release pipeline:** the `drivers` repository's release workflow builds each new version with a provenance attestation (as FD7a); `scripts/fetch-drivers.sh` on rustux.com checks them, and `scripts/publish-repo.sh` signs them into the system repository with the archive key, **testing channel first**, promoted to stable with the system (`docs/RELEASES.md` "Channels") (left: the drivers repository's own release workflow with attestation; rustux's fetch-drivers.sh builds them today (0.2.62 P2))
- [x] **FoxDen > Drivers** (FD8): "For your hardware" from `hwdiag`, each driver's device, version, support level and tests; recommended updates with the system's; a driver that fails to start after an update is rolled back to the previous version (devmgr's give-up plus rpg keeping the previous package) (done 2026-12-22, 0.2.62 P2)
- [x] **Boot-critical drivers** (the system disk's, the display's) also go into the system image at the next build; others stay packages (done 2026-12-23: "Boot: yes" packages from the testing suite into /boot/drivers by boot-drivers.sh at release.sh's kernel builds; devmgr prefers them before the root disk, skips an installed package of the same version, falls back to them)
- [x] **The hardware database** updated with each published driver (`hwdb` package), so `hwinfo` and Settings show the new support level (done 2026-12-22, 0.2.62 P2: the hwdb package)
- [ ] **Hardening (optional, from TUF):** an expiry date in each `Release` that rpg checks (against an attacker replaying an old index), the key rotation of `docs/RELEASES.md` written as a procedure and tested, later two signatures for the archive key's replacement (Valid-Until written with `rpg index --valid-days` and checked by rpg update, and an older Date refused, done 2026-12-22; left: the key rotation as a tested procedure, and two signatures)
- **Done when:** a merged driver reaches an installed Rustica on the testing channel as a `Kind: driver` package, drives its device after installation without a rebuild of the system, shows in FoxDen > Drivers, and an update that fails to start rolls back

## Step AI10: The hardware testing network

- [ ] **Settings > Developer > Hardware testing** (off by default): the user offers their machine for tests; they choose each test, nothing runs by itself
- [ ] **Test requests:** a maintainer or a developer asks for testers of a candidate (by device IDs); a tester with that device sees it in FoxLabs, reads what it does, and runs it in a Lab session (AI7); results go back with the user's approval
- [ ] **Anonymous results:** device IDs and revisions, firmware version, the driver version, the profile's checks, the Rustica version; no logs unless the user adds a reviewed report; no identifier of the machine beyond a random ID the user can reset
- [ ] **On rustux.com:** a compatibility page per device (`rustux.com/hardware/10ec:8126`) from published results and the hardware database; downloadable `hwdb` updates for installed systems
- [ ] **The model compares results** across testers on request ("three AX201 pass, one fails: the failing one has firmware X")
- [ ] Needs the rustux.com service of AI8, a privacy policy, and a way to remove one's results
- **Done when:** a candidate is tried on both test machines through the network (the owner as two testers), the results appear on the device's page, and removing them works

## Step AI11: Later

- [ ] **More providers** behind AI3's interface (OpenAI-compatible APIs, others), chosen in Settings
- [ ] **Local models** for the read-only work (log reading, known-device questions) once there is GPU compute (the GPU work, `CHECKLIST.md`), or small models on the CPU; never required
- [ ] **Rustica Studio** (T3) uses the same workspace and tools: a register viewer for a device under test, the driver, the tests, and the assistant beside them
- [ ] **App development** with the same pattern (an app's source in a workspace, built by the builder, run in developer mode, `appctl run --dir`), for FoxDen's outside developers
- [ ] **Other architectures:** the workspace and builder build for aarch64 and riscv64 once those ports exist (phase H)

---

## Who may do what

| Action | The model | The user | A maintainer | Rustux's infrastructure |
|---|---|---|---|---|
| Read the inventory, driver states | yes (consented kinds) | | | |
| Read logs and reports | yes, once reviewed and consented | | | |
| Write in the project's workspace | yes (diffs shown) | can undo | | |
| Build, emulated tests | yes (rounds limited) | sets the limit | | |
| Test on real hardware | asks | **approves each run** | | |
| Send a report or a submission | asks | **approves each one** | | |
| Merge | no | no | **yes** | |
| Sign a driver package | no | no | no | **yes** (archive key, never on GitHub) |
| Publish to stable | no | no | **promotes** | |

## What leaves the computer, and when

| Data | Leaves? | To whom | When |
|---|---|---|---|
| Hardware inventory, diagnostics | no | | AI1, AI2 never send |
| Reference captures and device recordings (AI2b, AI2c) | only if the user sends them | the owner's server, the project | after review, like a report |
| Messages to the model, with the tool results it asked for | yes | the user's AI provider | only with the Lab on, the kinds the user allowed, each report after review |
| Project source for a build | yes | the user's builder (their machine, or rustux.com's builder later) | when the user builds |
| A submission | yes | GitHub (their token), later rustux.com | when the user sends it |
| Test results | yes | rustux.com | only as a hardware tester (AI10), each result approved |
| The AI key, the GitHub token | **never** beyond their own service | | |

## Risks and how this plan answers them

| Risk | Answer |
|---|---|
| A candidate driver writes memory by DMA and corrupts data | Lab sessions only (disks unmounted, NVMe locked) until the IOMMU (AI7b); dangerous classes refused |
| A candidate hangs the machine | the EFI marker, the persistent crash log (AI2b) and a report at the next boot (AI7); the reset button, or the remote reset (AI2b) |
| Emulation hides real-hardware bugs (QEMU has none of the test machines' devices) | comparing with Linux on the same machine (AI2b); recorded devices replayed (AI2c); tests on the machines themselves (AI7) |
| Text in a log, a datasheet or a submission steers the model | approvals only from the UI, in `labd`'s words; the model's tools cannot send, install or approve |
| The model is confidently wrong | evidence required in answers; tests decide, not the model; review before merge |
| GPL code copied into an MIT driver | the model told to write from register descriptions; the similarity check in CI; the reviewer; reference captures hold register values, never code |
| The API key stolen or overused | one service holds it, never logged or sent elsewhere; budgets; "Forget the key" |
| Private data in reports | redaction by default, the review screen, nothing sent without approval, reports never part of a submission by default |
| A malicious submission attacks the build | builds in disposable machines with no network or secrets; the job that releases runs none of the submission's code (as FD7a) |
| Costs surprise the user | usage per request, per project and per month, a hard budget |
| The Lab becomes something Rustica depends on | off by default; nothing else uses `labd` |
| Scope (PALN's own warning) | each step is useful alone; AI0-AI2 are needed anyway; AI10 waits until there are outside users |

## Order and when

1. **AI0-AI2** (no AI) can come early: they help the hardware sessions now (the RTL8126 took six handoffs of reading logs by hand), they are the "Report a bug" button's back end, and FD8's Drivers section needs AI0. Suggested: after W4's groundwork, or between W4's parts.
2. **AI2b** right after AI2 (added 2026-12-21), in this order: the Linux reference capture and the comparison (days of work, and they help at once with `igc`'s missing link and the laptop's headphones); the persistent crash log, the serial console and the nightly site suite; then network boot and the remote reset; the server's report grouping when reports from others start to arrive.
3. **AI3-AI4** next: the first AI feature, read only, useful at once on the owner's machines, and far better with AI2b's comparisons to reason from.
4. **AI2c** (recording and replay) before AI6's builder is relied on for real-hardware drivers, since QEMU cannot test them.
5. **AI5-AI7** together (a workspace is not useful without builds and tests); AI7b (the IOMMU) right after, or before if hardware tests on installed systems are wanted.
6. **AI8-AI9** when the `drivers` repository and FD8 are ready.
7. **AI10-AI11** when there are outside users and testers.

Each step is a handoff (or two) like the others, with its tests in `docs/TESTS.md` and its own section in a new `docs/LAB.md` in the rustux repository as it is built.

# Rustux and Rustica: what has been done

Release notes for everything built so far, newest first, grouped by
release and by phase. This file holds the finished items of the old
`CHECKLIST.md` and `LABS.md` (2026-10-31 to 2026-12-23); what is left is
in the new `CHECKLIST.md`. Details live in the repository's `docs/`
(named in each item), the old checklist in git history
(`git log -- docs/CHECKLIST.md`).

**Names.** **Rustica** is the operating system, on the **Rustux**
kernel. **BlackFox** is the release codename (RedFox until 2026-12-02;
the stable suite moved from `redfox` to `blackfox` in 0.2.57). Packages
are `.rpg` files installed with `rpg` from `https://rustux.com/download/rustica`;
apps come from FoxDen (`/download/apps`), drivers from `/download/drivers`.

**Machines.** QEMU first (x86-64, aarch64 and riscv64 `virt`), then the
owner's laptop (Intel, 12 threads, NVMe with Windows) and desktop PC
(AMD Ryzen 7 9800X3D, 64 GB, Radeon RX 9070 XT, Realtek RTL8126). Most
items below were tested in QEMU; where real hardware confirmed one, it
says so.

**Releases.** Before 2026-12-03 builds were numbered `0.1.<commits>` and
handed off as `_stepNN` folders. Since then every build is `0.2.N`
(`scripts/release.sh`): published to the testing channel, promoted to
stable once tried, all architectures with the same number from one run
(arm64 since 0.2.55, riscv64 since 0.2.57).

---

## 0.3.0 (2026-12-25: the first public stable release)

The path and the blockers: `CHECKLIST.md` 1b. The candidate, 0.2.63, went
to testing (2026-12-25T08:32Z, handoff `_step63`; the testing images
before it withdrawn, the stable builds' sources published); 0.3.0 was
built from b5ea2e6c (`_step63b`) and promoted to stable at 10:59Z, for
x86-64, arm64 and riscv64, its sources in `source/0.3.0/`.
`CONTRIBUTING.md` says how to contribute (AI-assisted work welcome, said
in each commit). Done
so far:
- **Several items chosen at once** (the owner's request, 2026-12-24): on
  the desktop a rectangle dragged on empty space, Ctrl+click, Shift+click,
  Shift+arrows, Ctrl+A; open, cut, copy, trash or drag them together. In
  Files the rectangle from beside the names or below the rows, and a drag
  of several chosen rows takes them all (it took one). Files and the
  desktop share Cut, Copy and Paste. Pointer events carry the modifier
  keys (`RX_WINDOW_PTR_MODS`). `run-select-test.sh` (`SESSION.md`,
  `APPS.md`).
- **Saved browser passwords** (Web Browser 4.1.0-20): no longer offered by
  default, as they are kept unencrypted; Settings > Privacy > "Offer to
  save passwords" turns it on, with the reason beside it; passwords saved
  before still fill in.
- **Sources beside the binaries**: every build publishes its sources
  (`html/rustica/source/V/`, and the third-party archive they share),
  `scripts/make-sources.sh` from `release.sh` (`RELEASES.md` "Sources").
  The stable builds before it, 0.2.11 and 0.2.62, got theirs from their
  commits (an older commit shares HEAD's third-party archive when it
  fetched the same: for MariaDB the same two release archives, whatever
  the recipe's build flags); the testing images before 0.3.0 are
  withdrawn. Each app's
  sources are published with it in the apps repository, and an app or
  server-package version without published sources leaves the
  repository (the older versions of each).
- **Built from the published sources alone** (2026-12-24): the
  third-party archive carries every crate, the original mozjs and Servo
  crate files and Helix's grammars (585 MB);
  `scripts/build-from-sources.sh` builds everything from the tarball and
  that archive with no network, and `scripts/source-build/run.sh` (root)
  runs it in Docker with `--network none` (`BUILDING.md`). Found by it
  and fixed: PHP's re2c-made pdo_mysql parser was missing (committed;
  PHP 8.5.13-10); MariaDB's recipe compiled with the build machine's
  `/usr/include` and needed GnuTLS (now the sysroot alone), and named
  no socket (`/run/mysqld/mysqld.sock`, built in). nginx 1.30.8-8,
  sqlite3 3.54.1-5 and tcc 0.9.28~rc-3 rebuilt with the current C
  library, so their sources are the release's; a server package built
  at an older commit gets that commit's tree beside the build's.
  MariaDB's first start made its TLS key in wolfSSL's 32-bit code
  (minutes in QEMU): 64-bit now in the recipe. MariaDB 12.3.4-5 rebuilt
  from the release commit (an installed -3 or -4 upgrades with its data:
  `run-mariadb-upgrade-test.sh`). Then, from the owner's Docker run: the
  builds follow the C locale (`LC_ALL=C` in `userspace/build.sh` and
  `build-ports.sh`: a glob's order had put the C library's members in
  the builder's locale's order). Since then the C library, the 116 C
  programs, nginx, sqlite3 and TinyCC's library are byte for byte what
  the Docker build from the published sources makes; PHP, TinyCC and
  MariaDB still carry their build paths, the Rust programs too (after
  0.3.0). The server packages built again so: nginx 1.30.8-9, sqlite3
  3.54.1-6, php 8.5.13-11, tcc 0.9.28~rc-4, mariadb 12.3.4-6, jstest
  153.8.0-7 (all from the release commit: no older tree needed now).
  The owner's second Docker run (2026-12-25) gave the same files again,
  and found `runtests` (a script beside the programs) missing from the
  tarball: kept in it now.
- The installer's disk list fits its frame (the owner's laptop: the NVMe
  line and the partitions' types were cut off).
- **The pre-release review** (`~/incoming/REVIEW-0.3.0.md`, 2026-12-24):
  its low item L1 was worse than it said. `channel_read` checked a
  message's size, then took the next message, so two threads reading one
  channel could be given a larger message past their buffers (in their
  own memory: the kernel's was safe). Now one lock (`take_fitting`);
  `threadtest`'s new check failed 3 of 3 without the fix, passes with it.
- **Licences in the system** (the review's M1, the owner's form): every
  component's own licence files in `/usr/share/licenses/NAME`, each app's
  in `/apps/ID/licenses`, each server package's in
  `/opt/share/licenses/PKG`, with COMPONENTS.txt and SOURCES.txt
  (`scripts/licenses.toml`, `make-licenses.sh`; `RELEASES.md`
  "Licences"). The apps (but the browser's 4.1.0-20, not published yet)
  and the server packages (fonts-cjk too) have new versions for it. release.sh refuses to
  build with stale licence files and to publish or promote a build
  without its sources.
  The licence texts are complete (MPL-2.0, LGPL-2.1 and BSL-1.0 copied
  for the 125 entries that had none; ICU's own LICENSE in the browser).
  The wallpapers and the sounds were made for the project with Claude
  (Anthropic's AI). The startup sound is too: `make-system-sounds.py`
  makes it in place of Pixabay's, whose licence forbids passing it on
  by itself.
- **The race search and the compositor review** (the owner's step
  before 0.3.0; `CHECKLIST.md` has each finding). Fixed: a program could
  stop the whole machine by unmapping or protecting a buffer from one
  thread while another passed it to a call (the kernel's copy faulted in
  kernel mode; now the call fails, `arch::usercopy`, every architecture);
  `vmar_protect` from no access back against an unmap left page-table
  entries for pages that could be freed; a thread started twice at once
  kept its process from ever ending; a driver that forked with pages
  pinned for DMA lost them to the child (a fork now copies such a VMO
  at once). Each has a check (`threadtest` 3, `edutest` 1) that failed
  without its fix and passes with it. The compositor
  now tells apps in their sandbox apart (the kernel marks their messages,
  `RX_SENDER_SANDBOXED`): such an app can no longer make itself the
  panel (which closes and hides every window), and gets the clipboard
  and screenshots only while one of its own windows has the focus (or
  just after Print Screen); 8 windows at most (`WINDOWS.md`;
  `run-sandbox-test.sh` checks each).
- `rpg update` warns about a plain `http://` source (M3); labd's log says
  once a run when `api=` is plain `http://` (M4).
- **Drivers' messages stay off the screen** (the owner's laptop install,
  2026-12-24: igc's "no link yet" written over the installer's questions,
  every few seconds with no cable). They are in `dmesg`, `logs -k`,
  `devctl lines` and the debug port as before; `drivers=screen` on the
  kernel command line shows them too (`DRIVERS.md`; the kernel's
  `debuglog_write` option `RX_LOG_WRITE_NO_SCREEN`).

What the 0.3.0 notes must say (besides the above):
- Memory: 1 GB at least, 2 GB recommended (`INSTALL.md`).
- Updates: the repositories' signed indexes carry no expiry date
  (Valid-Until). rpg refuses an index older than the one it has, so an
  update is never rolled back; but someone who can stand between a
  computer and rustux.com (and get past HTTPS) could keep it from seeing
  new ones. Left so on purpose: an expiry date means signing the
  repositories again on a schedule, or every computer's updates stop.
- Drivers' memory access (DMA) is not confined by the IOMMU: a driver
  runs in its own process, but its device can read and write all of
  memory, as drivers inside Linux's kernel can. `iommu=on` on the kernel
  command line (AMD-Vi, Intel VT-d) turns the IOMMU on and confines
  every driver's device to the memory its driver pins (off by default;
  the devices the kernel drives itself, such as USB's xHCI, stay
  untranslated). Tested in QEMU (amd-iommu, intel-iommu), not on real
  hardware.
- On some computers Windows still starts first after installing
  alongside it (the owner's PC and laptop): F12 (the firmware's boot
  menu) picks Rustica, whose menu also starts Windows.
- arm64 and riscv64 are previews: their random numbers are not strong
  enough for keys yet (no `RNDR`/`Zkr`), so `sshd` refuses to run there
  (exit 78, not restarted, no host key made).
- `sshd` is off by default on the Desktop edition, on for the Server.
  Systems installed before 0.2.62 keep their setting (`svc disable sshd`
  turns it off); an older arm64 or riscv64 install starts the refusing
  sshd until its start limit, then shows it failed (`svc disable sshd`).
  A host key made before 0.2.62 on arm64 or riscv64 came from the weak
  source: remove `/etc/ssh/ssh_host_ed25519_key*` there.
- Known rough spots: the app hang after the Image Viewer; the browser's
  Gmail and Drive, and YouTube's freezes and blank search (the PC,
  2026-12-25: GPU support needed, after 0.3.0). MariaDB's error at
  every start is gone (the PC on 0.2.63: three warnings only, as
  below).

## 0.2.62 (2026-12-24: testing at 01:19Z, promoted to stable the same day; handoffs `_step62`, `_step62b`)

Planned as 0.2.62 and 0.2.63 (`docs/design/plan-0.2.62.md`): one build
carries both. Built from main (riscv64-r1 fast-forwarded into it; the
old main tagged `pre-ff-main`).

**The owner's fixes (G1-G6)**
- Browser: the tab's right-click menu (New tab, Close, Mute, Reload,
  Bookmark); a second browser window no longer counted as a crash; the
  Google sign-in's last step kept inside a web app (G5, read from the
  log, to confirm on the PC); Gmail's and Drive's `int64` check
  investigated with evidence (G1: still open).
- Dialogs keep their buttons inside the box; every app's containers
  checked for overflow (`run-ui-overflow-test.sh`).
- MariaDB starts (the missing `conf.d`).

**System**
- Shell built-ins inside pipelines, all parts running at the same time.
- Terminal: double-width characters and font fallbacks (CJK).
- USB hubs: port changes and halted endpoints recovered.
- Scheduled jobs for system units (`man svc`).
- Job control: Ctrl+Z, `jobs`, `fg`, `bg`; SIGSTOP and SIGCONT in the
  kernel.
- Every setting of the clock is logged (once a boot before: a `date -s`
  after timesyncd's had no line).
- `--json` for 18 uutils commands (`ls stat wc du df id whoami uname date
  pwd nproc realpath readlink env printenv md5sum sha256sum cksum`).
- `which`, `file`, `tree`; `date -s` sets the clock, the x86 RTC written.
- Windows have a smallest size the compositor holds
  (`RX_WINDOW_SET_MIN_SIZE`).
- The kernel: `object_get_child` caps a child's rights by the parent
  handle's; `Vmar::stats` made linear (keys no longer lost while
  `sysinfod` reads every process); the boot thread's stack aligned as
  the ABI wants; `kill` reaches processes the caller's job handle
  cannot.

**SSH**
- `sshd` is off by default on the Desktop edition and on for the Server
  (all architectures; `enabled=server`, by `/var/lib/rustica/edition`,
  on the live image by its boot); `svc enable sshd` turns it on.
  Systems installed earlier keep their setting: sshd stays on there
  until `svc disable sshd`.
- On arm64 and riscv64 `sshd` refuses to run, with a message, and makes
  no host key, until the kernel reads the CPU's random generator (`RNDR`,
  `Zkr`): `getrandom` there is too weak for keys. Its unit does not
  restart it (`restart_prevent=78`); older installs' unit does, until its
  start limit. A host key made there by an earlier build came from that
  weak source: remove it.

**Packages**
- Mod packages (`Kind: mod`): themes and wallpapers (`MODS.md`).
- Driver packages (AI9): their own signed repository `download/drivers`,
  `fetch-drivers.sh`, `publish-drivers.sh`, `rpg rollback`, devmgr's
  fallback, FoxDen > Drivers, the `hwdb` package.
- Boot-critical drivers (`Boot: yes`) built into each image as
  `/boot/drivers/NAME`, recorded in BUILDS.txt and releases.json.
- TinyCC as the package `tcc` (C compiled on Rustica).
- Helix (`hx`) with 21 grammars linked in; Terminal's OSC 52 clipboard.
- rpg: Valid-Until and an older Release refused (freshness, from TUF);
  Published dates, FoxDen's "Recently updated"; `rpg newest`, and rpg's
  version order the only one the scripts use (`run-version-order-test.sh`).
- The lab builder accepts only `0.N.N` (or a development build's `0.N`)
  versions and refuses others with a clear error.
- `release.sh` takes each split kernel's system image from the build's
  own output, so a second run at one commit (after a stop) finds it; the
  lab builder's self-test reads only SDK folders, not the tarballs
  beside them.
- `release.sh` refuses, in its first checks (`--dry-run` too), a server
  package already published with other contents; jstest 153.8.0-5 (its
  program rebuilt against the new C library).

**FoxLabs**
- AI0: a function reset (FLR, else D3hot) between drivers; USB devices
  bound by hand (`devctl unbind|bind|restore usb:ID`).
- AI1: the firmware's vendor and SMBIOS names, the compatibility report
  in Settings > About > Hardware and the installer's "This computer".
- AI2: the site suite's pass/fail rules per site.
- AI2b: register dumps (`devctl dump`, `diagreport --registers`),
  `diagcompare`, the persistent crash log (pstore), the nightly site
  suite, network boot of test builds, reports grouped by signature;
  `tools/rx-refcapture.sh` for Linux reference captures.
- AI4: Explain in Settings > About > Hardware and System Monitor; a
  conversation added to a report; the `lab` permission and
  `/svc/lab-app` for apps' questions.
- AI7: a driver's interrupt and DMA counts (`devctl`) and limits in the
  watchdog.
- AI7b: Intel VT-d, the same confinement as AMD-Vi (QEMU).
- Browser (NetSurf engine): downloads paused and resumed, over HTTPS with
  cookies; a pause as a download finishes counts as done
  (Web Browser 4.1.0-19).
- `devctl` shows a driver's program and drivers file whole.

---

## 0.2.61 (2026-12-22): the browser's sites, the look, the apps

One release for groups 2-4 of `docs/design/plan-0.2.58.md` (0.2.59 and
0.2.60 were never built). x86-64, arm64 and riscv64.

- **Browser** (4.1.0-17): files dropped onto a page are uploaded through
  the file portal; IndexedDB on; an ad and tracker blocker (filter
  lists; "allow ads here"); reader view (Ctrl+Alt+R); pictures behind a
  sign-in show after a restart; page errors in the system log and the
  site suite.
- **The look** (`DESIGN.md`): an off-black palette, rounded windows with
  shadows, title bars in the window's colour; tiling made visible
  (Super+T); four workspaces (Super+1-4); the window overview (Super+W);
  a top bar and a dock as an option (Settings > Panel > Style).
- **Apps**: FoxDen's Home as cards (Featured, Updates waiting,
  Categories, All apps); Settings in cards with a narrower sidebar;
  System Monitor 1.1.0 (per-CPU graphs, sortable processes, disks and
  links, through the new `sysinfod`); FoxLabs' coloured outcomes and a
  site's details.
- **Web apps** (`WEBAPPS.md`): `Kind: webapp`, a site in its own window
  with its own icon and sign-in; Guacable, the local marketplace, comes
  with the system.
- An `fsd` watchdog: init logs when the file service is 15 s late.

## 0.2.58 (2026-12-21): the lockup and the desktop

- **The lockup fixed**: `fsd` freed the boot image's top directory twice
  when `/boot` was opened and closed (FoxLabs' reports look there).
  `init` now logs when `fsd` or the device manager ends; a full
  connection table says "Too many open files".
- Text boxes wrap by word; button rows wrap; a window larger than the
  screen is asked to fit; desktop icons' "Open within..." and Compress
  to `.tar.gz` or `.zip`; Ctrl-drag copies, Ctrl+Shift-drag links.
- Browser: the right click reaches the page (`contextmenu`); a restart
  with the browser open brings its tabs back without a crash report.
- Wallpapers: blackFox (the default) and Cosmic; the old one is Fox
  lines. The image's package source is the blackfox suite.

## 0.2.57 (2026-12-21): RISC-V

- **riscv64** (`PORTING.md` R0-R8): the toolchain (ELF to PE32+ by
  `scripts/elf2efi.py`), boot by device tree or ACPI, Sv39 page tables
  with a memory layout per architecture, traps and the timer (Sstc or
  SBI), the PLIC, the other harts through SBI HSM, U-mode with `ecall`,
  devices by interrupt, the desktop, the live image and the installer.
  Tested on QEMU `virt` (`acpi=off`); no board yet.
- The firmware's framebuffer used on aarch64 and riscv64 when there is
  no other graphics device (`src/bootfb.rs`).
- Memory the firmware used only while starting (Boot Services) is
  reclaimed.
- Files: Open with > Choose another app…; Ascending or Descending.
- The desktop no longer flashes before the login or lock screen.
- stdio streams locked per stream (threads no longer mix lines);
  `ps -T` lists threads by name; `ls -l` shows the total.
- Settings > Updates > Sources: Edit (and `rpg source edit`); the stable
  suite renamed redfox to blackfox, sources moved by the update.

## 0.2.55 (2026-12-20): a boot partition

- New installations get a boot partition for the kernels and system
  images; the EFI partition keeps only the boot manager.
  `rustica-migrate-boot` moves an existing installation when its disk
  has free space (nothing resized). Tested from 0.2.54
  (`run-release-migrate-test.sh`).
- The split kernel: `system.img` beside the kernel instead of inside it.
- Browser: YouTube's thumbnails, related videos and comments
  (IntersectionObserver, YT1, 4.1.0-15).
- **arm64 images** (`PORTING.md` A8): installing on aarch64, system
  packages per architecture, `release.sh --arm64`; the first release with
  an arm64 image.
- `release.sh`: image folders per architecture, releases.json for the
  download page, `--test DIR` builds with a throwaway key.
- `fsck.fat -a` repairs what a power cut leaves; FAT cache fixes.

## 0.2.40 to 0.2.54 (2026-12-16 to 18): FoxLabs' driver work, ARM64

- **FoxLabs AI5-AI7b** (`LAB.md`): the driver workspace (projects from a
  template or an existing driver); **the Rustica SDK** (`make-sdk.sh`:
  headers, `libc.a`, `rx-cc`, `rxld.sh`, the Rust target, `rustica-driver`)
  and `rx-checkbin`; **the builder service** (`labbuildd`, rootless Docker,
  no network, QEMU tests of the candidate with `labtest`); hardware tests
  in a Lab session (`devctl try`, rollback, the test manager); **AMD-Vi**
  (each device's DMA confined to what its driver pinned).
- **aarch64** (`PORTING.md` A1-A7): UEFI on QEMU `virt`, ACPI, the GIC
  (v2 and v3), the timer, SMP through PSCI, EL0 programs, the C library,
  the C and Rust programs, device interrupts, faults as signals, the
  desktop, an image (published from 0.2.55).
- **Official, test and custom builds** (`RELEASES.md`): a build signed by
  anyone's own key with its own version suffix (`0.2.52+me.1`).
- Browser B1 and B2 (4.1.0-12 to -14): rich editors, popovers, container
  queries; YouTube's seeks, Google's search box, cookies, reports.

## 0.2.12 to 0.2.39 (2026-12-07 to 11): Servo, video, FoxLabs' first steps

- **Servo** as the browser's engine (W4, `BROWSER.md`; first on the PC
  in 0.2.12): the groundwork it needed (`epoll`, `eventfd`, `mmap` of
  files, `clock_nanosleep`, tokio), software rendering, one process.
  The browser keeps NetSurf as a second engine.
- **Video and audio** (W5): the browser's own media backend (MP4,
  WebM; AV1 by rav1d, H.264 by OpenH264; AAC, MP3, Vorbis, FLAC, PCM,
  Opus) and Media Source Extensions: YouTube plays.
- **JavaScript's JIT and WebAssembly** (W6): SpiderMonkey's baseline and
  Ion; faults delivered to programs as signals for the first time.
- With Servo: WOFF2 web fonts, WebSockets, local storage kept on disk;
  saved passwords (Library > Passwords, not encrypted); sites' storage
  in SQLite; downloads paused and resumed.
- `timesyncd`: the clock from the internet, a hardware clock kept in
  local time noticed (the PC's).
- **SV2b**: copy-on-write `fork`, signals with handlers, masks and
  `alarm`, `exec` in place, descriptors over socketpairs.
- **SV3**: MariaDB 12.3.4 with PHP's mysqli and pdo_mysql.
- **FD8**: FoxDen's sections Apps, Server (nginx, php, sqlite3 and the
  `web-server` bundle: install, start, stop, the firewall) and Drivers;
  `Kind: service` and `driver`, `rpg service`.
- **FoxLabs AI0-AI4** (`_stepLB1` to `_stepLB9`): drivers outside the
  image (`/etc/drivers.d`), `devctl bind|unbind|restore`, `lsusb`;
  `hwinfo` and the hardware database; `diagreport` with redaction and a
  review screen; sending a report (AI8-lite); crash reports; `labd`, the
  AI service (the user's own key, Claude first, consent per kind of
  data, costs); the AI Lab app with read-only tools and Explain buttons.
- AHCI (SATA) driver (LB6).
- Apps that come with the system: Clock, Notes, Screenshot, Log Viewer
  (0.2.29); Music and Archive Manager (0.2.30); Document Viewer (MuPDF),
  Welcome and Help (0.2.31); FTP in `curl`, termscp.
- Per-thread names; the Rumble, Google and YouTube site work recorded in
  `BROWSER.md`.

## 0.2.1 to 0.2.11 (2026-12-03 to 05): numbered builds, the server stack

- **Numbered builds** and the first update on hardware (0.1.9x to 0.2.1
  on the PC); `release.sh` writes the number into `/etc/os-release`.
- **A testing channel** (`_stepCH1`, 2026-12-05): every build to
  testing, `--promote` to stable, Settings > Updates > Get test builds.
- Updates checked once the network is up; install automatically
  (optional).
- **System sounds** (startup, login, logout, shutdown, notification,
  volume; MP3; sound themes as folders).
- Calculator and System Monitor come with the system.
- **SV1**: nginx 1.30.8, PHP 8.5.13 and SQLite as packages.
- **SV2**: `fork` and `execve`; nginx with a worker per processor,
  php-cgi with children.
- **W3**: C++20 (libc++, libc++abi, libunwind; `rx-c++`).
- **The browser's own window** (WF1-WF3, on NetSurf's core): tabs, an
  address bar that searches and suggests, bookmarks with folders and
  import/export, a start page, find, zoom per site, full screen, the
  right-click menu, history, downloads, view source, settings, clearing
  data, a private window, session restore.
- Fixes from the PC (`_stepFX1`): PHP's 502 (FIONREAD), nginx's alerts,
  `$USER`, Terminal's resize, the startup sound; Files' and the desktop's
  right-click menus; the administrator's password for protected folders.

## The 0.1 series (2026-11-02 to 12-02): from a CLI to a desktop

**Phase A, a usable command line** (steps 7-11)
- Arguments and environment (Fuchsia's processargs); the C library;
  stdio as handles to the console.
- `fsd`, the file service (bootfs and tmpfs), file descriptors, pipes on
  kernel sockets, the ELF loader in userspace; the kernel keeps no file
  code.
- Process and system information: `ps`, `kill`, `uptime`, `free`, `date`,
  `uname`, `dmesg`, `reboot`, `poweroff`; time zones; the kernel log.
- A VT100/xterm terminal, keyboard layouts (US, de, uk), raw mode,
  history and Tab completion; **Rust's standard library** (musl target
  linked against the C library); threads, TLS, futexes.
- uutils coreutils (67 commands), `grep`, `find`, `xargs`, `less`, `edit`
  (nano), `tar`, `gzip`, `man`, a shell with a real parser; `runtests`.

**Phase B, a persistent system** (steps 12-17)
- Drivers in userspace for PCI devices: `devmgr`, ECAM, MSI and MSI-X,
  DMA through BTIs and PMTs.
- Disk drivers (virtio-blk, NVMe, USB storage) and GPT; FAT32; ext2 with
  symbolic links, grown into ext4 (extents, journal, checksums).
- Users, permissions, login, `sudo`; system configuration.

**Phase C, an installable server** (steps 18-20)
- Services and logging (`init` units, `logd`).
- `rboot`, the boot manager (dual boot with Windows or Linux).
- `rustica-install`, the installer (menus since `_stepHW5`).

**Phase F, the desktop** (`DESKTOP.md` F1-F16)
- Demand paging; the display service; the input service (USB and PS/2
  mice); the compositor and window protocol; the toolkit `rustica-ui`;
  the session (graphical login, panel, launcher, lock); Terminal, Files,
  Settings, Text Editor, Image Viewer; virtio-gpu.
- The Mint-like desktop (F10-F16): applets on any edge, a menu with
  search, desktop icons and the trash, tiling, drag and drop, the power
  button and screensaver; themes (Rustica, Dracula, Forest, Arctic,
  Sakura, your own), the fox wallpapers, taskbar icons with pinning.
- **BlackFox** (`_stepBF1`, 2026-12-02): the codename, its theme and
  wallpaper the default, the fox in each theme's colours, the boot menu
  and installer in its colours, "Rustica OS" on the console.

**Phase D, the network** (`NETWORK.md` D1-D6)
- virtio-net and `netd` on smoltcp; POSIX sockets, TCP and UDP; DHCP,
  DNS, `curl` over HTTPS (mbedTLS); e1000e, IPv6 with SLAAC; `sshd`, the
  firewall (`fwctl`); Settings > Network, `netcfg`.
- igc (the laptop's Killer E3100, I225/I226) and rtl8125 (the PC's
  RTL8126: works on the PC, 2026-11-26).

**Phase E, packages and updates** (`PACKAGES.md` E1-E6)
- `rpg` and the `.rpg` format, the package database, recovery from a
  power cut; signed repositories (Ed25519, the archive key); the system
  as image packages with the previous one kept bootable; boot counting
  and fallback; publishing on rustux.com; Settings > Updates.

**FoxDen, the app store** (`FOXDEN.md` FD1-FD7)
- App packages in `/apps/ID`, the sandbox (`appctl run`), the apps
  repository with its own key, installing as a user through
  `/svc/packages`, the FoxDen app, updates and permissions, the file
  chooser; outside developers through `gitrustux/foxden-apps` (FD7a);
  apps from outside FoxDen marked and confined (FD7c).

**Phase S, sound**: the HD Audio driver (`hda`), `soundd`, `soundctl`,
`play`, the panel's volume; tested on both machines (0.1.83).

**Phase W, the browser (first part)**: NetSurf with curl and mbedTLS
(W1), as an app with a default-browser setting (W1b), JavaScript with
Duktape and polyfills (W2a), HTTP/2, Brotli, zstd, the clipboard,
uploads, kept cookies (W2b).

**Porting preparation** (2026-11-20): the C library's CPU code per
architecture, the kernel's CPU calls through `arch::cpu`, `build.rs`
refusing new assembly outside `src/arch`, `check-ports.sh`.

**The hardware session** (2026-11-24 onward): the PC boots (framebuffer
above 512 GiB, x2APIC), every xHCI controller driven, the boot steps
shown, fault lines naming the program, the boot menu redesigned, date
and time formats, drivers' output in the kernel log; the laptop's wired
port found faulty (Windows fails the same way).

## Foundations (2026-10-31 to 11-01): the kernel (steps 1-6)

All confirmed on the laptop.
- **Memory**: the kernel's own page tables, the direct map, the kernel in
  the upper half, the PMM from the UEFI map, a DMA allocator.
- **One kernel on the hardware**: PS/2 and USB keyboards (xHCI, hubs, the
  KVM) on the Rustux kernel.
- **Object system calls** (Zircon's): handles and rights, waiting,
  events, timers, channels, VMOs and VMARs, processes, threads, jobs.
- **A driver in userspace**: the PS/2 keyboard driver, restartable.
- **No `static mut`**: global state locked, per-CPU data, the other CPUs
  started.
- **Threads on every CPU**: SMP scheduling, TLB shootdowns, FPU state.

---

## Decisions that still hold

- **A moddable OS** (the owner, 2026-12-02): Rustica ships bare-bones;
  everything visible is replaceable through documented slots, installed
  from FoxDen as mods.
- Editions are profiles on one base (Server, Desktop); live memory boot
  stays supported.
- Filesystems and drivers run in userspace; ext4 as the root (readable by
  Linux); `rboot` instead of GRUB; one tool (`rpg`) and one repository
  for every edition.
- The browser: Servo for today's sites, NetSurf kept; GPU drivers for AMD
  (the PC) and NVIDIA (the laptop) when that work starts.
- FoxLabs: the AI proposes, the user approves tests and anything sent,
  maintainers merge, only Rustux's infrastructure signs; compilers stay
  on the Linux builder until T4.
- Ports: Sv39 on riscv64, a memory layout per architecture; all
  architectures share one number per release.

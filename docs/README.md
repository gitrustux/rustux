# Rustux and Rustica: start here

This is the entry point to the documentation. It is written so that a
person or an AI arriving with no context can find their way, build the
system, and write programs, apps, drivers and services for it. Each section
gives the essentials and names the document with the details. Everything
here describes the system as it is (last brought up to date 2026-12-04);
the plan and its history are in `ROADMAP.md`, `HISTORY.md` and the
project's checklist.

To contribute (and the rule for AI-assisted work): `CONTRIBUTING.md` at
the top of the repository.

## What it is

- **Rustux** is a microkernel in Rust for x86-64 UEFI machines, with
  Zircon's (Fuchsia's) object model: processes hold **handles** to kernel
  objects (channels, sockets, VMOs, VMARs, events, timers, jobs, processes,
  threads, interrupts), each with **rights**. There are no file paths, users
  or drivers in the kernel beyond the minimum: the screen's frame buffer,
  the xHCI USB controller (keyboards, mice, USB storage transport), and the
  calls that hand device memory, interrupts and DMA to userspace drivers.
  The kernel runs on every CPU (SMP), with demand paging and `fork`.
- **Rustica** is the operating system on it (release codename
  **BlackFox**, numbered builds 0.2.N): a C library with a POSIX
  interface, services in userspace (files, devices, network, sound,
  logging, authentication), a shell and the usual commands, a desktop
  (compositor, panel, Files, Terminal, Settings), an app store (**FoxDen**)
  with sandboxed apps, a web browser (NetSurf in a window of Rustica's
  own), and a server stack (nginx, PHP, SQLite). Two editions from one
  base: Rustica Desktop and Rustica Server. It boots live from a USB stick
  (entirely from memory) or installs to a disk beside Windows or Linux,
  through its own boot manager, `rboot`.

`FEATURES.md` sums up what is different from Linux and Windows;
`ARCHITECTURE.md` describes the kernel.

## Repositories

| Repository | What |
|------------|------|
| `gitrustux/rustux` (this one) | the kernel, `rboot`, and all of userspace: the C library, programs, Rust programs, ports, apps, server packages, the build and test scripts, the docs |
| `gitrustux/rustica` | the distribution: images, releases; this repository is its submodule `repo/kernel` |
| `gitrustux/apps` | the command naming and output rules (`CHECKLIST.md` there) |
| `gitrustux/foxden-apps` | apps from outside developers, sent as pull requests, built and checked on GitHub (`FOXDEN.md`, "Outside developers") |

On rustux.com the repositories live under `/var/www/rustux.com/prod`;
releases are built there (`BUILDING.md` at the repository root).

## The layout of this repository

```
src/                 the kernel (Rust): arch/ (amd64; aarch64 and riscv64 started),
                     kobj/ (kernel objects), syscall/, mm/, process/, drivers/ (console,
                     PS/2, USB), acpi/
rboot/               the boot manager (a UEFI program; BOOT.md)
build.rs             embeds userspace/bin, userspace/apps, files/ in the kernel's boot image
files/               the boot image's /etc, /usr/share, ... (copied into / at start)
userspace/
  libc/              the C library (include/, src/; USERSPACE.md); <rustux/*.h> are Rustux's own interfaces
  c-progs/           C programs: one .c file = one program in /bin (init, shell, services, drivers, commands, tests)
  rust/              Rust programs, one Cargo package each (rustica-ui, rustica-window, Files and
                     Settings in rustica-apps, the desktop in rustica-desktop, netd, rpg, sshd, the browser...)
  ports/             third-party C and C++ code built for Rustux (zlib, curl, mbedTLS, FreeType,
                     NetSurf, nginx, PHP, SQLite, libc++...; ports/README.md)
  apps/              FoxDen apps: one folder per app ID (manifest, RPG/control, icon), programs in apps/bin (the browser's fetched: apps/prebuilt)
  server/            server packages (nginx, php, sqlite3): RPG/ and their files
  bin/               the built programs (committed: building the kernel does not need a toolchain for them)
  build.sh, build-rust.sh   the builds of the C and Rust programs
scripts/             tests (run-*-test.sh), packaging, publishing, release.sh
docs/                these documents
```

## Building

Needs: Rust nightly-2026-01-03, pinned in `rust-toolchain.toml` (rustup
installs it with `rust-src` and the UEFI targets; another toolchain with
`rust-src` also works, the build uses `RUSTC_BOOTSTRAP=1` for
`-Zbuild-std`), gcc and binutils for x86-64,
python3; for tests QEMU, OVMF, mtools.

```sh
# The kernel with everything in userspace/bin and userspace/apps embedded
cargo build --release --bin rustux --features uefi_kernel --target x86_64-unknown-uefi
#   -> target/x86_64-unknown-uefi/release/rustux.efi
cd rboot && cargo build --release --target x86_64-unknown-uefi   # the boot manager

# After changing userspace (the binaries are committed, so only what changed)
userspace/build.sh                       # the C library and every C program (SKIP_TESTS=1: no QEMU run)
userspace/build-rust.sh [PACKAGE...]     # Rust programs (all, or those packages)
bash userspace/ports/build-ports.sh [PORT...]   # ports (netsurf also builds the browser)

./build-live-image.sh                    # a live USB image (releases use scripts/release.sh)
```

Rebuild the kernel after any userspace change: it embeds the binaries.
Details: `TESTS.md` (building and running in QEMU), `RUST.md` (how Rust's
std runs on the C library), `CXX.md` (C++ with libc++), `PORTING.md`
(other architectures), `ports/README.md` (third-party code).

## Writing programs

### C

Put `NAME.c` in `userspace/c-progs/`; `build.sh` makes `/bin/NAME` of it.
Plain POSIX C works: stdio, files and directories, `fork`/`exec`,
`posix_spawn`, pipes, `poll`, threads, sockets (TCP, UDP, IPv4 and IPv6),
DNS, time zones, termios, `mmap` (`USERSPACE.md` lists what is there and
what is not: no signals but `SIGCHLD`, no shared libraries, no `epoll`).
Rustux's own interfaces are in `<rustux/...>`: `syscalls.h` (every kernel
call), `process.h` (spawning with handles), `service.h` (`/svc/NAME`
services), `window.h` (the compositor), `sound.h`, `portal.h` (an app's
file chooser), `device.h` and `driver.h` (drivers), `block.h`, `auth.h`.
For ports with build systems of their own, `userspace/ports/tools/rx-cc`
(and `rx-c++`, `rx-clang`) compile for Rustux.

### Rust

A new Cargo package in `userspace/rust/` (binary named like the package,
or listed in a `rustux-bins` file). `std` works (files, threads,
processes, `std::net`); programs are static musl-target binaries linked
against Rustux's C library (`RUST.md`). Crates that issue Linux system
calls directly do not work; `rustix` is built in its libc mode.

### Desktop programs and the look

GUI programs use **rustica-ui** (immediate-mode widgets drawn with
tiny-skia: buttons, text fields, lists, tables, tabs, menus, dialogs,
scroll areas) on **rustica-window** (the compositor's window protocol).
A window is one call:

```rust
rustica_ui::run("Hello", 360, 160, None, |ui, ctl| {
    ui.label("Hello");
    if ui.button("Quit") { ctl.quit = true; }
}).unwrap();
```

The theme (colours, fonts, scale) comes from the desktop and changes live;
use the theme's colours, never fixed ones, so every theme and mod works.
`GUI.md` (the toolkit), `WINDOWS.md` (the protocol: windows, the clipboard,
drag and drop, cursors, notifications), `SESSION.md` (the panel, menu,
desktop icons, themes and wallpapers), `APPS.md` (Terminal, Files,
Settings and the others as examples).

## Writing an app for FoxDen

An app is a sandboxed package, kept apart from the system (`FOXDEN.md`):

1. Its ID in reverse DNS (`org.example.notes`), a folder
   `userspace/apps/ID/` (or your own repository) with:
   - `manifest`: `Id`, `Name`, `Summary`, `Exec: bin/notes`, `Icon`,
     `Categories`, `Types` (file extensions it opens), `Permissions`,
     `Screenshots`, `Platform: 1`;
   - `RPG/control`: `Package: ID`, `Version`, `Architecture: x86_64`,
     `Kind: app`, `Maintainer`, `License`, `Description`;
   - its program in `bin/`, its icon, its resources.
2. `rpg build DIR` makes the `.rpg`; it refuses scripts, files outside
   the app's folder, set-user bits, dependencies and unknown permissions.
3. It runs with `appctl run ID` in a sandbox: its own folder read-only,
   its data in `~/.local/share/apps/ID`, `~/.config/apps/ID`,
   `~/.cache/apps/ID` (`XDG_*` point there), and only what its
   permissions give: `network`, `files:documents` (pictures, music,
   videos, downloads), `files:home`, `removable`, `audio`, `system`.
4. Without a `files:` permission it still reads and writes the files the
   user picks, through the **portal** (`<rustux/portal.h>`: `rx_portal_open`,
   `rx_portal_save`), and can ask to open a file with its app, show it in
   Files, open Settings > Default apps, or start another window of itself
   (`rx_portal_launch`, `reveal`, `settings`, `again`).
5. Rustica's own apps are published to the apps repository
   (`scripts/build-apps.sh`, `scripts/publish-apps.sh`); outside developers
   send theirs to `gitrustux/foxden-apps` (`FOXDEN.md`). For testing,
   developer mode runs an app from a folder: `appctl run --dir DIR`.

The app guide for writing a good app (interface rules, permissions,
updates) is `APPS-GUIDE.md` in the project's documents; the apps that come
with the system (`userspace/apps/preinstalled`) are worked examples.

## Writing a driver

Drivers are ordinary userspace programs, started by **devmgr**, one
process per device, each with access to its own device and nothing else
(`DRIVERS.md`):

1. A C program in `userspace/c-progs/` using `<rustux/driver.h>`: the
   device channel gives its PCI configuration space, BARs as VMOs (mapped
   uncached), an MSI or MSI-X interrupt object, a BTI for DMA (pinned
   buffers with device addresses), bus mastering. USB devices go through
   the kernel's `usb_*` calls (mass storage is the example).
2. A line in `files/etc/drivers` matching it by `vendor:device` or class;
   devmgr starts it, restarts it if it ends (gives up after 5 quick
   failures), and turns off its DMA and interrupts meanwhile.
3. It serves what the system expects: a block device (`<rustux/blockdev.h>`:
   partitions come for free), a network interface to `netd`
   (`NETWORK.md`; `e1000e`, `igc`, `rtl8125`, `virtio-net` are examples),
   sound to `soundd` (`SOUND.md`; `hda`).
4. Its output goes to the kernel log (`dmesg`, `logs -k`); add a watchdog
   and state logging from the start, as `rtl8125` has: most hardware can
   only be tested on the hardware. Linux's drivers are the reference for
   register values only (Linux is GPL-2, Rustux MIT).

Drivers ship in the system image today; drivers as packages of their own
are planned (FoxDen's Drivers section).

## Writing a service

A service is a program run by init's service manager from a unit file,
`/etc/svc/NAME.svc` (or `/usr/lib/svc/` in the image): `exec=`, `user=`,
`type=`, `restart=`, `needs=`, `after=`, `ready=/svc/NAME`, `env=`
(`SERVICES.md`). It may publish `/svc/NAME` (`rx_service_publish`) for
clients to connect to over channels, with the caller's credentials on
every message. Its output goes to the system log (`logs -u NAME`). Manage
with `svc start|stop|restart|enable|status NAME`.

## Packages and updates

Everything is a `.rpg` package (`PACKAGES.md`): the system image itself
(`rustica-system-VERSION`, two kept, a failed boot falls back), the
editions, server packages (`Kind` unset: installed to `/opt`, `/etc`,
with scripts), apps (`Kind: app`). One tool, `rpg` (`update`, `upgrade`,
`install`, `remove`, `list`, `search`, `build`, `index`); signed
repositories (Ed25519): the system at `https://rustux.com/download/rustica`,
apps at `https://rustux.com/download/apps` with a key of their own.
Desktop updates go through the installer service (`/svc/packages`).

## Testing

`scripts/run-*-test.sh` boot QEMU with the built kernel and check by
logs, screenshots and sound recordings: commands (`run-command-tests.sh`,
which also runs `runtests` inside), filesystems, users, services, boot,
install, network, display, input, windows, desktop, apps, FoxDen, the
browser, sound, server, and more. `TESTS.md` describes each, and how to
debug (QEMU's monitor, the debug console, `dmesg`). A change is tested by
the tests that touch it before it is handed off.

## How changes reach the server

There is no GitHub access from development machines. Changes travel as
**handoffs**: git bundles with an `apply.sh` in `prod/_stepNAME/` on
rustux.com, which checks the repositories, fast-forwards them, builds,
pushes to GitHub and publishes the apps. Then `scripts/release.sh` builds
the numbered system release, publishes its packages and the live image
(`BUILDING.md`). Private keys stay outside the web root and git
(`/root/keys/`).

## Rules for contributors

- The docs use plain words and say what is, not what was planned; when
  code changes, its document changes in the same commit.
- Everything visible must stay replaceable through documented interfaces
  (themes, icons, sounds, applets, shells): Rustica is meant to be modded
  (the checklist's "vision" and phase M).
- Licences: the kernel and Rustica's own code are MIT; ports keep theirs
  (`ports/README.md`); the browser is GPL 2 as NetSurf.
- Commands follow the naming and output rules of `gitrustux/apps`
  (`--json` where it makes sense, `--help` always).

## The documents

| Area | Documents |
|------|-----------|
| Kernel | `ARCHITECTURE.md`, `OBJECTS.md`, `SYSCALL.md`, `CONCURRENCY.md`, `PORTING.md`, `design/` (original design notes) |
| Userspace base | `USERSPACE.md` (C library, processes, shell), `RUST.md`, `CXX.md`, `COMMANDS.md`, `FS.md` (filesystems, fsd, ext4, FAT), `USERS.md`, `SERVICES.md` |
| Booting and installing | `BOOT.md` (rboot, efibootmgr, bootctl), `INSTALL.md` |
| Hardware | `DRIVERS.md`, `LABS.md` (FoxLabs' plan, AI0-AI11) and `LAB.md` (what is built), `DISPLAY.md`, `INPUT.md`, `SOUND.md`, `NETWORK.md`, `usb-keyboard.md` |
| Desktop | `WINDOWS.md`, `GUI.md`, `SESSION.md`, `APPS.md` |
| Apps and packages | `PACKAGES.md`, `FOXDEN.md`, `BROWSER.md` |
| Server | `SERVER.md` (nginx, PHP, SQLite) |
| Process | `CHECKLIST.md` (what is left), `INFO.md` (what is done, as release notes), `TESTS.md`, `RELEASES.md`, `ROADMAP.md`, `HISTORY.md`, `FEATURES.md` |

## License

MIT; see `LICENSE`. Ported code keeps its own licence.

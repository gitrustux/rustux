# Rustux

A capability-based microkernel written in Rust, booting directly from UEFI on x86_64.

Rustux is the kernel of **Rustica OS**. The full OS (live USB image, shell, apps, GUI plans) is in [gitrustux/rustica](https://github.com/gitrustux/rustica), which includes this repository as a submodule at `repo/kernel`.

Contributing (AI-assisted work welcome, said in each commit): [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Status

**Boots to an interactive shell in QEMU and on the test laptop.** Checklist steps 1-14 are done (phase A: a usable command line; userspace PCI drivers; disk drivers: virtio-blk, NVMe read-only, USB storage; GPT partitions; FAT12/16/32 with `mount`, `mkfs.fat`, `fsck.fat` and the EFI partition at `/boot/efi`); step 15 (ext2 read and write, symbolic and hard links, the root filesystem on a disk with `root=` on the kernel command line, `mkfs.ext2`, `fsck.ext2`) passes on QEMU; step 16 (ext4 read and write with its journal, metadata checksums, extents, flexible groups; `mkfs.ext4`, `fsck.ext4`, `tune2fs -l`; the root on ext4; a power-loss test) passes on QEMU; step 17 (users and groups with permissions enforced by every filesystem server, `login`, `su`, `sudo`, `passwd`, `useradd` and friends, `timedatectl`, `localectl`, power-off through init; [`docs/USERS.md`](docs/USERS.md)) passes on QEMU; step 18 (init as a service manager with units in `/etc/svc`, `svc`/`systemctl`, the system log `logd` with `logs`/`journalctl` and `logger`, the rescue target; [`docs/SERVICES.md`](docs/SERVICES.md)) passes on QEMU; step 19 (the boot manager `rboot` with recovery and live entries, Windows and Linux found on the disks, UEFI variables from the kernel, `efibootmgr`, `bootctl`; [`docs/BOOT.md`](docs/BOOT.md)) passes on QEMU; step 20 (the installer `rustica-install`: erase, alongside, replace or manual, every change shown first, rboot and a firmware entry, the NVMe disk write-locked until the installer's confirmed choice; [`docs/INSTALL.md`](docs/INSTALL.md)) passes on QEMU. Desktop plan step F1 (demand paging: pages committed on first touch, guard pages under thread stacks, out-of-memory kills only the process that touches too much) passes on QEMU; step F2 (the display service on the UEFI framebuffer: one program at a time draws into a back buffer and presents damaged rectangles, Ctrl+Alt+F1/F7 between the text console and graphics, `fbtest`, `screenshot`; [`docs/DISPLAY.md`](docs/DISPLAY.md)) passes on QEMU; step F3 (the input service `inputd`: USB and PS/2 mice and tablets, the keyboard layout shared by the console and graphics, one consumer with the focus, `evtest`; [`docs/INPUT.md`](docs/INPUT.md)) passes on QEMU. Step F4 (the compositor: windows from separate processes, moved and resized with the mouse, focus, Alt+Tab, the clipboard; `<rustux/window.h>`, libwindow and the `rustica-window` crate; [`docs/WINDOWS.md`](docs/WINDOWS.md)) passes on QEMU. Step F5 (the toolkit rustica-ui: anti-aliased Inter text, tiny-skia drawing, PNG and JPEG, widgets with keyboard navigation, the `uidemo` demo; [`docs/GUI.md`](docs/GUI.md)) passes on QEMU. Step F6 (the desktop session: boot to a graphical login, a panel with the launcher, window list, clock, lock and log out, notifications, the wallpaper; [`docs/SESSION.md`](docs/SESSION.md)) passes on QEMU. Step F7 (the applications: pseudo-terminals with the line discipline shared with the console, Terminal with tabs, Files with the trash and USB sticks, Settings for the display, keyboard, mouse, time, users and disks, a Text Editor and an Image Viewer; [`docs/APPS.md`](docs/APPS.md)) passes on QEMU. Step F8 (the virtio-gpu driver for QEMU, KVM and Proxmox: the desktop follows the host window's size, the host draws the cursor, several heads make one screen, the text console redirected into the driver's memory; GOP still serves when virtio-gpu is absent; [`docs/DISPLAY.md`](docs/DISPLAY.md)) passes on QEMU. Network step D1 (the virtio-net driver, the network service netd on smoltcp with interfaces named in PCI order, static addresses from `/etc/network.conf`, `ip` and `ping`; [`docs/NETWORK.md`](docs/NETWORK.md)) passes on QEMU. Network step D2 (POSIX sockets in the C library over netd, TCP and UDP with flow control through kernel sockets, Rust's `std::net` unchanged, `nc` and `ss`) passes on QEMU. Network step D3 (DHCP, the C library's DNS resolver, `host`, `curl` over HTTPS with rustls) passes on QEMU. Network step D4 (the e1000e driver for Intel cards, several interfaces, IPv6 with SLAAC, `ping -6`, IPv6 sockets) passes on QEMU; the laptop's I219 is untested. Network step D5 (an SSH server on the sunset crate, with passwords and keys, sessions on pseudo-terminals; the firewall in netd and `fwctl`) passes on QEMU. Network step D6 (the panel's network status, Settings > Network for DHCP, fixed addresses and DNS servers, `netcfg` applying `/etc/network.conf` without a restart) passes on QEMU. Package step E1 (`rpg`, Rustica's one package tool: the `.rpg` format, `rpg build`, installing, upgrading and removing package files with configuration files kept, the package database, recovery from a power cut with `rpg fix`; [`docs/PACKAGES.md`](docs/PACKAGES.md)) passes on QEMU. Package step E2 (signed repositories: `rpg update` checks each source's Ed25519 signature and the indexes' hashes, `rpg install NAME` and `rpg upgrade` with dependencies, holds and autoremove, `rpg index` for publishing) passes on QEMU. Package step E3 (the system as packages, image-based: each system image, the kernel with its read-only `/bin` and `/usr`, is a package installed beside the previous one, `rpg boot update` writes rboot's entries, the server and desktop editions; the installer installs them, so `rpg upgrade` brings new images) passes on QEMU. Package step E4 (a new image gets three tries: rboot counts them, the system marks a boot that gets up as good, a kernel panic restarts with `panic=10`, and an image that runs out of tries gives way to the previous one; `rpg boot status`; two images kept; switching editions with `rpg install`) passes on QEMU. Package step E5 (`docs/RELEASES.md`: the repository at https://rustux.com/download/rustica built, signed and checked by `scripts/publish-repo.sh`, which the handoffs run) passes its test on the host. Package step E6 (updates on the desktop: the installer service `/svc/packages` with a daily check, `updates`, the panel's "Updates (N)" and Settings > Updates; units that come with the image in `/usr/lib/svc`) passes on QEMU. FoxDen step FD1 (`docs/FOXDEN.md`: app packages, `Kind: app`, each app in `/apps/ID` alone with its manifest, refused if it reaches outside; `rpg list --apps`; Applications lists and starts them) passes on QEMU. FoxDen step FD2 (the app sandbox: `appctl run ID` gives an app a root of its own, an fsd view with its folder, its data and what its permissions allow, in a job whose policy refuses the calls that reach the system without a handle; the user narrows permissions in `~/.config/apps/permissions`) passes on QEMU. FoxDen step FD3 (the apps repository at https://rustux.com/download/apps, by platform level and signed with an apps key of its own that rpg trusts for apps only; `rpg search`, `install`, `upgrade` and `remove` for apps by their ID; the Calculator and the System Monitor; `scripts/publish-apps.sh`) passes on QEMU. FoxDen step FD4 (installing as a user: rpg asks the installer service when not root, which lets anyone install, upgrade and remove apps from app sources and asks an administrator's password for system packages, package files, apps with `files:home` or `system`, and `--purge`) passes on QEMU. FoxDen step FD5 (the FoxDen app: Home, Categories, Search, an app's page with its icon, screenshots and permissions in plain words, Install, Open, Remove, Installed with changeable permissions, Updates; an administrator's password asked in its own sheet; in Applications and on the panel) passes on QEMU. FoxDen step FD6 (app updates in the background, a new version asking for more waiting for the user; Settings > Apps; the file chooser: a sandboxed app opens and saves the files the user picks, through appctl, with `<rustux/portal.h>`) passes on QEMU. See [`docs/ROADMAP.md`](docs/ROADMAP.md) and the checklist in the Rustux project.

| Area | State |
|------|-------|
| UEFI boot | Kernel is a standalone UEFI application (`BOOTX64.EFI`), no separate bootloader |
| Interrupts | GDT/IDT, Local APIC + IOAPIC (discovered via ACPI MADT), timer |
| Memory | Kernel-owned page tables; all physical memory mapped in the upper half (`0xffff_8000_0000_0000`); each process has a private lower half; kernel heap |
| Processes | ELF loading, process table (256 slots), kernel-stack switching on yield, exit and timer (user mode only), `int 0x80` syscalls; faults kill only the offending process |
| Objects | Handles, channels, events, VMOs, timers, jobs (Zircon-style capabilities) |
| Filesystem | VFS + embedded ramdisk |
| Drivers | 16550 UART, PS/2 keyboard, framebuffer console (ANSI colours, Dracula theme) |
| Other architectures | ARM64 (GIC) and RISC-V (PLIC) code present; build targets x86_64 only |

**Boot flow:**
```
UEFI Firmware → BOOTX64.EFI (rustux.efi) → Kernel → Init (PID 1) → Shell (PID 2)
```

### Known Issues

- **USB is keyboards only** (xHCI, USB 2.0 hubs, HID boot keyboards; polled). Root-port hot-plug works (KVM switching); a device unplugged from a hub's own port is not noticed, and a keyboard endpoint that halts is not recovered. See `src/drivers/usb/`.

- **No `wait`.** The shell starts a program and immediately shows its prompt, so program output can appear after the next prompt.
- **Boot services memory is not reclaimed.** The PMM uses only the free (`EfiConventionalMemory`) regions of the UEFI memory map; memory the firmware used during boot (`EfiBootServicesCode/Data`) stays unused.
- **Local APIC register struct** in `src/arch/amd64/apic.rs` does not match the Intel layout (the EOI and TPR writes the kernel uses are correct). See [`docs/README.md`](docs/README.md#known-issues).

## Building

### Prerequisites

```bash
# rust-toolchain.toml pins nightly-2026-01-03 (the kernel uses
# #![feature(abi_x86_interrupt)]); rustup installs it with its targets
apt install dosfstools mtools qemu-system-x86 ovmf
apt install gcc-x86-64-linux-gnu          # for the C userspace programs
```

### Build

```bash
# Kernel + bootable disk image (rustux.img)
./build.sh

# Kernel only
cargo build --release --bin rustux --features uefi_kernel --target x86_64-unknown-uefi
# → target/x86_64-unknown-uefi/release/rustux.efi
```

The `uefi_kernel` feature is required. A plain `cargo build` builds only the library.

### Run in QEMU

```bash
./test-qemu.sh        # builds rustux.img, boots it, checks for timer ticks
cat /tmp/rustux-qemu-debug.log
```

### Live USB image

```bash
./build-live-image.sh
```

Writing and booting the image is covered in the [Rustica README](https://github.com/gitrustux/rustica#quick-start).

## Documentation

| File | Contents |
|------|----------|
| [`docs/README.md`](docs/README.md) | Repository layout, component status, file reference |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Kernel architecture |
| [`docs/OBJECTS.md`](docs/OBJECTS.md) | Kernel objects |
| [`docs/SYSCALL.md`](docs/SYSCALL.md) | System calls |
| [`docs/USERSPACE.md`](docs/USERSPACE.md) | Userspace: C library, programs, shell |
| [`docs/FS.md`](docs/FS.md) | Filesystem service, protocol and boot image |
| [`docs/RUST.md`](docs/RUST.md) | Rust programs (std on Rustux) |
| [`docs/COMMANDS.md`](docs/COMMANDS.md) | The commands: where each comes from, differences from GNU |
| [`docs/DRIVERS.md`](docs/DRIVERS.md) | Drivers in userspace: devmgr, PCI, DMA, interrupts, block devices |
| [`docs/TESTS.md`](docs/TESTS.md) | Build, QEMU testing and debugging |
| [`docs/ROADMAP.md`](docs/ROADMAP.md) | Architecture checklist |
| [`docs/HISTORY.md`](docs/HISTORY.md) | Project history and decisions |
| [`docs/usb-keyboard.md`](docs/usb-keyboard.md) | USB keyboard status and debugging history |
| [`docs/design/`](docs/design/) | Design documents: capabilities, scheduler and IPC, syscall ABI, HAL traits |

## Related Repositories

- [gitrustux/rustica](https://github.com/gitrustux/rustica) – Rustica OS distribution
- [gitrustux/apps](https://github.com/gitrustux/apps) – userspace applications
- [gitrustux/loader](https://github.com/gitrustux/loader) – legacy UEFI kernel and USB/xHCI work

## License

MIT – see [LICENSE](LICENSE).

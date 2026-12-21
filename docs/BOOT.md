# Booting: rboot, the firmware's entries (step 19)

**rboot** is Rustica's boot manager: a UEFI application on an EFI system
partition (ESP) that shows a menu of what can be started (Rustica, its
recovery and live variants, Windows, Linux, the firmware setup), counts
down to the default, and starts the chosen one with its command line. It
is modelled on systemd-boot: the same entry files, the same `loader.conf`
keys, the same EFI variables, so `bootctl` works with it. The running
system changes the firmware's boot entries with `efibootmgr`.

Code: `rboot/` (its own crate: `cd rboot && cargo build --release --target
x86_64-unknown-uefi`; `build.sh` builds it), the kernel's side in
`src/efi.rs` (runtime services) and `src/main.rs` (`quiet`, `bootfs=`),
`userspace/c-progs/efibootmgr.c`, `bootctl.c`, `efivar.h`.

## The boot partition (the standard layout from 2026-12)

The kernel and the system image live on a Rustica partition of their own,
not on the EFI system partition (ESP), so the ESP stays small and Windows'
100 MiB one is never too small or written to. The same on x86-64 and
aarch64.

| Partition | GPT type | Size | Holds |
|---|---|---|---|
| ESP | EFI System, FAT32 | 256 MiB (erase); 100-256 MiB of Rustica's own beside Windows | `\EFI\Rustica\rboot.efi`, the firmware's fallback program when there is none, `\loader\loader.conf` |
| Rustica boot | XBOOTLDR (`BC13C2FF-59E6-4262-A352-B275FD6F7172`), FAT32 | 2 GiB | kernels `\EFI\Rustica\rustux-V.efi`, system images `\EFI\Rustica\system-V.img`, the entries `\loader\entries\*.conf` (boot counting as before), `\rustica\staging` |
| Rustica root | Linux filesystem, ext4 | the rest | as before |

Why FAT32 for the boot partition, not the ext4 root: every UEFI firmware
reads FAT itself, so rboot needs no filesystem driver of its own on any
architecture; and a boot loader that read ext4 without replaying its
journal could see stale files after a power cut, exactly when the fallback
must work. It is systemd-boot's layout (the Boot Loader Specification's
XBOOTLDR), which rboot follows.

**The kernel and its image.** A kernel built with the `split_image`
feature carries no system image (about 0.5 MB instead of 100-170 MB);
build.rs writes the image beside it as `system.img`. The kernel reads
`bootfs=PATH` through the firmware from the volume it was loaded from
(`src/bootfs.rs`): the boot partition. The default build still carries the
image (QEMU tests start kernels directly).

**Finding the boot partition.** rboot reads the GPT of the disk it was
started from and takes the XBOOTLDR partition there; `loader.conf`'s
`rustica-boot PARTUUID` (written by the installer) names it when there
could be doubt (two disks, two installations). It reads entries from both
the ESP and the boot partition, so the old layout keeps booting.

**Beside Windows.** Rustica makes an ESP of its own in the free space
(100-256 MiB) and registers rboot there with a firmware boot entry;
Windows' ESP is only read (rboot finds `bootmgfw.efi` on every ESP). For
firmware that boots only from the first ESP, the installer offers, with
explicit consent, to copy rboot (about 100 KB) to Windows' ESP.

**Upgrades and power cuts.** A new kernel and image are written under new
names, synced and checked against their hashes before the entry that
names them is written (a temporary file, then a rename). The previous
image and entry stay until the new one has started and been blessed;
rboot skips an entry whose files are missing. So a cut leaves either the
old entry or a new one whose files are whole, and boot counting falls
back from a new image that does not start. FAT has no journal: entries
are small separate files, old ones kept, and Rustica checks the boot
partition at startup (B6, 2026-12-18: its `/etc/fstab` line has pass 2, so
`mount -a` runs `fsck.fat -a` on it first; lost clusters and files whose
size and chain disagree are repaired, anything else leaves it mounted
read-only, FS.md "Mounts"). rpg writes an image's two files in the boot
partition's staging folder, `\rustica\staging\NAME.rpg-tmp`, reads them
back there, then renames them into `\EFI\Rustica`: a half-written file is
never where rboot and the kernel look, and what a cut leaves is in one
place (`rpg fix` and every rpg command that changes the system remove it
when no operation is in progress).

**Three kinds of installation.** New installations use this layout; an
installation of the old layout (kernels on the ESP) is migrated in place
when its disk has room for the boot partition (`rustica-migrate-boot`,
which changes nothing without the user's yes, verifies every copy before
switching, and keeps the old files until the new layout has started:
"Migrating" below); one that cannot be migrated keeps the old layout and
its updates, as below.

rboot first asks the firmware to connect every device (firmware that boots
fast connects only the disk it starts from), so Windows or the boot
partition on another disk is found; an entry whose program is missing on
its partition is left out of the menu.

**Packages.** A system image package holds the kernel and its image,
`/boot/efi/EFI/Rustica/rustux-V.efi` and `system-V.img`: the same paths for
both layouts. `rpg` puts those two files on the boot partition when one is
mounted at `/boot/rustica` (fsd serves the system image itself at `/boot`,
so the usual `/boot` is taken) and writes the entries there; `loader.conf`
(the default, `rustica-boot`) stays on the ESP. An older `rpg` on the old
layout installs the same packages on the ESP. The kernel finds its image by
its own file name (`rustux-V.efi` loads `system-V.img` beside it), so no
entry needs `bootfs=`. `rpg` reads an image's files back and checks their
hashes before anything switches to them.

Done so far: the split kernel and its image on both architectures; rboot's
side (the boot partition found by `rustica-boot` or by type on its disk,
entries from both, Windows on any disk); the packages and `rpg`; the
installer (2026-12-18: erase, replace, alongside Windows with Rustica's
own ESP, manual; `bootctl` reads entries from both partitions; the install
test passes on x86-64); B6 (2026-12-18): `release.sh` builds the split
kernel for the packages and the live image (and the full one for FoxLabs'
SDK, whose QEMU starts a kernel directly), `build-live-image.sh` puts its
`system.img` beside it, the startup check and the staging folder described
above; B5 (2026-12-18): `rustica-migrate-boot`, below.

## Migrating an installation of the old layout (B5)

`rustica-migrate-boot` (man page `rustica-migrate-boot`) moves an
installation whose kernels are on the ESP to a boot partition of its own,
in place, when its disk has free space outside its partitions. It resizes
nothing: an installation whose root fills the disk (most of them) keeps
the old layout, which keeps getting updates, and the command says so
(how much free space there is, how much a boot partition needs) and
changes nothing.

- **Detect.** `rustica-migrate-boot status` (and `rpg boot status` on the
  old layout) says which layout this is and whether it can move. Needed:
  rboot on the ESP that knows `rustica-boot` (an older one: `rpg upgrade`
  first), a GPT with a free entry and no XBOOTLDR partition yet, not a live
  session, rpg not working (its lock).
- **Space.** The image files on the ESP, twice the largest (an upgrade
  writes the new image before the oldest goes) and 32 MiB, at least 512
  MiB; the partition is the installer's size (2 GiB on a disk of 16 GiB or
  more, else 1 GiB) when the free space allows, else what is free.
- **Ask.** Nothing is written without a yes (`[y/N]`, or `--yes`).
- **Copy and verify.** A new XBOOTLDR partition "Rustica boot" in the
  largest free region (1 MiB aligned), FAT32; each kernel and image is
  copied through `\rustica\staging`, synced, read back and compared byte
  for byte, then renamed into `\EFI\Rustica`.
- **Switch.** On the ESP an entry `rustica-oldlayout` ("Rustica (old
  layout, before the boot partition)", sort key 10) for the image running
  now; on the boot partition the ESP's Rustica entries, the newest image's
  counted (`ID+3.conf`: three tries); `loader.conf` gets `rustica-boot
  PARTUUID=`; `/etc/fstab` the boot partition's line (pass 2). rboot
  prefers the boot partition's entries over the ESP's of the same id.
- **Keep the old files.** The old kernels and entries stay on the ESP until
  a start from the boot partition is blessed (`bootctl bless`, the
  boot-complete unit, runs `rustica-migrate-boot --blessed`); then they go.
- **Roll back.** Every step is recorded first in
  `/var/lib/rustica/migrate-boot` (on the root, which has a journal). The
  `migrate-boot` unit (`--at-startup`, after the mounts) undoes a
  migration that a power cut or an error interrupted before the switch
  was complete (the fstab line, `rustica-boot`, the fallback entry, the
  partition, found by its GUID, go), and one whose boot partition image
  failed its three tries (rboot then starts `rustica-oldlayout`, the
  fallback, sorted before the other entries); a cut during the finish or
  an undo is finished at the next start. rpg changes nothing while the
  state file is there. The log: `/var/log/migrate-boot.log`.

Tested by `run-install-test.sh` parts F (a cut while copying, undone; the
migration; the new layout starts and the ESP is cleaned; an upgrade
there), G (the boot partition's image fails: the fallback and the undo) and
H (a disk without free space: nothing changes).

## The ESP (the old layout)

```
\EFI\BOOT\BOOTX64.EFI          rboot (what the firmware starts from a stick)
\EFI\Rustica\rboot.efi         rboot (what a firmware entry names)
\EFI\Rustica\rustux.efi        the kernel (with its boot image built in)
\EFI\Rustica\rustux-V.efi      on an installed system: each system image
                               (package step E3: rpg installs them)
\rustica\packages\             on the live medium: the system's packages
\loader\loader.conf            the menu's settings
\loader\entries\*.conf         one file per entry
```

`build-live-image.sh` lays the stick out this way (`RBOOT=0`: the kernel as
`BOOTX64.EFI`, as before step 19), with two entries (step 20): "Try Rustica
Server" with no options (the kernel then still reads
`\EFI\BOOT\cmdline.txt` when there is one) and "Install Rustica"
(`installer`: INSTALL.md), and a third (desktop step F6): "Try Rustica
(desktop)" (`desktop`: the graphical target, `SESSION.md`). rboot adds no
recovery entry for an entry whose options say `installer` or `desktop`. An installed system's ESP is laid out the same
way by `rustica-install`, with the kernel as versioned images that `rpg`
installs (package step E3, `PACKAGES.md`): `rpg boot update` writes
`rustica.conf` for the newest, `rustica-desktop.conf` for the desktop
edition, and `rustica-VERSION.conf` ("Rustica VERSION (previous)") for
each older one, and sets `default` in `loader.conf`.

### loader.conf

| Key | Meaning |
|-----|---------|
| `default ID` | the entry to start (`*` at the end matches any rest: `rustica*`) |
| `timeout N` | seconds to wait (default 5); `0` starts at once unless a key is held; `menu-force` waits forever |
| `editor no` | no `e` (editing the command line) |
| `auto-entries no` | no Windows or Linux entries found on the disks |
| `auto-firmware no` | no "Firmware setup" entry |

### Entries

`\loader\entries\ID.conf`; ID is the file's name without `.conf`:

```
title   Rustica
efi     /EFI/Rustica/rustux.efi
options root=UUID=... quiet
bootfs  /EFI/Rustica/bootfs.img   (optional: a boot image from a file)
sort-key 1                         (optional: the order; then the id)
```

**Boot counting** (package step E4, `PACKAGES.md`), as systemd-boot's:
`ID+LEFT.conf` or `ID+LEFT-DONE.conf` is entry ID with LEFT tries left.
Before starting it rboot renames it to `ID+(LEFT-1)-(DONE+1).conf` (FAT's
rename, through SetInfo) and sets `LoaderBootCountPath` to that file; the
started system renames it to `ID.conf` once it is up (`bootctl bless`).
An entry at `+0` failed to start: all entries of its program go to the
end of the menu, "(failed to start)", and the default falls to the first
other entry (rboot logs `rboot: ID failed to start: OTHER instead`). A
Rustica entry's command line also gets `BOOT_IMAGE=PATH` (as GRUB gives
Linux), which rboot's log line leaves out.

`linux` is taken for `efi`. For each entry whose program is `rustux.efi` (or `rustux-VERSION.efi`)
rboot adds **ID-recovery** ("(recovery)": the options without `quiet` and
`autologin`, plus `rescue`: the rescue target, a root shell) and, for the
first one with a `root=` other than `live`, **ID-live** ("(live, in
memory)": `root=live`, the disks untouched) and **ID-lab** ("(Lab:
hardware tests)": `root=live lab`, every disk write-locked, the lab target
running a test FoxLabs prepared; `LAB.md` "AI7"). Without any Rustica entry, an
`\EFI\Rustica\rustux.efi` on rboot's partition is offered as "Rustica".

Found on every FAT partition the firmware sees: `\EFI\Microsoft\Boot\
bootmgfw.efi` ("Windows Boot Manager", id `auto-windows`) and, in each
other `\EFI\DIR`, `shimx64.efi`, `grubx64.efi` or `systemd-bootx64.efi`
("Linux (Dir)", id `auto-dir`). "Firmware setup" (`auto-reboot-to-
firmware-setup`) when the firmware supports it: it sets the
OsIndications bit and restarts.

## The menu

A framed header (Rustica, the release's codename BlackFox, rboot's version;
in BlackFox's colours since 2026-12-02: the frame and the countdown's bar
pink-violet, the chosen entry on violet, the countdown's words cyan), then the entries
numbered 1, 2, 3, ... (2026-11-26). A number key (1-9) starts that entry
at once; Up/Down, Home/End choose and Enter starts; `e` edits the command
line of this start only (Enter starts, Esc cancels); `d` makes the
selection the default (`LoaderEntryDefault`). While the countdown runs
the menu says what starts by itself and when ("No choice in 10 seconds:
Try Rustica Desktop starts by itself.") with a bar running down; any key
stops it. The live stick's menu: 1 Try Rustica Desktop (the default, after
10 seconds), 2 Try Rustica Server, 3 its recovery entry, 4 Install Rustica
Server. If a program
returns or cannot be loaded, rboot says so and shows the menu again.

The default is, in order: `LoaderEntryOneShot` (once, then removed),
`LoaderEntryDefault` (`bootctl set-default`, or `d`), `default` in
loader.conf, the first entry. The timeout: `LoaderConfigTimeoutOneShot`,
`LoaderConfigTimeout` (`bootctl set-timeout`), loader.conf, 5 s.

rboot writes what it shows to the debug port (QEMU's debugcon) too:
`rboot: N entries: ...`, `rboot: booting ID in N s`, `rboot: booting ID
(PATH OPTIONS)`.

## Variables

rboot speaks systemd's boot loader interface (vendor GUID
`4a67b082-0a4c-41cf-b6c7-440b29bb8c4f`):

| Variable | Set by | Meaning |
|----------|--------|---------|
| `LoaderInfo` | rboot | "rboot 0.1" |
| `LoaderEntries` | rboot | the menu's ids |
| `LoaderEntrySelected` | rboot | the id it started |
| `LoaderDevicePartUUID` | rboot | its partition's GUID (`mount` mounts that ESP as `EFI`) |
| `LoaderEntryDefault` | bootctl, `d` | the default (kept) |
| `LoaderEntryOneShot` | bootctl | the next boot's (removed when used) |
| `LoaderConfigTimeout`, `...OneShot` | bootctl | the timeout |
| `LoaderBootCountPath` | rboot | the counted entry this boot started (package step E4; `bootctl bless`) |

## The kernel's side

- The **command line** is the load options rboot gives (else
  `\EFI\BOOT\cmdline.txt`, as before); the kernel logs it (`[BOOT] command
  line: ...`). New words: `quiet` (the kernel's boot lines stay off the
  screen; `dmesg` has them), `noefi` (no runtime services), `bootfs=PATH`
  (the boot image from that file on the kernel's partition, loaded before
  ExitBootServices into memory the kernel then leaves alone). FS.md lists
  them all. Package step E4: `panic=N` restarts the machine N seconds
  after a kernel panic (the message stays on the screen meanwhile;
  without it the CPU stops), and `crash=boot`, for tests, makes the
  kernel panic just before it starts init, as a broken image would.
- **The screen's mode** (2026-12-10, LB3): before it records the
  framebuffer, the kernel chooses the graphics output's mode. Without
  `video=` it reads the screen's EDID from the firmware (the EDID Active
  protocol, else EDID Discovered; the first detailed timing is the
  screen's own resolution) and switches to that mode if the output
  offers it; without an EDID it keeps the firmware's mode (the laptop's
  firmware left 1024x768 of the 5 modes it offers). `video=WxH` asks for a
  mode, `video=max` for the largest offered, `video=keep` for the
  firmware's. `dmesg | grep gop` says what was chosen and why. If a mode
  ever shows nothing, press `e` in the boot menu and add `video=keep`.
- **Runtime services**: at boot the kernel keeps the UEFI memory map's
  runtime regions and calls SetVirtualAddressMap with their kernel
  addresses (code and data in the direct map, MMIO uncached), so the
  firmware's variable services work afterwards. The syscall
  `efi_variable` (SYSCALL.md) gives userspace GetVariable,
  GetNextVariableName (anyone) and SetVariable (root).

## Boot services memory

(2026-12-21, `src/bootmem.rs`.) After ExitBootServices the firmware no
longer owns the memory map's `EfiBootServicesCode` and
`EfiBootServicesData` (on QEMU tens of MiB; on a PC often more). Before
0.2.57 the kernel left it all unused. Now the page allocator gives those
pages records but keeps them Reserved from the start, and
`bootmem::reclaim` releases them just before init starts, less anything
on the list below that turns out to lie there. Boot services ranges with
the runtime attribute are never held. `bootmem=keep` on the command line
keeps everything held, for firmware that misbehaves anyway.

What must survive the boot, where it is, and how it is marked:

| What | Where it lives | Marked | Why it is safe |
|---|---|---|---|
| The runtime services' code and data, and their MMIO | the firmware's | `EfiRuntimeServicesCode`/`Data`, `EfiMemoryMappedIO` with the runtime attribute | never held (only boot services types are), and a held range with the runtime attribute is skipped; `efi.rs` keeps their descriptors |
| The UEFI system table | the firmware's | normally `EfiRuntimeServicesData` | checked: its page is kept if it lies in boot services memory |
| ACPI: the RSDP, the XSDT or RSDT, every table they list, the FADT's FACS and DSDT | the firmware's | normally `EfiACPIReclaimMemory` / `EfiACPIMemoryNVS` (never handed out either) | checked: every page of every table is kept if it lies in boot services memory; a table that cannot be read keeps everything held (the kernel reads the tables until shutdown, devmgr through `acpi_table_read`) |
| The boot framebuffer (GOP; ramfb on aarch64 and riscv64) | the firmware's | MMIO, or reserved RAM (ramfb) | checked: kept if it lies in boot services memory |
| The kernel image (rustux.efi) | loaded by the firmware | `EfiLoaderCode`/`Data` | never held: not a boot services type |
| The loaded system image (`bootfs=` or beside the kernel: system.img) | `bootfs.rs`, AllocatePages | `EfiLoaderData` | never held |
| What the kernel allocated before ExitBootServices (the uefi crate's allocator; the memory map from ExitBootServices) | pool | `EfiLoaderData` (the loaded image's data type) | never held |
| The command line, the framebuffer's mode, the RSDP's address, the device tree (riscv64) | copied into the kernel before or right after ExitBootServices | — | copies: the originals are not read again |
| The firmware's stack | the firmware's | `EfiBootServicesData` | held until init starts; the kernel moved to its own stack (from free memory) long before |
| The firmware's page tables (its identity map) | the firmware's | `EfiBootServicesData` | held until init starts; x86-64 loads its own tables right after building the page allocator, aarch64 and riscv64 drop the identity map after SetVirtualAddressMap |
| The firmware's GDT and IDT (x86-64) | the firmware's | `EfiBootServicesData` | the kernel loads its own before it drops the identity map |
| The page allocator's own records | carved from free memory | — | never from boot services memory (it may still hold the firmware's page tables then) |
| The SMP start-up page (x86-64) | free memory below 1 MiB | — | memory below 1 MiB is never handed out |
| Device DMA set up by the firmware (USB, disks, network) | boot services memory | — | the UEFI specification has every driver stop its DMA at ExitBootServices, and Linux frees this memory on that promise; the kernel's xHCI driver also resets its controller before the release; the disk and network drivers (userspace) reset theirs when they start, after it. A firmware that broke the promise would corrupt released pages: `bootmem=keep` is the way out |

The boot log says what happened: `[PMM] ... (and N MiB of boot services
memory held)` at the start, then `[MM] boot services memory: N KiB given
to the page allocator (R ranges), K KiB kept`, with a `kept` line for
each kept piece and what it holds.

## Commands

- `efibootmgr` (as Linux's): lists `BootCurrent`, `BootNext`, `Timeout`,
  `BootOrder` and each `BootNNNN` with its device path; `-o` order, `-n`/
  `-N` BootNext, `-b N -B` delete, `-a`/`-A` active, `-t`/`-T` timeout,
  `-c [-d DISK -p PART] [-l LOADER] [-L LABEL]` a new entry first in the
  order (default: rboot on the partition this boot came from). Changes:
  root.
- `bootctl`: `status`, `list` (the menu's entries, the default and the
  current one marked), `set-default ID`, `set-oneshot ID`, `set-timeout
  N`, `set-timeout-oneshot N`, `reboot-to-firmware [yes|no]`,
  `is-installed`; `--esp-path=` (default `/boot/efi`). Installing rboot
  is `rustica-install`'s job (INSTALL.md).

## Tests

`scripts/run-rboot-test.sh` (TESTS.md): QEMU with a variable store of its
own and two GPT disks (`scripts/gpt-wrap.py`): rboot's ESP and one with
stand-ins for Windows and Debian (`rboot/src/bin/fakeos.rs`, which reports
how it was started and powers off). Six boots: the menu to Windows, to
Debian, an edited command line (`noefi`), the default with `quiet` where
`efibootmgr -c` and `bootctl set-default`/`set-timeout` are used, the
firmware starting that new entry and rboot the recovery entry after 1 s,
and an entry with `bootfs=`.

## Not done (yet)

- Secure Boot: rboot and the kernel are not signed (turn Secure Boot off,
  or enrol them yourself); no shim.
- No graphical menu, no mouse; the text console's 80x25 mode.
- No `LoaderTimeInitUSec`/`LoaderTimeExecUSec` timing variables. Boot
  counting came with package step E4; a kernel that hangs (rather than
  panics) is not restarted: no watchdog.
- Linux kernels are not started directly (no EFI-stub `linux` with
  `initrd`): their own loaders (shim, GRUB) are.
- `bootctl install`, `update`, `remove`: `rustica-install` installs rboot
  (INSTALL.md); there is no separate update yet.

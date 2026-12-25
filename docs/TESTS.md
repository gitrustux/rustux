# Testing the Rustux Kernel

How to build the kernel, boot it in QEMU, and debug it. This replaces the older `TEST_INTERRUPTS.md` and the January version of this file.

## Prerequisites

```bash
# rust-toolchain.toml pins nightly-2026-01-03, production's (the kernel uses
# #![feature(abi_x86_interrupt)]); rustup installs it with both UEFI targets
sudo apt install qemu-system-x86 ovmf dosfstools mtools
```

Without `rustup` (e.g. a sandbox), a distro Rust plus its matching source package also works, building `core`/`alloc` from source:

```bash
sudo apt install rustc-1.91 cargo-1.91 rust-1.91-src lld
RUSTC_BOOTSTRAP=1 cargo-1.91 build --release --bin rustux --features uefi_kernel \
  --target x86_64-unknown-uefi \
  -Zbuild-std=core,alloc,compiler_builtins -Zbuild-std-features=compiler-builtins-mem \
  --config 'target.x86_64-unknown-uefi.linker="lld-link"'
```

## Build

```bash
./build.sh                                   # kernel + rustux.img
# or the kernel only:
cargo build --release --bin rustux --features uefi_kernel --target x86_64-unknown-uefi
```

The output is `target/x86_64-unknown-uefi/release/rustux.efi`. **Check its size:** a working kernel is about 1.8 MB. A file of a few KB means the compiler proved the entry path always panics and removed the kernel (this was the cause of the old "EFI OK" freeze).

`build.rs` builds a boot image (bootfs, `docs/FS.md`) with every program in `userspace/bin/` as `bin/<name>`; the kernel starts `bin/init` from it, and the filesystem service serves it as `/boot` and `/bin` (`init`, `shell`, the commands and the tests). The binaries are committed, so building the kernel needs no C compiler.

Rebuilding the user programs and the C library after changing C code (needs `gcc` and `ar`; details in `docs/USERSPACE.md`):

```bash
userspace/build.sh
```


## Command tests (step 11)

`build.sh` ends by running the command test suite in QEMU
(`scripts/run-command-tests.sh`, which needs `qemu-system-x86_64`, OVMF,
`socat` and `python3`; `SKIP_TESTS=1 ./build.sh` skips it). It boots the
kernel, types `runtests -v` at the shell and fails the build unless every
test passes. The tests are shell scripts in `files/usr/share/tests/`
(served as `/usr/share/tests/`), each with the output it must print in a
`.out` file next to it; `runtests` at the Rustux shell runs them by hand.

To add a test: write `NAME.sh`, run it with `bash --posix` on Linux to make
`NAME.out` (the commands behave like GNU's), check that output by eye, and
run `runtests NAME` on Rustux.

`json` (2026-12-23) checks `--json` of the uutils commands (`COMMANDS.md`
"Output"): the fields that stay the same between runs; its `.out` was
made on Linux with the same code built for the host.

`programs` (2026-12-17) runs the C test programs no other test ran
(`libctest`, `objtest`, `ipctest`, `systest`, `fstest`, `smptest`,
`spawntest`): two of them had gone stale unnoticed. Each passes when it
ends `NAME: N passed, 0 failed`; only failures are printed, so adding
checks to a program does not change `programs.out`.

## Device tests (step 12)

The command tests boot QEMU with `-device edu,dma_mask=0xffffffff`, QEMU's
educational PCI device, so `devices.sh` also runs `edutest`: the `edu`
driver (started by `devmgr`) maps the device's registers, takes an MSI
interrupt and does DMA in both directions, the last after a fork with
a page pinned (11 checks). `blktest` (16
checks, block protocol against RAM disks) and `drvtest` (driver calls
refused without the root resource) need no device. Without the `edu`
device, `devices.sh` skips `edutest`, so the laptop runs it too.

Step 13 adds a disk: the command tests make one with
`scripts/make-test-disk.py` and attach it three times, as virtio-blk, as
NVMe and as a USB stick on a `qemu-xhci` controller (`snapshot=on`, so
the file stays as it was), and `disks.sh` checks all three drivers.

By hand: `-device qemu-xhci,id=x -drive if=none,id=u,file=stick.img,format=raw -device usb-storage,bus=x.0,drive=u`;
`device_del` / `device_add` in the QEMU monitor unplug and plug it. `partitions.sh` uses RAM disks and runs anywhere. The
script also checks a disk image after Rustux wrote to it
(`make-test-disk.py check disk.img`), with its own GPT code.
`docs/DRIVERS.md` explains the device mask and what each test covers.

## FAT tests (step 14)

`fat.sh` (in the command tests, on RAM disks, so it runs anywhere) makes
FAT32, FAT16 and FAT12 filesystems with `mkfs.fat` (also on 4 KiB
sectors), mounts them and checks file operations through `fsd`'s
forwarding: long and non-ASCII names, case-insensitive lookups, a large
copy, a directory of 120 files, append, truncate, renames and moves,
removal, times, the read-only bit, refused names, `df`, `umount` while a
file is open (busy), a read-only mount, and `fsck.fat` on each result.
`disks.sh` also checks that the test disk's EFI partition on the USB
stick was mounted at `/boot/efi` at boot.

`scripts/run-fat-test.sh` checks Rustux's FAT against the host's tools:
it boots QEMU with a FAT32 disk made by the host's `mkfs.fat` and an
empty one, has Rustux run `/usr/share/fat/host-check.sh` (about 60 MiB
of large files and the main programs copied, removals and renames,
`mkfs.fat` on the empty disk, then filling it up), then runs the host's `fsck.fat -n` on both
and reads every file back with mtools. B6 (2026-12-18): two more disks,
damaged on the host by `scripts/fat-damage.py` as a power cut while
writing can leave them: C (lost clusters, FAT copies that differ, a chain
longer than its file, a file longer than its chain) is checked
(`fsck.fat`: exit 4), repaired (`fsck.fat -a`: exit 1) and checked again
(exit 0) in Rustux, then is clean for the host's `fsck.fat -n` with the
files' data kept; D (a cluster used twice) gets no repair at all (exit 4,
the disk byte for byte as it was) and, mounted from `/etc/fstab` with
pass 2, is mounted read-only. It needs dosfstools and mtools.

On a real machine: mount the stick's EFI partition (it is at `/boot/efi`
after boot), write files, `umount`, then open them in Windows, or run
`fsck.fat -n` on Linux.

## ext2 tests (step 15)

`ext2.sh` (in the command tests, on RAM disks) checks symbolic links on
tmpfs (relative, absolute, dangling, loops, `realpath`), then on a
filesystem made by `mkfs.ext2`: files and a large copy, a directory of
400 entries growing past a block, symbolic links within, out of and
pointing at directories (fast and slow ones), hard links, sparse files
and truncation, times and set-user-ID bits, renames across directories
and into itself (refused), `umount` while a file is open, `fsck.ext2`, a
read-only mount; with 1 KiB blocks, double indirect blocks and a full
disk.

`scripts/run-ext2-test.sh` boots QEMU three times: with `root=UUID=...`
in `\EFI\BOOT\cmdline.txt`, so the root filesystem is a host-made ext2
disk, `boot1.sh` copies about 30 MiB and the main programs onto another
host-made ext2 disk (`mkfs.ext2 -d`, with links and a sparse file),
removes, renames and links, runs `mkfs.ext2` on a third disk and fills
it, and writes files under `/root` and `/home`; the second boot finds
them; the third, with no command line and no disks, runs from memory.
Then the host's `e2fsck -f -n` checks the three disks (all must be clean
and marked clean) and `debugfs` reads the files back. It needs e2fsprogs.

## ext4 tests (step 16)

`ext4.sh` (in the command tests, on RAM disks): `mkfs.ext4` and `tune2fs
-l`, a large copy, two files appended to in turns (many extents) and
truncated, a directory of 300 names, a slow symbolic link, a hard link,
a file removed while open (its space comes back at close), `fsck.ext4`,
a read-only mount; then 1 KiB blocks without a journal, filled up.

`scripts/run-ext4-test.sh` boots QEMU with `root=UUID=...`: the root
filesystem is ext4 made by the host's `mkfs.ext4` with its defaults.
`/usr/share/ext4/boot1.sh` copies about 30 MiB and the main programs onto
a second host-made ext4 disk (`-O orphan_file,metadata_csum_seed`, with
links, a sparse file and a directory `e2fsck -D` has indexed: names are
added to and removed from it), removes, renames and links, runs
`mkfs.ext4` on a third disk, fills it, `fsck.ext4` and `tune2fs -l`; the
second boot finds what the first wrote on the root. The host's `e2fsck
-f -n` checks the disks (clean, marked clean, no recovery needed),
`debugfs` reads the files back, and the third disk must have Linux's
default features.

Then the power-loss test, `POWERLOSS_RUNS` times (6): `load.sh` writes
hard on an ext4 disk and on the root (copies, appends, small files,
renames, removals, truncation, links) until QEMU is killed, 3 to 20
seconds in. Copies of both disks go to the host's `e2fsck -fy`, which
must replay the journal Rustux wrote and find nothing else to fix; then
Rustux boots again, replays it itself at mount, unmounts, and the host's
`e2fsck -f -n` must find both disks clean.

The server's own code was also tested on the host (not in the tree): the
same ext2fs.c driven by a random workload (files, appends, overwrites,
truncation, removal while open, renames, links, symbolic links,
directories, full disks) against images from Linux's `mkfs.ext2`,
`mkfs.ext3` and `mkfs.ext4` (defaults, 1 KiB blocks, without a journal,
`uninit_bg` without 64-bit, `orphan_file`), checked by e2fsck and against
a model of the files; and cut off at a random write, with each unflushed
write kept or lost at random, then replayed (by ext2fs and by e2fsck)
and checked.

## Users tests (step 17)

`users.sh` (in the command tests): makes two users with `useradd` and
`chpasswd`, and checks as them, with `su -c`, what they may and may not
do: `/etc/shadow`, `/etc/passwd`, `/root`; a private file in the sticky
`/tmp` (the other user can neither read, remove, rename, chmod nor chown
it; its owner may change its group to one of its own); the umask
inherited by a child; root-only commands (`poweroff`, `reboot`,
`hostname`, `timedatectl`, `localectl`); killing root's fsd; `ps`
showing owners; `sudo -S` (a wrong password, a right one, remembered,
another target user, a user not in the sudoers file, `sudo -l`) and
`/var/log/auth.log`; then on an ext4 RAM disk owners and modes, a sticky
and a private directory, `blkid`, `umount` and `mkfs.ext4` refused to a
user; then removes the users (`userdel -r`).

`scripts/run-users-test.sh` boots QEMU twice with the root filesystem on
an ext4 disk: first (autologin) `boot1.sh` makes the user alice in group
sudo, passwords, the host name, time zone and keyboard layout, files of
alice's, and removes `/etc/autologin`; then with `login` on the kernel
command line the host types at the login prompt: a wrong password
(refused), alice's, commands she may not run, and `sudo poweroff` with her
password at sudo's prompt, all typed for the `de` layout boot 1 chose
(the input service reads it from the root filesystem, step F3). The host's
`e2fsck -f -n` finds the disk clean
(and marked clean) after each boot, and `debugfs` the files with their
owners and modes, the SHA-512 hash in `/etc/shadow` and no
`/etc/autologin`.

## Services tests (step 18)

`services.sh` (in the command tests): the image's units and their states,
`logger` and `logs -u` (text and JSON), `logs -k`; a unit that fails
(run as nobody, `restart=on-failure`, 0.2 s apart) is failed after its
three starts, with its output and init's messages in the log; a unit that
is killed is started again; `svc restart`, `stop`, `enable`, `disable`;
a user may look but not stop, enable or read the log; the log file is
root's and adm's, 0640. It removes its units again.

`scripts/run-services-test.sh` boots QEMU three times with the root
filesystem on an ext4 disk: first `boot1.sh` lists the units, checks the
built-in ones (no `/etc/svc`), runs a oneshot unit as another user and
finds its output in the log, then disables the login and enables a
console unit whose program is missing; the second boot must start the
emergency root shell, whose `logs -b -1` shows how the first boot ended;
then the host removes `/etc/svc` from the disk (a disk from before step
18), and the third boot, in rescue mode, has it back, a root shell and no
authd or login. `e2fsck -f` finds the disk clean after each boot, and the
log on the disk has the three boots, kernel lines, the unit's line with
uid 1000, mode 0640 root:adm.

## Memory test (DESKTOP.md step F1)

`memory.sh` (in the command tests) runs `vmtest`: a 1 GiB mapping costs
only the pages touched (the process's private memory and the system's free
memory both checked); the kernel copies into pages not touched yet
(`vmo_write`, `vmo_read`, `channel_read`, `write()`, `read()`); eight
threads fault the same 64 pages at once; 100 threads with 256 KiB stacks
cost little more than their kernel stacks; a stack overflow hits the guard
page and kills only its process; a process that touches memory until none
is left is killed and its memory given back. It passes with 128 MiB.

## Boot manager test (step 19)

`scripts/run-rboot-test.sh` boots QEMU with OVMF's code and a variable
store of its own (kept between the boots, as a computer keeps its
variables) and two GPT disks made by `scripts/gpt-wrap.py`: an ESP with
rboot, the kernel, `loader.conf` and two entries (one with `quiet`, one
with `bootfs=`), and a disk with stand-ins for Windows and Debian
(`rboot/src/bin/fakeos.rs`: it writes `FAKEOS <path> [<options>]` to the
debug port and powers off). Six boots: the menu to Windows, to Debian;
`e` and ` noefi` (the kernel's `[BOOT] Command line` and efibootmgr's
"no UEFI runtime services"); the default after the countdown, where
`efibootmgr -c` makes a firmware entry and `bootctl` sets the default to
the recovery entry and the timeout to 1 s; the firmware starting that
entry (`BootCurrent`) and rboot the recovery entry (rescue mode), with
`bootctl reboot-to-firmware`; and the `bootfs=` entry (`[INIT] boot image
from bootfs=`). rboot must be built (`build.sh` does it).

## Installer test (step 20)

`scripts/run-install-test.sh` (INSTALL.md "Tests"; `ARCH=aarch64` or
`ARCH=riscv64` for QEMU virt, `PARTS=` for some parts only; on riscv64,
whose EDK2 firmware has no USB keyboard driver, rboot's menu and the
installer are answered on the serial terminal, a socket, and a menu entry
is chosen by its digit): with a live medium as
`build-live-image.sh` makes it, eleven QEMU boots: the menu's Install
entry and the installer answered on the console onto an empty NVMe disk
(write-locked until then), the disk alone booting through rboot to a
login prompt, the user's file kept across boots (`e2fsck -f` clean); a
"replace" reinstall from the live session; a dry run and an "alongside"
install next to a stand-in Windows (its partitions byte for byte
unchanged, its loader started from rboot's menu); a power cut during
the installation, after which the computer still starts "Windows"; and
(2026-11-26) a disk whose EFI partition (40 MiB) is too small for the
kernel: alongside refused, nothing written. Writing the 70 MB image to
the FAT partition takes 8-12 minutes under QEMU (the test waits 20).
Given a kernel built with `split_image` (as releases are), the medium and
the packages carry its `system.img` beside it. B6 (2026-12-18): the boot
partition is checked at every startup (`fsck.fat: clean` in the log of
the first boot); the upgrade leaves the staging folder empty; before the
next boot the host damages the boot partition as a power cut can
(`scripts/fat-damage.py`: lost clusters, FAT copies that differ, a chain
longer than its file) and that startup repairs it; at the end the host's
`fsck.fat -n` finds the boot partition clean.

Package step E3 (`PACKAGES.md`): the medium carries the system's
packages 0.1.1 (made with the host's rpg, so the test needs cargo and
openssl). The first install is the server edition as packages; on the
installed system `rpg list`, `verify` and `boot list`, then an upgrade to
image 0.1.2 from a repository on a second disk, signed with a test key;
the next boot starts 0.1.2 with 0.1.1 in the menu as "(previous)". The
"replace" reinstall is the desktop edition: rboot starts
`rustica-desktop`, and the new user logs in on the text console
(Ctrl+Alt+F1).

Package step E4: the 0.1.2 boot is counted (`rustica+2-1.conf`) and made
good by init's boot-complete unit (`rpg boot status`: "good: it
started"); an upgrade to 0.1.3 from a second repository on the same disk
removes 0.1.1 (two images kept, the running one among them). The test
puts `crash=boot` on 0.1.3's entry, and one more boot, with QEMU allowed
to restart, sees three tries end in a panic and a restart (`panic=10`),
then rboot start 0.1.2 by itself; `rpg boot status` reports 0.1.3 as
failed and `bootctl list` marks its entry.

B5 (2026-12-18, parts F, G, H; `rustica-migrate-boot`, BOOT.md
"Migrating"): the installer's manual mode puts the old layout (a root, no
boot partition: the kernels on the EFI partition) on two NVMe disks, one
with 1.3 GiB free after its partitions, one without. F: on the first,
`rpg boot status` and `rustica-migrate-boot status` offer the move; the
migration is cut after the first copy (QEMU stopped at
`MIGRATE_TEST_PAUSE=copy:1`), the next start undoes it (two partitions
again); the migration again, rpg refusing until the restart; that start
is from the boot partition (counted), blessed, and the old files leave
the EFI partition; `rpg verify` and an upgrade to 0.1.2 there, the staging
folder empty; e2fsck and the host's `fsck.fat` clean. G (a copy of F's
disk just after the switch): the boot partition's entry gets
`crash=boot`; after its three tries rboot starts `rustica-oldlayout` and
that start undoes the migration (no boot partition, no fstab line, no
state). H: on the full disk the command says there is no free space and
why the old layout stays; the partition table is unchanged, byte for byte.

`LIVE_IMG=FILE` (2026-12-18): the medium is that live image (a copy; its
loader.conf set to the server entry, 2 s), as `release.sh` made it, not
one made from the kernel given; the versions checked are its packages'
and the next two (the upgrades, made from the kernel given), and its
image package's files are counted as its kernel is built (split, with
`system.img` beside it, or not), whatever the kernel given. A1 counts
the rows from the default entry to Install in rboot's list.
`ARCH=riscv64 LIVE_IMG=` with `release.sh --test --riscv64`'s image
passes A1-A4 (2026-12-20).

## A released installation upgraded and migrated (2026-12-18)

`scripts/run-release-migrate-test.sh OLD.img REPODIR PUBKEY.pem [SUITE]`
(BOOT.md "Migrating"): a copy of a released live image of the old layout
(0.2.54) installs Rustica in manual mode on a disk with an EFI partition
(512 MiB), a root (2 GiB) and 1.3 GiB free; that installation's own rpg
takes a test key and a new build's repository (`release.sh --test`) and
upgrades; the new build starts from the EFI partition, `rustica-migrate-boot
status` offers the move and the migration is done; the next start is from
the boot partition (counted), blessed, the EFI partition left with rboot
only; `rpg verify` and `rpg boot status`; the host's e2fsck and fsck.fat
are clean on all three partitions. The VM has 2 GiB (`MEM=`): 0.2.54's
live session runs out of 1 GiB while its rpg installs (its memory was
fixed in B4, after 0.2.54). First passed 2026-12-18: 0.2.54 to 0.2.55.
In a full run, when 0.2.54's rpg cannot write the image (below) the test
runs `rpg upgrade` again and says so (`NOTE: UPGRADE-RETRIED`).

An old image of the boot partition layout (0.2.55 on; told by the split
kernel's `EFI/Rustica/system.img` on its EFI partition; 2026-12-20): it
installs with `--mode erase` on an empty 4 GiB disk, its rpg upgrades once
(a second try fails the test here), and the new build starts from the
boot partition, counted (try 1 of 3) and then good; `rpg verify`; every
partition, found by its type, clean on the host. No migration. The PC's
path: 0.2.55 to the next build.

The upgrade alone, repeatable: `SAVE_BEFORE_UPGRADE=DIR` stops after the
installation and keeps its disk and firmware variables;
`UPGRADE_FROM=DIR` (the same arguments) runs only the upgrade from a copy
of them, looks at the EFI partition from the host (each file's SHA-256,
the free space, `fsck.fat -n`), and after a failure upgrades again in a
new boot and looks again: one line `RESULT first=OK|FAILED second=...`.
2026-12-18, 24 runs (four at a time): the first attempt failed in 8
(`rpg: rustica-system-0.2.55: /boot/efi/EFI/Rustica/system-0.2.55.img.rpg-tmp:
No such file or directory (os error 2); nothing was changed`), the second
succeeded in all 8. A failed attempt leaves no temporary file and a clean
filesystem; the one change on the EFI partition is rboot, upgraded in the
same run before the image (one cluster less free: the new rboot is 5 KiB
larger), and the system starts as before. After the second attempt the
EFI partition is as after a first that succeeded. The failures came in
clusters (batches of four: 1, 0, 3, 0, 4, 0 failed), so timing matters;
every attempt replaces rboot's file in the same folder just before, and
0.2.54's FAT driver predates the cache fixes of 2026-12-18 (cached
sectors kept when clusters are freed): likely the cause, not shown.

## Display test (step F2)

`scripts/run-display-test.sh` (`DISPLAY.md`): one QEMU boot. `fbtest
--check` (the service's snapshot is what fbtest drew); `fbtest --pattern`
in the background and `screenshot`, whose pixel CRC-32 must be that of
QEMU's `screendump`, which must in turn be the test pattern the script
computes; Ctrl+Alt+F1 (the console), Ctrl+Alt+F7 (the pattern again), `q`
(passed to fbtest, which ends: the console is back as it was); `fbtest -n
200` (200 frames, all shown, with the frame times); and the display service
killed (the console shows, devmgr restarts it, `fbtest --check` passes).
(2026-12-22: the code of a service ended by `kill` is -2063 since SV2b,
`kill` sending SIGTERM, -2048 - 15; the test looked for -1024, killed, and
failed since then. Either is taken now; the same in the input test.)

## Input test (step F3)

`scripts/run-input-test.sh` (`INPUT.md`): two QEMU boots. With the PS/2
keyboard and mouse: typing reaches the shell through `inputd`; `evtest`
takes the focus and sees keys with their text, mouse motion, a button and
the wheel, and Esc gives the focus back; `fbtest`'s cursor follows the
mouse and a click is reported where it is; killing `inputd` (init starts
it again, typing works); `localectl set-keymap de` (the key labelled Y
gives z). With a USB keyboard, mouse and tablet on three xHCI controllers
(an empty one on bus 0; the keyboard on a `qemu-xhci` and the mouse and
tablet on a `nec-usb-xhci`, each behind a PCIe root port, as on an AMD
desktop board): the kernel starts all three controllers and finds all
three devices, typing works, `evtest` sees relative motion and absolute
positions.

`scripts/run-console-load-test.sh` (2026-12-22; about 2 minutes): keys
typed on the console through QEMU's PS/2 keyboard while the system is
busy. 20 lines typed with it idle, 20 while three loops run (`ps` of every
process, `cat` of every program, a shell counting), and 20 more typed
fast (5 ms between keys, past what QEMU's keyboard queue holds) while
they run: every line's own output comes back. 4 checks. Not tested: a USB
keyboard (the kernel's own queue) and the desktop's terminal.

## Window test (step F4)

`scripts/run-window-test.sh` (`WINDOWS.md`): one QEMU boot with a USB
tablet (QMP sends exact pointer positions). The compositor and `wintest`
windows: overlapping windows checked by screendump pixels (content, title
bars, the desktop); a click focuses and raises, keys reach only the focused
window; dragging the title bar moves a window, dragging its corner resizes
it; the maximise, minimise and close buttons, Alt+Tab, F11, Alt+F4; the
clipboard between two windows; a killed client loses its window, a client
ignoring a close request loses it after 5 s, an animating client is paced
by frames; a window's smallest size (`wintest -m`, `RX_WINDOW_SET_MIN_SIZE`)
holds when its corner is dragged far in; killing the compositor leaves the
text console on the screen.

## Toolkit test (step F5)

`scripts/run-ui-test.sh` (`GUI.md`): one QEMU boot with a USB tablet; the
compositor and `uidemo`. The form with the keyboard (typing, Ctrl+A,
Ctrl+C, Tab, Ctrl+V, Space on the check box, Enter on Submit, the dialog
over the dimmed window, closed with Enter), Reset with the mouse; menus
with F10 and arrows and with the mouse; the text editor field; the list of
1000 items (click, End, Home, Page Down) and the tree (Right, Down); a PNG
and a JPEG drawn and anti-aliased text (screendump pixels); File > Quit
through its dialog; `--scale 2` gives a window twice the size.

## Desktop session test (step F6)

`scripts/run-browser-b1-test.sh` (2026-12-17, `BROWSER.md` "B1"): Servo
in the browser in QEMU. A contenteditable box as Froala makes one: a
click, "hello worlx", Backspace, "d", Enter, "again": its text "hello
world" and "again" in two paragraphs, input events seen (the page turns
green). Container queries (B1c): a grid whose columns come from
`@container` rules (on the `container` shorthand) puts a 600-wide content
right of a fixed rail, a query that should not match does not, `50cqi`
is half the page, with two frames (one 0x0) on the page. A popover: not drawn while closed, its popovertarget button opens
it above the page, a click outside closes it; showPopover() from the
page, :popover-open matching it and the toggle event (amber). About three
minutes.

`scripts/run-browser-b2-test.sh` (2026-12-17, `BROWSER.md` "B2"): Servo
in the browser in QEMU. A `<textarea rows="1">` as Google's search box is
`rows × line-height` high (36: green). Media Source Extensions as
YouTube's player: a seek while playing to 146 s where nothing is held
gives `waiting` (the page appends the data only then) and it plays on
past 148.5 s; a seek while paused has `readyState` below 3 at `seeked`,
then `canplay` once the data is appended, and `play()` plays on (blue;
amber: stuck; purple: the events not so). A page's uncaught error is in
`page-errors.txt` without its address's query. A cookie set, a page
loaded 20 s later, the browser killed (`kill -9`) and started at once:
the cookie is sent, the stale storage mark taken over. `svc stop
desktop`: the desktop's log says it closes the windows, the browser's
that it closed as from its close button (ended 0), and after `svc start
desktop` its next start is not "after a crash". About eight minutes.

`scripts/run-browser-yt1-test.sh` (2026-12-19, `BROWSER.md` "YT1"):
Servo's IntersectionObserver in the browser in QEMU. A. The first
callbacks (in view, out of view), rootMargin, a scroll into view,
thresholds, unobserve, disconnect, an observed element removed, 300
observers (green, red if not; the page sends its result, `io: ...` and
the milliseconds each step waited for its callbacks, to the test's
server, which prints it: each step waits up to 20 s for what it checks,
as the callbacks come with the next rendering, slow at times under
QEMU's emulation). B. A YouTube-like
page: a custom element that throws without IntersectionObserver as
YouTube's does and shows 12 green thumbnails on intersection; with
`intersection_observer=0` in browser.conf no green, the TypeError in
`page-errors.txt` and the log saying it is off. C. With `YT_REPLAY=DIR`,
a YouTube watch page recorded with `YT_RECORD=DIR`
(`scripts/web-replay.py`: an HTTPS server answering for YouTube's names
with a certificate from the test's own CA, which the guest trusts; the
guest's hosts file points the names at it; video data, ads and logging
answered 204): its related column has thumbnails with it on, is blank
with it off, and no `late,app` page error. The guest has no other
network (`restrict=on`). Recordings are kept out of git (YouTube's
content, about 20 MB); requests the recording lacks are counted at the
end, and connections that sent no TLS (web-replay does each handshake in
the connection's own thread and drops one after 30 s; with the handshake
in `accept()`, as before 2026-12-20, one such connection would hold up
every other: not seen in this test, 0 in its runs). The page keeps
both processors busy under QEMU's emulation; the test waits up to 10
minutes for the thumbnails, until two looks 10 s apart see them
(2026-12-20: with one look, a passing frame about 30 s in, before the
browser's window covered the column, ended the wait while the page was
still loading, and the check failed: 8 of 12 runs on 2026-12-19 and 20). It prints
how long they took. When the page has no thumbnails, the test prints
the whole screen's colours, whether the browser is running, its log's
end and how many requests the replay answered; with `SHOTS=DIR` it keeps
screenshots (the first passing look, `youtube-on-first`) and the
replay's log there. About six minutes; 25 with a recording.

`scripts/run-browser-extras-test.sh` (2026-12-09, `BROWSER.md`): Servo
in the browser against servers on the host: a WOFF2 web font drawn, a
WebSocket echo (text, binary, a long message, close), local storage kept
across a restart, a slow download paused and resumed (the rest asked for
with a range; the file's sha256), an H.264 video playing in a loop,
Media Source Extensions as YouTube uses them (segments appended in
600-byte pieces, a seek whose data is appended only after it began: the
time goes on), and the media log. 14 checks.
With `NETSURF=1` (2026-12-23) it checks only the paused and resumed
download, in NetSurf (`appctl run org.rustica.browser --netsurf`): over
HTTP; over HTTPS (a test CA added to the guest's bundle, a page setting
a Secure cookie, a file the server refuses without it: the cookie with
the first request and with the range); and a pause as the download
finishes (all of it sent with no length, the connection held 8 s: the
whole part kept, Resume's range past the end answered 416, the download
done and whole). 20 checks.

`scripts/run-menus-test.sh` (2026-12-09, `SESSION.md`, `APPS.md`,
`GUI.md`): the right-click menus, in one QEMU boot with `desktop`:
Terminal's Select all and Copy (read back with `clip`) and Paste (a
command pasted and run); a title bar's menu: Always on top, then Close
(Terminal ends); the panel's own menu; Files' address bar's menu (Select
all, Copy, Paste, then Ctrl+Z after typing over the selection), two rows
chosen with Ctrl+click (Copy the paths, Delete trashes both), Add to
Places on a folder (kept in `~/.config/rustica/places`); 2026-12-21:
Descending in the folder's menu, and "Choose another app…" on a file (its
list opens, Enter opens the file with the first app). 20 checks.

`scripts/run-ap1-test.sh` (2026-12-10, `APPS.md`): the apps of AP1, in
one QEMU boot with `desktop`: the Clock, Notes and Screenshot put in at the
first start; Screenshot `--now` typed at the console is refused (0.3.0:
no Print Screen before it, no window of its own), Print Screen saves a PNG
in `~/Pictures/Screenshots` (the compositor tells the panel, which starts
it with `--now`);
a note typed in Notes is in its folder; the Clock starts with a world
clock and an alarm due the next minute, which rings; the Log Viewer reads
this boot's log as root. `AP1_SHOTS=DIR` keeps screendumps. 10 checks.

`scripts/run-ap2-test.sh` (2026-12-10, `APPS.md`): the apps of AP2, with
an HD Audio device: the Archive Manager makes each kind (zip, tar, tar.gz,
tar.xz, tar.zst) and extracts it back the same (`cmp`), extracts a zip and
a tar.gz made by Python on the host (beside them: all in one folder),
refuses a zip with `../`, lists one and opens its window; Music finds
three songs served from the host (an MP3 and a FLAC with tags, a WAV
without) in `~/Music`, plays with Space and goes on with Ctrl+Right. Songs
made by the host's ffmpeg. `AP2_SHOTS=DIR` keeps screendumps. 14 checks.

`scripts/run-ap3-test.sh` (2026-12-10, `APPS.md`): the apps of AP3, booted
without `nowelcome`: Welcome opens by itself and remembers it; the
Document Viewer opens a three-page PDF made on the host and goes to page
2 with Page Down; curl against a pyftpdlib server on the host lists a
folder, downloads 300 KB (the same as over HTTP), uploads with `-T`,
gets 67 for a wrong password, fetches over explicit FTPS with the test
CA (`--cacert`) and refuses it without (60); termscp, in Terminal, signs
in and lists the folder (seen in the server's log). Needs pyftpdlib and
pyOpenSSL. `AP3_SHOTS=DIR` keeps screendumps. 15 checks.

`scripts/run-lb1-test.sh` (2026-12-10, `docs/LAB.md`): FoxLabs AI0 and
AI1, on the console with virtio-net, e1000e, edu, HD Audio and an xHCI
controller holding a hub (a USB mouse behind it: a USB keyboard would
take QEMU's typed keys), a tablet and a stick. `devctl` shows each
driver running with its status line and last lines; `lsusb -t` the hub,
the mouse behind it, the tablet, the stick with usb-storage; edu killed
three times makes three restarts and three events, five quick endings
make it give up (devctl, `lspci -k`, `hwinfo --unsupported`, an event);
`devctl restore` brings it back; e1000e unbound, bound to a copy (a copy
others may change refused), restored; a non-root user refused (since
0.2.63 a real account: `nobody`'s shell is `/bin/false`, so the check
before ran nothing and passed on the exit status alone); a driver
package's `drivers.conf` with `override` taken by `devctl restore` and
given back; one whose driver keeps failing falls back to the image's
until its file changes (0.2.62, AI9: 5 checks); `devctl dump`,
`diagreport --registers` and `diagcompare` (0.2.63, AI2b: 7 checks); the `drivers` unit ran;
`hwinfo` with support levels from the hardware database, `--device`,
`--json`; e1000e reset between drivers (D3hot), edu's "not reset" said
once; the kernel's counts (edu's interrupts rise with `edutest`, e1000e's
pinned rings), labtest stopped by a profile's `max_dma_kib` with the
system's driver back, a limit of 0 refused; the stick's usb-storage
unbound, bound to a copy and restored, with its events (2026-12-23, AI0
and AI7: 10 checks). 54 checks.

`scripts/run-lb2-test.sh` (2026-12-10, `docs/LAB.md`): FoxLabs' app and
the beaker, on the desktop (nowelcome) with virtio-net, the edu device and
a USB tablet. The browser installed first (for the suite); the beaker has
no dot; clicking it starts FoxLabs, which reads the inventory (the
panel's and FoxLabs' lines read from `logs`); edu killed six times
quickly: the panel says FoxLabs needs attention and a red dot shows on
the beaker; `devctl restore`: the panel says all is well and the dot
goes; `foxlabs --report hardware` writes its files, with the MAC
address's maker half only and the host name (planted) nowhere;
`foxlabs --report gpu` names QEMU's VGA and the GOP; the browser suite
on two pages served from the host: both load (timed), a screenshot of
each, the report. `LB2_SHOTS=DIR` keeps screendumps. 17 checks. (edu's
own start-up checks may fail their DMA when it is killed in the middle of
one: devmgr does not reset a device between drivers yet, AI7.)
Since 0.2.59 (B3) the second page throws an uncaught error, which the
suite counts (`N page errors`) and lists in the report.

`scripts/run-lb3-test.sh` (2026-12-10, `docs/LAB.md`, `docs/BOOT.md`): the
screen's mode and FoxLabs' finer names, in three console boots (OVMF's
standard VGA: 30 modes, no EDID). Without `video=` the firmware's
1280x800 is kept and `dmesg` says there was no EDID; nvme's and
usb-storage's status lines (an NVMe disk and a USB stick attached);
`hwinfo` names QEMU's NVMe controller by the nvme driver's rule with its
own IDs, and the Q35 host bridge by its own line without them;
`video=1024x768` gives that mode, `video=max` the largest (2048x2048).
7 checks.

`scripts/run-lb4-test.sh` (2026-12-10, `docs/LAB.md`, AI2): diagnostic
reports at the console. A host name, a user (in group sudo, with a
password), an e-mail address and a public IP are planted (the last two
with `logger -t netd`); `diagreport network` has none of them nor the
NIC's whole MAC in any file, and host1, user1, 52:54:00:mac1,
public-ip1 and email1 in their place, the same in the description and
the system log; 10.0.2.15 stays; `manifest.json` parses, with the kinds
replaced and their counts and no values; the private map is 0600 with
the values; `diagreport usb --pack` makes a .tar.gz that lists the
report; as the user without the password the system log is left out and
the report says why, with `--admin-stdin` it is in. 16 checks.

`scripts/run-lb4-review-test.sh` (2026-12-10, AI2): FoxLabs' review on
the desktop (QEMU with edu and a USB tablet). `foxlabs --make usb
--describe ...` opens the review: the description's line says host1 and,
chosen, shows its value; Remove this line and Save the report make the
.tar.gz, the line gone and the removal in the manifest; the private map
0600; Report a bug opens Reports; Discard removes a report and its map;
edu killed until it gives up: the beaker's dot, the panel's notification
once, and Overview's "Make a report about it" makes a report for
00:03.0 with what happened and its driver's lines; and (LB5) Send to
Rustica's developers, against rustux.com's inbox (`web/diag`) under the
host's `php -S`: asked first, Cancel sends nothing, Send gives the
receipt, kept in sent.tsv, and the inbox has the report. `LB4_SHOTS=DIR`
keeps screendumps. 20 checks; needs `php` on the host.

`scripts/run-ahci-test.sh` (2026-12-11, LB6, `docs/DRIVERS.md` "AHCI"):
QEMU's ich9-ahci with the boot medium on port 0, the GPT test disk of
`make-test-disk.py` on port 1, a CD drive on port 2 and an empty disk on
port 3. The driver finds the three disks (sata0-2) and names the CD drive;
sata1's partitions as Rustica reads them; the whole disk read is the
host's file (md5); a partition added and written, read back, and on the
host both GPT copies sound and the bytes in place; ext4 made on the other
disk, files copied and read back after mounting again, and on the host
`e2fsck -fn` clean and `debugfs` reading a file back. 9 checks.

`run-lb4-test.sh` gained (LB6): a warning logged 7 times kept 3 times
and counted; `usb@1-4.2` not taken for an e-mail; 1.1.1.1 kept; the
browser topic with the browser's lines only, its package and threads;
the boots listed with the password. 20 checks.

`run-browser-extras-test.sh` gained section 7 (LB6): a far seek as the
PC's YouTube log showed (to 146.11 s with 0-20 s held, the data appended
0.8 s later): it plays on past 148.5 s (test data
`scripts/test-data/dashfar`, made with ffmpeg from a 160 s test pattern).

`scripts/run-lb7-test.sh` (2026-12-11, LB7, `docs/LAB.md` "Crash
reports"): a fault (`sigtest --crash`), a panic and the browser's
"restored after a crash" (planted with logger) become one crash report
each (`diagreport --crash-scan`), packed, the crash in the manifest;
scanned again nothing new, the same fault again counted; with "Send
crash reports without asking" a new crash goes at once, the inbox's
record names it and `scripts/diag-inbox.sh` groups it; a user put in
`adm` as FoxLabs does gets the system log with no password from a new
login; `diagreport display` has the GPU report. 10 checks; needs `php`.
`run-lb4-review-test.sh` gained a program's crash on the desktop: the
panel makes the crash report and tells (21 checks); the extras test's
section 7 a right click on the video (its menu; Open video page in new
tab at the video's time).

`run-browser-extras-test.sh` section 8 (LB8): a page asking for
`video.buffered` all the time while the sound plays and it seeks every
0.7 s runs 20 s without a stuck player (the deadlock of `BROWSER.md`
"4.1.0-11"; it failed with 4.1.0-10).

`scripts/run-lb13-test.sh` (2026-12-16, LB13, `docs/LAB.md` "AI7b"): the
IOMMU. QEMU's amd-iommu and edu (whose self-test ends with a stray DMA to a
page it no longer pins). With `iommu=on` every driver is confined (0.3.0):
the network still gets its address, and edu, from the start, bound by
hand and restored, passes its checks with the stray write blocked each
time (the Lab session, where only the candidate is confined, is LB12's
test). Without the
option the IOMMU is found, not turned on, and edu bound by hand is told
"not confined". About a minute. `scripts/run-lb13-vtd-test.sh`
(2026-12-23, `IOMMU=intel`): the same with QEMU's intel-iommu (VT-d,
interrupt remapping off): every device passed through, and the blocked
write is also in the kernel log ("blocked a DMA write to 0x..."), none
of the unit's commands timed out. `VTD_OPTS=aw-bits=48` gives the unit
48 bits (4-level tables; QEMU's default here is 39, 3 levels): both
passed.

`scripts/run-lb12-test.sh` (2026-12-16, LB12, `docs/LAB.md` "AI7"; with
QEMU's amd-iommu since LB13: the candidate confined; `IOMMU=intel`
QEMU's intel-iommu instead, 2026-12-23: passed):
hardware tests across restarts. QEMU with OVMF's variables kept, an
e1000e card, rboot on an ESP whose entry has `root=` (so it adds
`rustica-lab`), and a FAT disk with a project and candidates signed with a
test lab key made on the host. Seven boots: a changed candidate refused
and build-1 prepared (ESP, `LabTest`, the one-shot); the Lab session (every
disk write-locked, the lab target, the test with its question answered y
at the console, 3 passed, the driver back); the result kept while its
project is not mounted, then imported into `results/try-1`; the edu driver
on the card stopped by the watchdog, the rest skipped; a hang at the
question (QEMU killed) reported at the next start with its step. About
eight minutes.

`scripts/run-lb11-test.sh` (2026-12-16, LB11, `docs/LAB.md` "AI6"): the
builder. On the host an SDK of the kernel under test, `labbuildd.py
--no-container` and the provider's stand-in; in QEMU `lab builder set`
(the token kept 0600), `lab build` of e1000e (built, `rx-checkbin` good,
its network profile passed in a second QEMU on the host, the system's
driver back, the candidate signed with the lab key, its SHA-256 matching),
a project that does not compile (the compiler's file and line), the
model's `build` tool, another user reading neither the token nor the lab
key, the builder's log. 7 checks; slow (two QEMUs on TCG). The container
itself is checked on the server by `scripts/lab-builder/setup.sh
--self-test` (release.sh runs it).

`scripts/run-lb10-test.sh` (2026-12-16, LB10, `docs/LAB.md` "AI5"): with
QEMU's edu device and the provider's stand-in: `edu-rs` (rustica-driver)
bound by hand passes its 7 checks on `/svc/edu` and `devctl restore` brings
`edu` back; the shipped profiles pass `lab profile check`, one running `rm`
does not; a project from hda (base/ read only, the audio profile) and one
from the pci-rust template; Development mode refused without the `project`
consent; `edit_file` shown, accepted, made, recorded; writes through `..`,
to `base/` or `project.toml`, and reads through a link refused; `diff_base`;
a refused change recorded and not made; undo; the development text and
`project.toml` in the request. 14 checks.
`scripts/run-lb10-gui-test.sh` (LB10): FoxLabs on the desktop with a USB
tablet: New project from hda, "Work on it with the assistant" (Development
mode), the model's change shown as a diff and made with "Make this change",
another refused with "Don't" and a note (which reaches the model), the
history, "Show the changes", "Undo the last change". 11 checks.

`scripts/run-lb9-test.sh` (2026-12-11, LB9, `docs/LAB.md` "AI3"): labd
against a stand-in for the provider (`scripts/lab-standin.py` on the
host, `/etc/lab.conf` pointing there; no key, no cost): init made the
user `lab` (in adm) and `/var/lib/lab` (0700); a wrong key refused and
not kept, a good one kept 0600; with nothing allowed no tools are offered
and one asked for anyway is refused; allowed kinds' tools run,
`read_source` cannot leave the bundle; the thinking block goes back as it
came, caching is asked for, the key is only in the header; the log's
e-mail and public address are replaced; a report is read only when
allowed and attached; another user reads neither the key nor uses the
assistant; the key is in no log or file; the budget stops a request
before it is sent; off and forget. 21 checks; needs only `python3`.
`scripts/run-lb9-gui-test.sh` (LB9, "AI4"): FoxLabs' Assistant tab on
the desktop with a USB tablet: the key typed into the setup and kept,
four kinds ticked and saved, a question asked with the button (two
requests, the conversation and `sent/` kept in `~/Lab`, 0700), Save as a
note, Show what was sent, and the Sound start (the audio report made,
reviewed, saved, attached, asked with it), then Add to a report (the
conversation in that report, its manifest and its packed copy; 2026-12-22).
13 checks.

`scripts/run-lb5-test.sh` (2026-12-10, AI8-lite): sending at the console,
rustux.com's inbox (`web/diag`) under the host's `php -S` at 10.0.2.2.
`diagreport --send` says what goes where and asks, "n" sends nothing;
`--yes` gives a receipt and a delete link, the inbox has the very file
(same SHA-256) and a record with no address and only the token's hash;
`sent.tsv` (0600) and `--sent`; a .tar.gz that is not a report is
refused; the delete link with a wrong token deletes nothing, with the
right one the report is gone. 9 checks; needs `php` on the host.

`scripts/run-desktop-test.sh` (`SESSION.md`): one QEMU boot with `desktop`
on the kernel command line and a USB tablet. The desktop starts at boot
(root's session from `/etc/autologin`: the panel on the wallpaper);
Applications opens the launcher and, clicked again, closes it; the Super
key alone opens it too; Enter starts an application; the panel shows
Files' icon, a window of Settings started at the console gets a button
with the gear, a right click on it pins Settings (`popmenu`) and a right
click on the new launcher unpins it (the log says both); `notify` from
the console shows top right; Log out ends the session and brings the
graphical login, which refuses a wrong password and lets alice (made at the
console) in; Lock shows the lock screen, refuses a wrong password, takes
hers; the console works throughout; the system log records it all, and no
program of either session is left after logging out (`ps`). `SOAK=MINUTES`
(2026-12-21) adds a long session: vmtest and threadtest over and over from
the console for that long (a round that fails shows threadtest's FAIL
lines), the screen looked at every fifth round, then
no kernel panic in `dmesg` and the boot services memory given to the
page allocator (`BOOT.md` "Boot services memory"); on every architecture.

## Applications test (step F7)

`scripts/run-apps-test.sh` (`APPS.md`): one QEMU boot with `desktop`, a
USB tablet and a USB stick (a FAT image made by the script). Terminal runs
a command, a second tab, `top`, and closes with its last tab; Files copies
a file to the stick (mounted from the side bar), pastes into a folder,
renames, moves to the trash (with its `.trashinfo`), makes a folder, shows
properties, opens a text file in the Text Editor (changed and saved), and
ejects the stick; Settings as root sets the mouse speed, the time zone,
the scale and a new administrator, carol, who logs in and changes the
mouse speed with her password (`sudo -S`); last the keyboard layout.
With `KEEP=1` it keeps its screenshots and the console's log (the folder
it names at the end), as `run-appearance-test.sh` does.
Network (step D6, a virtio-net card on QEMU's user-mode network):
Settings > Network gives eth0 10.0.2.50/24 and DNS server 9.9.9.9
(`/etc/network.conf`, `/etc/resolv.conf`, `ip addr`, the gateway pings),
then DHCP again with no DNS server of its own; netd applied both without
a restart (its log), and the panel's Net went 10.0.2.15, 10.0.2.50,
10.0.2.15 (the system log). The
file copied is then looked for on the stick image (`mdir`).
`runtests terminal` (every build) tests pseudo-terminals with `ptytest`.

## virtio-gpu test (step F8)

`scripts/run-virtio-gpu-test.sh` (`DISPLAY.md`): three QEMU boots with
`desktop`. With `virtio-vga` and a VNC server: the driver serves the
screen (not `/bin/display`), the desktop comes up, the pointer is a
hardware cursor (none in the screen's pixels), Ctrl+Alt+F1 shows the text
console (redirected into the driver's memory) and Ctrl+Alt+F7 the desktop,
and a VNC client's request for 1600x900 (RFB SetDesktopSize, sent by the
script) resizes the screen and the desktop with it. With two heads (the
second sized by a VNC client on it): one screen of 2080x800, the panel on
the first head, the second showing its part (QMP screendumps of each
head). With `virtio-gpu-pci` (no UEFI framebuffer): the desktop still
comes up. The GOP framebuffer without virtio-gpu is every other
graphical test's case.

## Network test (step D1)

`scripts/run-network-test.sh` (`NETWORK.md`; it types each line, waits
for its echo, and types it again after Ctrl+U if QEMU's sendkey lost a
key: lines over 140 characters, which the shell's editor redraws, are
not checked): one QEMU boot with two
virtio-net cards, the first transitional (`1af4:1000`) on QEMU's
user-mode network, the second modern-only (`1af4:1041`) on a
`-netdev dgram` wire to the script, where a peer at 10.0.3.1 written in
Python answers ARP and pings. netd names the cards eth0 and eth1 in PCI
order and gives eth0 10.0.2.15 from `/etc/network.conf`; `ip addr`, `ip
route` and `ip -br link` show it; `ping 10.0.2.2` (the gateway) gets 3
replies, a missing address none (exit status 1), localhost answers with
1000 bytes; `nobody` may not add an address, root adds 10.0.3.15 to eth1;
the peer's ARP request and 3 pings are answered (their data checked), the
guest pings the peer; without the default route 1.1.1.1 is unreachable,
the route comes back; a bad prefix is refused; `ip link set down/up`;
last `svc restart netd`: the drivers connect again and eth0 has its
address again. Sockets (step D2), in the same boot, with two of the
guest's ports forwarded from the host (`hostfwd`) and a TCP and a UDP
server that the script runs on the host: `nettest local` (Rust's
`std::net` on 127.0.0.1 and 10.0.2.15); the guest's `nc` and `nettest`
reach both servers at 10.0.2.2 (`nc -u` too); `ss -tln` shows `nc -l
8080`, which the host reaches through its forwarded port, both ways; the
host reaches `nettest serve` (a Rust `TcpListener`); `nobody` may not
listen on port 80. `runtests sockets` (every build) runs `nettest local`
and `nc` on lo. DHCP, DNS and the web (step D3): the lease from QEMU's
DHCP server (address, route, DNS 10.0.2.3 in a netd-written
`/etc/resolv.conf`), the host name in eth1's DHCP requests (seen by the
peer); a DNS server the script runs on the host's port 53 (A, CNAME,
PTR, NXDOMAIN, 40 addresses: truncated over UDP, so asked again over
TCP) answers `host`, `nslookup`, a short name with the search domain,
`ping` and `nettest` by name; `curl` over HTTP (by name, `-o`, `-w`, a
redirect with and without `-L`, `-I`, `-f` 22, `-d`) and HTTPS with a
test CA made by openssl: refused (60) without `--cacert`, the page with
it, `-k`; a name that does not resolve is 6. Real cards and IPv6 (step
D4): a third card, an e1000e on a second user-mode network
(10.0.5.0/24, fd05::/64), is eth2 with its DHCP lease, and ping and curl
go through it; a fourth, QEMU's `igb` (the 82576, igc's driver) on
10.0.6.0/24, is eth3 with its lease, and ping and curl go through it;
IPv6 link-local and SLAAC addresses and the routers'
default routes (`ip -6`), `ping -6` to both routers and ::1, an address
added by hand, `nc -6`; `nettest local` checks IPv6 TCP and UDP and a
dual-stack `[::]` listener. SSH and the firewall (step D5): the image's
firewall is on (the tests above open 8080 and 8081 with `fwctl`);
`fwctl deny tcp 8080` keeps the host from `nc -l 8080` (the rule's hits
counted) and `fwctl delete 1` lets it through again; from the host,
OpenSSH's `ssh` through a forwarded port: a key login runs a command
(output, exit status 3), `ssh -tt` gets the interactive shell (exit 5),
a password login as a new user (`useradd`, `chpasswd`, `SSH_ASKPASS`),
root's password refused, an unknown key refused, 1 MB up and down;
sshd's log. (Skipped without `ssh` on the host.) Since 2026-11-26 it also checks that a driver's lines (igc's) are in
`dmesg` and `logs -k`, and the interfaces are numbered among Ethernet
controllers only. The rtl8125 driver has no QEMU test (no such emulated
card).

## sshd's defaults test (2026-12-23)

`scripts/run-sshd-default-test.sh` (`NETWORK.md` "SSH", `SERVICES.md`
`enabled=server`): the live system in QEMU x86-64, booted twice. A
multi-user boot (the Server's): sshd enabled and running; with
`/var/lib/rustica/edition` "desktop" written and `svc reload` (an
installed Desktop at its text console), disabled. A `desktop` boot, at
the text console (Ctrl+Alt+F1): the desktop running, sshd disabled and
not started; `svc enable sshd` leaves `/etc/svc/enabled/sshd` only, and
it starts; `svc disable sshd` leaves `/etc/svc/disabled/sshd` only; with
the edition "server" the disabled mark still wins, and with the mark gone
sshd is enabled. sshd's refusal on aarch64 and riscv64 is in
`run-arm64-test.sh` and `run-riscv64-test.sh`. About two minutes.

## App packages test (FoxDen step FD1)

`scripts/run-apppkg-test.sh` (QEMU, the live desktop; it needs cargo): an
app package, `org.rustica.example` (its program is `wintest`), built on
the host with the host's rpg, on a second disk. `rpg install` puts it in
`/apps/org.rustica.example/` and nowhere else, `rpg list --apps` shows it
and `rpg verify` is clean; Applications lists it beside the system's
applications and starts it (`appctl run`, in its sandbox); `rpg remove --purge` removes
its folder and the user's data for it, and Applications lists only the
apps that come with the system afterwards. 2026-12-18: it first waits
until the installer service has installed every app of
`userspace/apps/preinstalled` (11), checks `rpg list --apps` against that
list, and takes the launcher's counts from it and from
`files/usr/share/applications` (12); it had counted 5 and 9 by hand,
stale since AP1-AP3 and LB2 (2026-12-10), and waited only for the fifth
app, so it failed while six were still being installed. The refusals (files outside the folder, scripts, set-user
bits, links out, relations, a newer platform, a bad manifest) are `cargo
test`'s, in `userspace/rust/rpg/src/app.rs` (`docs/FOXDEN.md`).

## Sandbox test (FoxDen step FD2)

`scripts/run-sandbox-test.sh` (QEMU, the live desktop with QEMU's user
network; it needs cargo): two apps built on the host around `sandtest`,
which tries to leave its sandbox: Aardvark asks for no permissions, Abacus
for `network`, `files:documents` and `lab`. At the console, `appctl view` and
`appctl permissions` show what each gets, and a line in
`~/.config/apps/permissions` narrows Abacus (its view loses the network).
Applications starts both (`appctl run ID`); each checks that it reads its
own manifest and data, `/usr` and `/dev/null`, and nothing else: not
`/etc/shadow`, `/bin`, another app, `~/secret` (also not through a link
it makes in its data folder, or `..`), not `/svc/auth`,
`/svc/packages` or `/svc/lab`, not writing its own folder, not starting `/bin/shell`;
`process_set_creds`, `debug_write` and `system_get_firmware` (the
computer's make and model) are refused by the job policy (the apps run as
root here, so nothing else would stop them). Only Abacus reaches the
test's server at 10.0.2.2, reads and writes `~/Documents`, and has
`/svc/lab-app` in its view (`appctl view`) and an answer from it to
`status` (`rx_lab_app`; Aardvark gets ENOENT).
Both windows come. The compositor (0.3.0): with the clipboard set at the
console and no window of their own focused, neither gets the clipboard
nor a screenshot (`EPERM`) nor sets the clipboard; focused, each reads
it; neither becomes the panel; of 9 more windows each gets 7 (8 at
most). As a control, the same `sandtest` started at the
console without `appctl` must fail most of its checks.

## Apps repository test (FoxDen step FD3)

`scripts/run-appsrepo-test.sh` (QEMU, the live desktop; it needs openssl
and cargo): test repositories made on the host from `userspace/apps`
(`scripts/build-apps.sh`, `rpg index --apps`, signed with a test apps key
and a test archive key) on a second disk, read as `file://` sources. `rpg
update` reads the apps source, `rpg search` finds the Calculator, `rpg
install` says what it asks for and installs it; `appctl` runs it and the
System Monitor sandboxed, and keys typed into the Calculator give 12+30*2
= 72. Refused: an apps index signed with the archive key, one that lists
a system package, one changed after signing, and an app in a system
repository. A newer Calculator in the apps source comes with `rpg
upgrade`; `rpg remove` removes it.

## Installer service test (FoxDen step FD4)

`scripts/run-installsvc-test.sh` (QEMU, the console; it needs openssl and
cargo): an apps source (the Calculator, the System Monitor, a test app
asking for `files:home`, then a Calculator 1.1.0) and a system source
with a package `hello`, made on the host, on a second disk. carol (not an
administrator) installs the Calculator with rpg, through the installer
service, without a password; she is refused `hello`, the `files:home` app
and a package file without an administrator's password, with erin's wrong
one, and with the name of someone who is not an administrator; with
erin's name and password she gets the `files:home` app; erin installs
`hello` with her own. carol's `rpg update` and `rpg upgrade` bring the
Calculator 1.1.0; `rpg remove --purge` needs an administrator, `rpg
remove` does not. The log names who asked and who allowed it.

## App updates and file chooser test (FoxDen step FD6)

`scripts/run-appupdates-test.sh` (QEMU, the live desktop; it needs
openssl and cargo): two apps sources made on the host on a second disk.
From the first, the Calculator, the System Monitor and `org.test.portal`
(`portaltest`, no permissions) are installed; the source switched to the
second, the installer service's check (`updates check`) upgrades the
Calculator 1.1.0 at once and leaves the System Monitor 1.1.0 waiting (it
asks for `network`): the status and the log say so and the panel notifies
both; `rpg install` (the user's yes) upgrades it. `portaltest` cannot
open `~/Documents/note.txt` by its path; keys typed into the chooser give
it the file, which it reads and nothing beside it (read only, no folder,
the path still refused); it saves `copy.txt` through the chooser; a
cancelled question gives it nothing.

## Desktop shell test (2026-11-25)

`scripts/run-shell-ui-test.sh` (DESKTOP.md steps F10-F13): the desktop in
QEMU with a USB tablet. The desktop's icons (Home; files put in
`~/Desktop` appear; one dragged onto the trash goes there; a right click
on the desktop opens its menu and New folder works); a file dragged from
Files onto the desktop and back into Files; the power button's menu; the
Image Viewer started alone asks for a picture; twelve windows
leave the panel's Lock and Log out where they were; a window dragged to
the left edge is tiled left, Super+Right gives it its size back and then
tiles it right; the menu finds Terminal for "term" and Enter starts it;
the wheel scrolls Settings > Panel; `panel.conf` puts the panel on the
left, then at the top with auto-hide, hidden until the pointer reaches
the top edge.

## Selection test (0.3.0)

`scripts/run-select-test.sh` (SESSION.md "desk", APPS.md "Several
rows"): the desktop in QEMU with a USB tablet and four files in
`~/Desktop`. A rectangle drawn on the empty desktop chooses three icons;
Ctrl+click adds the fourth (Ctrl held through QMP); a drag of one moves
all four to the fourth column, each in its row; Shift+click takes Home
to b.txt down the columns; Ctrl+A all six; a rectangle over the four and
Ctrl+C, then Ctrl+V in a Files window pastes them there (the shared
clipboard); in Files a rectangle from below the rows chooses rows and
Ctrl+C copies them all; Delete with two chosen puts both in the trash.
The desktop's lines are read from `logs` at the end (it writes to the
system log); `SHOTS=DIR` keeps the screen pictures.

## Shell pipeline test (2026-12-22)

`scripts/run-jobs-test.sh` (2026-12-23, `docs/USERSPACE.md` "The shell"
and "Signals"): job control at the console in QEMU. `sleep 300` and
Ctrl+Z: "[1]+  Stopped", `$?` 148, `jobs`; a loop writing a line a second
(`sh -c`) stopped: no more lines; `bg`: lines again; `fg %2` and Ctrl+C:
it ends and leaves `jobs`; a second stopped job, `fg %1` stopped again
keeps its number, Ctrl+C leaves [2]; Ctrl+Z typed at the prompt does not
stop the next command; `kill -STOP` and `-CONT`; `sigtest` (otherwise run
only on arm64 and riscv64). About two minutes.

`scripts/run-shell-pipe-test.sh` (0.2.62, S1, `docs/USERSPACE.md` "The
shell"): `scripts/shell-pipe-test.sh` run at the console in QEMU. Built-ins,
functions, aliases and compound commands in each place of a pipeline (a
function in the middle; three built-ins; `echo x | read v` setting v); a
loop writing for ever stopped by `head -1` (EPIPE, 141); a part sees the
shell's variables not exported, its folder, `$$`, `$?` and arguments; the
pipeline's status is its last part's; a part's own redirections; a
here-document (still one part after another); `tail -f` feeding a
`while read` line by line, tail stopped by the next line once the loop
has ended. Each check is a line, `PT ok` or `PT FAIL`.

(Also: a redirection after a loop, `done < FILE`, `done > FILE`, `fi >
FILE`.)

## Scheduled jobs tests (2026-12-22)

`scripts/test-svc-schedule.sh` (0.2.62, S5, `docs/SERVICES.md` "Scheduled
jobs"): on the build machine, the schedule code of `svcmgr.h` compiled
with `scripts/svc-schedule-test.c`; 18 cases of `sched_parse` and
`sched_next` in America/New_York (each form, cron's lists, ranges, steps
and day names, the either-day rule, 29 February (the next leap year),
the nights daylight saving starts and ends, bad schedules refused).
`scripts/run-svc-schedule-test.sh`: `scripts/svc-schedule-test.sh` at the
console in QEMU: a unit with `every 10s` runs ten seconds apart, one
with a cron line for the next minute runs in it, `svc list` and `svc
status` show the next run, `svc run` runs one now, a disabled job runs no
more, the runs are in `logs -u`. Not tested: `persistent=yes` across a
restart, a clock changed while a job waits.

## USB hub test (2026-12-22)

`scripts/run-usb-hub-test.sh` (0.2.62, S4, `docs/DRIVERS.md` "USB hubs"):
QEMU with `qemu-xhci`, a `usb-hub` and the display bound keyboards
(`-vga none -device VGA,id=video0`, so QMP's `input-send-event` can name
a keyboard). A `usb-kbd` added behind the hub through the monitor
(`device_add usb-kbd,bus=...,port=1.2`), the kernel's line for it, typing
on it (`expr 41 + 1` gives 42), `lsusb`, removed (`device_del`: the
disconnect line, the device gone), added on another of the hub's ports
and typed on again. QEMU's own errors and QMP's answers are printed when
a step fails.

## Terminal wide characters test (2026-12-22)

`scripts/run-terminal-wide-test.sh` (0.2.62, S2 and S3, `docs/APPS.md`
"Terminal"): the desktop with a data disk holding Noto Sans CJK (copied
from the build machine to where the package `fonts-cjk` puts it) and a
text of four lines (`中a`, `xxa`, `e` with a combining acute and `x`, the
power sign and three CJK characters); Terminal shows it and the test
reads the screen: `中a` ends where `xxa` does (two cells), the CJK
character has ink (the fallback font, not an empty box), `éx` is
narrower than `xxa` (the mark takes no cell), the symbols are drawn.
`SHOTS=DIR` keeps the screenshot. The unit tests of `vt.rs` and
`wcwidth.rs` run on the build machine (rustica-apps builds for Rustica by
default: compile the two files with `rustc --test`); the toolkit's
fallback test is `cargo test --target x86_64-unknown-linux-gnu --lib` in
`rustica-ui`.

## Register dumps and Linux comparison tests (0.2.63, 2026-12-22)

`scripts/run-refcapture-test.sh` (AI2b R1 and R2, `docs/LAB.md`
"Register dumps", "Comparing with Linux"; on the build machine, a few
seconds): `tools/rx-refcapture.sh` on a fake sysfs (`RX_SYSFS`,
`RX_PROC`): an e1000e whose BAR 0 is a file and whose configuration space
holds a PCIe serial number, an RTL8125 (r8169) whose BAR cannot be opened
(as `CONFIG_IO_STRICT_DEVMEM` refuses). The capture: e1000e's STATUS read
from the BAR, its MAC left out, the serial zeros; r8169's registers
"blocked" and the note about `iomem=relaxed`; a codec; the manifest; the
.tar.gz; `--no-redact` keeps the MAC and serial. Then `diagcompare`
(built for the host) between the capture and a Rustica report: STATUS
differs, the noise register and a BAR listed apart, PCIe Link Control
differs, the serial never compared, the RTL8125 only in A, `--json`
parses, a report without registers refused. The comparison's unit tests:
`cargo test --target x86_64-unknown-linux-gnu --lib diagcmp` in
`rustica-apps`. On real Linux the script has not run yet (sysfs's
`resourceN` of a real BAR, `ethtool -d raw`, lspci's output).

In QEMU, the LB1 test (section 6c): `devctl dump` of edu (its ID register,
0x010000ed; the configuration space) and e1000e (STATUS read, the MAC
`(private)`, the serial zeros, `--private --json`), refused to a user who
is not root; `diagreport --registers`; `diagcompare` of two such reports
(nothing differs in the configuration space). The overflow test shows
FoxLabs' comparison table (`foxlabs --compare`).

## Crash log test (0.2.63, 2026-12-22)

`scripts/run-pstore-test.sh` (AI2b R3, `docs/LAB.md` "The crash log"):
five boots in QEMU at the console, OVMF's code and a copy of its variable
store as flash (so its variables are kept), `panic=1`, without
`-no-reboot`. Boot 1: "nothing from a previous boot", `dmesg --previous`
has none, `reboot --test-panic` refused to a user who is not root; as
root: the panic, kept in the firmware's variable too, the restart. Boot 2:
"the previous boot (1) ended in a kernel panic: ... a test panic", the
variable not told twice, `dmesg --previous` holds the `[PANIC]` line,
`diagreport --crash-scan` makes a crash report, a boot report holds
`logs/previous-boot.txt`; `reboot`. Boot 3: "ended with a restart or
power-off"; QEMU's `system_reset`. Boot 4: "ended without a shutdown or a
panic" with its last lines, the crash scan; another test panic, QEMU quit
within the second before the restart. Boot 5, QEMU started again (new
memory, the variable store kept): the region holds nothing, "the firmware
kept a kernel panic of boot 4", `dmesg --previous` its text. 23 checks.
The crash scan's parsing has a unit test in diag.rs (`previous_boot`).
Not tested: real firmware (whether it keeps RAM; its variable store's
limits), aarch64 and riscv64 beyond booting with it.

## Helix test (0.2.63, 2026-12-22)

`scripts/run-helix-test.sh` (T2, `userspace/rust/helix/RUSTICA.md`; about
4 minutes): hx in QEMU. At the console: `hx --version`, `--grammar fetch`
says the grammars are built in, `hx --health` finds the parser and the
highlight queries of all 21 grammars of `grammars.list`, a Rust file
opened is highlighted (several colours) with its status line, `:q`; a new
file: `i`, text, Esc, `:wq` (the file holds it), opened again, `x d`,
`:wq` (empty); Helix's log without a panic or error. Booted again into the
desktop: `terminal -e hx`, the file in the default theme's own 24-bit
colours (background, comment, keyword, number, string, each by its RGB
value), `x` and Space y put the line on the desktop's clipboard (OSC 52,
read back with `wintest p`), `:q` ends hx. 14 checks. `runtests helix`
(every build, every architecture): the version, the grammars, the Rust
and Python health, the clipboard provider. Not tested: the pickers
(Space f and the global search), splits, macros, long files, other
themes; aarch64 and riscv64 beyond `runtests helix`.

## Site suite test (0.2.63, 2026-12-22)

`scripts/run-site-suite-test.sh` (AI2b R5, `docs/LAB.md` "The site suite
every night"; about 10 minutes): `scripts/run-site-suite.sh` run twice in
QEMU on two pages served from the build machine (`--sites`, 35 s each).
The first run makes the baseline (exit 0). Then page A is broken on
purpose (another colour, a script error, a 12 s wait before the server
answers: a load time counts from the browser's start, 8-9 s in QEMU, so a
shorter wait was lost in it); page B stays. The second run must exit 1, its summary name page
A (the screen's regions, the new page error, slower) and not B, keep A's
screenshots (before and now) and log beside it, and become the baseline.
A third run with `--rules` (2026-12-22): page A, still broken, fails its
`load<=2` and `no-page-errors`, page B passes its own and is not named; a
rules file with an unknown rule stops before QEMU (exit 2, its line).
10 checks. Not tested: the default list over the internet, and cron (not
installed; the line is in `docs/LAB.md`).

## Firmware names and compatibility report test (2026-12-22)

`scripts/run-hwreport-test.sh` (FoxLabs AI1, `docs/LAB.md` "The
firmware's names and the compatibility report"; about 2 minutes): QEMU
given SMBIOS names of its own (with serial numbers and a UUID), an EHCI
controller and an empty NVMe disk. `hwinfo` shows OVMF's vendor and the
UEFI version, the computer's maker, model, version and family and the
board's; `--json` has them under `system.firmware`; the serial numbers and
the UUID are nowhere; `hwinfo --plain` names the EHCI controller "not
supported yet" in plain words and not the e1000e card; `rustica-install
--dry-run --yes` says how many devices are not fully supported and logs
them. 7 checks. Settings > About > Hardware is checked by the overflow
test (its report line against hwinfo's count, and nothing past its
column). The installer test's A1 goes through the installer's "This
computer" screen (Enter). Not tested: Explain clicked, aarch64 and riscv64 (the same code, their
firmware's SMBIOS not checked), a real PC's tables.

## Network boot test (0.2.63, 2026-12-22)

`scripts/run-netboot-test.sh` (AI2b R6, `docs/LAB.md` "Booting a test
build over the network"; about 3 minutes): QEMU with OVMF's code and a
copy of its variable store as flash, the kernel served from the build
machine by `tools/rx-netboot-serve.sh` (QEMU's user network). Boot 1 (the
disk): `efibootmgr -c -u URL --next` makes the entry, BootNext set, its
path `Uri(URL)`, not in BootOrder, the same URL again updates it;
`reboot`. Boot 2: the firmware fetched the kernel (the server's log: HEAD,
then GET), `[boot] started over the network from URL`, BootNext used up;
`reboot`. Boot 3: the disk again, the server not asked; `efibootmgr -B`
removes the entry. 16 checks. The server's refusals (another address:
403; `..`, hidden files, links out, folders: 404; POST: 405; a bad Range:
416; `/var/www` refused) were checked by hand with curl, not by a script.
Not tested: the PC's AMI firmware, a real network's DHCP, aarch64 and
riscv64 (they build the same detection, untested).

## Driver packages tests (2026-12-22)

`scripts/rpg-driver-test.sh` (0.2.62, P2, `docs/DRIVERS.md` "Driver
packages"; on the build machine, `rpg --root`, a few seconds): `rpg build`
refuses a driver package with a file outside `/drivers/NAME`, a program
others may change, a drivers.conf naming a program it lacks, a script; 1.0
then 1.1 installed, 1.0's file kept; `rpg rollback`: 1.0 again and held,
again: 1.1 (the two swap); installing 1.1 by name ends the rollback's hold
but not one of `rpg hold`'s; rollback refused with nothing kept, for a
package not installed, for one that is not a driver; removal takes the
kept files; the `hwdb` package holds `/var/lib/hwdb/rustica.tsv` and
nothing else; `rpg index` refuses a bad driver package.

`scripts/run-drivers-publish-test.sh` (the same, a throwaway key):
`fetch-drivers.sh` from a sample checkout (a driver `build.sh` makes for
three architectures, one for x86_64 alone, the hwdb); `publish-drivers.sh`
with nothing given makes empty signed indexes for both suites and every
architecture (a client reads them), again: nothing to do; `--add` into
testing only, a client installs from it its architecture's; the same
version with other contents refused, a package that is not a driver
refused; `--promote` into blackfox, one not in testing refused; `--keep 2`
drops the oldest from testing, the pool keeping what blackfox lists; the
client upgrades with 1.0 kept and rolls back to it; `boot-drivers.sh`
(2026-12-23) takes the `Boot: yes` package's newest version per
architecture and suite (its drivers.conf naming `/boot/drivers/NAME`, its
VERSION), and refuses another key (PEM), a changed package file, leaving
nothing; a repository with no indexes: none. 23 checks.

`scripts/run-boot-drivers-test.sh` (2026-12-23, QEMU, the console, an
edu device): test-edu marked `Boot: yes` published (1.0, then 1.1 whose
driver ends at once), repo1's taken by `boot-drivers.sh` and built into a
kernel (`RUSTUX_BOOT_DRIVERS`, into `$BOOT_TARGET`): at boot the image's
copy (`/boot/drivers/test-edu/edu`) drives the device; `rpg install` of
the same version leaves the same driver process; 1.1 takes it and ends 5
times, and devmgr falls back to the image's copy rather than `/bin/edu`;
`rpg remove`: the image's copy again; the package's long name (37
characters): `devctl` shows the whole 64-byte path of its drivers.conf.
10 checks.

`scripts/run-drivers-test.sh` (QEMU, the console, an edu device): the
two repositories made so (test-edu 1.0, a copy of `/bin/edu`, and the
hwdb; then 1.1, whose driver ends at once) on a FAT disk; the image's
`drivers.list` line pointed at the first: `rpg update`, `rpg list --kind
driver --available`, `rpg install test-edu hwdb` (rpg's rescan), `devctl
restore` gives the device to the package's driver, hwinfo reads the hwdb
package's line; the second: `rpg upgrade` to 1.1, whose driver ends 5
times, and devmgr falls back to `/bin/edu`; `rpg rollback` refused to carol
with a wrong password, done for erin (group sudo) with hers through the
installer service: 1.0 back, held, devmgr giving the device to it again;
`rpg upgrade` leaves it, `rpg install` ends the hold; the service's log
says who. 16 checks.

devmgr's fallback is in the LB1 test (section 6b, QEMU): a package's
driver that ends 5 times in a row gives the device back to the image's
`/bin/edu` (`devctl` and an event say so), `devctl rescan` leaves it while
the program's file is the same, and tries the package's again once the
file is replaced.

## Mod test (2026-12-22)

`scripts/run-mod-test.sh` (0.2.62, P1, `docs/MODS.md`): a mod (a theme,
BlackFox with a blue panel, and a green wallpaper) made with `rpg build`
on the build machine, on a data disk; the desktop in QEMU: `rpg install`
puts it in `/mods/ID`, `theme list` lists its theme "from the mod",
`theme --desktop` turns the panel blue on the screen, `settings
--wallpaper` with its picture turns the desktop green, `rpg remove` takes
it and its theme away. The checks of a mod's files (`modpkg.rs`) have a
unit test in rpg (`cargo test`).

## TinyCC test (2026-12-22)

`scripts/run-tcc-test.sh` (0.2.62, P3, `docs/TCC.md`): the package `tcc`
on a data disk, installed in QEMU; hello compiled and run; a program of
the C library's common parts (a constructor, the heap and qsort, floating
point and the maths functions, files, errno, four threads with a mutex
and thread-local variables, arguments, the environment, its exit status)
compiled with `-Wall -O2 -lm -lpthread` and run; two objects linked; the
same program with `tcc -run` (without thread-local variables); a compile
error with its file and line.

## UI overflow test (2026-12-22)

`scripts/run-ui-overflow-test.sh` (0.2.62, G4, `docs/DESIGN.md` "Dialogs
and the overflow check"): the desktop in QEMU; FoxLabs with 24 reports
sent and its "Clear every report?" dialog (`foxlabs --tab reports
--confirm-clear`) maximized and tiled: every button inside the box. Then
each section of Settings, each tab of FoxLabs, FoxDen's Home, Updates and
Drivers, Files, Terminal and the Log viewer started with
`RX_UI_CHECK=overflow`, tiled to half the screen and maximized: no
`ui: overflow` line. Slow (about 25 minutes: everything is typed at the
console). Since 0.2.63 also with an edu device: a `diagreport
--registers` report and a copy of it as a Linux capture, FoxLabs' Reports
tab listing it and `foxlabs --compare` showing the comparison.

## Browser tabs test (2026-12-22)

`scripts/run-browser-tabs-test.sh` (0.2.62, G1, G2, G6, `docs/BROWSER.md`
"0.2.62 group 1"): page errors with their stacks, a second browser (no
crash counted), the tab's menu, and Mute on a page and its frame (the
screen's colours say which of the two plays).

## Workspaces, tiling and overview test (2026-12-22)

`scripts/run-workspace-test.sh` (0.2.60, V3-V6, `docs/WINDOWS.md`): the
desktop with a USB tablet. The default panel's workspace buttons (the
first pressed); Super+T with one `wintest` window (it fills the work
area), a second (each takes half), Super+T again (both back to their
places, the compositor's `untiled to` lines); Super+W (the overview's
workspace strip) and Esc; Super+Shift+2 moves the focused window, the
panel's "2" shows workspace 2, Ctrl+Alt+Left goes back; `tiling=auto`
then `tiling=off` written into `~/.config/rustica.conf` (read again
within a second); `style=topbar` in `panel.conf` (the fox in the top
bar, the dock started) and `style=classic` (the dock stopped). About 4
minutes.

## Web apps test (2026-12-22)

`scripts/run-webapp-test.sh` (`WEBAPPS.md`): a test web app built on the
host with rpg (`cargo build` for the host first), its Scope, Sign-In and
an outside site served over HTTPS from the host (a test CA), its icon one
colour and its bridge a line. First, that Guacable (`com.guacable.app`,
preinstalled) was installed as the system started. The eight checks of WEBAPPS.md: installed
from the file, `launcher --list` lists it with `appctl run`; started with
`appctl webapp`: the start page, the toolbar in its Theme-Color and no
tab strip or address bar, the bridge ran (with `navigator.standalone`
and display-mode: standalone), its icon on the panel; a link inside the
Scope stays, one outside opens a browser window (closed again, the app's
page unchanged); a Sign-In page loads in the window without the bridge,
its redirect back stays; cookies apart (a page colour says which cookies
came); started again: appctl says its window was brought forward and the
compositor logs it; quit after Super+T filled the screen and started
again: still signed in, the size kept (900x600 the first time, wider the
second); the user agent, appctl's `url` lines, the profile's folder.
`SHOTS=DIR` keeps screendumps. About 8 minutes.

## Filesystem service test (2026-12-21)

`scripts/run-fsd-test.sh` (plan 0.2.58 L1-L3, the PC's lockup): the
desktop on an ext4 root (`root=UUID`) with a USB tablet. The browser
sandboxed and tiled right, a desktop folder dropped on it; three FoxLabs
"all" reports by a user through sudo and 200 `ls /boot` (fsd once freed
the boot image's top directory twice); `fshold` fills fsd's connections
(opens fail with "Too many open files", fsd warns in the kernel log,
programs start again once they are closed); a root-only
`mkdir /run/fsd-test-pause` makes fsd answer nothing for 25 s, and init's
watchdog must say so ("has not answered for 1x s") and then "answers
again" (2026-12-22). Passes when the kernel log
has no "filesystem service ended" and no bad free.

## Leak test (2026-11-26)

`scripts/run-leak-test.sh`: the desktop in QEMU; from the console 40
windows (`wintest`) opened and killed and 10 sandboxed apps (the Image
Viewer) started by `appctl` and ended: fsd's connections (`df -i /`) the
same afterwards (10 at most more) and no "Bad file descriptor" (the
desktop PC's "appctl: Bad file descriptor" and freeze). About ten seconds
a window under emulation, so it is a test of its own.

## Appearance test (2026-11-24; themes 2026-11-25)

`scripts/run-appearance-test.sh`: the desktop in QEMU. The Rustica theme,
the fox wallpaper and the panel's fox button by default; a right click on
the wallpaper opens the desktop's menu, whose Change background... opens
Settings > Appearance with a preview card for each of the five themes;
there Dracula and then Forest change the panel and the title bars at once
(the title bar in the theme's `bg` since 0.2.60's frame, V2; the test
looked for `surface` before); a theme of our own ("Night Moss", its background
typed as a hex code, the preview following) is saved in
`~/.config/rustica/themes/night-moss.theme` and used; the Arctic wallpaper
goes with it; a picture of the user's (a screenshot in `~/Pictures`), its
path typed in the picture field, becomes the wallpaper as
`~/.config/rustica/wallpaper-N.qoi`, and so does `settings --wallpaper
FILE` (what Files > Set as wallpaper runs); `theme list` shows the five
and ours, `theme --desktop rustica` sets the desktop back and `theme
--console sakura` the console's own colours (`/etc/console-theme`); Log
out on the live system offers Continue as root, without a password.
`SESSION.md` "Appearance".

## Port check (porting preparation)

`scripts/check-ports.sh` (no QEMU; needs clang): compiles the C library
and every C program for aarch64 and riscv64, and `cargo check`s every
Rust program for `aarch64-unknown-linux-musl` and
`riscv64gc-unknown-linux-musl` (`--quick`: C only). It fails on `asm!` in
the Rust programs, on a C program that does not build (except those in
`userspace/X86-ONLY`) and on one in that list that does. The kernel's
side, no `asm!` outside `src/arch` beyond `src/arch/NOT-YET-MOVED`, is
checked by `build.rs` on every build. docs/PORTING.md.

## aarch64 test (port steps A1-A7b)

`scripts/run-arm64-test.sh` (QEMU `virt` with AAVMF, GICv3 then GICv2,
four CPUs; needs `qemu-system-aarch64`, clang, lld, the aarch64 libgcc,
`socat`, `python3`). It runs `check-ports.sh --quick` and `ARCH=aarch64
userspace/build.sh` first, then checks the boot (firmware, memory, the
interrupt controller, the timer, the CPUs), six copies of the EL0 test
program, `/bin/init` up to the shell with a USB keyboard on QEMU's xHCI
(PCI through ECAM), and `libctest`, `objtest`, `ipctest`, `threadtest` (since
0.3.0 also two threads reading one channel, with small and large buffers;
a buffer unmapped and protected by another thread while the kernel copies
into it, which stopped the machine before; `vmar_protect` against an
unmap, which left page-table entries behind),
`systest` and `smptest` typed at the shell, `sshd` refusing to run
(2026-12-23: `svc status sshd` "it refused to run", its "not started"
line in `logs -u sshd`, no restart); in the GICv3 boot also the
command tests (`runtests`, the test disk attached as on x86-64) but
`cxx`, which waits for libc++ on aarch64; in both boots
`edutest` (MSI through the ITS, then GICv2m). The kernel
is passed with QEMU's `-kernel`, which the firmware runs as a UEFI
application: no boot disk, so the test disk is `vda` as on x86-64. The Rust programs are used as `ARCH=aarch64
userspace/build-rust.sh` last built them. A third, short boot starts
from an image (mtools) through rboot as `BOOTAA64.EFI`: its menu, its
entry's kernel and options, the shell.

The desktop test runs on aarch64 too: `ARCH=aarch64
scripts/run-desktop-test.sh` (QEMU virt, virtio-gpu-pci, USB keyboard
and tablet; the same 28 checks, its pauses and time limits three times
x86-64's: `TIME_SCALE`), and on riscv64: `ARCH=riscv64
scripts/run-desktop-test.sh` (QEMU virt with a device tree, EDK2's
RISC-V firmware, the same devices and checks; the kernel
`run-riscv64-test.sh` built). With `GPU=ramfb` (aarch64, riscv64;
2026-12-20) the screen is the firmware's framebuffer instead (UEFI GOP
on QEMU's `ramfb`, no virtio-gpu): the kernel's text console and the
display service on it, at 1024x768 (`video=1024x768`: ramfb offers no
1280x800); the test's places on the panel are measured from the
screen's bottom and right (`SCREEN=WxH`, which `GPU=ramfb` sets).

## riscv64 test (port steps R0-R6, R8; R7: the desktop test above)

`scripts/run-riscv64-test.sh` (QEMU `virt` with EDK2's RISC-V firmware
on OpenSBI, four harts with Sv39 and no Svadu (`-cpu
rv64,sv48=off,svadu=off`, as the VisionFive 2's U74), booted three
times: with ACPI, QEMU's default, with `acpi=off`, a device tree, and
with a device tree and no Sstc (`sstc=off`, as the U74: the tick through
SBI TIME); needs `qemu-system-riscv64` and `qemu-efi-riscv64`,
`python3`). It runs `check-ports.sh --quick`, builds the kernel for
`targets/riscv64gc-unknown-uefi-elf.json` and makes it a UEFI
application with `scripts/elf2efi.py`, checks that rboot builds and
converts too (R0), then boots the kernel with `-kernel` and checks R1:
SBI and its debug console, the firmware's tables (ACPI's RHCT and MADT,
or the device tree), the boot hart (0 or 1: OpenSBI's pick) and the
timebase, ExitBootServices, the page allocator, the heap, the
self-tests (heap, pages, the clock, the FP registers); and R2: Sv39 on,
the direct map and the device window at their addresses, the image moved
to `KERNEL_VBASE` and running there on its own stack, the identity map
dropped, the heap in the direct map, the self-tests (the image mapped
high and not at its load address any more, one page through the direct
map and the device window, a user address space with the kernel half
shared: a page mapped, made read-only, unmapped, its tables freed);
and R3: the trap entry (a breakpoint trapped and stepped over, the
registers kept), the PLIC and the boot hart's context (from the device
tree; QEMU 8.2's ACPI tables describe no PLIC, so the ACPI boot has no
device interrupts and says so), the tick by `stimecmp` or SBI TIME (100
ticks in about a second by the counter), the UART's interrupt through
the PLIC (claimed and completed), no interrupt without a handler; and
R4: the other three harts started with SBI HSM (whichever one booted),
each one's own tick, an IPI to each, a TLB flush on every hart; and R5:
six copies of `src/arch/eltest.c` in U-mode (a system call, the BSS paged
in on demand, FP kept across preemption, the programs together on more
than one CPU, every one exited), then `/bin/init` from the boot image
to the shell's prompt (init starting every service it starts; the C
programs from `ARCH=riscv64 userspace/build.sh`, the boot image built
into the kernel), and R6 so far: a virtio disk and network card, an NVMe disk (the test
disk again; behind a PCIe root port, as on a board) and an empty SATA
disk on QEMU's ich9-ahci (behind a PCI bridge at device 2, so its pin
is swizzled), on PCI (the
device tree's ECAM) on their wired interrupts through the PLIC (no
driver falling back to polling), a USB keyboard on QEMU's xHCI (the
kernel's driver) typed on through QEMU's monitor (`sendkey`), and, typed on the serial terminal (a
socket; by the UART's receive interrupt), `echo`, `lsblk`, `ip addr`
and `ping 10.0.2.2` (netd on virtio-net: the Rust programs from
`ARCH=riscv64 build-rust.sh`), no service failed but `sshd`, which
refuses to run (2026-12-23: `svc status sshd` "it refused to run", its
"not started" line in `logs -u sshd`, no restart), the command tests
(`runtests`, all but cxx, on the test disk from `make-test-disk.py`,
`snapshot=on`; up to 25 min), then `mkfs.ext2 -I` and `fsck.ext2` on the
disk; the NVMe disk's first 4 MiB read (the host's md5), the SATA disk
written and read back (md5), `mkfs.ext2` and `fsck.ext2` on it; then QEMU is stopped (up to 180 s a boot
for the prompt). R8: on every boot the firmware's runtime services
moved to kernel addresses (`SetVirtualAddressMap`), and on the
device-tree boot `efibootmgr -t 4` writes a firmware variable that
`efibootmgr` reads back; then a fourth boot, from a live image
(`RUSTUX_ARCH=riscv64 build-live-image.sh` with a split kernel built
for it) on virtio-blk: the firmware starts rboot as
`\EFI\BOOT\BOOTRISCV64.EFI`, its menu, the server entry chosen by
pressing 2 on the serial terminal, the kernel reading `system.img`
from beside it (`bootfs=`), the shell's prompt. On the ACPI boot QEMU 8.2 has no MCFG (as no PLIC), so
PCI is not tested there; the test says so. An early trap, a kernel
exception or a program's fault fails it. Needs socat. It does not build
userspace: run `ARCH=riscv64 userspace/build.sh` first after a change
there (the image holds what is built). Each boot's console is kept in
`$LOGDIR` (`/tmp`) as `run-riscv64-test-NAME.log`; set LOGDIR, not
TMPDIR, to a long path: QEMU's sockets are in TMPDIR and a Unix
socket's path is at most 107 characters. Before booting, it
checks that the kernel never uses gp (`llvm-objdump`: only the trap
frame's save and restore, and a new program's zero). The device-tree
boots are the ones that count (the first board has one); the ACPI boot
checks ACPI's tables. Without the firmware it stops after the builds
with exit code 2
(`RISCV64_FIRMWARE=DIR` names another folder holding
`RISCV_VIRT_CODE.fd` and `RISCV_VIRT_VARS.fd`). docs/PORTING.md.

## Apps from outside FoxDen test (FoxDen step FD7c)

`scripts/run-sideload-test.sh` (QEMU, the live desktop, a FAT disk: a
FoxDen stand-in, an app source signed by a key put in
`/etc/rpg/store-keys`; a third party's source; package files). `rpg list
--apps --available` shows From; FoxDen's `org.test.store` is not shadowed
by the third party's newer one, installs from FoxDen without the warning
and is not upgraded from the third party; a package file installs with the
warning (Installed-From: file); a package file of the FoxDen app is
refused; the third party's own app installs with the warning. carol is
refused a package file, root sets `rpg config outside anyone`, carol
installs one with no password, is still refused one asking for
`files:home`, and cannot change the setting; `rpg list --apps --file`.
Developer mode: carol's `appctl view --dir` (the folder read only, not her
home), `appctl run --dir` (6*7 = 42 typed), not installed. `foxden
FILE.rpg` says the app is not from FoxDen.

## Outside developers test (FoxDen step FD7a)

`scripts/run-outside-test.sh` (QEMU, the live desktop, a FAT disk with a
test apps repository). On the host: a developer's folder (the Calculator's
source as `io.github.alice.dice`) is signed with her key and `rpg dev
verify` passes; `scripts/build-outside-app.sh` builds it from source and
`rpg dev check-package` passes; a folder changed after signing, a package
with a file the folder lacks and an app outside its developer's namespace
are refused; `scripts/fetch-outside-apps.sh --from` takes it and
`publish-apps.sh --add` publishes it beside the project's apps, with its
sources (its signed folder; the project's namespace refused). In QEMU: `rpg show` lists its developer and
source, it installs and runs sandboxed (12+30*2 = 72), and a 1.0.1 of the
same ID from another developer is refused by `rpg upgrade`. Needs cargo
with rust-src and gcc (the build), like `userspace/build-rust.sh`.

## Open with test (FoxDen step FD6b)

`scripts/run-openwith-test.sh` (QEMU, the live desktop): the installer
service installed the Text Editor and the Image Viewer at its start (from
`/usr/share/rpg/apps`, noted in `/var/lib/rpg/preinstalled`; `/bin/editor`
and `/bin/viewer` are gone). `appctl view ID FILE` puts the file in the
view read-write; a folder, a path with `..` and a missing file are
refused. `appctl open` gives the editor `~/Documents/a.txt`, which it
changes and saves in place, and the viewer one of two pictures, of which
it sees one. A new text is saved through the chooser (`Untitled.txt`, in
Documents), saved again shorter (no old bytes left), and Ctrl+O opens
`a.txt` through the chooser. An app removed is not installed again when
the installer service restarts. `$SHOTS=DIR` keeps screendumps of both.

**Known failure (2026-11-27, step S1; to be fixed):** section 4 fails in
about two runs of three ("Save asks with the chooser ..." and the checks
after it). The Text Editor started right after the Image Viewer closes
never shows its window and spins at full CPU, apparently while it loads
its font; an app started after any other window works. W1 (`8f9d31d`)
passes every time, and W1 with only S1's `userspace/apps/bin/viewer`
fails every time: the viewer's source did not change, only its build
(rustica-ui gained code it does not use), so the new layout exposes a
timing race rather than causing it. Ruled out: the editor (W1's hangs
too), the compositor (W1's too), soundd, the browser app, the pointer
and window position, the font files, system calls and page faults (the
stuck editor makes few of either). Any instrumentation of the kernel's
page freeing hides it, and it happens on one CPU too: most likely a race
in the kernel or fsd while one process is torn down and the next starts.
To reproduce: a worktree at `8f9d31d` with S1's `viewer` copied into
`userspace/apps/bin`, the kernel built, this test run.
WF2 (2026-12-04): while it spins the editor's memory grows steadily and
the CPU is in the kernel's `vmar::find_gap`: malloc maps every block over
4 KB on its own, so the editor holds thousands of mappings, and each new
one searched them all from the start. `find_gap` now starts at the
search's start; the loop goes on (something keeps allocating, most likely
the font loading), still about one run in two.

## FoxDen test (FoxDen step FD5)

`scripts/run-foxden-test.sh` (QEMU, the live desktop; it needs openssl
and cargo): an apps source made on the host (the Calculator and the System
Monitor with their icons and screenshots, and a test app asking for
`files:home`) on a second disk. FoxDen lists its three apps, all three
under Home's "Recently updated" (the index's Published dates, today here;
2026-12-23), and opens the Calculator's page; Install installs it (its icon and screenshot cached in
`~/.cache/foxden`), Applications lists it, Open starts it sandboxed;
Remove (after the question) removes it. carol's FoxDen asks for an
administrator for the `files:home` app; with erin's name and password in
its sheet the app installs; on Installed carol turns its network
permission off, and `appctl` then gives it `files:home` only.

## Updates test (package step E6)

`scripts/run-updates-test.sh` (QEMU, the live desktop; it needs openssl
and cargo): a second disk holds a package `hello-up 1.0` and a repository,
made with the host's rpg and signed with a test key, with `hello-up 1.1`,
which needs a new package `hello-dep`. At the console the test installs
1.0, makes the repository the only source and the installer service's
daily check come at once; the check finds both packages (`updates`), the
panel shows "Updates (2)" and a notification says so (the log), a user
who is not an administrator and an administrator with a wrong password
are refused (`updates install -S`), and Settings > Updates, as root,
installs them: 1.1 and hello-dep are installed, `updates` says everything
is up to date and the panel's button goes. Then (2026-12-20) Settings >
Updates > Sources: the source's Edit fills the form, its suite changed
to blackfox and saved (`rpg source edit`, the keyboard only), and `rpg
source list` shows the line changed. The test waits for every app that
comes with the system (`/usr/share/rpg/apps`) before it restarts the
installer service (2026-12-20: it waited for sysmon, no longer the last,
and the restart then came in the middle). Not covered: a new system
image there (the live system has none installed: the install test covers
images), Settings as a user with a password (the apps test covers that
bar).

## Publishing test (package step E5)

`scripts/run-publish-test.sh` runs on the host alone (no QEMU; it needs
openssl, cargo, the kernel and rboot built): `scripts/publish-repo.sh`
into a web root of its own with a test key. A key inside the web root
and a key that is not the trusted one are refused; 0.1.1 is published and
a client (`rpg --root`, with only the public key) reads the index and
installs the system from it; publishing 0.1.1 again does nothing; after
0.1.2-0.1.4 three versions are kept and 0.1.1's files are gone; the
client's `rpg upgrade` brings 0.1.4; a package changed on the server is
refused by the client (`RELEASES.md`). Since 2026-12-20 (the stable
suite's rename): `--suite stable` publishes into blackfox and redfox, each
signed and read by a client under its own name; an empty `dists/blackfox`
gets redfox's versions on a promote; a second promote says "published in
blackfox,redfox already". Since 0.3.0: with `--sources` an old server
package version no build's `PACKAGES.txt` lists leaves the index and the
pool, and the apps' sources (`source/ID/VERSION`, the tree they were built
from) come with them, go with their version, and a version without them
is left out (`RX_SOURCES_TEST=1`: no third-party archive in the tests).
Since 2026-12-24 an outside app (the Calculator under another ID, its
sources beside it): published with `--add`, kept by a run without it;
without its sources it stops the run, the index unchanged; `--drop
ID=VERSION` and `--drop ID` take it out with its sources; a `--drop` of
nothing published or of the project's own app is refused.
The package counts the checks expect come from
the tree (the server packages listed in `make-server-packages.sh`, the
apps), so a new package does not break them.

## Version order test (2026-12-23)

`scripts/run-version-order-test.sh` runs on the host alone (no QEMU; it
needs openssl, cargo, the kernel and rboot built), with throwaway keys:
each script that picks or keeps package versions, given versions where
rpg's order and `sort -V`'s differ, picks rpg's; each check also checks
that `sort -V` would have picked otherwise. `rpg newest`: `1.0+b1` over
`1.0-1`, `1.0a` over `1.0-9`, `1:0.1` over `2.0`, and the pairs where the
two agree (`1.0.0-10` over `1.0.0-9`, `1.0` over `1.0~rc1`, `1.0.0` over
`1.0`: these prove nothing about the scripts, so they are not used
there). `publish-repo.sh --keep 2` after `0.2.900-9`, `0.2.900a`,
`0.2.900+b1` keeps the last two (`-9` gone from the pool), then refuses
`0.2.900-10`; `publish-apps.sh --keep 2` keeps the Calculator's `1:0.1-1`
and `1:0.1+b1` over `2.0`; `publish-drivers.sh --keep 2` keeps `1.0a` and
`1.0+b1` over `1.0-9`, and `boot-drivers.sh` takes `1.0a` over `1.0-9`;
`release.sh --test`: `--index` (the fixed name at `0.2.900+b1`,
releases.json and SHA256SUMS in rpg's order), `--promote` (`0.2.900+b2`
over `0.2.900-10`; stable keeps three, `0.2.900-9` to the archive), a
promotion of `0.2.900-1` after `0.2.900+b2` refused, `--version
0.2.900-1` refused and `0.2.900+b3` taken. The lab builder, which has
no rpg (its own order of `0.N.N` and a development build's `0.N`, nothing
else; `LAB.md`): `labbuildd` (no workers) lists SDKs `0.1 0.2.9 0.2.10`
in order and leaves out `0.2.62-1` and `0.2.x`, gives each system the
newest SDK not newer than it, refuses a system version `0.2.62-1`;
`rx-checkbin` refuses an SDK stamp `0.2.62-1` and `--target 0.2.62+b1`.
26 checks.

## Packages test (steps E1 and E2)

`cargo test` in `userspace/rust/rpg` checks versions (Debian's order),
control files and the tar. `scripts/run-packages-test.sh`
(`PACKAGES.md`; it needs cargo to build rpg for the host) builds a
package on the host with the host's rpg (the host's `tar` must read it)
and puts it on a FAT disk, then boots QEMU three times with the root on
ext4. Boot 1 (`/usr/share/rpg/tests/boot1.sh`): the host's package
installs (its postinst runs; `rpg owner`, `files`, `verify`); version
1.1-1, built in Rustux, upgrades it: a configuration file changed by the
administrator is kept and the new one written beside it as `.rpg-new`,
an unchanged one replaced, a dropped file gone; a package with a file of
another, and one with an unmet `Depends`, are refused; `rpg remove`
refuses while a package needs it, then removes both, keeping the
configuration files until `--purge`; a user cannot install. Then a
300-file upgrade is paused half-way through its renames
(`RPG_TEST_PAUSE`) and QEMU killed: a power cut. Boot 2: `rpg fix`
finishes it (every file version 2, no `.rpg-tmp` left); another upgrade
is cut while its files are being written. Boot 3: `rpg fix` undoes it
(version 2 untouched), `big` is removed, poweroff. Boot 4 (step E2,
`boot4.sh`, a virtio-net card): the host builds repositories with its
rpg (`rpg index`), signs them with a test key (`openssl pkeyutl -sign
-rawin`) and serves them over HTTPS with a test CA's certificate for
10.0.2.2, at one address whose contents the guest switches (`curl
.../switch/NAME`). The image's default source and archive key are
listed, then replaced with the test ones (`rpg source`, `rpg key add` of
a PEM key); `rpg update`, `search`, `show`, `install -y hello` brings
`libgreet` with it (marked as installed for it), `policy`; a newer
release: `list --upgradable`, a held `libgreet` keeps hello's upgrade
back while `tool` upgrades, then `upgrade` brings hello 2.0 and the new
`libcolour`; `autoremove` after removing hello; no answer to the
question installs nothing; an index changed after signing and a Release
signed by another key are refused (exit 1, the lists from before kept),
a package changed in the pool is refused at download; without the CA the
certificate is refused; `nobody` can search but not update. Then
(2026-12-20) the installer service switches the Rustica line to testing
and back, `rpg source edit 1` changes it to blackfox (and refuses an
ftp:// address), stable keeps a blackfox line on blackfox, testing then
stable gives redfox again, and `updates.conf`'s channel is checked. The host's
`e2fsck -f` finds the disk clean.

## Run in QEMU

```bash
./test-qemu.sh          # builds rustux.img, boots it, checks the log for [TICK]
```

USB keyboards: add a controller and devices, e.g. a keyboard behind a hub, and turn off PS/2 so typing can only come through USB:

```bash
qemu-system-x86_64 -machine q35,i8042=off ... \
  -device qemu-xhci,id=x -device usb-hub,bus=x.0,port=1 \
  -device usb-tablet,bus=x.0,port=1.1 -device usb-kbd,bus=x.0,port=1.2
```

The monitor commands `device_del` / `device_add` on the hub simulate a KVM switching away and back. The boot log lists each device (`[USB] Port 5: ...`, `keyboard 0627:0001 ready`).

Try different memory sizes too: the PMM is built from the firmware's memory map, so `-m 128M`, `-m 512M` and `-m 6G` (memory above 4 GiB) exercise different layouts.

Manually:

```bash
qemu-system-x86_64 -machine q35 -m 512M -smp 1 \
  -bios /usr/share/ovmf/OVMF.fd \
  -drive file=rustux.img,format=raw \
  -debugcon file:/tmp/rustux-qemu-debug.log \
  -no-reboot
```

To build an image by hand:

```bash
dd if=/dev/zero of=rustux.img bs=1M count=64
mkfs.fat -F 32 rustux.img
mkdir -p esp/EFI/BOOT && cp target/x86_64-unknown-uefi/release/rustux.efi esp/EFI/BOOT/BOOTX64.EFI
mcopy -i rustux.img -s esp/EFI ::
```

### Expected debug output

The kernel writes progress to the QEMU debug port (0xE9). A good boot looks like this (heap and PMM lines omitted):

```
EBS OK
[PMM] UEFI memory map: 9 free regions -> 8 arenas
[PMM]   0x100000 - 0x800000  7 MiB
...
[PMM] Usable: 454 MiB, page records: 2748 KiB at 0x1b8c6000
[VM] Kernel page tables active, physical memory mapped at 0xffff800000000000
[VM] Kernel image relocated to 0xffffffff80000000
[STACK] Switching to kernel stack: vaddr=0xffff800000442000 size=0x40000
[INIT] Heap at physical 0x1780000
[INIT] Heap initialized successfully (MB: 0x1A)
[DMA] Self-test passed
[1/5] Setting up GDT...           ✓ GDT configured
[2/5] Setting up IDT...           ✓ IDT configured
[3/5] Installing timer handler... ✓ Timer handler at vector 32
[3.5/5] Installing keyboard handler...
[3.6/5] Installing syscall handler...
[4/5] Initializing APIC...        ✓ APIC initialized
[4.5/5] Configuring keyboard IRQ... IRQ1 → Vector 33
PS/2: test=55 cfg=77->65 port=00 kbd=FA
[5/5] Configuring timer...
[DISPLAY] Text console initialized
[INIT] init started
[TICK]
```

The screen turns red at UEFI entry and green after ExitBootServices; white bars then appear one by one along its top as the kernel sets up its memory (seven at most), then the console clears to the Dracula background, shows each boot step (`[boot] Local APIC`, `[boot] Timer`, ...) and the shell prompt (`rustux >`) appears. Try `help`, `ls /bin`, `echo hi > /tmp/a`, `cat /tmp/a | upper`, `fstest`.

A CPU exception in a user program makes the shell print `[crashed (CPU exception): -1025]`; the kernel prints a `[FAULT] ...` line with RIP, error code and fault address on the debug port; the shell keeps running.

## Debugging techniques

**Watch CPU exceptions and interrupts.** Add `-d int,cpu_reset -D /tmp/qemu.log`. Each line shows the vector (`v=0e` page fault, `v=0d` general protection, `v=06` invalid opcode, `v=20` timer, `v=21` keyboard), the privilege level (`cpl=3` is userspace), `IP` and `CR2`.

**Use the QEMU monitor.** Add `-monitor unix:/tmp/mon.sock,server,nowait`, then send commands with `socat`:

```bash
m() { echo "$1" | socat - UNIX-CONNECT:/tmp/mon.sock; }
m stop                       # pause the CPU
m "info registers"           # RIP, RSP, CR3 ...
m "gva2gpa 0x401000"         # where does a virtual address map in the current CR3?
m "xp /16xb 0x2001000"       # dump physical memory
m "sendkey h"; m "sendkey ret"   # type into the guest
m "screendump /tmp/screen.ppm"   # capture the framebuffer
```

**Debug with GDB.** Add `-s -S` to QEMU and attach with `gdb` → `target remote :1234`.

**Inspect the binary.** `objdump -d target/x86_64-unknown-uefi/release/rustux.efi | head` shows whether the kernel was optimised away (a tiny `.text` ending in a `hlt; jmp` loop is the panic handler).

## Troubleshooting

| Symptom | Likely cause |
|---------|--------------|
| `rustux.efi` is a few KB | Something on the entry path always panics (e.g. `mem::zeroed()` of a reference, `uefi::system::with_stdout` after ExitBootServices); the optimizer removed the rest |
| QEMU exits right after a step (with `-no-reboot`) | Triple fault; run with `-d int,cpu_reset` and look at the last exception |
| `bin/init missing from the boot image` (kernel panic) | `userspace/bin/` is empty: run `userspace/build.sh` |
| `[FAULT] ... in KERNEL mode` | Kernel bug; the line shows RIP and (for page faults) the address |
| A program crashes at once | Built with the `syscall` instruction instead of `int 0x80`, or not with `userspace/build.sh` |
| Triple fault on the first interrupt from user mode | TSS/IDT/GDT descriptor wrong for an upper-half address (the TSS descriptor once dropped bits 63:48 of its base) |
| No `[TICK]` | LAPIC timer not configured, or interrupts not enabled |
| `[PMM] OUT OF MEMORY` | The line shows what was asked for (pages, flags) and how many pages are still free |
| `PS/2: test=55 ... kbd=FA` | 8042 self-test passed (`55`), keyboard port OK (`00`), keyboard acknowledged scanning (`FA`); `--` means no reply |
| `[DMA] SELF-TEST FAILED` | Contiguous or below-4 GiB allocation broken in the PMM |

## Browser test (2026-11-26)

`scripts/run-browser-test.sh` (phase W, `docs/BROWSER.md`): QEMU with the
desktop, user networking and web servers on the host (HTTP, and HTTPS with
a certificate for 10.0.2.2 from a test CA the script makes). From the
console: NetSurf is the app `org.rustica.browser`, installed as the
system starts, and `browser --which` names it; `curltest` refuses the
unknown CA, the CA is added to `/etc/ssl/certs/ca-certificates.crt` (the
sandbox sees it); `browser URL` shows a page over HTTP (its box and heading
counted by colour, its text); the pointer over its link is the hand (three
pixels of its palm); a click on the link downloads a 2.5 MB file into
`~/Downloads` (sha256 against the host's, no `.part` left); a URL typed
into the address bar loads a page over HTTPS; a local file opens by its
path (`appctl open`); a page with `overflow` on its body has one scrollbar
(from the page's colour to the window's border no more than the window's
scrollbar); a heavy page (160 pictures from 40 host names, each looked
up through a DNS server the script runs on a high port of the host,
`*.rx.test` (since 2026-12-19: a relay the guest fetches from the test,
`scripts/test-progs/dnsrelay.c`, answers on the guest's port 53 and asks
it there, so the test needs no root; it is built against
`userspace/build/libc.a`, so `userspace/build.sh` first), over
connections kept open; `HEAVY_HOSTS=300` for more names), then another
site typed into the same window, then Back (2026-11-27: after a heavy site
the browser resolved nothing more on the hardware), then a search result
linked through DuckDuckGo's redirect (`duckduckgo.com`, answered by the
same DNS server) opens the result itself (2026-12-04); then 1000 sockets held open by `sockhold` while a name is looked up and a page fetched (2026-11-29: netd stopped answering past about 510 sockets, `docs/NETWORK.md`);
JavaScript (2026-11-30, W2a): a page whose scripts color a box as it
loads, check `querySelector` and the other polyfills and `localStorage`,
fetch the server's page with `XMLHttpRequest` (status, text, a header; a
request to another origin refused), add an element from a timer and color
a box when it is clicked, each counted by color; the clipboard (W2b): the
text of a field copied in the browser is pasted by `wintest` in another
window, and `wintest`'s copied text pasted into the field (a script colors
a box when the field has it); a file upload (W2b): the form's file field
opens the file chooser, `note.txt` typed in it, the form sent, and the
server colors its answer only if it got the file's name and text; a cookie
that lasts an hour, set by one page, comes back to the server after the
browser was closed and started again. Rustica's window (2026-12-04, W2
step WF1; the browser's `browser: ...` lines on the console): zoom in
twice (Ctrl+=: 125%, the box larger) and back (Ctrl+0), find in page
(Ctrl+F: found, then not found), Ctrl+D bookmarks the page (kept in
`bookmarks.tsv`), Ctrl+T opens the start page in a second tab, where
`10.0.2.2/scr` typed into the address bar suggests the page visited in an
earlier run (the third suggestion, Down and Enter), words typed are
searched for (DuckDuckGo's address), Ctrl+W closes the tab, F11 full
screen and back. WF2 (2026-12-04): a right click on the link opens the
menu for links, whose "Copy link address" reaches `wintest`'s paste; a
middle click opens the link in a tab behind (a download: done, and the
empty tab closes); Ctrl+J and Ctrl+H open the library, Esc closes it;
Ctrl+Shift+T reopens a closed tab with its page; Ctrl+U shows the page's
source as text. WF3 (section 15): Ctrl+= keeps 110% for the site, a new
window opens another of its pages at it, Ctrl+0 goes back to the default
and `zoom.tsv` no longer has the site; the site's icon (found from the
page's top left) opens its menu, which says an HTTP page is not secure;
Ctrl+Shift+Delete opens the settings at Privacy, where All time and Clear
now clear the history, cookies and cache; Ctrl+Shift+N starts a private
window through appctl (`another window (--private)`), which loads a page
that then is in neither `URLs` nor `session.tsv`; with two tabs open the
browser is killed and started again: the two tabs are back, the current
one shown. The address bar is reached with Ctrl+L and Back is Alt+Left.
About 30 minutes. The network test
also checks libcurl with `curltest` (an unknown CA refused, HTTPS with
`--cacert`, HTTP by name through its resolver thread) and, against a
Hypercorn server on the host (`pip install hypercorn h2 brotli
zstandard`; skipped without them), HTTP/2 over TLS and answers encoded
with Brotli and with Zstandard.

Since 2026-12-21 (0.2.58, B1): a page that cancels `contextmenu` gets the
right click, and the browser's menu does not open over it. The BlackFox
wallpaper has pixels of a link's blue and of the theme's violet, so the
link is looked for under the page's green box, and `find` with a row
length needs the whole row inside the screen (also in the other browser
tests). The "known failure" before 0.2.59 ("the browser closed and
started again sends it back", a lasting cookie) was the test's own: the
heavy page's browser was never closed (its Alt+F4 went to the console),
so the next browser found the profile in use. Section 7 now goes back to
the desktop first and checks that it closed.

Since 2026-12-22 (0.2.59, group 2): `js.html` also stores a value in
IndexedDB and reads it back (B6), and has a `console.error` and an
uncaught error, which must both be in the log as `browser: page error`
(B3); section 9b: `article.html` (a navigation bar, an article, a
picture from another host listed in `blocklist.txt`) in reader view
(Ctrl+Alt+R: only the article's colour; again: the page back) and the
blocker's line for the picture; section 11b: `dropped.txt` dragged from
a desktop icon onto `dropzone.html`, confirmed in the chooser (Enter),
and the page colours its box when its `drop` handler got the file's text
(B7); after the restart, `memberimg.html`'s picture, answered 403 without
the `rx=kept` cookie, is shown (B8).

## Sound test (2026-11-26)

`scripts/run-sound-test.sh` (phase S, `docs/SOUND.md`): QEMU's `intel-hda`
with an `hda-output` codec whose sound QEMU writes to a WAV file (its
`wav` audio backend), the console only. `dmesg | grep hda` shows the
controller, the codec's line out and "ready", and that the codec answers
through the command ring; `soundctl status` shows the device in use and
the volume 70. Then tones with silence between: 1000 Hz for 2 s at volume
100, again at 50, again muted (`soundctl status` says so), 440 Hz made at
44100 Hz in one channel, and `play` of a 660 Hz WAV file at 22050 Hz; the
volume set to 35 survives `svc restart sound`; a 770 Hz tone sent right
after `svc restart sound`, before the driver has joined the new soundd,
waits for it (2026-12-04: the startup sound on the PC). After the power-off the
script listens to the recording in windows of 50 ms (loudness and
zero crossings): about 2 s of each 1000 Hz tone, the second a quarter as
loud (0.2-0.3), nothing of the muted one, 440 Hz in both channels, 660 Hz
for about 1.5 s, 770 Hz for about 1.5 s. About 3 minutes.

## Server test (2026-12-03)

`scripts/run-server-test.sh` (the server stack, `docs/SERVER.md`): the
server packages (`scripts/make-server-packages.sh`: sqlite3, nginx, php)
on a FAT disk, QEMU with a network whose port 80 the host reaches, the
console only. In the guest (`scripts/server-test.sh`): `rpg install` of
the three (the `www-data` user, the nginx and php-cgi services started),
`sqlite3` by `PATH` (a join, an aggregate, JSON, FTS5, the file read again
with `integrity_check`), the test's site in `/var/www/html` with a
directory listing and a rewrite added in `/etc/nginx/default.d`, `nginx -t`,
`svc restart nginx`, `fwctl allow tcp 80`; `svc list` shows both services
running. From the host with curl: the page with its type and `Server:
nginx`, a PNG with its length, a 404, gzip for a large text file, the
listing, then PHP through FastCGI (a query string, `PHP 8.5`, PDO with
SQLite, `json_encode`, `preg_replace`, a POSTed form), `/hello/Fox`
rewritten to the PHP page, a 2.4 MB PHP answer and `phpinfo()` (larger
than nginx's buffers: 502 before 2026-12-04), and the access log with the
requests; at the end nginx's error log has no `[alert]`, `[crit]` or
`[emerg]` lines (but the killed worker's). Then
(since `fork`, 2026-12-03) the processes: nginx's master as root and its
workers as `www-data`, php-cgi's parent and four children, a 4-second PHP
request not holding up a quick one, a worker killed and replaced by the
master. About 2 minutes.

### MariaDB's upgrade (2026-12-24)

`scripts/run-mariadb-upgrade-test.sh OLD.rpg`: an older mariadb package
(the pool's 12.3.4-3, or 12.3.4-4 made from an older commit with
`make-server-packages.sh`) installed in QEMU, databases made in it
(InnoDB, Aria and MyISAM tables, a user of their own), then this tree's
package installed over it (`scripts/mariadb-upgrade-test.sh` in the
guest). Checked: rpg's version changed, the service up again with the new
`mariadbd`, the rows, the engines and the user kept, root's password
kept, the socket still `/run/mysqld/mysqld.sock`, a `svc restart` after
it, no `[ERROR]` in the log. About 4 minutes.

`fork.sh` in `runtests` (2026-12-03) runs `forktest`: a forked child's
copy of memory, `MAP_SHARED` memory, `getpid`/`getppid` and `waitpid`'s
status, a pipe, an open file shared with its offset, files the child
opens, a child that forks, 100 forks in a row, a fork beside another
thread, three children accepting from one listening socket, and fork then
exec (a pipe as the program's output, its exit status, a missing file).

`epoll.sh` in `runtests` (2026-12-07, W4c) runs `epolltest` (34
checks: eventfd's counter, semaphore mode and blocking read; epoll level-
and edge-triggered, one-shot, MOD and DEL, hang-up, a closed fd leaving
the set, an fd added by another thread waking the waiter, 300 fds, TCP
through netd with accept, an epoll set inside poll) and `iotest`
(`userspace/rust/iotest`: tokio on a current-thread and a 4-thread
runtime: timers, a time-out, 64 TCP clients echoed at once, a task woken
from a plain thread, an mpsc channel, a refused connection). `libctest`
checks `mmap` of a file.

## C++ (2026-12-03, W3)

`cxx.sh` in `runtests` runs `cxxtest` (`userspace/cxx/cxxtest.cpp`,
`docs/CXX.md`): exceptions (three frames down, `std::out_of_range`,
rethrow, carried between threads), virtual calls, `dynamic_cast` and
`typeid`, containers and strings, string streams, `stoi`/`stod`/
`to_string`, wide strings, `std::format`, eight threads with a mutex, a
condition variable and an atomic, atomic wait and notify, `shared_mutex`,
`thread_local`, `std::async`, `std::filesystem` (directories, files, a
recursive listing, sizes, rename, `remove_all`, `space`), `steady_clock`,
regex, `random_device`, and a global object built before `main` and
destroyed at exit.

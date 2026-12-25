# Handover: continuing Rustux development

For a Claude Code session (or a person) picking up the work. Written
2026-12-18 at the move from Anthropic's cloud container to the server
(`rxdev`, Remote Control). Read this first, then `docs/README.md` (the
map of every document) and the documents named below for the part you
work on.

## What this is

**Rustux** is a capability-based microkernel in Rust (Zircon-like:
handles, rights, kernel objects; drivers, filesystems, network and the
desktop in user mode). **Rustica** is the operating system on it: C
library, services, shell, desktop, browser (NetSurf with Servo), package
manager `rpg`, installer, boot manager `rboot`, FoxLabs (diagnostics),
FoxDen (apps). x86-64 is the shipped architecture; aarch64 runs in QEMU
(`docs/PORTING.md`); riscv64 comes after aarch64.

`docs/ARCHITECTURE.md` is the kernel's map; `docs/BOOT.md` the boot
chain and the new boot partition layout; `docs/TESTS.md` every test.

## Repositories and where they are

| Repository | Holds | Production checkout on the server |
|---|---|---|
| rustux | the kernel, userspace, rboot, scripts, docs (the main one) | `/var/www/rustux.com/prod` |
| rustica | the OS repository; `repo/kernel` is a submodule pointing at rustux | `/var/www/rustux.com/prod/rustica` |
| apps | Rustica's own apps | `/var/www/rustux.com/prod/apps` |
| foxden-apps | outside developers' apps (FoxDen) | `/var/www/rustux.com/prod/foxden-apps` |

All are on GitHub (pushed only by the owner's `apply.sh`, below).
Development clones belong in the `rxdev` account (`~/work/…`, see
`docs/DEV-SERVER.md`), never in `/var/www`.

Server paths that matter:

- `/var/www/rustux.com/step/_stepXX/`: handoffs (`apply.sh` and git
  bundles); the owner's PC mirrors it at `H:\SERVER\netCup\www\rustux.com\step`
- `/var/www/rustux.com/html/download/rustica`: the signed system
  repository; `…/download/apps`: FoxDen's
- `/var/www/rustux.com/html/rustica/{testing,stable,archive}/{amd64,arm64}`:
  live images; `…/html/rustica/releases.json` lists them for the site
- `/var/www/rustux.com/diag-inbox`: FoxLabs reports sent by users
  (private: only PHP's user reads it)
- `/root/keys/rustux-archive-2026.key`, `/root/keys/rustux-apps-2026.key`:
  the signing keys. Never in git, never under `/var/www`, never readable
  by `rxdev`.

## How changes reach production (do not change this)

1. Development commits go into the development clones only. Nobody but
   the owner pushes, and nothing is published from a development session.
2. When the owner says so, a **handoff** is prepared:
   `step/_stepXX/` with `rustux.bundle` (git bundle of the new commits on
   top of what production has), `rustica.bundle` (the submodule bump
   commit) and `apply.sh` (copied from the previous step's, with the new
   name, bundle SHA-256, expected commits, release number and the list of
   things to check on the PC). From `rxdev` it goes to `~/handoff/_stepXX`
   and the owner copies it to `/var/www/rustux.com/step` (or runs it with
   `RX_STEPS=~rxdev/handoff`), after reading it.
3. The owner runs `bash /var/www/rustux.com/step/_stepXX/apply.sh --yes`
   (checks, fast-forward, build, push to GitHub, publish apps), then
   `cd /var/www/rustux.com/prod && scripts/release.sh` (`--arm64`, `--riscv64`: those images too; the next 0.2.N in
   the testing channel; `--promote` later makes it stable).
4. Versions were `0.2.N` until the public 0.3.0 (2026-12-25); now
   `0.3.N`. The last handoff is `_step64` (2026-12-25, after 0.3.0:
   `CONTRIBUTING.md` and docs only, pushed). Before it `_step63b`
   (2026-12-25, after `_step63` was applied and 0.2.63
   published: release.sh keeps a build's sources while a suite offers
   its packages, then `release.sh --index` for the download page, the
   stable images having been removed by hand). Before it `_step63`
   (prepared 2026-12-24, for release 0.2.63, the candidate
   for 0.3.0, all three architectures from one `release.sh --version
   0.2.63 --arm64 --riscv64` run; it carries the third-party archive in
   parts into `step/src`, the browser's 4.1.0-20 program, and says the
   steps after the build: `--withdraw-testing 0.2.63`, `--sources
   0.2.11`, `--sources 0.2.62`; the lab builder's setup again). Before
   it `_step62` (prepared 2026-12-23, for release 0.2.62, all three
   architectures from one `release.sh --version 0.2.62 --arm64 --riscv64`
   run: plan-0.2.62's items, sshd off on the Desktop and refused on
   arm64 and riscv64, Web Browser 4.1.0-19, twelve apps' new versions,
   the drivers repository's first, empty indexes, the lab builder's
   setup again), and its follow-up `_step62b` (2026-12-23, after
   `_step62` was applied: jstest 153.8.0-5, whose rebuilt program under
   153.8.0-4 stopped the release at publishing; release.sh checking that
   before it builds; fetch-outside-apps saying when gh has no
   `attestation` command). Before it `_step61` (2026-12-22, release
   0.2.61), and
   `_step58` (prepared 2026-12-21, for release 0.2.58: the lockup's fix,
   the desktop fixes, the wallpapers, the sources on blackfox, Web
   Browser 4.1.0-16, the ten apps' patch versions; one `release.sh
   --version 0.2.58 --arm64 --riscv64` run). Before it `_step57`
   (prepared 2026-12-21, for release 0.2.57: the riscv64 port,
   the blackfox rename, 0.2.57's items; 0.2.56 was a test build only, so
   production's `release.sh` takes `--version 0.2.57`). Before it
   `_stepBP3` (the image folders) and `_stepBP2` (2026-12-20, for release
   0.2.55: the boot partition and Web Browser 4.1.0-15; it replaced
   `_stepBP1`, never applied; named BP because `_stepB1`/`_stepB2` were
   the browser's).
5. A new browser program (kept out of git; `userspace/apps/prebuilt`
   holds its size and SHA-256) travels with the handoff as
   `netsurf.gz.part00`, `part01`: `apply.sh` runs
   `scripts/fetch-prebuilt.sh`, which takes it from the published
   browser package if that version is published, else
   `--from` the step's folder, and accepts it only if its SHA-256 is
   git's. Production never builds the browser (no LLVM or `~rxdev`
   needed); `publish-apps.sh` packages it (the Web Browser app's new
   version) when `apply.sh` publishes the apps.

**Never package or hand off until the owner gives the word.**

## The owner's standing rules

- `changes.txt` holds an earlier analysis: never touch it.
- No GitHub account is linked to development: changes travel only as
  handoff bundles.
- FoxLabs: nothing is sent in the background (except the user-chosen
  "Send crash reports without asking", off by default); reports are
  reviewed and redacted before they leave; only `labd` holds the AI key;
  the AI is opt-in with the user's own key; approvals only from user
  clicks.
- The builder token once pasted in a chat must be considered revoked;
  never paste tokens or keys into chats.
- Don't install Rustica on the owner's work laptop.
- The owner likes pushback: if a request is a bad idea or much more work
  than it looks, say so and ask, with the reasons.
- Commit as `gitrustux <gitrustux@users.noreply.github.com>` with the
  trailers `Co-Authored-By: Claude …` and `Claude-Session: …` (the
  session's link).

## Building

Rust: production builds the system with **1.94.0-nightly-2026-01-03**,
pinned in `rust-toolchain.toml` (2026-12-18): rustup picks it, with
rust-src and both UEFI targets, in any folder of the checkout. (Corrected:
this page said 1.91 before; 1.91.0 is what the lab builder's Docker image
pins for FoxDen builds, `scripts/lab-builder/Dockerfile`, which run outside
this checkout.) The cloud container used 1.97 with `RUSTC_BOOTSTRAP=1 …
-Zbuild-std=core,alloc,compiler_builtins
-Zbuild-std-features=compiler-builtins-mem` because it had no UEFI std
installed; that still works without rustup (`docs/TESTS.md`).

```
# the kernel (x86-64; aarch64: --target aarch64-unknown-uefi)
cargo build --release --bin rustux --features uefi_kernel --target x86_64-unknown-uefi
# a kernel without its system image (the boot partition layout;
# writes target/<triple>/release/system.img beside it)
cargo build --release --bin rustux --features "uefi_kernel split_image" --target x86_64-unknown-uefi
# rboot (and its test stand-in fakeos.efi)
(cd rboot && cargo build --release --target x86_64-unknown-uefi)
# the C library and C programs: x86-64 into userspace/bin (committed), aarch64 into userspace/build/aarch64
(cd userspace && SKIP_TESTS=1 ./build.sh); (cd userspace && ARCH=aarch64 ./build.sh)
# the Rust programs (names: only those); aarch64 output is not committed
(cd userspace && ./build-rust.sh rpg); (cd userspace && ARCH=aarch64 ./build-rust.sh)
# the browser's program is kept out of git: scripts/fetch-prebuilt.sh
```

The kernel embeds the boot image (bootfs) built by `build.rs` from
`userspace/bin` (x86-64) or `userspace/build/aarch64/bin`, plus `files/`.
Rebuild the kernel after rebuilding programs. `build.rs` fails the build on
a `static mut`. The browser, servotest and jstest need clang 19 and its
libclang (mozjs's bindings); `rustux-build` defaults to
`/usr/lib/llvm-19/lib`, elsewhere set `LIBCLANG_PATH` and put `clang-19`
on PATH. rxdev (no root) has the LLVM 19.1.7 release in `~/opt/llvm-19`,
its `clang-19`, `clang++-19`, `ld.lld-19`, `llvm-ar-19` in `~/opt/bin`:
`PATH=$HOME/opt/bin:$PATH LIBCLANG_PATH=$HOME/opt/llvm-19/lib
./build-rust.sh browser`. **The shipped browser (Web Browser 4.1.0-17, `prebuilt`
SHA-256 `bb149fd8…`) was built with that LLVM, 19.1.7** (the official
release, `LLVM-19.1.7-Linux-X64.tar.xz`, sha256
`4a5ec53951a584ed36f80240f6fbf8fdd46b4cf6c7ee87cc2d5018dc37caf679`). Ubuntu 24.04's `clang-19` is
19.1.1, so a build with the system's packages would likely come out different (not tried). Future
browser builds should use one pinned LLVM version, recorded with the
build. Not yet pinned in the scripts; 19.1.7 is what was tested. The kernel builds with **no warnings** on both
architectures: keep it so (`cargo check` on both targets). The aarch64
userspace build is not clean yet (2026-12-18, older than B5): clang warns
that `-no-pie` is unused (each C file), `libc/src/iconv.c:517`
(-Wstring-plus-int), `c-progs/useradd.c:354` (unused `n`), and rustc that
`outline-atomics` (build-rust.sh's flags) is unstable; x86-64 is clean. The browser, servotest and jstest are skipped on aarch64
(2026-12-19: before, only a missing `build/mozjs_sys` skipped them, so
`ARCH=aarch64 build-rust.sh`, and `release.sh --arm64`, failed in
SpiderMonkey on a machine where the x86-64 ports are built).

## Testing

Everything runs in QEMU (`docs/TESTS.md` describes each). Useful ones:

| Script | What | Time (2 cores, TCG) |
|---|---|---|
| `run-command-tests.sh` | 24 command checks | 1.5 min |
| `run-services-test.sh`, `run-users-test.sh` | services, users | 1 min each |
| `run-desktop-test.sh` (`ARCH=aarch64`, `ARCH=riscv64` too; `GPU=ramfb`) | 28 desktop checks | 3 min (riscv64 7) |
| `run-packages-test.sh` | rpg, upgrades | 6 min |
| `run-rboot-test.sh` | the boot manager, old layout | 1.5 min |
| `run-install-test.sh` (`ARCH=aarch64`, `ARCH=riscv64`, `PARTS="A1 A2"`, `KEEP_WORK=1`) | installer: erase, upgrades, boot counting, replace, alongside Windows, power cut; F G H: migrating the old layout (B5) | 60-90 min |
| `run-release-migrate-test.sh OLD.img REPODIR PUB.pem` | a released old-layout install (0.2.54) upgraded to a `release.sh --test` build and migrated | 40 min |
| `run-arm64-test.sh` | aarch64: GICv3, GICv2, rboot image | 7 min |
| `run-riscv64-test.sh` | riscv64: R0-R8, ACPI and device tree boots, a live image through rboot | 15-35 min (runtests) |
| `run-fat-test.sh` | FAT driver against the host's tools | 1.5 min |
| `run-browser-b1-test.sh`, `run-browser-b2-test.sh`, `run-lb4-review-test.sh`, `run-appupdates-test.sh` | browser, FoxLabs review, app updates | 4-11 min |
| `run-browser-yt1-test.sh` (`YT_REPLAY=DIR`: a recording made with `YT_RECORD=DIR`, kept out of git) | IntersectionObserver; a recorded YouTube page offline | 6 min; 25 with `YT_REPLAY` |

QEMU 8.2 or newer is needed (Debian 12's 7.2 aborts on the `edu` test
device). Tests make sparse disk images; a full install test needs about
2 GB free.

## Where the work stands (2026-12-20)

**Next (2026-12-22): `docs/design/plan-0.2.62.md`**, the plan after 0.2.61
(published on testing and installed on the PC; `_step61` applied): the
owner's word on it (Gmail and Drive, the tab menu, Google's 400), the system
items, the packages, FoxLabs' AI2b and Helix. Approved 2026-12-22 (the split: 0.2.62 groups 1-3, 0.2.63 AI2b and
Helix); its open questions are at its end.

**Before (2026-12-21): `docs/design/plan-0.2.58.md`**, the owner's tests of
0.2.57 on the PC (a lockup; browser sites; desktop fixes; the look) and
the M items in one order. Approved 2026-12-21 (the look after the browser
fixes; "Open within..."; blackFox and cosmic wallpapers; the dock an
option in Settings). Every architecture carries the same version number
(0.2.58 on amd64, arm64 and riscv64). Group 1 prepared as `_step58`
(2026-12-21, at the owner's word): the lockup found and fixed (a double free in `fsd`, the
plan's "Found"), L2 (the watchdog after, 2026-12-22), L3 (`run-fsd-test.sh`),
D1-D5, the sources on blackfox. **Before 0.2.58 is published:** the
server's `dists/blackfox` is an empty folder (no signed Release, checked
2026-12-21); the image's source now says blackfox, so stable must be
published into blackfox (publish-repo.sh's stable writes both suites)
or a new stable system cannot update.

Groups 2-4 of the plan (2026-12-22, the owner: "continue with everything,
do not stop to do a handoff for a build to me until you are done with
0.2.61"): one release, **0.2.61** on all three architectures, after 0.2.58
(`_step58` applied and 0.2.58 published on testing, 2026-12-21);
0.2.59 and 0.2.60 were never built. Prepared as `_step61`.
The browser fixes (group 2),
the look (group 3: `docs/DESIGN.md`, the compositor's V2-V6, the dock and
workspaces in Settings), and the apps (group 4: FoxDen's Home and cards,
Settings' cards, System Monitor 1.1.0 on the new `sysinfod`, FoxLabs' dots
and site details). **Web apps** (the owner's request, from
`~/incoming/guacable-webapp.zip`): `Kind: webapp` packages in rpg, the
browser's `--app ID` window, `appctl webapp`, `scripts/run-webapp-test.sh`
(passes), and `com.guacable.app` preinstalled as the first one
(`docs/WEBAPPS.md`, its "As built" section lists what differs from the
spec). The owner signs in to Guacable with Google on the PC: not tested
here (no account; the test's sign-in is a local stand-in). Found on the
way: `sysinfod` asking every process's TASK_STATS every 2 s lost console
keystrokes, because `Vmar::stats` was quadratic in the mappings under the
address space's spin lock; made linear, the probe lost none. Why a busy
kernel drops keys at all (a keyboard queue not read in time, most likely)
is not found: CHECKLIST. Also found: rpg built at opt-level "s" became
twice as slow on Rustica after the web apps' small change (the browser's
`rpg build` 71 s at 0.2.58, 153 s; the same on the host), which made the
live session's first install wait past `run-install-test.sh`'s part B
limit; rpg is built at opt-level 3 now (55 s, 0.7 MB more).

Applied: `_stepBP2` (2026-12-20; rustux `b1c81188`, rustica `5cac3a8`;
0.2.55 built, the PC on it): A8a, A8 (installing on aarch64, packages per
architecture, UEFI runtime services on aarch64), B1–B6 (the boot
partition), the FAT write fix, the toolchain pin, the release tooling,
YT1.

Applied: `_stepBP3` (2026-12-20; rustux `934ec784`, rustica `91d7853`):
the Rumble findings (BROWSER.md, not fixed), the images in a folder per
architecture (`html/rustica/{testing,stable,archive}/{amd64,arm64}/`,
riscv64/ with its first image; old addresses kept as links;
`releases.json` and `SHA256SUMS` instead of `index.html`, which is the
site's now: RELEASES.md "releases.json"). `release.sh --index` moved
production's images (checked 2026-12-20: nothing deleted, every old
address answers 200, the root `rustica-live-amd64.img` now points at
stable 0.2.11; the unrelated dead link `rustica-live-amd64-rustux.img`
left as it was).

Since `_stepBP3`, in `_step57` (prepared 2026-12-21, not applied yet): the riscv64 port, R0-R6 (part)
(PORTING.md "riscv64": the toolchain, `scripts/elf2efi.py`, rboot and
the kernel built for riscv64; R1 boots in QEMU with EDK2, with ACPI and
with a device tree; R2 the kernel's Sv39 page tables, the memory layout
per architecture (`USER_TOP` from `arch::mmu`: the same values on
x86-64 and aarch64); R3 traps, the tick (Sstc or SBI TIME), the PLIC; R4 the other harts
(SBI HSM, IPI, RFENCE); R5 U-mode (system calls, faults, the context
switch; `src/arch/eltest.c`, now shared with aarch64; `/bin/init` to
the shell's prompt; `ARCH=riscv64 userspace/build.sh`; the C library's
end of user space per architecture, `RX_ARCH_USER_TOP`); R6 PCI from
the device tree with wired interrupts (INTx) through the PLIC (behind
bridges too: the pin swizzled)
(`RX_INTERRUPT_PCI_INTX`, devmgr's `RX_DEV_IRQ_OR_INTX`, virtio-blk,
virtio-net, nvme and ahci), USB keyboards (the kernel's xHCI driver,
polled on the tick as elsewhere), the serial console's input by the UART's interrupt (text
records to inputd); the Rust programs (`ARCH=riscv64 build-rust.sh`),
faults as signals, the command tests passing on riscv64; R7 the
desktop (`ARCH=riscv64 run-desktop-test.sh`: the 28 checks pass, no
kernel change needed); R8 the image (rboot as `BOOTRISCV64.EFI`, the
split kernel, EFI runtime services, packages, the installer,
`release.sh --riscv64`; `ARCH=riscv64 run-install-test.sh` passes);
the firmware's GOP framebuffer on aarch64 and riscv64 (`src/bootfb.rs`,
moved from x86-64's kmain; `GPU=ramfb run-desktop-test.sh`). The x86-64 binaries in `userspace/bin` rebuilt for
it (devmgr, inputd, the drivers: x86-64 behaves as before, MSI there):
`run-riscv64-test.sh`, `qemu-efi-riscv64`
installed 2026-12-20). It goes with 0.2.57 (the owner's plan of
2026-12-21: the test release for all three architectures), with its own
tests (`run-riscv64-test.sh`, the riscv64 desktop, its soak and its
install test, from the release's image too).

Also since `_stepBP3` (in `_step57`): **the stable suite's rename, redfox to blackfox**
(the owner's call, 2026-12-20; RELEASES.md "The stable suite's rename").
The owner made the empty `dists/blackfox` on production. `release.sh
--promote` now publishes stable into both suites (`publish-repo.sh
--suite stable`). rpg moves an official redfox line to blackfox on `rpg
update`, once blackfox's index is there and signed. `rpg source edit N
...` and Settings > Updates > Sources' Edit button are new. **The update
after the next one:** packagesd's stable and the default `sources.list`
say blackfox, publishing stops for redfox, and `dists/redfox` can go.
The x86-64 Rust programs in `userspace/bin` and `userspace/apps/bin` are
relinked (the C library changed with the riscv64 work; the C programs
rebuilt identical).

**0.2.57** (2026-12-21, the owner's plan of that day; in `_step57`,
not applied yet): the five S items and two menu items. Per-thread names in `ps -T`;
stdio `FILE` locking (USERSPACE.md); `ls -l`'s "total" (the C library's
`st_blocks` in 4 KiB pieces off ext2); no bare desktop before the login
(the compositor's veil, `--veil` as `desktop` starts it: a compositor
started by hand, as the window tests do, draws at once); the firmware's boot services memory given to the
page allocator before init (`src/bootmem.rs`, BOOT.md "Boot services
memory": the inventory of what must survive came first, as asked;
`bootmem=keep` turns it off); Files' "Choose another app…" (a list dialog
in rustica-ui, `choose_dialog`) and Ascending/Descending instead of
Reverse order. The x86-64, aarch64 and riscv64 programs relinked; the ten
apps that come with the system raised a patch version each (their
programs changed with the C library; `publish-apps.sh` refuses a
published version with other contents). **CHECKLIST.md is in the
repository now** (`docs/CHECKLIST.md`, from the server's copy of
2026-12-08 with the 2026-12-20 notes appended; the items done ticked):
keep it current here (2026-12-23: split in two, `docs/CHECKLIST.md`
what is left and `docs/INFO.md` what is done, as release notes; LABS.md's
open steps moved into the checklist). **The build service's design**
(`docs/design/app-build-service.md`) waits for the owner's review: no
code until then.

The test build for 0.2.57 (2026-12-21, at e80fddfd; later commits
change only docs): `release.sh --test --version 0.2.57 --arm64
--riscv64` (all three images, the SDK). Its images: the x86-64 install
test from its live image (all parts), `run-release-migrate-test.sh`
(the published 0.2.55 image installed, upgraded to 0.2.57 by its own
rpg, started from the boot partition), the aarch64 and riscv64 install
tests from theirs (A1-A4). Before it, from the same code: the command
tests (24), desktop with a 45-minute soak (153 rounds of vmtest and
threadtest), packages, updates, services, FAT, ext2, ext4, AHCI,
virtio-gpu, network, apps, appearance, foxden, ui, window, shell-ui,
leak, sound, sandbox, appupdates, browser B1, LB1, LB9 GUI, rboot, the
install test; menus, openwith, users (a little earlier: before the
compositor's `--veil`); `run-arm64-test.sh`,
`run-riscv64-test.sh`, the aarch64 and riscv64 desktops (virtio and
ramfb), their 40-minute soaks (150 and 145 rounds; reported FAIL only
because the script was edited while they ran: every check passed) and
install tests. Known failures, as before: display and input (the killed
service's exit code), server (MariaDB), the browser's cookie check (not
run this time). Not run: the full browser suite, servotest and jstest
(not relinked: Servo), real hardware, `release.sh` as root.

The final build for 0.2.55 (2026-12-19/20, at 4ee291c9; later commits
change only tests and docs): all built from that commit (kernels full
and split on both architectures, userspace, rboot, the ports but php
and mariadb, the browser reproduced as 8c7662c2), `release.sh --test
--arm64`. Passed, one test at a time: the install tests on both
architectures (all parts), `run-release-migrate-test.sh`, browser (79
of 80: the known cookie check), B1, B2, yt1 (5 in a row), extras,
servotest, command (24), packages, FAT, rboot, arm64, desktop (both
architectures), apps, services, users, menus; live YouTube (a video:
related videos; the home page: YouTube's "Try searching" signed out;
search: no results, known), Google and Wikipedia (the portal's
languages, an article). Not built or run: php and mariadb (the
published ones stay), real hardware, `release.sh` as root.

**The boot partition architecture, B1-B6 done** (`docs/BOOT.md` "The
boot partition"; the owner's requirements: ESP with rboot only; kernels,
images, entries and staging on an XBOOTLDR FAT32 partition; Windows' ESP
never written; boot counting and fallback kept; interrupted upgrades never
leave the system unbootable; x86-64 and aarch64 alike):

- B1 done: `split_image` kernel; the kernel loads `system-V.img` named
  after its own file (or `bootfs=`), both architectures.
- B2 done: rboot finds the boot partition (`rustica-boot PARTUUID=` in
  loader.conf, else XBOOTLDR by type on its own disk), merges entries,
  connects all devices (Windows on another disk is found).
- B3 done: packages carry kernel + image at the old paths; the new rpg
  puts them on `/boot/rustica` when mounted (`RPG_BOOT`), writes entries
  there, reads image files back before switching. Old rpg on old installs
  keeps working with the same packages.
- B4 done (909dd09f; the install test passes on both architectures): the installer's
  new layout (ESP 256 MiB, boot 1-2 GiB, root; alongside: Rustica's own
  ESP, Windows' untouched; `--windows-esp-copy` only with consent), fsd's
  `/boot/rustica` mount point, `bootctl` reading both entry folders,
  `run-install-test.sh` updated; a failed installation unmounts what it
  mounted, so it can be run again at once; it waits for packagesd's
  preinstalled apps (see the open notes on memory).
- B5 done (2026-12-18, after B6): `rustica-migrate-boot` (BOOT.md
  "Migrating", man page) moves an old-layout installation to a boot
  partition when its disk has free space: status, asks, a new XBOOTLDR
  partition, copies verified through the staging folder, the switch
  (`rustica-oldlayout` on the ESP as the fallback, the newest image's
  entries counted on the boot partition, `rustica-boot`, fstab), the old
  files removed only when a boot from the boot partition is blessed
  (`bootctl bless` runs `--blessed`); a state file on the root, the
  `migrate-boot` unit (`--at-startup`) undoes an interrupted migration or
  one whose image failed its tries; rpg refuses while it runs. No free
  space: it says why and changes nothing; nothing resizes partitions
  (shrinking ext4 is not built: ask the owner before building it). Found
  on the way: the block library refused a rescan while any partition of
  the disk was open; now unchanged partitions stay (open or not) and only
  a changed or removed open one refuses (DRIVERS.md). rboot keys failed
  images by partition and path (the same path on the ESP and the boot
  partition are different images). Tested: `run-install-test.sh` parts
  F, G, H (a cut while copying, the migration, the new layout started and
  the ESP cleaned, `rpg verify` and an upgrade after it; the fallback and
  undo when the new image fails; a full disk unchanged).
- B6 done (2026-12-18, before B5 as the owner asked): `release.sh` builds
  the split kernel for the packages and the live image, kept in
  `target/release-kernels/TRIPLE/` (both builds write the same
  `rustux.efi`), and the full one for the FoxLabs SDK; `publish-repo.sh`
  takes `SYSTEM_KERNEL_AMD64`/`_ARM64`; `build-live-image.sh` puts
  `system.img` beside a split kernel (refused with `RBOOT=0`); `mount`
  runs `fsck.fat -a` on a vfat fstab line with pass ≠ 0 (the installer
  gives the boot partition 2) and mounts read-only what it cannot repair;
  `fsck.fat -a` repairs lost clusters, chains and sizes that disagree,
  differing FAT copies, FSInfo, in a second pass only when nothing else
  is wrong; rpg stages image files in `\rustica\staging`. Tested:
  `run-install-test.sh` with the split kernel on both architectures (the
  startup check clean, then repairing damage from
  `scripts/fat-damage.py`; the staging folder empty), `run-fat-test.sh`
  (repairs; a crosslink refused and mounted read-only),
  `run-command-tests.sh`, `run-packages-test.sh`. Not run here (needs
  root, `/var/www`, the key): `release.sh` itself; `build-live-image.sh`
  was run with stand-ins for parted, losetup and mount. The migrated
  scenario's tests come with B5.

- Release tooling (2026-12-18): `release.sh --test DIR` makes a whole
  release as rxdev (throwaway key, every output under DIR, `/var/www`
  refused, nothing published; BUILDING.md); `build-live-image.sh` needs no
  root (compared with the loop-device image: the same); packages no longer
  take the builder's umask. Run: the test release 0.2.55 (x86-64 and
  arm64); `run-install-test.sh` with `LIVE_IMG=` from both images (all
  parts; the only failures were checks hard-coding a 5-character
  version's padding, fixed and checked against those runs' logs);
  `run-release-migrate-test.sh`: the released 0.2.54 installed, upgraded
  by its own rpg to 0.2.55, migrated. The upgrade from 0.2.54 fails
  in about a third of first attempts (8 of 24: 0.2.54's rpg cannot write
  the image through its old FAT driver; rboot is already upgraded, the
  image not, nothing left behind) and the second attempt succeeded in all
  8 (TESTS.md); the release note is in the 0.2.55 section of
  `files/usr/share/rustica/help/02-whatsnew.md` (it assumes the next
  build is 0.2.55). Still not run: `release.sh` for real
  (root, the key, `/var/www`: the owner's). `build-apps.sh` and
  `build-outside-app.sh` had the same umask dependence: fixed the same
  way; `make-server-packages.sh` copies with `cp -a` (the checkout's
  modes): its files now get git's 644/755. Built as rxdev, the 11 apps and
  7 server packages are byte for byte the root-built published ones (the
  system's packages: 0.2.54 rebuilt from its parts, the same); without
  the umask line an app's folders come out 775.

- YT1 (2026-12-19, Web Browser 4.1.0-15; in `_stepBP2`): YouTube's pages
  missed their thumbnails, related videos and comments because they
  throw without IntersectionObserver, which Servo has off by default.
  Now on, with `intersection_observer=0` in browser.conf to turn it off
  without a new build (`BROWSER.md` "YT1"). Not a regression of -12 to
  -14: -11 to -14 all fail the same on today's YouTube. Checked:
  `run-browser-yt1-test.sh` (IntersectionObserver cases; a recorded
  YouTube watch page served offline, thumbnails with it on, none off),
  10 live rounds each of a video and a search page (no exit, no page
  error), B1, B2, extras, servotest, command tests, live Google and
  Wikipedia. Still open: YouTube's search results stay empty (not
  IntersectionObserver); the home page signed in was not checked.
  The test itself (2026-12-20): its replay check failed in 8 of 12 runs
  on 2026-12-19/20, with the same browser, kernel and recording as the
  passes. Not the browser: the wait for the thumbnails ended on one
  passing look about 30 s in (before the browser's window covered the
  column), and the page, still loading (about 48 requests of its 200),
  was then measured white. It now needs two looks in a row and waits up
  to 10 minutes (the thumbnails come at about 170 s). Found by keeping
  the replay's log (`SHOTS=`) and comparing it with the recording's
  order, and a 35 s failure with a 600 s limit. Ruled out on the way:
  the guest's clock and the server's Date (the recording's time pinned:
  still failed), the kernel's build stamp, the test's own changes. Also
  fixed, not this failure's cause: web-replay did TLS handshakes in
  `accept()`, so one silent connection held up all (shown on the host;
  0 in the test's runs). The IntersectionObserver page's steps wait for
  their callbacks (up to 20 s each) instead of a fixed 1.5 s, which was
  too short at times (the 2026-12-19 regression run: red).
  Then 5 runs in a row passed all checks (thumbnails at 161-181 s).
- 0.2.55 on the PC (2026-12-20): the update worked, x86-64; YouTube
  plays. **Rumble's video pages** show a black box, no player: not
  Cloudflare's check, the page loads; it throws `ReferenceError:
  indexedDB is not defined` (Servo's IndexedDB is off by default) and no
  media element is ever made (`BROWSER.md` "Rumble's videos"). Not
  fixed: the owner is checking other sites first. The likely fix is
  IndexedDB on, with a browser.conf switch; unproved until a build tries
  it. The aarch64 image: not yet tried by the owner.

**FAT driver (central to the boot partition):** fixed 2026-12-18: writes
were quadratic (399 s for 168 MB, now 33 s, like ext4); cached sectors are
dropped when clusters are freed, zeroed or written directly; a failed
write-back keeps the sector (EIO). 12 upgrade-like rounds and
`run-fat-test.sh` pass. A transient "not found" right after writing a big
file was seen before the write fix and not since; if it comes back,
`rpg`'s errors name the step (create, write, sync, read back,
permissions) and `run-install-test.sh` with `KEEP_WORK=1` keeps the disks.

**aarch64 still to do** (`docs/PORTING.md`): the ports (libc++, the
browser), FoxDen apps per architecture, INTx from ACPI `_PRT` and IORT,
the text console without a framebuffer (Ctrl+Alt+F1 blanks the screen
there). `release.sh --arm64` exists, off by default (the server needs the
aarch64 toolchain first).

**Building the server ports from scratch (2026-12-19; not fixed in
0.2.55, the published packages are not affected).** The owner's
decision: mariadb and php are not rebuilt this release, their published
binaries stay. After BP2 is applied the owner installs `apt install
libgnutls28-dev re2c clang-19 lld-19 libclang-19-dev`, and the mariadb
recipe fix (the header search and the GnuTLS client link) is a task of
its own:

- mariadb's cross build takes headers from the build machine.
  `ports/mariadb/recipe.sh` points pkg-config at the sysroot, but it
  sets no `CMAKE_FIND_ROOT_PATH`, so CMake's own `find_path` searches
  the build machine's `/usr`. Where `libpcre2-dev`, `libzstd-dev`,
  `libbz2-dev` or `liblzma-dev` are installed (this server has all four),
  `PCRE2_INCLUDE_DIR`, `ZSTD_INCLUDE_DIRS`, `BZIP2_INCLUDE_DIR` and
  `LIBLZMA_INCLUDE_DIR` come out as `/usr/include`. That `-I/usr/include`
  comes before the Rustux C library's headers, so glibc's `pthread.h`
  replaces ours and the build stops (`bits/wordsize.h` not found). With
  `PCRE2_INCLUDE_DIR`/`ZSTD_*` pointed at the sysroot and the other two
  unset, mariadbd builds.
- With `-DWITH_SSL=bundled`, MariaDB's `mariadb_connector_c.cmake`
  picks GnuTLS for the client library. So both stages need GnuTLS's
  headers (`libgnutls28-dev`), and the client then links the host's
  `libgnutls.so` into a static program, which fails. The recipe's
  `client-without-tls.patch` covers only the OpenSSL branch (wolfSSL's
  OpenSSL layer, no TLS). `-DCONC_WITH_SSL=OPENSSL` should select that
  branch and leave GnuTLS out: the host stage then builds without
  GnuTLS; the cross stage was not run to the end.
- The published `mariadbd`, `mariadb` and `mariadb-dump` (2026-12-09)
  are static and hold no host library: no glibc symbols, no GnuTLS, no
  zstd/lzma/bzip2 code (the client's two "zstd" strings are option
  names); their pcre2 is the port's. They were built on a machine where
  none of this leaked.
- The recipe's error report runs `tail -20` on two files (it needs
  `tail -n 20`), so a failure of the host stage shows only tail's own
  error.
- php: `ext/pdo_mysql/mysql_sql_parser.c`, made by re2c, was never
  committed with SV3 (the other generated parsers are). Without `re2c`
  the port does not build. With it, configure finds it and only that
  file is generated (the committed scanners stay byte for byte).
  Committing the file would drop the need.

**Open notes:** the live USB's Installed list; an intermittent malloc
"bad pointer" once under Tokio on aarch64 (the report now shows the
pointer and caller); `run-browser-test.sh`'s cookie check fails in the full
run (its DNS checks run as rxdev since 2026-12-19: the test's DNS
server on a high port, a relay in the guest on port 53;
`run-network-test.sh` still binds the host's port 53, so as rxdev its
DNS part cannot run); the update test has 2 timing failures; the caret in contenteditable;
once a keystroke was lost under a flood of console output
(`run-lb4-review-test.sh`); memory in the live session (2026-12-18): installing
right after the live session starts ran a 1 GB machine out of memory,
because packagesd was setting up the preinstalled apps at the same time
(`rpg build` of the browser: 230 MB) while the installer's rpg held the
system image (fsd holds another 135 MB of boot image). Fixed: packagesd
marks `/run/rpg-preinstall` and the installer waits for it; rpg no longer
keeps extra copies of package data. 2026-12-23: an upgrade's system image
ran the 1 GB machine out of memory again (install test A2: the whole
unpacked tar, about 200 MiB, beside its files); rpg now unpacks a package
as it reads it, one buffer for each file, and sizes a download from its
Content-Length. Still, rpg holds every package of one install in memory
together and `rpg build` compresses in memory: streaming both is the
thorough fix; 1 GB is the smallest machine tested; Windows' default 100 MiB ESP is why alongside
needs Rustica's own ESP now.

## Conventions

- Documents are plain and specific; each change notes its date or step
  (A8, B3, LB13…), what it does and why; `docs/*.md` are kept current with
  the code in the same commit.
- Every feature gets a test or a check in an existing test; both
  architectures where it applies.
- Code comments say why, briefly; no dead code (the 2026-12 cleanup
  removed 12,800 lines of it); no compiler warnings.
- Line endings LF.
- Report results honestly: say what was not tested.

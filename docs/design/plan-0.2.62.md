# The plan for 0.2.62 (2026-12-22)

The owner's word on 0.2.61 (running and installed on the PC, 2026-12-22),
the items left "after them" in `CHECKLIST.md`, and FoxLabs' next steps
(AI2b, AI2c, AI8-AI11 in the private `LABS.md`), in one order. **No code
until the owner approves this plan.** Each group is its own handoff;
**every architecture carries the same version number**, from one
`release.sh --arm64 --riscv64` run.

## The owner's word on 0.2.61

- **Guacable looks good.**
- **Gmail and Google Drive: the same problems** (Drive does not start;
  Gmail's reply shows only the background). FoxLabs concluded "engine
  limitations in Servo".
- **No menu on a tab's right click** (New Tab, Close Tab, Mute, Reload,
  Bookmark).
- **"The request was malformed" (400) at Google's sign-in**, though it
  signs in; the same on the Android browser.

### Pushback on "engine limitations"

That may well be right, but it is not yet a finding: it names no
missing feature, and "Servo cannot" has been wrong before. YouTube's
thumbnails were one switch (IntersectionObserver, off by default in
Servo 0.8); Rumble's player was another (IndexedDB). Both were found by
reading the page's own error, not by the engine's reputation. Since 0.2.58
(B3) the browser keeps exactly that: `page-errors.txt` in its data folder,
and a FoxLabs browser report carries its newest 150 lines. **No report from
0.2.61 has come in** (`~/incoming` and the inbox hold none), so the
conclusion was reached without those lines.

What decides it (G1 below): one browser report made right after Drive
fails and Gmail's reply fails. If the error names something Servo has
behind a switch, it is a switch and a test (S). If it names something
Servo lacks entirely (for example a missing DOM API), that is a real
limit, and the plan then says what it would take (a polyfill script, as
the blocker's are, or work in Servo), with a size, instead of stopping at
"limitations".

### The report from the PC (2026-12-22, `~/incoming/20261222-5038bd8a632c048b`)

A crash report (topic crash, 0.2.61), 09:48-09:51: Gmail, Drive, then
Guacable's Google sign-in. What it shows:

- **Gmail and Drive fail on the same error**: `Error: int64` from
  Google's protobuf code (Gmail at 09:48:19 as an unhandled
  `goog.Promise` rejection; Drive at 09:49:00), and in Drive two coded
  errors after it (``id`pVbxBc``, ``hd`n7wSQ`Tmjjhc``, Google's obfuscated
  messages). In Drive's script (fetched 2026-12-22, the same address) the
  check is `if(!wca(a))throw Error("int64")`: a 64-bit field got a value
  that is neither a BigInt, a finite number, nor a decimal string. So
  something hands Google's code `NaN`, `undefined` turned to a number, or
  an object, and the value most likely comes from a Web API Servo answers
  differently. **Not proved to be "engine limitations"**: one wrong value
  can stop both apps. Which value is not known yet: the log has no stack.
- **The stack is cut off by the browser itself**: `page_error`
  (`browser/src/store.rs`) keeps 400 characters, and Google's script
  addresses alone are 300, so the stack never survives. The uncaught
  errors carry no line and column either.
- **"SecurityError: The operation is insecure"** from four scripts
  (Gmail's, Google's bar, Google search, Cloudflare's beacon on
  Guacable), each in the second a page was being left
  (`window.location.origin` in Cloudflare's, `clearTimeout` in Google's
  bar). Servo apparently refuses a leaving page's handlers what they
  touch. Harmless to the page being left, but to be checked against
  Servo.
- **Guacable**: Alpine.js from unpkg fails to parse (`cdn.min.js:3:36
  unexpected token ':'`): Guacable's site works without it, but it is a
  parse failure to check (likely a syntax our SpiderMonkey lacks, or
  unpkg answering with something other than the script).

### The 400 at Google's sign-in: found

The owner: it shows in Google's own sign-in pop-up, and once that is
closed the sign-in has worked. The report shows why. Google's sign-in
ends by passing through `https://accounts.youtube.com/accounts/SetSID`
(it signs the browser in to YouTube too). Guacable's `Sign-In` list
holds `https://accounts.google.com/` only, so the app treated that step
as outside and **opened it in the web browser**, without what the
sign-in had sent with it; Google answered there "Error 400 (Bad
Request)", the window the owner closed. The app itself was already
signed in. The Android wrapper sends sign-in to Chrome in the same way,
which explains the same 400 there (Guacable's own matter).

### The crash in the report was not one

The browser did not crash. The SetSID address started a second browser
at 09:50:30 while the first (Gmail, Drive) was still open (its log line
"another browser has the sites' storage" says so). The second one found
the first's session marked `running`, took it for a crash
(`store.rs`: `crashed = first line == "running"`), restored the first's
tab and counted a crash, which FoxLabs then reported. Every second
browser window opened while one is running does the same.

## What was looked at (2026-12-22, no code changed)

- **MariaDB** (`CHECKLIST.md`: "Fatal error in defaults handling" at every
  start). `userspace/server/mariadb/etc/mariadb/my.cnf` ends with
  `!includedir /etc/mariadb/conf.d`, and `mariadb.svc` starts
  `mariadbd --defaults-file=/etc/mariadb/my.cnf`. Git keeps no empty
  folder, and `scripts/make-server-packages.sh` makes a `conf.d` for php
  and nginx only, so the package has no `/etc/mariadb/conf.d`. MariaDB
  aborts its option reading with exactly that message when an
  `!includedir` cannot be opened. **Likely the cause; not yet proved**: to
  reproduce in QEMU first.
- **The shell** (`userspace/c-progs/shell.c`). Without fork, a pipeline
  that holds a built-in, a function or a compound command runs its stages
  **one after another** in the shell itself, through files in `/tmp`
  (`pipe_sequential`). So `yes | head -1` never ends; `tail -f log | while
  read l` shows nothing; an endless stage hangs. A pipeline of programs
  only already runs together (`pipe_concurrent`). Today every stage runs
  in the current shell, so `echo x | read v` does set `v`, and scripts may
  depend on that.
- **Terminal** (`rustica-apps/src/vt.rs`, `bin/terminal.rs`). A cell is
  `{ch, fg, bg, attr}`, no width: a Chinese character or an emoji takes one
  column and the rest of the line is off by one. The C library already has
  `wcwidth`; programs compute widths that the Terminal does not keep. **No
  font in the image has CJK glyphs** (JetBrains Mono, Inter and 30 Noto
  faces: Latin, Greek, Cyrillic, Arabic, Indic, Thai, symbols, math), and
  none has colour emoji.
- **USB hubs** (`src/drivers/usb/device.rs`). Nested USB 2.0 hubs are set
  up at boot and a root port's changes are handled (the KVM switch that
  pulls its whole hub). What is missing: **a hub's own status-change
  endpoint** is never read, so a device plugged into or pulled from a
  port *of a hub* is not noticed; and a keyboard endpoint that halts is
  not recovered.
- **Scheduled jobs.** `SERVICES.md`: "No scheduled jobs (`cron`, timers)".
  init has services only.
- **The browser's tab strip** (`browser/src/main.rs`, `tab_strip`): a left
  click switches, the cross closes; a right click does nothing. The
  toolkit's buttons already report `right_clicked`, and `open_popup` is
  what the bookmark bar's menu uses. Muting has nothing to build on yet:
  no tab has a volume.
- **Driver packages (AI9)**: the plumbing is built (AI0: `Kind: driver`,
  `/drivers/ID/drivers.conf`, `override`, `devctl rescan`, rpg rescans after
  an install). What is missing is the distribution: the repository, the
  pipeline, FoxDen's page, rollback.
- **The build service** (`docs/design/app-build-service.md`): a proposal
  with five questions to the owner, unanswered.

## The groups

Sizes: S (a day or less), M (a few days), L (a week or more).

### Group 1 (0.2.62): fixes the owner sees

| # | What | Size |
|---|------|------|
| G1 | **Gmail and Drive, with evidence**: (a) page errors keep their stack (script addresses shortened to host and file, line and column kept, 2000 characters) and uncaught errors their position; (b) with that, from the PC or a recorded copy of the page, the caller of the `int64` check read in Google's script (public, as done above), and the Web API that hands it the wrong value found; (c) fixed in the browser if ours (a value Servo gives wrong, as YouTube's switch was), otherwise a written finding with its size; (d) the leaving page's SecurityError checked against Servo | S for (a); (b)-(c) unknown until then |
| G5 | **Sign-in that passes through other Google addresses**: a sign-in started in the app window stays in it until it comes back into the Scope (every redirect of the chain, not only the addresses in `Sign-In`); `accounts.youtube.com` added to Guacable's `Sign-In` as well; a test with a sign-in chain of three hosts | S |
| G6 | **No crash counted for a second browser**: the session's mark says which process holds it; a browser that finds it held by a live process neither restores its tabs nor counts a crash; FoxLabs' crash count follows | S |
| G2 | **The tab's menu**: New tab, Reload, Duplicate, Mute/Unmute site, Bookmark tab, Close tab, Close other tabs, Close tabs to the right, Reopen closed tab; a speaker mark on a tab that plays sound, clickable to mute | S-M |
| G4 | **Dialogs whose buttons break out of the box** (FoxLabs > Reports > Clear all, the owner's photo, 2026-12-22): the toolkit's `dialog` (`rustica-ui/src/ui.rs`) makes the box as wide as the message's widest line, never as wide as its title or its row of buttons, which it right-aligns from the box's right edge, so three long buttons run out on the left. The box made wide enough for the title and the buttons; where the window is too narrow, the buttons go on two rows and the message wraps by word (as D1 did for button rows and text boxes). One change for all 17 dialogs in the apps; the Text Editor's "Save the changes?" (three buttons, a short message) is likely just over the edge too. Then **the other containers**: a check in the toolkit (`RX_UI_CHECK=overflow`) that logs any text or control drawn past its card, dialog, popup or panel, and a test that opens each app's screens at three window sizes with it on and fails on a line (`run-ui-overflow-test.sh`); what it finds fixed in this group | S-M |
| G3 | **MariaDB starts**: reproduce in QEMU; ship `/etc/mariadb/conf.d` (a README in it so git keeps it, or made by the package script, as for php); a check in `run-server-test.sh` that mariadbd answers | S |

G2's Mute: every media element of a tab goes through the browser's own
player (`media.rs`), so a per-tab mute is a gain of 0 in that tab's
players. Whether Web Audio goes the same way is to be checked first; if
not, Mute covers media elements only and says so.

Done when: (G1) the page errors from the PC are read and either the fix
is in, tested on a recorded copy of the page (as YouTube's), or the
finding is written in `BROWSER.md`; (G2) every item works in QEMU, with a
test (`run-browser-tabs-test.sh`); (G3) MariaDB starts in QEMU from the
installed package and on the PC; (G4) every dialog fits at 800x600 and
larger, and the overflow test passes for every app that comes with the
system.

### Group 2 (0.2.62): the system

| # | What | Size |
|---|------|------|
| S1 | **Shell built-ins in pipelines**: every stage but the last runs as a child `/bin/shell` that gets the shell's state (variables, functions, options, the current folder) in a pipe at its start; the last stage stays in the shell itself (as ksh and zsh do), so `echo x \| read v` keeps working as today. Pipelines of programs unchanged | M |
| S2 | **Double-width characters in Terminal**: a width per cell (a wide character and its continuation), the same width table as libc's `wcwidth` (Unicode 15), wrapping, erasing half of a wide character, cursor moves, selection and copy; combining marks kept with their character | M |
| S3 | **A CJK font as a package** (`fonts-noto-cjk`, optional, not in the image: Noto Sans CJK is 8-20 MB a weight, depending on the languages kept) and the Terminal's fallback to it and to NotoSansSymbols; colour emoji not in 0.2.62 (the renderer has no colour glyphs) | S |
| S4 | **USB hubs' port changes**: each hub's status-change endpoint read through xHCI interrupts (no polling of our own); a port's devices removed and the new one enumerated, with the root port's code; a halted endpoint reset (`Reset Endpoint`, `Set TR Dequeue Pointer`) so a keyboard comes back | M |
| S5 | **Scheduled jobs**: `schedule=` in a `.svc` (`daily 03:15`, `hourly`, `weekly sun 04:00`, `every 15m`, cron's five fields), `persistent=yes` to run once at boot if a time was missed while off, `random_delay=`; run as the unit's user, logged like services; `svc list` shows the next run, `svc run NAME` runs one now. System units only in 0.2.62; per-user jobs later | M |

What S5 depends on: the clock. Wall time must be right before the first
job (the RTC at boot, then NTP when netd has it); jobs scheduled by local
time use the system's time zone, and a change of the clock (NTP's first
answer, daylight saving) moves the next run, never runs one twice.

S1's risk: the state passed across must be complete (exported or not,
readonly marks, `set -e` and the others, positional parameters, `$?`),
or a stage behaves differently than it did. Traps are not passed (POSIX
resets them in a subshell). A test runs every built-in in each position
of a pipeline against the expected output (a new test,
`run-shell-pipe-test.sh`), including `yes | head`, `tail -f | while read`, and a function in
the middle.

As built (2026-12-22): the state goes on the child's command line
(`/bin/shell -c` with the variables not exported, the functions as their
source text, the aliases, `set -e`/`-x`) and the part itself in its
environment (`RX_SH_PART`), with `$$` and `$?` (`RX_SH_PID`,
`RX_SH_STATUS`); the folder is the process's own, which a spawned program
inherits. Not passed: traps. (No readonly marks to pass: the shell's
`readonly` is `export`.) A part with a here-document keeps the old
way (files in `/tmp`, one after another). `timeout` is not in the
system's coreutils, so the `tail -f` check stops tail with a line written
after the loop has ended.

As built, S2-S5 (2026-12-22): S2 as planned, the width table musl's
(`wcwidth.rs`, Unicode 15); S3 needed no new package (`fonts-cjk`, Noto
Sans CJK in `/opt/share/fonts/noto-cjk`, came with W4f): the toolkit got
font fallbacks (`ttf-parser` for the `.ttc`) and Terminal four of them.
S4: the hub's status-change endpoint configured and read on the event
ring; a halted endpoint's reset is written but untested (QEMU cannot halt
one). S5: as planned, plus `OnCalendar`/`Persistent`/`RandomizedDelaySec`
accepted for systemd units' simple cases; the next run is reckoned from
the last run, so a clock change makes at most one run.

Tests: all in QEMU (S4 with QEMU's `usb-hub` and a keyboard added and
removed behind it through the monitor), and S4 on the PC with the KVM
switch.

### Group 3 (0.2.62): packages

| # | What | Size |
|---|------|------|
| P1 | **M1, mod packages**: `Kind: mod`, signed like apps, installed per user (`~/.local/share/mods/ID`) or for all; manifest slots (`theme`, `wallpaper`, `icons`, `font`); Settings > Appearance lists what is installed; no code runs (data only), so no sandbox is needed; themes, wallpapers, icon packs and fonts first (M2-M5 later) | M |
| P2 | **AI9, driver packages**: a `gitrustux/drivers` repository's layout; `fetch-drivers.sh` and `publish-repo` (testing first, then stable); FoxDen > Drivers (FD8); rollback (the previous version kept, `rpg rollback ID`, and devmgr going back to it when the new one keeps failing, with AI7's rule); drivers needed to boot copied into the image; `hwdb` as its own package | M-L |
| P3 | **T1, TCC**: tinycc built for Rustica (static, our libc, our ELF loader), its `libtcc1.a` and the headers; `tcc -run` in one process; spawn where tcc would exec. A package (`tcc`), with a test that builds and runs hello and a small program with libc | M |

As built, P1 and P3 (2026-12-22): P1 with the theme and wallpaper slots;
fonts and icon packs wait (nothing reads them from a mod yet: the
browser's font list and an icon lookup by name), mods are installed for
all in `/mods` rather than per user, by anyone from an app source
(`docs/MODS.md`). P3 as planned (`docs/TCC.md`); `tcc -run` refuses
thread-local variables (TinyCC's own limit).

P2 as built (`docs/DRIVERS.md` "Driver packages"): signed with the archive
key (the owner's answer) but in a repository of their own,
`download/drivers` (suites testing and blackfox), not the system's: rpg
before 2026-12-09 refused a whole index with a kind it did not know, so
`publish-repo.sh` stays system and app; the image reads it through
`sources.list.d/drivers.list` (its own file: the tests that clear the
default sources by number are unchanged but for one `rm`), and the
channel switch moves it too. `fetch-drivers.sh` documents the
`gitrustux/drivers` layout; the repository itself was not read (it is
private and this computer has no credentials for it): the first real
checkout is the first test of it. `release.sh` makes the empty signed
indexes. Rollback: rpg keeps the current and previous files, `rpg
rollback` (held, the hold ended by an install by name), FoxDen's Roll back;
devmgr falls back to the device's next line when a package's driver gives
up, until its file changes: not to the package's previous version, as the
plan said (that would have devmgr change installed packages by itself,
and the version before may fail too; the image's driver is there at
once, and `rpg rollback` is one step for an administrator). Drivers needed to boot stay in the image
(packages are on the root disk, mounted after devmgr): documented, not
copied. `hwdb` is a package of its own (`/var/lib/hwdb/rustica.tsv`).

### Group 4 (0.2.63): FoxLabs' test rig (AI2b) and Helix

AI2b in LABS.md's own order:

| # | What | Size | Needs |
|---|------|------|-------|
| R1 | **The Linux reference capture** (`tools/rx-refcapture.sh`) and **`diagreport --registers`** (each driver answers devmgr's new `DUMP`; rtl8125, igc, e1000e, hda first) | M | a Linux live USB on the PC (the owner) |
| R2 | **`diagcompare`** and its FoxLabs view | M | R1 |
| R3 | **The crash log that survives a reset** (a reserved RAM region with a checksum; an EFI variable after a panic) | M | the PC, to learn whether its firmware keeps RAM |
| R4 | **A serial console on the PC** (COM header or a USB-to-serial adapter on the receiving side) | S | does the PC's board have a COM header? the cable |
| R5 | **The site suite every night** (on the rxdev account) | S-M | none; uses the browser's page errors |
| R6 | **Network boot of test builds** (UEFI HTTP Boot) | M | the PC's firmware offers it? the network path from the PC to the server |
| R7 | **A remote reset** (optional) | S | the owner's choice of plug or relay |
| R8 | **Reports grouped by signature** on rustux.com | M | later; few reports yet |

| # | What | Size |
|---|------|------|
| T2 | **Helix**: tokio on Rustica (or the parts Helix uses), its terminal back end on our TTY, tree-sitter grammars linked in statically (Rustica has no dynamic loading) | L |

As built, R1 and R2 (2026-12-22; `docs/LAB.md` "AI2b"): the register
lists in `/usr/share/hwdb/regs` (rtl8125, igc, e1000e, hda, edu), `devctl
dump`, `diagreport --registers`, `tools/rx-refcapture.sh`, `diagcompare`
and FoxLabs' "Compare with Linux". One change: devmgr reads the
registers itself (a read-only mapping of the BAR) rather than asking each
driver for a `DUMP`: no driver changes, and it works when the driver is
stuck. The cost: the lists may hold only registers whose reading changes
nothing. The script ran on a fake sysfs only; the first real capture is
the owner's.

As built, R3 (2026-12-22; `docs/LAB.md` "The crash log"): as planned,
both: 68 KiB of RAM (the kernel log mirrored into it as it is written, so
a hang followed by a reset leaves its last lines, not only a panic) and
the `RustuxPanic` variable from the panic handler. Added: how the
previous boot ended (a panic, a restart, neither), `dmesg --previous`,
crash reports of it, `reboot --test-panic`, `nopstore`. Tested in QEMU
(`run-pstore-test.sh`); whether the PC's firmware keeps RAM is still to
be seen.

As built, R5 and R6 (2026-12-22; `docs/LAB.md`): R5,
`scripts/run-site-suite.sh` (QEMU, `foxlabs --run-suite`, the results on
a second disk; screenshots compared by 4 x 4 regions, new page errors,
slower loads, crashes; a baseline and a folder a night); the cron line is
documented, not installed. R6, `efibootmgr -c -u URL --next`,
`tools/rx-netboot-serve.sh` (a small read-only server for one address),
the kernel's `[boot] started over the network` line on all three
architectures. Both tested in QEMU (`run-site-suite-test.sh`,
`run-netboot-test.sh`); the PC's firmware's HTTP boot not yet.

As built, R8: `scripts/diag-inbox.sh --html FILE`, the text grouping
(LB7's) as a private page (mode 600, `noindex`, refused under
`/var/www`); putting it on rustux.com is left to the owner. Checked by
hand on a made-up inbox (escaping, counts, the refusal); no script test.

As built, T2 (2026-12-22; `userspace/rust/helix/RUSTICA.md`): Helix
25.07.1 as `hx`. tokio, crossterm and the TTY needed no change (termscp
had paved the way); the work was the grammars: 21 linked in by a crate
of our own (`rustica-grammars`, from GitHub tarballs checked by sha256),
tree-house-bindings without libloading. Smaller than feared: one C
library addition (`static_assert`), one Helix fix (the executable's path
not required). Also Terminal's OSC 52, for Helix's clipboard. Left out:
YAML (its scanner is C++), gix (the git gutter). The image grows by
about 27 MB (hx 26 MB, its runtime 1.9 MB).

Helix is in this group, not 0.2.62, because it is the largest single
item here and carries the most risk (tokio, and some 20 grammars as C
built in); it should not hold up the others. It can start as soon as
group 2's Terminal work is in (Helix draws wide characters).

### Group 5 (later): the rest

- **AI2c** (trace mode in the driver library, replay as a fake device,
  regression tests from the PC's and the laptop's recordings): after R1
  and R2, which give the register names it records.
- **The build service**: its design waits for the owner's five answers
  (below); B1 (the server's `app` job) can start the day they come.
- **AI8, submissions** (pull requests to `gitrustux/drivers`, the DCO, CI
  with the GPL similarity check, the rustux.com API): after P2, which
  makes the repository it submits to.
- **AI10, the hardware testing network**: needs outside users, a privacy
  policy and AI8's API. Not before there are users.
- **AI11** (other providers, local models, Rustica Studio, app
  development, other architectures): later; Studio comes with the build
  service's B3.
- **Colour emoji** in Terminal and the desktop (a colour glyph format in
  the renderer).

### The split, in short

0.2.62 = groups 1, 2 and 3 (G1-G6, S1-S5, P1-P3). 0.2.63 = group 4
(AI2b and Helix). Later = group 5. **Approved by the owner
(2026-12-22).** The owner's earlier list put all of it
in 0.2.62: I suggest against it. Groups 1-3 are already the size of
0.2.58-0.2.61 together, AI2b depends on hardware and on the owner's time
at the PC, and Helix alone is a week; putting them in one release means
the fixes the owner sees (G1-G3) wait for all of it.

## Questions for the owner: all answered (2026-12-22)

- The report is in `~/incoming` (read above); the 400 is in Google's own
  sign-in pop-up (found: G5); the split is approved.
- **Driver packages (P2)**: `gitrustux/drivers` is made (empty, private
  until AI8). Signed with the **archive key**, as AI0 planned (a key of
  their own would add work without adding protection yet).
- **The build service**: decided, `docs/design/app-build-service.md`
  "Decided": one service with two job types, tokens tied to developer
  keys, no signing key on the server (unsigned package and its hash),
  results 1 day and a log line 90 days, quotas from the start. B1 can be
  scheduled; it stays in group 5 unless the owner moves it.
- **The rig**: the PC's board is an **MSI PRO X870E-P WIFI (MS-7E70)**
  (AMI UEFI). Its manual (MSI's English user guide, 39 pages) lists **no
  serial header** (no `JCOM1`), but two free PCIe x1 slots (PCI_E2 and
  PCI_E4, from the chipset) and the front panel's reset pins (`JFP1`).
  So R4 is **a PCIe serial card** with a 16550-compatible port (the
  kernel finds it on PCI and uses its 8250 code at the card's I/O or MMIO
  address; to buy: one whose chip is documented, e.g. WCH CH382L or
  OXPCIe952), a null-modem cable, and a USB-to-serial adapter on the
  receiving computer. R6 (HTTP Boot): the manual does not say; the
  firmware's Settings > Advanced > Network Stack Configuration does
  (IPv4 HTTP Support), checked on the PC. R7, optional: a relay on
  `JFP1`'s reset pins.

## Not tested, not yet known

- MariaDB's cause is a reading of its configuration, not a reproduction.
- Whether Web Audio goes through the browser's player (G2's Mute).
- Whether the PC's firmware keeps RAM across a warm reset (R3) or offers
  HTTP Boot (R6).
- Gmail's and Drive's cause: the `int64` check is found, the value that
  fails it is not (G1(b) needs the stack).
- G5 and G6 are read from the log and the code; not reproduced yet.

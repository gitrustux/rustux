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

### The 400 at Google's sign-in

It happens on Android too, and the sign-in completes. So it is not
Rustica's browser. Most likely it is one of the requests a sign-in page
makes on the side (Google's "One Tap" or FedCM check, a stale second
attempt) that fails, while the real sign-in succeeds. If this is
**Guacable's "Sign in with Google"**, it belongs to Guacable's site (its
OAuth client settings at Google: the redirect address and the JavaScript
origins, or the Google Identity script loaded twice). Nothing for 0.2.62
to change; one question for the owner (below).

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
| G1 | **Gmail and Drive, with evidence**: read the page errors from a report of the PC (below); a switch or a polyfill if that is what they name; otherwise a written finding: what is missing, and its size | S to find; the fix unknown until then |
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

Tests: all in QEMU (S4 with QEMU's `usb-hub` and a keyboard added and
removed behind it through the monitor), and S4 on the PC with the KVM
switch.

### Group 3 (0.2.62): packages

| # | What | Size |
|---|------|------|
| P1 | **M1, mod packages**: `Kind: mod`, signed like apps, installed per user (`~/.local/share/mods/ID`) or for all; manifest slots (`theme`, `wallpaper`, `icons`, `font`); Settings > Appearance lists what is installed; no code runs (data only), so no sandbox is needed; themes, wallpapers, icon packs and fonts first (M2-M5 later) | M |
| P2 | **AI9, driver packages**: a `gitrustux/drivers` repository's layout; `fetch-drivers.sh` and `publish-repo` (testing first, then stable); FoxDen > Drivers (FD8); rollback (the previous version kept, `rpg rollback ID`, and devmgr going back to it when the new one keeps failing, with AI7's rule); drivers needed to boot copied into the image; `hwdb` as its own package | M-L |
| P3 | **T1, TCC**: tinycc built for Rustica (static, our libc, our ELF loader), its `libtcc1.a` and the headers; `tcc -run` in one process; spawn where tcc would exec. A package (`tcc`), with a test that builds and runs hello and a small program with libc | M |

P2 needs the owner: the `gitrustux/drivers` repository made on GitHub,
and whether driver packages are signed with the archive key (as AI0
says) or a key of their own.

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

0.2.62 = groups 1, 2 and 3 (G1-G4, S1-S5, P1-P3). 0.2.63 = group 4
(AI2b and Helix). Later = group 5. The owner's earlier list put all of it
in 0.2.62: I suggest against it. Groups 1-3 are already the size of
0.2.58-0.2.61 together, AI2b depends on hardware and on the owner's time
at the PC, and Helix alone is a week; putting them in one release means
the fixes the owner sees (G1-G3) wait for all of it.

## Questions for the owner

1. **Gmail and Drive**: on 0.2.61, open Drive and let it fail, then open
   Gmail and a reply; then FoxLabs > Report > Browser, review, and send
   it (or save it to `~/incoming`). Its page errors decide G1.
2. **The 400**: on which page exactly: Google's own sign-in
   (accounts.google.com), or Guacable's "Sign in with Google"? If
   Guacable's, its OAuth client settings at Google are where to look.
3. **Driver packages** (P2): may I plan on a `gitrustux/drivers`
   repository (you make it)? Signed with the archive key, or a key of
   their own?
4. **The build service**: the five questions in
   `docs/design/app-build-service.md` (one daemon or two; tokens bound to
   developer keys; who signs; how long builds are kept; quotas).
5. **The rig** (group 4): does the PC have a COM header, or should it be
   a USB-to-serial adapter on the server's side? Does its firmware offer
   UEFI HTTP Boot? A remote reset: wanted, and which hardware?
6. **The split**: 0.2.62 as groups 1-3, AI2b and Helix in 0.2.63?

## Not tested, not yet known

- MariaDB's cause is a reading of its configuration, not a reproduction.
- Whether Web Audio goes through the browser's player (G2's Mute).
- Whether the PC's firmware keeps RAM across a warm reset (R3) or offers
  HTTP Boot (R6).
- Gmail's and Drive's cause: unknown until the report.

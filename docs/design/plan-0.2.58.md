# The plan after 0.2.57 (2026-12-21)

The owner's testing of 0.2.57 on the PC (2026-12-21), the reports in
`~rxdev/incoming` (four: two browser crashes, two "all" reports), and the
items already planned (the M items, CHECKLIST.md), in one order. **No code
until the owner approves this plan.** Each group is its own handoff;
**every architecture carries the same version number** (0.2.58 is 0.2.58
on amd64, arm64 and riscv64: `release.sh` already uses one `V` for all the
images and packages it makes, and 0.2.57's test build did).

## What was found

### The lockup (the most serious)

Boot 77's full log (`logs -b 77`, from the owner, 2026-12-21) gives the
sequence:

- 10:38:01 FoxLabs makes a report (all); its `sudo lsblk` at 10:38:19;
  the report is made (32 files). Nothing goes wrong.
- 10:46-10:47 Google Drive open in the browser (tiled, then maximized);
  10:47:51 a desktop folder (`browser-suite-...`) dropped on its window.
- 10:48:55 FoxLabs makes a second report (all); its `sudo lsblk` at
  10:49:07. **In the same second `packagesd` and `authd` exit with code
  1**, and init cannot start them again: `cannot start /bin/packagesd:
  Input/output error`. The report ends early (24 files, not 32).
- 10:50:27 the browser cannot create a file in its folder in the home
  (`Input/output error`, os error 5; its databases become read-only) and
  ends.
- From 10:51 on: FoxLabs and the launcher are asked for again and again
  from the panel and never open (`/bin` cannot be read). The log goes on
  being written to the disk until 10:53:14, when the PC is switched off.
- No kernel fault (`[FAULT]`), no panic, nothing about a disk in the
  whole boot.

What it means:

- The disk and its server (`ext2fs`, the root) kept working: logd wrote
  to `/var/log` on it to the end. Opened files talk to their server
  directly; logd's file was open.
- What failed is **`fsd`**: `/bin` is served by `fsd` from memory, and
  every new open (a program's start, a file in the browser's sandbox,
  which goes through `fsd`'s view) answered `EIO`. The C library gives
  `EIO` when the connection's other end is closed. And it **never came
  back**: the browser's end at 10:50 freed its connections, yet nothing
  could start after it. So not a full connection table (`fsd` has 1000;
  it would have recovered), and not a slow disk (`fsd` gives up on a
  forwarded request after 30 s): `fsd` either **ended** or **stopped
  serving for good**.
- If it ended, init printed "the filesystem service ended" **on the
  console only** (init's own `printf`, not the system log): that is why
  the log does not say. No CPU exception was logged, so if it ended it was
  not a crash the kernel saw.
- If it stopped serving: one way is in its main loop, which does
  `if (rx_object_wait_many(...) != RX_OK) continue;`: a handle in its
  table that is no longer valid would make every wait fail, and `fsd`
  would spin on one CPU forever, serving no one. Not shown, a candidate.
- The trigger is likely in what happened just before: the second report
  (its `sudo`, which starts programs as root through `authd`) while the
  browser, sandboxed, had a dropped folder in its view. The first report,
  without the drop, was fine.
- The boot services memory change is now an unlikely cause (the failure
  came the same second as the report's command, and nothing else broke);
  not ruled out.

To find it (no code yet; the plan): reproduce in QEMU the same sequence
(the browser on a heavy site, a folder dropped on it, two reports with
`sudo`), with `fsd` instrumented: a line when a wait fails, its
connection count, a watchdog (init asks `fsd` for a `STAT` every few
seconds and logs, with `fsd`'s CPU time, when it does not answer). Then
the fix, and a test that does the sequence (L3).

**Found (2026-12-21):** a double free in `fsd`. Opening `/boot` follows
the mount to the boot image's top directory, which is in no directory;
`fsd` freed it when the last open `/boot` closed, and freed it again at
the next close. FoxLabs' reports look under `/boot` (lsblk, bootctl,
efibootmgr). libc's bad-free check then aborted `fsd` (code -6), and the
message went only to the screen's console. Reproduced in QEMU on an ext4
root: on tmpfs the corruption stayed silent. A guard then showed a second
case: directories removed while open were freed while their entries
still pointed at them. Both are fixed: the mounts' tops and the root are
kept, and a freed directory's entries are freed with it.

### The browser

- **Rumble, black video**: the page loads; the browser read one video,
  "mp4 8.0 s, H264 640x360, no audio": an 8-second silent clip, likely the
  pre-roll ad the owner suspected, played in a player that never shows;
  the real video is never asked for. Earlier (BROWSER.md): Rumble's page
  calls `indexedDB`, which Servo has off.
- **Google Drive "fails to start"**: drive.google.com loads (its title is
  "Google Drive"), so the app's script stops after the page. The log has
  no script error for it (the browser does not log page errors by
  default). The owner also dropped a file on its window: dropping files on
  a page (upload) is not supported yet.
- **Gmail**: reading works now; replying shows only the background. No
  error in the log either.
- **Two browser crashes** ("ended unexpectedly", found at the next start;
  4 and 2 tabs restored): no detail recorded at all.
- **No right-click menu on pages** (Back, Forward, Reload, Copy, Paste,
  Open link in a new tab, Save image).

Gmail and Drive can only be tried with a Google account; the owner's
cannot be used from here (item B5, a question).

### The desktop

- **Text boxes**: `rustica-ui`'s `text_area` breaks lines only at typed
  newlines, never wraps: a long sentence runs off the right edge (FoxLabs'
  "Tell us what happened" and every other multi-line field). One fix in
  rustica-ui reaches every app.
- **Menus cut off** (the screenshot): the launcher's bottom row ("To
  deskto", "Shut dow") is clipped by its own window; popups near the right
  edge must move in, and wide rows wrap.
- **Files/desktop**: "Open the folder it is in" -> "Open within..."
  (the owner's wording; "Open the containing folder" is the other common
  one); Compress on a file or folder (tar.gz by default: Archive Manager
  already makes zip and tar, `.tar.gz` to be checked); Ctrl while dragging
  copies, Ctrl+Shift makes a shortcut (a link), as Windows.
- **Wallpapers**: blackFox the new default, cosmic as an alternative. The
  copies that came through the chat are WebP and smaller than 1920x1080;
  the compositor reads PNG, JPEG and QOI. The originals (`blackFox.png`,
  `cosmic.png`) are asked for; they are shipped as JPEG (size) or QOI.

### MariaDB

On the PC too: `mariadb: Fatal error in defaults handling. Program
aborted` at every start (the known open item; it is the server test's
failure).

## The look (the owner's 2026-12-21 direction)

The owner wants the desktop to look like the photos given (COSMIC's
tiled desktop and its tiling menu, KDE Plasma's window overview): cleaner,
with **off-black windows** (a neutral near-black, less purple in the
backgrounds), and the purple accent kept (the owner's photo of the tiling
menu has it purple). The dock-style panel (centred, at the bottom) is a
**choice in Settings > Panel**; the owner decided (2026-12-21).

What that means, element by element (from the photos):
- A **top bar**: workspaces and applications on the left, the date and
  time in the middle, the status icons (keyboard layout, sound, network,
  power) on the right; the window list moves out of it into the dock or
  the overview.
- **Windows**: off-black backgrounds (about #1B1B1F for windows, #242428
  for raised parts), rounded corners (about 8 px), a soft shadow; the
  title bar the same colour as the window and merged with the app's own
  header (an app's menus and tabs can sit in it), its buttons flat icons
  that light up on hover; the focused window marked by a thin accent
  outline (the "active hint", which the photos' menu turns on and off).
- **The dock** (optional): pinned and running apps as large icons, a dot
  under running ones, centred at the bottom.
- **Tiling**: the panel menu of the photo (tile this workspace, new
  workspaces tiled or floating, the keys, the active hint), automatic
  tiling with gaps between windows.
- **The overview**: workspaces down the left, every window of the chosen
  one as a thumbnail, a search box at the top.
- **Controls**: flat, rounded (6 px), one height; menus and popups with
  rounded corners and a little space around their items; toggles as
  switches.

Kept ours: Rustica's name, logo, icons and the purple accent; the photos'
icons and artwork are not copied (they are COSMIC's and KDE's), only the
style: colours, shapes, spacing, layout. A **design system** first
(`docs/DESIGN.md`) with these values, used by rustica-ui and the
compositor; then every app follows it.

## The groups, in order

Sizes: S (a day or less), M (a few days), L (a week or more).

### Group 1 (0.2.58): the lockup and quick fixes

| | Item | Size |
|---|---|---|
| L1 | The lockup: reproduce (the browser sandboxed with a dropped folder, two reports with sudo), find why `fsd` stops, fix it | M |
| L2 | Never silent again: init logs "the filesystem service ended" in the system log as an error and the desktop shows it; `fsd` logs a failed wait and never spins; a watchdog logs when `fsd` stops answering; a report carries the previous boot's last 10 minutes and `fsd`'s connection counts | S-M |
| L3 | A test that kills `fsd` in QEMU and checks that it is reported (and, if it can be done safely, that `fsd` is restarted with the programs reconnecting: to be designed, not promised) | M |
| D1 | `text_area` wraps long lines (rustica-ui; every app) | S |
| D2 | Menus and popups stay on the screen; the launcher's rows wrap | S |
| D3 | "Open within..."; Compress (tar.gz) on files and folders | S |
| D4 | Ctrl-drag copies, Ctrl+Shift-drag makes a link | S |
| D5 | The wallpapers: blackFox the default, cosmic beside it | S |
| B1 | The browser's right-click menu on pages | S |
| B2 | A crash leaves its last lines and a backtrace in the report | S |

Tests: command, desktop (with a soak), menus, openwith, the window and
ui tests, the browser B1 test, a new one for D1/D2 (screenshots); all
three architectures; the release's images installed (A1-A4) and the
migrate test from 0.2.57.

Done (2026-12-21, QEMU x86): L1; L2 except the watchdog (`init` and
`fsd` log to the kernel log, the panel toasts a program that cannot start,
reports carry the previous boot's end and `df -i /run`, a full table
gives EMFILE); L3 as `scripts/run-fsd-test.sh` (the sequence, the full
table; killing `fsd` was checked by hand, not in the test; a restarted
`fsd` not attempted); D1-D5; B1 (the right button to the page; the browser's menu when the
page lets it); B2 (the two "crashes" were the system going down: told
apart now, and a real one carries the browser's last lines). The
watchdog (2026-12-22): a thread in `init` stats `/` every 5 s; when the
answer is 15 s late it logs "init: warning: the filesystem service has not
answered for N s (its CPU time: M ms)", again each minute (busy or
waiting, from whether the CPU time grew), and "answers again (after N s)".
Tested by a root-only `mkdir /run/fsd-test-pause`, which makes `fsd` sleep
25 s. **A restarted `fsd`: not done, by decision.** `fsd` holds the tmpfs
(`/run`, `/tmp`, the desktop's sockets and state), the mount table and
every program's open files and current directories as channels; a new
`fsd` would start with none of them, so every running program would fail
at its next file call and the services' state would be gone. A safe
restart needs the state outside `fsd` (or kept across the restart) and
libc reconnecting by path; too large for 0.2.58. When it ends, init says
so, the desktop toasts it, and a reboot is the remedy.

### Group 2 (0.2.59): the browser's sites

| | Item | Size |
|---|---|---|
| B3 | Page errors logged (console errors to the browser's log, and in FoxLabs' site suite), so Drive and Gmail say why they stop | S |
| B4 | Google Drive starts; Gmail's reply opens | M-L (Servo: depends on what is missing) |
| B5 | A Google test account to try them with (the owner's) | question |
| B6 | Rumble: indexedDB (on in Servo, or a store of ours), the ad's player | M |
| B7 | Files dropped on a page (uploads by drag and drop) | M |
| B8 | Images that need the sign-in: rustux.com's forum serves attachments only to members (`index.php?attachments/...` answers 403 "must be logged-in" without its cookie); in Rustica the screenshot in a post (thread foxlab-reports, post 6) does not show though the browser was signed in. Likely the session cookie is not sent with image requests, or not kept across the browser's restart (the browser test's one known failing check: a lasting cookie not sent after a restart). A local test: an image behind a cookie, before and after a restart | S-M |
| M-ad | The ad and tracker blocker (an M item): it may also clear Rumble's pre-roll | M |
| M-rv | Reader view (an M item) | M |

Done 2026-12-22 (QEMU; `BROWSER.md` "Group 2"): B3, B6 (IndexedDB on),
B7, B8 (the known failure was the browser test's own; a closing browser
now hands its profile over), the blocker and reader view. B4 and B5 wait
for the PC and the owner's Google account; Rumble's player is for the PC.

### Group 3 (0.2.60): the design system and window management

| | Item | Size |
|---|---|---|
| V1 | `docs/DESIGN.md` (the values above); the off-black palette in the themes; rustica-ui's controls one height, rounded, their focus/hover/selected states | M |
| V2 | Windows: off-black, rounded corners, shadows, title bars merged with the app's header, flat buttons, the active hint | M |
| V3 | Tiling made visible: a tiling menu in the panel (tile this workspace, new workspaces tiled or floating, the keys), automatic tiling as a choice (snapping to halves and quarters exists: F13) | L |
| V4 | The window overview (every window at once, pick one; with workspaces if they come) | M-L |
| V5 | The top bar (workspaces, applications, the clock in the middle, status icons) and the optional dock (Settings > Panel: top bar and dock, or the panel as now); taskbar buttons icon-only or with labels | M |
| V6 | Workspaces (the overview and the tiling menu use them) | M |

Done 2026-12-22 (QEMU; `DESIGN.md`, `WINDOWS.md` "Tiling, workspaces and
the overview", `run-workspace-test.sh`). The tiling menu is the panel's
menu (Tile windows automatically, Show all windows) and Settings >
Appearance > Windows (tiling, gaps, the active hint); "new workspaces
tiled or floating" is one choice for all of them.

### Group 4 (0.2.61): the apps

| | Item | Size |
|---|---|---|
| A1 | FoxDen: taller cards, two-line descriptions, a hover state, a quieter Installed badge; Home with Featured, Recently updated, Categories | M |
| A2 | Settings: a narrower sidebar, cards per section (Network: Connection, IPv4, DNS), descriptions under settings | M |
| A3 | System Monitor: an overview (CPU, memory, storage, network), larger graphs, per-core CPU, a sortable process table, storage and network pages | L |
| A4 | FoxLabs: coloured outcomes (loaded green, warnings amber, errors red, crashes stronger red), a row opens its details | S-M |
| A5 | Web apps (asked 2026-12-22, the owner's `WEBAPPS.md`): `Kind: webapp` packages, `browser --app ID` (its own window, profile and Scope), `run-webapp-test.sh`; Guacable (`com.guacable.app`) the first | M-L |

Done 2026-12-22 (QEMU; `FOXDEN.md`, `DESIGN.md`, `APPS.md`, `LAB.md`,
`WEBAPPS.md`, `run-webapp-test.sh`). Not done: FoxDen's "Recently updated"
(the repository's index has no dates yet), the compositor keeping a web
app's minimum size, FoxDen's review of web apps. Guacable's Google sign-in
is the owner's test on the PC.

### After them: the M items already planned

In small groups, each its own handoff: cron-style jobs; double-width
characters in Terminal; shell built-ins in pipelines; USB hub port
changes (the KVM test is the owner's); TCC (T1) and Helix (T2); M1 mod
packages; AI9 driver packages; the build service (its design waits for
review: `docs/design/app-build-service.md`). MariaDB's start (above) fits
with these. The reader view and the ad blocker moved up into group 2.

## Questions for the owner

1. ~~Boot 77's log~~: received 2026-12-21 (above).
2. The wallpapers' originals (`blackFox.png`, `cosmic.png`).
3. A Google account for testing Gmail and Drive from QEMU (a throwaway
   one), or should those be tested only on the PC?
4. The order above: the lockup and quick fixes first, the browser's sites
   second, then the look. Or the look before the browser?
6. When the lockup happened: was one CPU at 100% in System Monitor, and
   did Ctrl+Alt+F1 (the text console) show a line from init? Only if
   remembered; the reproduction should tell.
5. "Open within..." as written, or "Open the containing folder"?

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

Boot 77 (2026-12-21 10:26-10:53): at 10:49:07 `packagesd` and `authd`
ended together with code 1, and init could not start them again:
`cannot start /bin/packagesd: Input/output error`. `/bin` is not on the
disk: `fsd` serves it from the boot image in memory (FS.md). The C library
answers `EIO` to a file call whose connection to its server has closed
(`fs.c`: `RX_ERR_PEER_CLOSED` -> `EIO`). So the likely story is that
**`fsd` ended**: every program touching a file then failed (the apps
closed, the desktop's file list emptied, FoxDen and Menu could not start,
no report could be made). logd still wrote at 10:49:08 (its open log file
goes to the disk's own server, not through `fsd`), which fits.

Not known yet: **why** `fsd` ended. init logs "the filesystem service
ended" at info level, and a kernel fault (`[FAULT] ... program=fsd`) goes
to the kernel log; a report carries only the previous boot's *warnings*,
so neither is in it. Asked of the owner: `sudo logs -b 77 -o short-iso >
~/boot77.txt`. Candidates, none proven:
- `fsd` faulted (a bug in it, or its memory overwritten);
- 0.2.57's boot services memory change: 157 MB given to the page
  allocator on the PC (33 MB in QEMU); a device still writing into that
  memory after the firmware handed over could corrupt whatever got those
  pages (`fsd` starts first, so it gets early pages). `bootmem=keep` is
  the check: if the lockup does not come back with it, this is the cause;
- memory pressure (the browser on Gmail and Drive for 20 minutes; the
  kernel heap is 256 MiB at most).

Whatever the cause, the reporting must not miss it again (item L2 below).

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

## The look (the owner's 2026-12-21 direction, with ChatGPT's review)

Keep Rustica's identity (near-black, purple, white; Rustux stays red,
white and black for the kernel); polish and consistency, not a redesign.
The owner's screenshots of COSMIC (tiled windows, the tiling menu) and KDE
Plasma (the window overview) are taken as **features to have**, not looks
to copy: no copy of their docks, icons or layout. A centred dock-style
panel can be a choice in Settings > Panel, not the default.

A **design system first** (`docs/DESIGN.md`, used by rustica-ui and the
compositor): the palette (background #0B0A0F, windows #121118, cards
#1A1822, accent #B58AFF, second accent #8B5FC7, text #FFFFFF, secondary
text #B8B4C4, borders #302A3C), type sizes, spacing, control heights,
cards, focus/hover/selected states, dialogs, notifications, icon sizes.
Then each app follows it.

## The groups, in order

Sizes: S (a day or less), M (a few days), L (a week or more).

### Group 1 (0.2.58): the lockup and quick fixes

| | Item | Size |
|---|---|---|
| L1 | The cause of the lockup, from boot 77's log; then the fix | ? (M once known) |
| L2 | Never silent again: init logs "the filesystem service ended" as an error and shows it on screen; a report carries the previous boot's last 10 minutes, not only its warnings; a kernel fault in a system service is a warning | S |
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

### Group 2 (0.2.59): the browser's sites

| | Item | Size |
|---|---|---|
| B3 | Page errors logged (console errors to the browser's log, and in FoxLabs' site suite), so Drive and Gmail say why they stop | S |
| B4 | Google Drive starts; Gmail's reply opens | M-L (Servo: depends on what is missing) |
| B5 | A Google test account to try them with (the owner's) | question |
| B6 | Rumble: indexedDB (on in Servo, or a store of ours), the ad's player | M |
| B7 | Files dropped on a page (uploads by drag and drop) | M |
| M-ad | The ad and tracker blocker (an M item): it may also clear Rumble's pre-roll | M |
| M-rv | Reader view (an M item) | M |

### Group 3 (0.2.60): the design system and window management

| | Item | Size |
|---|---|---|
| V1 | `docs/DESIGN.md`; the palette in the themes; rustica-ui's controls one height, its focus/hover/selected states | M |
| V2 | Title bars taller, the buttons larger, window shadows | S-M |
| V3 | Tiling made visible: a tiling menu in the panel (tile this workspace, new workspaces tiled or floating, the keys), automatic tiling as a choice (snapping to halves and quarters exists: F13) | L |
| V4 | The window overview (every window at once, pick one; with workspaces if they come) | M-L |
| V5 | Taskbar buttons: icon only or icon and label (Settings > Panel); spacing | S |

### Group 4 (0.2.61): the apps

| | Item | Size |
|---|---|---|
| A1 | FoxDen: taller cards, two-line descriptions, a hover state, a quieter Installed badge; Home with Featured, Recently updated, Categories | M |
| A2 | Settings: a narrower sidebar, cards per section (Network: Connection, IPv4, DNS), descriptions under settings | M |
| A3 | System Monitor: an overview (CPU, memory, storage, network), larger graphs, per-core CPU, a sortable process table, storage and network pages | L |
| A4 | FoxLabs: coloured outcomes (loaded green, warnings amber, errors red, crashes stronger red), a row opens its details | S-M |

### After them: the M items already planned

In small groups, each its own handoff: cron-style jobs; double-width
characters in Terminal; shell built-ins in pipelines; USB hub port
changes (the KVM test is the owner's); TCC (T1) and Helix (T2); M1 mod
packages; AI9 driver packages; the build service (its design waits for
review: `docs/design/app-build-service.md`). MariaDB's start (above) fits
with these. The reader view and the ad blocker moved up into group 2.

## Questions for the owner

1. Boot 77's log (`sudo logs -b 77 -o short-iso > ~/boot77.txt`, into
   `~/incoming`).
2. The wallpapers' originals (`blackFox.png`, `cosmic.png`).
3. A Google account for testing Gmail and Drive from QEMU (a throwaway
   one), or should those be tested only on the PC?
4. The order above: the lockup and quick fixes first, the browser's sites
   second, then the look. Or the look before the browser?
5. "Open within..." as written, or "Open the containing folder"?

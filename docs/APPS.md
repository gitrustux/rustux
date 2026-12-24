# The applications (DESKTOP.md step F7)

Terminal, Files and Settings, and the first two of the applications "next
in line", the Text Editor and the Image Viewer. Terminal, Files and
Settings are one Rust package, `userspace/rust/rustica-apps` (programs
`terminal`, `files`, `settings`), built on the toolkit (`GUI.md`) and
started from the launcher (`/usr/share/applications/*.app`) or a shell.
The Text Editor and the Image Viewer are apps since FoxDen step FD6b
(`FOXDEN.md`, "Opening files"): `org.rustica.texteditor` and
`org.rustica.imageviewer`, programs `editor` and `viewer` in
`userspace/rust/foxden-apps`, which come with the system.

## Pseudo-terminals

A terminal in a window needs what the text console has: a line
discipline between the keys typed and the program reading them, and a
size the program can ask for.

- **The line discipline** moved out of init into the C library
  (`<rustux/ldisc.h>`, `libc/src/ldisc.c`): cooked mode (echo, Backspace,
  Ctrl+U, Ctrl+W, the line sent on Enter, Ctrl+D), raw mode, ISIG (Ctrl+C
  clears the line and raises `RX_CONSOLE_SIGNAL_INTERRUPT` on the
  program's end, as before) and ICRNL. init runs it for the text console
  (one key at a time from the input service); a pseudo-terminal runs the
  same code on a stream of bytes, split into keys (characters, UTF-8
  sequences, escape sequences; one cut by the end of a write waits for
  its rest).
- **posix_openpt** (`libc/src/pty.c`) makes a console channel
  (`<rustux/console.h>`) and gives the calling process its console end as
  the master: `write(master)` types (through the line discipline, in this
  process), `read(master)` returns what the programs print plus the echo.
  The other end is the **slave**, the same kind of handle a program on the
  text console has, so the shell, `top` and everything else run on it
  unchanged. `open(ptsname(master))` gives the slave once as a file
  descriptor, to pass to a program (`posix_spawn` with `dup2`). When every
  copy of the slave is closed (the program ended), reading the master
  fails with `EIO`. `grantpt` and `unlockpt` do nothing; `poll` works on
  the master.
- **The size**: a channel has a terminal size now, the kernel property
  `RX_PROP_TTY_SIZE` (5), the same for both ends (set with WRITE, read
  with READ; `SYSCALL.md`). `ioctl(master, TIOCSWINSZ)` sets it, a
  program's `ioctl(TIOCGWINSZ)` reads it; init sets the text console's
  from the screen, so the old fallback (the kernel console's size) is
  only for channels without one.

Unlike Linux there is no `/dev/pts` directory, no controlling terminal and
no SIGWINCH: a slave has a name only in the process that opened the
master, Ctrl+C reaches the shell as before, and programs read the size
again when they redraw (`top` does each second).

`ptytest` (in `runtests terminal`) runs a program of its own and the
shell on pseudo-terminals and checks the size, echo, Backspace, cooked
and raw mode, Ctrl+C and the end.

## Terminal

`terminal [-e PROG ARGS]`: the shell (`TERM=xterm-256color`) on a
pseudo-terminal in a window. The emulation (`rustica-apps/src/vt.rs`) has
the text console's sequences (`DISPLAY.md`): cursor movement, erasing,
inserting and deleting lines and characters, scrolling regions, the
alternate screen, 16, 256 and true colours (kept as they are, not
approximated), bold, dim, underline and reverse; cursor position and
device attribute reports; OSC 0/2 titles; OSC 52 puts a program's text on
the clipboard (0.2.63, for Helix's Space y; a program may write it, never
read it). A scrollback of 5000 lines.

Wide characters (0.2.62, S2: Chinese, Japanese and Korean, most emoji)
take two cells, with the width table of the C library's `wcwidth`
(`rustica-apps/src/wcwidth.rs`, generated from musl's); one that does not
fit at the end of a line goes to the next, leaving the last cell empty;
writing or erasing over half of one clears the other half; a resize never
splits one; selection and copy take it once. Combining marks (width 0)
stay with the character before them and are drawn over it. Colour emoji
are not drawn (the toolkit has no colour glyphs): their two cells show
the symbol fonts' outline where there is one, else an empty box.

The text is JetBrains Mono (OFL, `/usr/share/fonts/jetbrains-mono`); a
character it lacks is taken from Noto Sans Symbols 2, Noto Sans Symbols,
Noto Sans Math (with the system) or Noto Sans CJK (the package
`fonts-cjk`, `/opt/share/fonts/noto-cjk`), in that order, through the
toolkit's font fallbacks (0.2.62, S3: `rustica-ui` `Face::add_fallback`,
read when first needed; `ttf-parser` outlines the glyphs of a `.ttc`
collection, which fontdue cannot read); box
drawing and block characters are drawn as lines and rectangles so they
join between cells. The window is 80 x 24 cells at first and any size
after a resize (the programs are told). A resize wraps the text anew
(2026-12-04: it was cut off): lines that went on past the right margin
are joined and wrapped at the new width, the scrollback with them, the
cursor stays on its character, and rows that no longer fit go to the
scrollback and come back when the window grows; the shell's line editor
reads the new width at its next key.

Tabs (Ctrl+Shift+T, the + button; Ctrl+Shift+W or the tab's x closes,
Ctrl+PgUp/PgDn switch); a tab closes when its program ends, the window
when the last one does. Selection with the mouse, Ctrl+Shift+C copy,
Ctrl+Shift+V or the middle button paste (lines end in CR, as Enter);
Ctrl+= / Ctrl+- / Ctrl+0 font size; Shift+PgUp/PgDn and the wheel scroll
back. Every other key goes to the program as the input service's layout
made it (the same bytes as the console's).

A right click opens Terminal's menu (2026-12-09): Copy (the selection),
Paste, Select all (the scrollback and the screen), New tab, Close tab,
Larger text, Smaller text, Normal size. A right click outside the
selection drops it; inside it keeps it for Copy.

The window is drawn by the terminal itself (rustica-window and the
toolkit's canvas, not immediate-mode widgets); a thread per tab reads the
master and wakes the window's event loop (`rx_window_wake`, `WINDOWS.md`).

## Files

`files [FOLDER] [--select NAME]` (NAME selected; 2026-12-04), `files --open FILE` (the file opened with its app, no window: appctl's portal for sandboxed apps, `FOXDEN.md`), `files --properties PATH` (its folder, its properties shown; the desktop's Properties): a menu bar (File, Edit, View, Go), Back, Up, New folder
and the path (type one and Enter), the side bar and the folder as a table
(name with an icon, size, modified; folders first).

- **Opening**: Enter or a double-click opens a folder, or a file with the
  application whose `types=` lists its extension (`.app` files), or an
  installed app whose manifest's `Types:` does (`appctl open ID FILE`, in
  its sandbox with that file: `FOXDEN.md`): text with the Text Editor, PNG
  and JPEG with the Image Viewer. File > Open in
  Terminal starts a terminal in the folder.
- **Changing**: Ctrl+C / Ctrl+X / Ctrl+V (a folder is copied with all it
  holds; a name that exists gets " (copy)"; a move to another disk is a
  copy and a delete), F2 renames, Ctrl+Shift+N makes a folder, Delete
  moves to the trash, Shift+Delete deletes for good (after asking).
- **The right-click menu** (2026-12-04): on a file or folder, Open, Open
  with (every app for its type), Choose another app… (2026-12-21: a list
  of every app that opens files, those for its type first; Enter or a
  double click opens it), Open in Terminal (a folder), Cut, Copy,
  Paste into the folder, Copy the path, Rename, Duplicate, Make a link,
  Compress to NAME.tar.gz or Extract here (`tar`), Move to the trash,
  Delete for good, Send to the desktop (a link in `~/Desktop`), Set as
  wallpaper (pictures), Properties; on the folder's empty part, New
  folder, New file, Paste, Sort by name, size or modified, Ascending or
  Descending (2026-12-21; was Reverse order),
  Show hidden files, Open in Terminal, Properties; in the trash, Restore,
  Delete for good, Empty the trash.
- **Renaming**: F2, Rename in the menus, or a click on the name of the
  file already chosen (a second click soon after opens it instead); the
  name without its extension is selected.
- **Folders the user may not change** (2026-12-04; one of root's, as
  `/var/www/html`): a copy, move, rename, new folder or file, or delete
  there asks "The administrator's password is needed to change files in
  FOLDER", with "Remember it until I log out or lock the screen"; the
  change is then done as root through `sudo -S` by `cp -a`, `mv`, `rm -rf`,
  `mkdir` or `touch` (that change only, not Files as root), logged by
  authd. Remembered, it is not asked again until logout or the lock
  (`sudo --remember`, forgotten by `sudo -k`, which the session runs at
  both); "Forget the administrator password" in the tool bar forgets it
  sooner.
- **The trash** follows freedesktop.org's: `~/.local/share/Trash/files`
  and `info/NAME.trashinfo` (`Path=`, `DeletionDate=`). In the trash:
  Restore puts a file back where it came from, Empty trash deletes all.
  Something on another disk (a USB stick) cannot be moved there: Files
  offers to delete it instead.
- **Properties** (Alt+Enter, File > Properties): kind (and the application
  that opens it), size (of everything in a folder), modified, accessed and
  changed times, owner and group, permissions.
- **Drag and drop** (2026-11-25): a row dragged out of the table goes to
  the window it is dropped on (the compositor's `DRAG_START` and
  `EV_DROP`): another Files window or the desktop (into `~/Desktop`, or
  onto the trash). Dropped on Files, files move into the folder under the
  pointer, else the one shown (on another filesystem: copied, then
  removed).
- **Disks**: the side bar has Home, Desktop, Documents, Downloads,
  Pictures (made when first opened), Computer (/), Trash, and every USB
  stick or removable disk with a filesystem (`lsblk -J`, every 3 seconds).
  Clicking one that is not mounted mounts it at `/media/LABEL` (`mount`,
  step 14) and shows it; Eject under the side bar unmounts the one shown
  (`umount`: written out, safe to pull) and says so. The system's own
  disks are left out.

Several rows (2026-12-09): Ctrl+click and Shift+click choose several;
their right-click menu ("N items chosen") cuts, copies, copies their
paths, compresses them into `Archive.tar.gz`, sends links to the
desktop, moves them to the trash or deletes them, and Delete, Ctrl+C,
Ctrl+X and dragging take them all. 0.3.0: a drag that starts beside the
names or below the rows draws a rectangle that chooses the rows it
crosses (Shift adds them, Ctrl flips them); a press on one of several
chosen rows keeps them all for a drag (that row alone once it is let go
without moving). Cut and Copy share the clipboard with the desktop and
other Files windows (`sys::file_clip_set`, SESSION.md "desk"). A folder's menu and the empty part's
offer **Add to Places** (`~/.config/rustica/places`, a path a line,
listed after Trash). A right click on a place opens its menu: Open, Open
in Terminal, Remove from Places (the user's own), Properties; a drive's:
Mount and open, or Open, Eject, Properties; the Trash's: Empty the trash.

Mounting needs root for now (the mount tool starts the filesystem's
server): in a user's session Files shows mount's error.

## Settings

`settings [SECTION]`, a list of sections on the left:

| Section | What | Where it is kept |
|---|---|---|
| Display | the scale of windows: 100% or 200% (`RUSTICA_SCALE` still wins) | `~/.config/rustica.conf` (`scale=`), the user's |
| Keyboard | the layout, for the console too | `/etc/keymap` (`localectl set-keymap`) |
| Mouse | the pointer speed, 25-400% of the mouse's own movement (relative mice; a tablet is exact) | `/etc/input.conf` (`inputctl set-pointer-speed`) |
| Sound | the volume (a slider), Mute, the sound devices and their outputs (speakers, headphones, line out: playing, off, nothing plugged in), Play a test sound (`SOUND.md`, 2026-11-26) | `/var/lib/sound/state` (soundd) |
| Network | the cards (state, address, gateway, traffic, the DHCP lease); each one Automatic (DHCP), a fixed address and gateway, or off; DNS servers of your own (network step D6) | `/etc/network.conf` (`netcfg`, applied at once) |
| Date & Time | the clock (local time) and the time zone (a list to filter) | the RTC (`timedatectl set-time`), `/etc/timezone` |
| Users | the users (root and uid 1000 and up), add one (name, password, administrator), remove one with their home, make one an administrator or not | `/etc/passwd`, `group`, `shadow` (`useradd -m`, `chpasswd`, `usermod -G`, `userdel -r`) |
| Disks | disks and partitions: size, filesystem, where mounted (read only) | `lsblk` |
| Updates | the system's and the apps' updates found by the installer service, Install (package step E6) | `/var/lib/rpg/updates` (`updates`) |
| Apps | each installed app: version, what it takes up, a checkbox per permission it asks for, Open, In FoxDen, Remove (FoxDen step FD6, `FOXDEN.md`) | `~/.config/apps/permissions`, the user's (`appctl`); `rpg remove` |
| Default apps | the web browser: the installed apps and application files in the `WebBrowser` category; "Web Browser", Files' web pages and links open in it (`BROWSER.md`, 2026-11-26) | `~/.config/rustica/defaults` (`browser=`), the user's |
| About | Rustica's version and codename (`/etc/os-release`: Rustica 0.1, BlackFox; RedFox until 2026-12-02), the kernel, the computer's name, processors, memory, graphics, how long it has run | |

The user's own settings are written directly. The system's are root's: in
root's session Settings runs the commands itself; in another user's it
asks for **their** password once and runs them with `sudo -S` (so the
user must be allowed by `/etc/sudoers`: an administrator, group `sudo`);
a refused password or a failing command shows its message.

The input service reads `/etc/input.conf` at start and whenever the
layout is reloaded (`INPUT.md`); the panel shows the layout as it changes.

## Text Editor and Image Viewer

Apps since FoxDen step FD6b (`FOXDEN.md`), started by Files or from
Applications in their sandbox:

- `editor [FILE]`: the toolkit's text editor field over the whole window,
  a status line (lines, characters), File > Open (Ctrl+O), Save (Ctrl+S;
  a new file asks where), Save as and Quit (Ctrl+Q; with changes it asks
  to save). Open and Save as ask with the file chooser; outside a sandbox
  Save as asks for a path. The title marks unsaved changes.
- `viewer [FILE]`: the picture made smaller (never larger) to fit the
  window, centred; Left and Right step through the pictures it can see in
  its folder. File > Open… (Ctrl+O), and at once when started without a
  picture (from the menu), asks with the file chooser (version 1.0.2,
  2026-11-25: before, started alone it ended at once).

## Clock, Notes, Screenshot and the Log Viewer (2026-12-10, AP1)

- **Clock** (`org.rustica.clock`, FoxDen, comes with the system;
  `audio`): the time and date large, world clocks (a city found by
  typing; from `/usr/share/zoneinfo/zones`), alarms (a time, the days it
  repeats or once, a name; they ring while the Clock is open, minimized
  or not, with a notification; Stop, Snooze 5 minutes), a timer (minutes,
  m:ss or h:mm:ss, or 1-60 minutes at a click) and a stopwatch with laps.
  Its world clocks and alarms are in `~/.config/apps/org.rustica.clock/clock.conf`.
- **Notes** (`org.rustica.notes`; no permissions): notes kept as they are
  typed (a second after the typing stops), a list by date, searching
  (Ctrl+F), Ctrl+N a new one; each a text file in
  `~/.local/share/apps/org.rustica.notes/notes`, its first line its title.
- **Screenshot** (`org.rustica.screenshot`; `files:pictures`): the whole
  screen, a window (clicked) or an area (dragged), after a delay of up to
  10 s; saved as `~/Pictures/Screenshots/Screenshot DATE TIME.png`, shown,
  opened, shown in Files, its path copied, deleted. The compositor takes
  the picture (`RX_WINDOW_SCREENSHOT` in `<rustux/window.h>`): the app gets the pixels
  and nothing else of the screen, its own window left out. **Print
  Screen** takes the whole screen at once (`screenshot --now`). As an
  app in its sandbox it is given the screen only while its window has
  the focus or just after Print Screen (0.3.0, `WINDOWS.md`): `appctl run
  org.rustica.screenshot --now` typed in a terminal is refused ("No
  screenshot: Operation not permitted").
- **Log Viewer** (`/bin/logviewer`, in the menu under System): the system
  log (`logs`) as a table: this boot, the one before or all; everything,
  warnings or errors; a source and words to search; kept up to date every
  2 s; Copy the line, **Copy for a bug report** (the newest lines shown
  that fit the clipboard, with the system's version), Save to a file
  (`~/Documents/system-log-DATE.txt`). A system program, not a FoxDen app:
  the log is root's and group adm's, which no sandbox is given; others are
  asked for the administrator's password (sudo, remembered until logout or
  the lock, as Files does).

## Music and the Archive Manager (2026-12-10, AP2)

- **Music** (`org.rustica.music`, FoxDen, comes with the system; `audio`
  and `files:music`): the songs in `~/Music` (MP3, AAC/M4A, FLAC, Ogg
  Vorbis, WAV, in folders as deep as eight) by title, artist and album
  from their tags (ID3 and the streams' own), sorted by artist, album and
  track, searched; double-click or Enter plays the list from there;
  Space pauses, Ctrl+Right and Ctrl+Left the next and the one before;
  seek, its own volume, shuffle, repeat (all, one). Decoded by Symphonia,
  as the browser's audio is; Files opens such songs in it (`Types:`).
- **Archive Manager** (`/bin/archives`, a system program beside Files: it
  reads and writes wherever the user does): `.zip`, `.tar`, `.tar.gz`
  `.tgz`, `.tar.xz` `.txz`, `.tar.zst` `.tzst` (all in Rust: zip, tar,
  flate2, lzma-rs, ruzstd); a window to look through one, test it and
  extract all of it or the files chosen (beside it: into a folder of its
  name, unless all of it is in one folder already). Names that would
  land outside that folder (`..`, `/`) are refused. Files' **Extract
  here** and **Compress to NAME.zip / NAME.tar.gz** go through its command
  line: `archives --list FILE`, `--extract FILE [--to DIR]`, `--compress
  OUT FILE...`. Not yet: `.tar.bz2`, `.7z`, `.rar`, passwords.

## The Document Viewer, Welcome, FTP (2026-12-10, AP3)

- **Document Viewer** (`org.rustica.documents`, FoxDen, comes with the
  system; no permissions: it reads what it is given and what Open… is
  given through the portal): PDF documents a page at a time, drawn by
  hayro (Rust, with the standard fonts built in) and kept six pages at a
  time; Fit width, Whole page, zoom; Page Up and Down, the wheel, a page
  number; Ctrl+O. Files opens PDFs in it (`Types: pdf`). Chosen over
  MuPDF (C, AGPL) for being Rust and MIT/Apache. Not yet: text selection,
  search, forms, printing.
- **Welcome** (`org.rustica.welcome`, FoxDen, comes with the system):
  pages from `/usr/share/rustica/help/*.md` (a tour, what's new, the
  desktop, Files, apps and FoxDen, updates, the keyboard, when something
  goes wrong). The panel starts it once, the first time a user signs in
  after it is installed (it writes `~/.config/apps/org.rustica.welcome/seen`);
  not with `nowelcome` on the kernel command line (the tests use it). The
  menu has it as Welcome.
- **FTP**: `curl` speaks FTP and FTPS (suppaftp on rustls: listing,
  download, `-T` upload, explicit `--ssl-reqd` and implicit `ftps://`;
  `man curl`), and **termscp** (`/bin/termscp`, termscp 0.19.1 ported:
  `userspace/rust/termscp/RUSTICA.md`, `man termscp`) browses a server in
  Terminal, two panes, bookmarks. FTP and FTPS only for now; SFTP and SCP
  come with libssh2. An FTP app of Rustica's own (rustica-ui) is planned.
- The libc answers Linux's `TCGETS2`/`TCSETS2` ioctls: rustix asks with
  them first, so crossterm's raw mode (termscp, any Rust terminal UI)
  failed on Rustica's terminals before.

## FoxLabs (2026-12-10, LB2)

- **FoxLabs** (`/bin/foxlabs`, a system program like the Log Viewer; the
  beaker on the panel opens it): the hardware lab. Overview, Hardware
  (every device, its driver and support; restart or stop a driver with the
  administrator's password), Events, GPU (the display path, the GPUs and
  what a driver needs; a GPU report), Browser (the site suite: a list of
  sites opened in the browser one after another, timed, errors and
  crashes counted, screenshots, a report), Reports (a hardware report,
  with MAC and IP addresses and names replaced). `docs/LAB.md`.

## System Monitor and Guacable (0.2.61)

- **System Monitor** (`org.rustica.sysmon` 1.1.0, an app, sandboxed):
  Overview (CPU, memory, uptime and processes as tiles; the CPU's graph
  and one per core; memory's), Processes (a table: name, user, PID,
  threads, memory, CPU; a click on a header sorts by it), Storage (each
  filesystem's size and room) and Network (each link). `sysmon
  --processes`, `--storage`, `--network` open at that tab. In its sandbox
  it sees no other process: it reads what `sysinfod` writes in
  `/run/sysinfo` (`SERVICES.md` "System information"), which appctl
  shows it because `/usr/lib/sandbox/monitor` lists it; the CPUs' time
  is the kernel's (`SYSCALL.md`). It can look, never touch: no handle to
  end a process. Without sysinfod the Overview still works.
- **Guacable** (`com.guacable.app`, the first web app, `WEBAPPS.md`):
  guacable.com, the local marketplace, in a window of its own, signed in
  apart from the web browser. Comes with the system (x86_64).

## Helix (0.2.63, T2)

- **Helix** (`/bin/hx`, Helix 25.07.1 ported: `userspace/rust/helix/RUSTICA.md`,
  `man hx`): a modal code editor in Terminal, with tree-sitter
  highlighting, indentation and text objects for 21 grammars linked in
  (Rustica loads no libraries at run time): Rust, C, C++, Python,
  JavaScript, TypeScript, TSX, JSON, TOML, Markdown, Bash, HTML, CSS, Go,
  Lua, Make, diff, INI, XML, comments, and the languages written in them.
  Its runtime (queries, themes, the tutor) is `/usr/share/helix/runtime`.
  In Terminal (true colour) its themes' own colours; at the console, 16.
  Space y copies to the desktop's clipboard (OSC 52). Not yet: YAML (a
  C++ scanner), the git gutter, language servers. About 26 MB.

## Tests

- `runtests terminal` (QEMU, every build): pseudo-terminals (`ptytest`).
- `runtests helix` and `scripts/run-helix-test.sh` (QEMU): Helix (`TESTS.md`).
- `scripts/run-apps-test.sh` (QEMU with a USB tablet and a USB stick):
  Terminal (a command, a second tab, top, tabs closing), Files (copy to
  the stick mounted from the side bar, paste, rename, trash, new folder,
  properties, a file opened and saved in the Text Editor, eject; the copy
  is checked on the stick image afterwards), Settings as root (mouse
  speed, time zone, scale, a new administrator, the network: a fixed
  address and a DNS server, then DHCP again, with the panel's Net
  following) and as that user (her password through sudo), and the
  keyboard layout.

## Not yet

- A pseudo-terminal per tab is in the terminal's process: a terminal that
  crashes ends its tabs' shells (they get end of input).
- Drag and drop, several selected files, thumbnails, searching; mounting
  as a user (a polkit-like rule); trash on USB sticks.
- Settings: the screen resolution (step F8), key repeat, microphones, per-user
  keyboard layouts; in Network: IPv6 settings, the host name, the
  firewall (`fwctl`), Wi-Fi.
- The Calculator's next steps; System Monitor ending a process (it has
  no handle for it, by design: the sandbox).
- Seen in QEMU only: while Files reads a USB stick (every 3 seconds, for
  the side bar), a very short click of the USB tablet can be missed (the
  test holds the button half a second). To look at with the USB HID
  driver.

# What's new

## 0.3.0

- Choose several icons on the desktop as on other desktops: a rectangle dragged on the empty desktop, Ctrl or Shift and a click, Ctrl+A; open, cut, copy, trash or drag them together. In Files, a rectangle from beside the names; Files and the desktop share copy and paste.
- Web Browser: it no longer offers to save passwords unless you turn that on (Settings > Privacy), as saved passwords are not encrypted. Those saved before are still filled in.
- Every component's licence is in `/usr/share/licenses` (and each app's and server package's own folder), and the complete source of each version is published beside its images.
- `rpg update` warns about a source on plain `http://`.
- Drivers' messages no longer appear on the screen over the installer or the text console (`dmesg` and `logs` still have them).
- Safer: a program can no longer stop the whole computer through a buffer taken away while the system works on it, and apps in their sandbox see the clipboard or take screenshots only while you are using them, and can no longer act as the panel.

## 0.2.62

- Web Browser: a tab's right-click menu (New tab, Close, Mute, Reload, Bookmark); a second browser window is no longer reported as a crash; downloads can be paused and resumed.
- Dialogs keep their buttons inside the window; MariaDB starts again.
- Terminal: Chinese, Japanese and Korean characters, two columns wide; copying to the clipboard from programs inside it.
- The shell: Ctrl+Z stops a program, `jobs`, `fg` and `bg` bring it back; built-in commands work inside pipelines.
- New commands: `which`, `file`, `tree`, Helix (`hx`, an editor); TinyCC, a C compiler, as a package (`sudo rpg install tcc`); `date -s` sets the clock; many commands give JSON with `--json`.
- Themes and wallpapers come as packages (mods); drivers come from a repository of their own (FoxDen > Drivers), with a rollback.
- Settings > About > Hardware: this computer's compatibility report, and Explain.
- SSH: the SSH server is off on the Desktop edition (`sudo svc enable sshd`, then `sudo svc start sshd`, turns it on) and on for the Server. On 64-bit ARM and RISC-V it does not run yet: the system's random numbers there are not strong enough for its keys. A system installed before 0.2.62 keeps the SSH setting it had.

## 0.2.61

- Web Browser: files dragged onto a page are sent to it (after you confirm the file); sites' storage (IndexedDB) is on; ads and trackers are blocked (Settings > Privacy, and "allow ads here" in the site menu); reader view (Ctrl+Alt+R); pages that need your sign-in show their pictures after a restart; a page's errors are in the system log.
- A new look: off-black windows with rounded corners and soft shadows, title bars in the window's colour, buttons that light up under the pointer.
- Windows can tile automatically (Super+T, or Settings > Appearance > Windows); four workspaces (Super+1 to 4, the panel's buttons); every window at once with Super+W.
- Settings > Panel > Style: a top bar with the clock in the middle and a dock at the bottom; window buttons can show icons only.
- FoxDen's home: featured apps, updates waiting, categories and all apps, as cards.
- Settings: pages in cards, and a narrower sidebar.
- System Monitor: each processor's graph, the processes (sortable), the disks and the network links.
- FoxLabs: each site's outcome as a coloured dot; double-click a site for its details, screenshot and log.
- Web apps: a site in a window of its own, with its own icon and its own sign-in. Guacable, the local marketplace, comes with the system.

## 0.2.58

- The desktop no longer loses its files after a FoxLabs report: the file service ended when /boot was opened and closed again. Should a system service end, the kernel log says so, and the panel says when a program cannot start.
- Text boxes wrap at the edge; rows of buttons wrap instead of running off; a window bigger than the screen is made to fit.
- Desktop icons: Open within... (the folder it is in), Compress to .tar.gz or .zip. Dragging with Ctrl copies, with Ctrl+Shift makes a link (desktop and Files).
- Web Browser: a right click reaches the page, so sites with menus of their own (Google Drive) show them; the browser's menu shows elsewhere. After the system restarts with the browser open, its tabs come back without a crash report.
- New wallpapers: BlackFox (the default) and Cosmic; the old one is Fox lines.
- The system's package source is now the blackfox suite.

## 0.2.57

- RISC-V: Rustica runs on 64-bit RISC-V computers with UEFI (tested in QEMU), with its own images and packages.
- On ARM and RISC-V the screen the firmware set up is used when there is no other graphics device.
- Files: Open with > Choose another app… opens a file in any app; the sort order is now Ascending or Descending.
- The desktop no longer shows for a moment before the login or lock screen.
- Memory the firmware used only while starting is now free for programs.
- Programs that print from several threads no longer mix their lines.
- `ps -T` lists each thread with its name; `ls -l` shows the total.
- Settings > Updates > Sources: an Edit button (and `rpg source edit`). The stable channel's name changes from redfox to blackfox; the update moves your sources on its own.

## 0.2.55

- New installations get a boot partition for the kernels and system images; the EFI partition keeps only the boot manager. Existing installations keep their layout and its updates.
- `rustica-migrate-boot` moves an installation to a boot partition when its disk has free space outside the partitions (nothing is resized).
- Web Browser: YouTube's thumbnails, related videos and comments show again.
- Upgrading from 0.2.54 can fail with 'No such file or directory' while writing the new image. The boot manager is already updated then, the system is not, and it still starts as before: run the upgrade again.

## 0.2.31

- Document Viewer: PDF files, fitted to the window, zoomed, page by page.
- Welcome and Help: this window.
- FTP: `curl` fetches and sends files over FTP and FTPS; termscp, a two-pane file transfer in Terminal.

## 0.2.30

- Music: the songs in your Music folder, by title, artist and album.
- Archive Manager: zip and tar archives opened, tested, extracted and made; Files' Extract here and Compress go through it.

## 0.2.29

- Clock (world clocks, alarms, a timer, a stopwatch), Notes and Screenshot. Print Screen takes a screenshot at once.
- Log Viewer: the system log, filtered and searched, copied for a bug report.
- The clock is right from the start on a PC that keeps local time for Windows.
- The network icon is gray when not connected and blinks while connecting.

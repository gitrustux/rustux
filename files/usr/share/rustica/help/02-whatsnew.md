# What's new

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

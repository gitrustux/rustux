# What's new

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

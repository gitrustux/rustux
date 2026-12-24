# When something goes wrong

- The Log Viewer (in the menu, System) shows what the system and the apps reported. Copy for a bug report puts the newest lines on the clipboard.
- In Terminal: `logs -b` (this start's log), `dmesg` (the kernel's), `threads NAME` (what a program's threads are doing), `top`.
- An app that stopped answering: close its window, or right-click its button on the panel and close it.
- If a new system does not start, choose the one before in the boot menu.
- Help and news: https://rustux.com

# Licences and sources

Rustica is free software. Its own code is under the MIT licence; the programs and libraries it carries keep theirs. `/usr/share/licenses` has each one's licence files and COMPONENTS.txt, the list of them; each app has its own in `/apps/ID/licenses`, each server package in `/opt/share/licenses`. The complete source of every version is at https://rustux.com/rustica/source/ (SOURCES.txt says which folder is this system's).

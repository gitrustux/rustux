# The desktop session (DESKTOP.md step F6)

Booting to a graphical login, a user's desktop with a panel, launching
programs, locking the screen and logging out; the text console stays on
Ctrl+Alt+F1 throughout.

## Starting it

- **At boot**: "Rustica (desktop)" in the boot menu (an installed system's
  `rustica-desktop.conf`, `INSTALL.md`) or "Try Rustica Desktop" (1, the
  default) on the live stick (`BOOT.md`) put `desktop` on the kernel command line: init
  boots the **graphical** target (`SERVICES.md`), everything multi-user has
  plus `desktop.svc`.
- **From the console**: `desktop` (root) asks the service manager to start
  the `desktop` unit; `desktop --stop` stops it. Ctrl+Alt+F1 goes back to
  the console, Ctrl+Alt+F7 to the desktop.

## The pieces

```
 init (service manager) -- desktop.svc --> desktop --run (root)
                                             |-- compositor (root; control channel: "user NAME")
                                             |-- greeter (root; stdin/stdout: "login\tNAME\tPASSWORD" -> "ok"/"fail")
                                             `-- job of the session, as the user:
                                                   panel --> launcher (the menu) --> applications
                                                     `-- desk (the desktop's icons)
```

- **desktop --run** (`c-progs/desktop.c`): starts the compositor, then over
  and over: the greeter; when it reports a name and password, desktop
  checks them against `/etc/shadow` (as `login` does: a locked account is
  refused) and answers; then the session: a job of its own, the panel
  started in it as the user (`rx_spawn_as`: the user's uid, groups, HOME,
  USER, PATH, in the home directory). When the panel ends (Log out), every
  window is first asked to close, as its close button does (the
  compositor's control message `close-all`; it answers `closed` once they
  have, or after the 5 s each is given), then the job is killed with
  everything in it, and the greeter comes back. The same happens when the
  desktop service is stopped (a restart or power-off: `desktop.svc`'s
  `stop_signal=TERM`, `stop_timeout=8`; a thread of `desktop --run` waits
  for TERM): programs end as their user would end them, so the browser
  keeps its tabs and cookies and does not take the restart for a crash
  (2026-12-17). The
  first session starts without the login if `/etc/autologin` names a user
  (the live image: root). If the compositor ends, so does desktop --run,
  and the service manager starts it again.
- **greeter** (Rust, rustica-ui): full screen, the host name, Name and
  Password (dots), Log in; "Wrong name or password" on failure.
- **panel** (Rust, rustica-ui), the session's first program and its life
  (step F10): docked at an edge (the compositor's panel role: no frame,
  always on top, never focused; maximised windows stay out of it) and
  made of applets in three zones, start, centre and end, as Cinnamon's:
  the **fox** button (the menu, since 2026-11-25 a fox in place of the
  word "Apps", which FoxDen holds: a second click, or the Super key pressed alone,
  which the compositor passes on as `RX_WINDOW_EV_DESKTOP` with
  `RX_WINDOW_DESKTOP_LAUNCHER`, opens it or closes it), the launchers
  (pinned apps: FoxDen, Files, Terminal; since 2026-11-27 each its app's
  icon, or its name when it has none, as FoxDen; a pinned app's windows
  are on its button, as Windows': a line under it while one is open, the
  accent's when focused; a click starts the app, or brings its window
  up, or the next of several), the window list (each button the app's
  icon and the window's title, only as wide as they need, up to 220
  pixels; click: focus, or minimise when it has the focus; a minimised
  one in brackets; when they do not fit they share the room left, their
  titles shortened, and past 90 pixels each a "+N" button stands for the
  rest, so the end of the panel never leaves the screen). A right click
  on a window's button or a launcher (`popmenu`, 2026-12-09) offers **New
  window** (or Open NAME), **Pin to taskbar** or **Unpin from taskbar**
  (the choice goes into the user's `panel.conf`) and **Close window** (or
  Close all N windows: the compositor asks them to close, as their close
  buttons do; `RX_WINDOW_ACTIVATE` with `RX_WINDOW_ACTIVATE_CLOSE`); a
  right click elsewhere on the panel offers **Panel settings...** and
  **System Monitor**. The icons: an app's manifest (`Icon:`), or a `.app` file's
  `icon=` (the system's programs: `/usr/share/icons/rustica/`, drawn by
  `scripts/make-system-icons.py`); the window says its app (`SET_APP`,
  `WINDOWS.md`), Updates (when there are some), the keyboard layout
  (`/etc/keymap`), the volume (a speaker with one to three waves, or a
  cross when muted, and the percentage; the wheel over it changes it by
  5, a click opens Settings > Sound; `SOUND.md`), the network (an icon,
  since 2026-11-26: a wired network's three linked boxes, or Wi-Fi's dot
  and three arcs lit by strength, dimmed when not connected; a click
  opens Settings > Network), the clock (in the formats of Settings >
  Date & Time, below), and the power button at the far end
  (`powermenu`: Lock screen, Log out, Restart, Shut down, Power
  settings; Suspend and Hibernate wait for ACPI). Lock and Log out are
  applets of their own too, no longer on the panel by default
  (2026-11-26: the power button has them). Its settings are `~/.config/rustica/panel.conf` (else
  `/etc/rustica/panel.conf`): `position=bottom|top|left|right`, `size=`
  (a bottom or top panel's height, 36), `width=` (a side panel's, 180),
  `autohide=yes|no`, `start=`, `centre=`, `end=` (applet names: `menu
  launchers windows updates keyboard volume network clock lock logout
  power`),
  `launchers=` (`.app` names or FoxDen app IDs). Settings > Panel writes
  them, and a right click on the panel opens it; the panel reads them
  again within a second and asks the compositor to dock it anew
  (`SET_PANEL`). It starts the commands in `/etc/autostart` and the
  desktop's icons (`desk`, again if they fail).
- **launcher**, the menu (Rust, step F11): a search field, focused at
  once (apps by name, description and keywords; Settings pages; Lock,
  Log out, Restart, Shut down; files in the home folder by name; Up, Down,
  Enter, Esc), or, without a search, the categories (from `categories=`
  in `.app` files and `Categories:` in apps' manifests, freedesktop.org
  names) and their apps; a side bar of favourites
  (`~/.config/rustica/favorites`) and places (Home, Documents, Downloads,
  Pictures, Trash); for the app chosen Open, Favourite, Pin to panel, To
  desktop. Apps come from `/usr/share/applications/*.app` (`name=`,
  `exec=`, `comment=`, `categories=`, `keywords=`; `types=` lists the
  file name extensions an application opens, for Files: step F7,
  `APPS.md`) and the installed apps (FoxDen). Log out and Lock end the
  menu with status 10 and 11, which the panel carries out.
- **desk**, the desktop's icons (Rust, step F12): the compositor's
  desktop role. Home, Trash (full or empty), the drives under `/media`,
  then `~/Desktop`'s folders, files and app shortcuts (`.app` files: the
  menu's To desktop; `~/Desktop` is made when the session starts); in
  columns, or where one was dragged
  (`~/.config/rustica/desktop-icons`). A double click or Enter opens one;
  dropped on the trash, or with Delete, it goes to the trash. Files,
  folders and shortcuts can be dragged into Files (and Files' rows onto
  the desktop, a folder icon or the trash), through the compositor's drag
  and drop (a plain drag moves, Ctrl copies, Ctrl+Shift makes a link); Home, Trash and drives stay. A right
  click on an icon: Open, Open within... (the folder it is in), Rename,
  Copy the path, Compress to NAME.tar.gz or NAME.zip, Move to the trash,
  Properties (Files' window); on the trash, Empty the
  trash; on the desktop: New folder and New file (named at once), Arrange
  by name, type, size or date, Keep arranged (auto-arrange: the icons
  kept in that order, `arrange=` in desktop.conf), Open in Terminal,
  Change background, Desktop settings (2026-12-04). Renaming is in place
  (F2, the menu, or a click on the name of the icon already chosen; Enter
  keeps the name, Esc does not; the icon keeps its place). Settings
  > Desktop (`~/.config/rustica/desktop.conf`) hides them or some of them.
  Several at once (0.3.0): a drag on the empty desktop draws a rectangle
  that chooses the icons it touches (with Shift added to those chosen,
  with Ctrl flipped); Ctrl+click adds or takes away one, Shift+click
  takes those between the last one clicked and this one, down the
  columns; Shift+arrows the same, Ctrl+A all, Esc none. Their menu (Open
  N items, Cut, Copy, Copy the paths, Move to the trash), Enter, Delete,
  Ctrl+C, Ctrl+X and a drag act on all of them (a drag on the desktop
  moves each by as much as the one held). Cut and Copy share the
  clipboard with Files (`~/.cache/rustica/files-clipboard`, the paths on
  the text clipboard too: copied text elsewhere replaces them); Paste
  (Ctrl+V, the desktop's menu) puts the files in `~/Desktop`.
- **compositor** (`WINDOWS.md`): the wallpaper, notifications (top
  right of the work area, 5 seconds, three at most: `notify TEXT`, or
  `RX_WINDOW_NOTIFY` from any client), the lock screen, tiling, the
  desktop's own menu when `desk` is not running.

## Appearance (2026-11-24; themes 2026-11-25; BlackFox 2026-12-02)

### Themes

Six themes come with the system, each a file of **semantic tokens** in
`/usr/share/rustica/themes/NAME.theme`; users make their own in
Settings > Appearance, kept in `~/.config/rustica/themes/NAME.theme`:

| Theme | Background | Surface | Primary | Accent | Panel |
|---|---|---|---|---|---|
| **BlackFox** (the desktop's default since 2026-12-02) | `#0B0A10` | `#16141E` | `#BD93F9` | `#FF79C6` | `#0F0D16` |
| **Rustica** (the default until 2026-12-02) | `#101010` | `#202024` | `#FF6500` | `#D71920` | `#151416` |
| **Dracula** (the server console's default) | `#282A36` | `#343746` | `#BD93F9` | `#FF79C6` | `#21232E` |
| **Forest** | `#101B17` | `#192720` | `#4F9D69` | `#C5A66A` | `#0C1511` |
| **Arctic** | `#101923` | `#192A3A` | `#69C9E8` | `#A9DFF2` | `#0B141D` |
| **Sakura** | `#1D1520` | `#30202F` | `#D77BA6` | `#F0AFCB` | `#171019` |

A theme file is `key=#RRGGBB` lines (`#` comments) with `name=` (what
people see) and these tokens: `bg`, `surface`, `surface-raised`,
`surface-hover`, `border`, `text`, `text-muted`, `primary`,
`primary-hover`, `accent`, `selection`, `success`, `warning`, `danger`,
`info`, `taskbar` (the panel), `fox` and `fox-end` (the fox, from its
top-left to its bottom-right: one colour when the two are the same; since
2026-12-02), and `ansi0`-`ansi15` (the terminals' 16 colours, normal then
bright). A token a file lacks is Rustica's, but a missing `fox` is the
theme's `primary` (a user's theme made before the fox had colours). Its name
(the file's) is a-z, 0-9 and `-`, at most 15. What is worked out rather
than given: the text on primary buttons (white if its contrast with the
primary colour is 2.9:1 or more, else the background) and the keyboard
focus ring (`primary-hover`).

- **One place:** every program draws from the tokens. rustica-ui (`Theme`
  in `ui.rs`: `background`, `surface`, `surface_hi`, `surface_hover`,
  `border`, `text`, `dim`, `accent` = primary, `accent_hover`,
  `secondary` = accent, `selection`, `good`, `warning`, `danger`,
  `info`, `taskbar`, `ansi`) reads the files; so does the compositor
  (`themefile.h`: title bars from `surface`, the unfocused ones half way
  to `bg`, the focused border `primary`, the close button `danger`,
  menus `surface` with `surface-hover`, the lock screen and
  notifications `surface`), and the console (`theme --console`: `text`,
  `bg` and the 16 ANSI colours). BlackFox (and Rustica and Dracula in
  rustica-ui) is built in too, should a file be missing; an unknown name
  is BlackFox.
- **Where it is chosen:** `theme=` in `~/.config/rustica.conf`, else in
  `/etc/rustica/appearance`; a user's own theme file of a name comes
  before the system's. Settings > Appearance > Themes shows a card per
  theme (a small picture of its background, panel, a window, text, a
  selection, a primary button and its accent) and switches at a click;
  `theme --desktop NAME` does the same at the console; it is kept across
  restarts (the configuration file).
- **How it spreads, at once:** the compositor looks at the session user's
  file every second; on a change it reads the theme file, redraws, and
  sends every window `RX_WINDOW_EV_APPEARANCE` with the theme's name and
  its colours (the file's text after the event), so every window changes
  without a restart, and a new window gets the same as its first event.
  Sandboxed apps cannot read the user's files: appctl starts them with
  `RUSTICA_THEME` and `RUSTICA_THEME_COLORS` (the text, `;` for newlines),
  and the compositor's events do the rest. The compositor reads the
  user's files as root, so it takes only plain files that user owns.
- **A theme of one's own:** Settings > Appearance > Make your own from
  this one... copies the chosen theme into an editor: a name, each token
  by hex code beside a swatch, a preview that follows, warnings where text
  would be hard to read (under 4.5:1 on the background or surfaces, 3:1 on
  primary buttons); Save and use it writes
  `~/.config/rustica/themes/ID.theme` (the ID from the name) and switches
  to it. The user's own themes can be changed or deleted there; the
  terminal colours are kept from the theme it was made from. A system
  theme's name cannot be taken.
- **The fox:** `/usr/share/rustica/fox.svg` (and `fox-outline.svg`), drawn
  by the panel's menu button (rustica-ui `Icon::Fox`, `FOX_OUTLINE`,
  `FOX_EYES`), FoxDen's icon on the panel (`icon=theme:fox` in its `.app`
  file) and the theme previews, in the theme's `fox` to `fox-end` (since
  2026-12-02; the brand's orange `#FF6500` in every theme before):
  BlackFox's magenta to cyan, as its wallpaper, Rustica's orange,
  Dracula's violet to pink, the others' primary to accent. The theme
  editor has it beside the other tokens. Apps' own icons keep their
  colours.

### Wallpapers

Separate from the theme (any wallpaper with any theme): the black fox
(BlackFox, the default since 2026-12-02; a portrait cut on screens taller
than wide, and for the mobile edition), the Rustica fox (also with a
portrait cut), Dracula
(liquid violet), Forest (a forest at night), Arctic (aurora over ice),
Sakura (cherry blossom), all QOI in `/usr/share/backgrounds/` (made with
`scripts/make-wallpaper.py`); a gradient in the theme's colours; or a
picture of the user's.

- Where it is set: `wallpaper=` (`blackfox`, `rustica`, `dracula`, `forest`,
  `arctic`, `sakura`, `gradient`, or a QOI file of the user's) in
  `~/.config/rustica.conf`, else in `/etc/rustica/appearance`. Settings >
  Appearance writes it: a button per wallpaper, or a picture (PNG, JPEG or
  QOI) from any folder, by its path, the file chooser, or the list of
  `~/Pictures` and the home folder, which becomes
  `~/.config/rustica/wallpaper-N.qoi`. Files > Set as wallpaper runs
  `settings --wallpaper FILE`, which does the same without a window.
- A right click on the wallpaper opens the desktop's menu (Change
  background... opens Settings > Appearance; Display settings...,
  Desktop settings...).
- A right click on a window's title bar (or its buttons) opens the
  window's menu (the compositor's, 2026-12-09): **Minimize**, **Maximize**
  or **Restore**, **Always on top** (the window stays above the others,
  below the panel; marked when on) and **Close**.
- The console: `theme --console NAME` (OSC 4, 10 and 11 sequences, which
  the kernel console understands); as root it is kept in
  `/etc/console-theme`, which login sets at every start. `theme list`
  lists the system's themes and the user's own.

## Logging out of the live system

On the live image `/etc/autologin` names root, whose session starts
without the login. After Log out, the greeter (`greeter --auto root`)
offers **Continue as root**, which needs no password (the desktop accepts
it only for the user `/etc/autologin` names), beside the usual name and
password. An installed system has no `/etc/autologin`, so its login always
asks.

## Locking

Lock screen in the power menu, Super+L or Ctrl+Alt+L: the compositor hides every window
behind the lock screen and takes all keys; the session's user's password
and Enter unlock it ("Wrong password" otherwise). A user without a
password (the live image's root) cannot lock: a notification says so.
Ctrl+Alt+F1 still reaches the console (whose own login protects it).

## Who may do what

The compositor, desktop and greeter run as root: they own the screen and
the input and read `/etc/shadow`. Everything of the session runs as the
user. Window clients may be any user's (the compositor does not check yet).

## Not yet

- Several sessions, switching users, logging in as root graphically from
  a system with a root password (it works; nothing stops it).
- Notifications with actions, a notification history; a Wi-Fi driver
  (the network icon's bars wait for one).
- The lock screen with the toolkit's fonts; idle locking and screen
  blanking.
- Session services under the service manager per user: the session is a
  job, not a set of units.

## Date and time formats (2026-11-26)

Settings > Date & Time chooses how dates and times are shown: the
**24-hour** clock (14:05) or the **12-hour** one (2:05 PM), with or
without seconds; the date as **2026-11-26** (ISO), **11/26/2026** (US),
**26/11/2026**, **26.11.2026**, **Thursday, November 26, 2026** or
**Thursday 26 November 2026**; and whether the panel shows the date
under the time, as Windows' taskbar does (the default since 2026-11-26:
"2:05 PM" over "11/26/2026", the long formats shortened to "Thu, Nov 26,
2026"; without it one line, "Thu 14:05"). The choice is the user's
(`~/.config/rustica.conf`: `clock=24|12`, `seconds=yes|no`,
`date=iso|us|eu|dots|long|long-eu`, `panel_date=yes|no`), over the
system's default in `/etc/rustica/datetime` (24-hour, ISO, the date on
the panel). The panel's
clock (within a second), Settings and Files' times follow it
(`rustica_ui::clock`). The console's `date` keeps its own format
(`date +FORMAT`). Languages, and with them each language's own formats,
come later (CHECKLIST.md phase L).


# The compositor and windows (DESKTOP.md step F4)

Several programs share the screen through windows. The compositor is a
userspace program: it takes the screen from the display service
(`DISPLAY.md`) and the input from the input service (`INPUT.md`), and
clients talk to it over `/svc/window`.

```
 wintest, rustica-window, ...        compositor                        display, inputd
 ----------------------------        ----------                        ---------------
 buffer (VMO) --CREATE/COMMIT-->  copy of each window ---PRESENT--->  framebuffer
             <--CONFIGURE, KEY,   title bars, cursor  <--key, pointer-- inputd (GRAPHICS)
                POINTER, FOCUS,
                FRAME, CLOSE
```

## Starting it

`compositor [-v] [--veil]` as root (from the console: `compositor &`), then window
programs (`wintest NAME &`, `rustica-window &`). `--veil`, as `desktop`
starts it, keeps the screen black until the login or a session's panel
has drawn (at most 5 s), so the bare wallpaper never shows before them;
by hand it draws at once. Ctrl+Alt+F1 goes back to
the console (the compositor keeps running, unseen), Ctrl+Alt+F7 to the
windows. The desktop session (step F6) will start it at login.

## Protocol (`<rustux/window.h>`)

One channel per window. The client creates a VMO of w x h pixels
(`0x00RRGGBB`, `w * 4` bytes a row), maps it, and sends `CREATE` with the
title, the size, an optional position and the VMO (read-only for the
compositor). It draws, then `COMMIT`s the damaged rectangles: the
compositor copies them into its own copy of the window at once, so the
client may draw the next frame straight away, and sends `FRAME` when they
are on the screen. Drawing, committing and waiting for `FRAME` paces
animation to what the screen takes.

| Compositor to client | |
|---|---|
| `CONFIGURE w h` | the size the window should be (resize, maximise, full screen): the client sends `BUFFER` with a new VMO of that size, draws, commits; the window keeps its old content until then |
| `KEY` | HID usage, modifiers, pressed/released/repeat, the layout's text: focused window only |
| `POINTER` | x, y in the content, buttons, wheel; motion, button or wheel; `LEAVE` when the pointer leaves the content; `MODS` (0.3.0): `mods` holds the modifiers held now, as a key event's (Ctrl+click in a window without the keyboard; rustica-window puts them in flags' bits 16-23) |
| `FOCUS` | in or out |
| `STATE` | maximised, full screen, minimised |
| `CLOSE_REQUEST` | the close button or Alt+F4 |
| `FRAME` | the last commit is on the screen |
| `WINDOW_INFO` | (to the panel) x -1 starts a new list, then one per window: its id, title (15 characters), focused, minimised; since 2026-11-27 the event's `info` holds its app (`SET_APP`), a 0 byte and its whole title; sent on every change |
| `APPEARANCE` | (110) the theme or the wallpaper changed, and a new window's first event; text: the theme's name; `n` bytes follow, its colours as a theme file's text (`rx_window_drop_text`). `SESSION.md` "Themes" |
| `DESKTOP` | (111, to the panel) the desktop's menu was used: flags 1 Change wallpaper, 2 Appearance settings |

| Client to compositor | |
|---|---|
| `CREATE` | title, size, position or -1,-1 (the compositor chooses), or `RX_WINDOW_AT_END` (-2) for x or y: against the work area's right or bottom edge (menus by the panel); the buffer: answered with the window's place |
| `COMMIT` | up to 64 damaged rectangles (none: all) |
| `BUFFER` | a new buffer after `CONFIGURE` |
| `SET_TITLE`, `SET_FULLSCREEN` | |
| `SET_APP` | (2026-11-27) + text: the app the window belongs to, an app's ID or a `.app` file's name (letters, digits, `.`, `-`, `_`; 63 at most), for the panel's icons (`rx_window_set_app`, `Window::set_app`). The C library sends it as the window is made: `APP_ID` (which appctl gives every app), else the program's name |
| `SET_CURSOR` | (2026-11-26) flags: the pointer's shape over the window's content, `RX_WINDOW_CURSOR_ARROW`, `HAND` (a link), `TEXT`, `WAIT`, `MOVE`, `RESIZE_H`, `RESIZE_V`, `RESIZE_NWSE`, `RESIZE_NESW` (`rx_window_set_cursor`, `Window::set_cursor`). The compositor draws the resize arrows on windows' edges and while resizing itself |
| `SET_MIN_SIZE` | (22, 2026-12-22) w, h: the content's smallest size (0, 0: none; no larger than the work area). Resizing by the edges, tiling and the compositor's other sizes never go below it; a window smaller already is asked to grow (`rx_window_set_min_size`, `Window::set_min_size`, rustica-ui's `Request::MinSize` in units). A web app sends its `Window-Min-Size` |
| `CLIPBOARD_SET`, `CLIPBOARD_GET` | text, up to 4000 bytes; `GET` is answered with the text |
| `SET_ROLE` | `PANEL` (step F6): no frame, docked at an edge, always on top, never focused (it gets the pointer while over it); maximised and tiled windows stay out of it. `DESKTOP` (step F12): no frame, the work area, always below every other window, never in the panel's list; its buffer's top byte is premultiplied alpha, so it is drawn over the wallpaper (the desktop's icons) |
| `DRAG_START` | (step F12) text: while the left button is held in this window, drag these file paths (a line each): a label follows the pointer, and on release the window under it gets `EV_DROP` (x, y, flags: 1 if it is the same window, 2 Ctrl held (copy), 4 Shift held (with Ctrl: a link), 2026-12-21; the text after the event) |
| `SET_PANEL` | (the panel, step F10) flags: its edge (`RX_WINDOW_EDGE_BOTTOM`, `TOP`, `LEFT`, `RIGHT`), x: its thickness (24-400), y: 1 auto-hide (it takes no room and shows while the pointer is at that edge or over it). Maximised and tiled windows, the desktop and notifications move to the new work area |
| `ACTIVATE` | (the panel) a window's id: focus and raise it, bring it back if minimised, minimise it if it has the focus |
| `NOTIFY` | text: a notification, top right, 5 s; also as a connection's first message, without a window (`notify`) |
| `LOCK` | lock the screen (`SESSION.md`) |
| `POPUP_SHOW`, `POPUP_COMMIT`, `POPUP_HIDE` | (2026-12-04) the window's pop-up: a surface of its own (a VMO, as `CREATE`'s buffer) shown above every window at x, y relative to the window's content, moved only to stay on the screen, so a menu can reach past the window's edges. `COMMIT` copies in its pixels again; one per window. Its pointer events come on the window's channel as the window's, in the window's coordinates as if the pop-up were where it asked to be; a press anywhere but the pop-up or the window's content, the window losing the focus, minimised, tiled, maximised or made full screen hides it and sends `EV_POPUP_DISMISS` (113). `rx_window_popup_show`, `_commit`, `_hide`; `Window::popup_show` and `Event::PopupDismiss` in Rust; rustica-ui uses it for menus that do not fit the window (`GUI.md`) |

**Apps in their sandbox** (0.3.0, the review): the compositor reads every
message with its sender (`CHANNEL_READ_CREDS`); one from a job with the
sandbox policy (`RX_SENDER_SANDBOXED`, `FOXDEN.md`) may do less than the
user's own programs. It cannot take `SET_ROLE` (the panel closes, hides
and shows every window and is told their titles; the desktop is the
session's). The clipboard (`CLIPBOARD_SET` and `GET`, with or without a
window) and screenshots (`SCREENSHOT`, answered `-EPERM`) are its only
while one of its own windows has the focus (made by the same process),
or, for a screenshot, in the 10 s after Print Screen (the panel then
starts the Screenshot app with `--now`, which has no window; one
request). A `GET` refused is answered with no text. It may have 8 windows
open at once (the table holds 32 for everyone).

Clients: `rx_window_*` in libc (`src/window.c`) for C, the
`rustica-window` crate (`userspace/rust/rustica-window`, a safe wrapper of
it) for Rust. `rx_window_wake(ch)` (step F7; `Window::waker()` in Rust)
may be called from any thread: the window's next `rx_window_next_event`
returns `EV_WAKE` (a user signal on the client's own end of the channel,
nothing goes to the compositor), so a program waiting for its window can
be woken when, for example, a terminal's program prints.

## Window management

- Click: focus and raise (the click also reaches the window).
- Title bar: drag to move (it cannot go above the top of the screen);
  double-click to maximise or restore. Its buttons, right to left: close
  (asks the client), maximise or restore, minimise.
- The right and bottom border and the corner (with 5 pixels outside them):
  drag to resize. The client is asked for one size at a time, the next
  when it has answered.
- **Tiling** (step F13): a window dragged with the pointer to the left or
  right edge of the work area fills that half; to the edge's upper or
  lower quarter, that quarter; to the top edge, the whole work area
  (maximised). A tinted outline shows where while dragging. Dragged away,
  it gets its own size back. Super+Left and Super+Right tile the focused
  window (from the other half, they first give it its size back),
  Super+Up maximises, Super+Down restores a tiled or maximised window and
  minimises any other. A maximised window can be dragged out too.
- Alt+Tab: the bottom-most other window comes to the top with the focus
  (a minimised one comes back); repeated, it goes through all of them.
- Alt+F4: ask the focused window to close. F11: full screen and back.
- **Screensaver** (step F15): after `blank=` idle minutes (in
  `~/.config/rustica.conf`, else `/etc/rustica/appearance`; 15 by
  default, 0 never) the screen goes black (`screensaver=blank`) or shows
  the wallpaper dimmed (`dim`); any key or movement brings it back (and
  does nothing else); `lock_on_blank=yes` locks the screen then. Only in a
  session, only while the desktop is shown.
- Keys go to the focused window only. Pointer events go to it while the
  pointer is over its content; while a button is held, to the window it
  went down in. The wheel scrolls the window under the pointer, focused
  or not (step F13).

## Tiling, workspaces and the overview (0.2.60, V2-V6)

- **The frame** (V2, `docs/DESIGN.md`): the title bar in the window's own
  colour, rounded corners, a soft shadow, flat buttons that light under
  the pointer, the accent's outline on the focused window
  (`active_hint=0` in the appearance file turns it off). Maximised, tiled
  edge to edge and full-screen windows have neither corners nor shadow.
- **Automatic tiling** (V3): `tiling=auto` in `~/.config/rustica.conf`
  (Settings > Appearance > Windows, the panel's menu "Tile windows
  automatically") or Super+T for now. One window fills the work area;
  with more, the first takes the left half and the others share the
  right, one above another, `gaps=` pixels (8; 0-40) between them and
  around. Not tiled: windows the app placed itself (menus, `-p`),
  maximised, full-screen, minimised or always-on-top ones. A tiled window
  dragged by its title bar floats from then on (until tiling is turned
  off). Turned off, every window gets its own size and place back. The
  manual tiling of F13 (edges, Super+arrows) is unchanged and makes a
  window float.
- **Workspaces** (V6): four. Super+1 to 4 shows one; Super+Shift+1 to 4
  moves the focused window there; Ctrl+Alt+Left and Right go to the
  previous and next. Activating a window of another workspace (the panel,
  Alt+Tab) goes there. The panel's Workspaces applet (in the default
  panel since 0.2.60; Settings > Panel > Add for an older `end=` list)
  shows the four, the one shown pressed and a line under those with
  windows, and lists only the shown workspace's windows.
- **The overview** (V4): Super+W, the applet's four squares or the panel's
  menu "Show all windows" show every window of the workspace at once,
  scaled, with their titles, and the workspaces down the left; a click on
  a window brings it forward, on a workspace shows it; Esc or Super+W
  closes it.
- **The top bar and the dock** (V5): `style=topbar` in
  `~/.config/rustica/panel.conf` (Settings > Panel > Style) puts the menu,
  the workspaces, the clock (in the middle) and the status icons in a bar
  at the top, and the pinned apps and the windows in a dock at the bottom
  (`panel --dock`, started and stopped by the first panel; `dock=no` keeps
  them on the bar; `dock_size=`, `dock_autohide=yes`). The dock shows
  icons only unless `labels=yes`; `labels=no` makes the one panel's
  window buttons icons only too. The compositor docks any number of
  panels; the work area leaves room for each.
- **The protocol**: `RX_WINDOW_WORKSPACE` (20; `flags` the workspace, `x`
  1 to move the focused window there instead), `RX_WINDOW_OVERVIEW` (21;
  `flags` 0 close, 1 open, 2 toggle), and to panels
  `RX_WINDOW_EV_WORKSPACE` (114: `flags` the shown one, `x` how many, `y`
  a bit for each with windows, `w` automatic tiling, `h` the overview
  open) before each window list; `RX_WINDOW_EV_WINDOW_INFO`'s `flags`
  bits 8-11 carry the window's workspace.

## The desktop session (step F6)

`desktop --run` starts the compositor with a control channel on which it
names the session's user (`user NAME`, or `user` for none). The compositor
draws a wallpaper (a dithered gradient) instead of a plain colour, shows
notifications, and has a lock screen: `LOCK`, Super+L or Ctrl+Alt+L hide
every window and take the keys until the session's user's password
(checked against `/etc/shadow`) is typed. `SESSION.md` has the rest.

## Robustness

- A client that ends or is killed: its channel closes, its window goes.
- A client that ignores a close request loses its window after 5 seconds
  (its channel is closed; it learns it from the next call).
- A client that stops answering otherwise: it only keeps its last frame
  (the compositor never waits for a client).
- The compositor that ends or is killed: the display service shows the
  console again, the input service sends keys to it, and clients see their
  channel close. Starting `compositor` again gives an empty desktop.

## Drawing

Software only, into the display's back buffer: for each damaged rectangle
the wallpaper, the windows bottom to top (border, title bar with the
8x16 console font, buttons, content) and the cursor; then one `PRESENT`
of the damaged rectangles. The cursor is the shape for where the pointer
is (the window's own over its content, the resize arrows on an edge),
drawn with its hot spot at the pointer, or given to the display as its
hardware cursor when it has one (virtio-gpu); the shapes are bitmaps in
`compositor.c`, made from masks by an outline (black outline, white
fill; the text cursor the other way round). Only what changed is drawn and copied. Titles
are UTF-8: the font has ASCII, dashes, a times sign and quotes are drawn
as their ASCII look-alikes, anything else as '?' (step F7).

## Tests

`scripts/run-window-test.sh` (`docs/TESTS.md`): with a USB tablet for exact
pointer positions, two `wintest` windows overlap (screendump pixels), click
to focus, keys to the focused window only, move, resize, maximise and
restore, minimise and Alt+Tab, F11, the clipboard, a killed client, a
client ignoring a close request, an animating client paced by frames,
Alt+F4, and the compositor killed (the console comes back).

`scripts/run-workspace-test.sh`: the panel's workspace buttons, Super+T
(one window fills the area, two share it, back to their sizes), the
overview (Super+W, Esc), a window moved to workspace 2 and the panel's
"2", Ctrl+Alt+Left, `tiling=auto` and `tiling=off` read from the
appearance file, and `style=topbar` with the dock started and stopped.

## The display's size and heads (step F8)

On virtio-gpu (`DISPLAY.md`) the pointer is the display's hardware
cursor (the arrow sent once, then only its position: moving the pointer
redraws nothing); when the display changes size the compositor makes the
wallpaper again, docks the panel at the new bottom, gives maximised and
full-screen windows the new size, keeps other windows' title bars on the
screen, and draws everything. With several heads the screen is one, side
by side; the panel, maximised and full-screen windows, the lock screen
and notifications stay on the first head, and a tablet's absolute
position covers the first head (as QEMU's window).

## Not yet

- Window decorations drawn with the toolkit's fonts (step F5); resizing
  from the left and top edges; snapping; per-window input methods.
- Drag and drop; clipboard formats other than text.
- Clients are any user's; the session (F6) will limit them to the logged
  in user's processes.
- Double buffering is the client's choice (it may draw while the
  compositor copies only during `COMMIT`); there is no vertical sync.

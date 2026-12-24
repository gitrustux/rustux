// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// The window protocol, /svc/window (DESKTOP.md step F4, docs/WINDOWS.md).
//
// The compositor owns the screen (through the display service) and the
// input while graphics are shown (from the input service). A client opens
// one channel per window and sends CREATE with a buffer: a VMO of w x h
// pixels, 0x00RRGGBB, w * 4 bytes a row. It draws into the buffer and
// sends COMMIT with the damaged rectangles; the compositor copies them
// (from then on the client may draw again) and sends FRAME once they are
// on the screen, which paces animation: draw, commit, wait for FRAME.
//
// The compositor draws the title bar and border, moves, resizes,
// minimises, maximises, raises and focuses windows. It asks the client to
// change size with CONFIGURE; the client answers with BUFFER (a VMO of the
// new size) and a COMMIT. Input goes only to the focused window, with
// pointer coordinates relative to its content. CLOSE_REQUEST asks the
// client to close (the close button, Alt+F4); a client that does not
// within 5 seconds loses its window. Closing the channel removes the
// window.
//
// Client to compositor: rx_window_req_t, then the payload (CREATE and
// SET_TITLE: the title; COMMIT: rectangles; CLIPBOARD_SET: text). Only
// CREATE and CLIPBOARD_GET are answered (op | RX_WINDOW_REPLY).
// Compositor to client: rx_window_event_t, a CLIPBOARD_GET reply followed
// by the text.

#ifndef RUSTUX_WINDOW_H
#define RUSTUX_WINDOW_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#include <stddef.h>
#include <rustux/syscalls.h>

typedef struct {
    uint32_t op;
    uint32_t n;         // COMMIT: rectangles; payload bytes otherwise
    int32_t x, y;       // CREATE: where the content goes (-1, -1: the compositor chooses)
    uint32_t w, h;      // CREATE, BUFFER: the buffer's size
    uint32_t flags;     // SET_FULLSCREEN: 1 on, 0 off
} rx_window_req_t;

typedef struct {
    uint32_t x, y, w, h;
} rx_window_rect_t;

#define RX_WINDOW_REPLY          0x80000000u

// Requests
#define RX_WINDOW_CREATE         1u  // + title; the buffer VMO attached; reply: status, w, h
#define RX_WINDOW_COMMIT         2u  // + n rectangles (0: everything)
#define RX_WINDOW_BUFFER         3u  // a new buffer (after CONFIGURE), VMO attached
#define RX_WINDOW_SET_TITLE      4u  // + title
#define RX_WINDOW_CLIPBOARD_SET  5u  // + text (UTF-8)
#define RX_WINDOW_CLIPBOARD_GET  6u  // reply: event with n = bytes, then the text
#define RX_WINDOW_SET_FULLSCREEN 7u  // flags 1 or 0
// The desktop session (step F6)
#define RX_WINDOW_SET_ROLE       8u  // flags RX_WINDOW_ROLE_PANEL: docked at the bottom, on top, never focused
#define RX_WINDOW_ACTIVATE       9u  // (the panel) x = a window's id: focus and raise it, or minimise it if focused;
                                     // flags RX_WINDOW_ACTIVATE_CLOSE: ask it to close instead (2026-12-09);
                                     // x = -1 from any window: bring itself forward (not while another is typed in)
#define RX_WINDOW_ACTIVATE_CLOSE 1u
#define RX_WINDOW_NOTIFY         10u // + text: a notification (also as a connection's first message, without a window)
#define RX_WINDOW_LOCK           11u // lock the screen (the session's user's password unlocks it)
#define RX_WINDOW_SET_PANEL      12u // (the panel) flags = edge (RX_WINDOW_EDGE_*), x = thickness, y = 1 auto-hide
#define RX_WINDOW_DRAG_START     13u // + text: while the left button is held, drag this (file paths, a line each); the drop goes to the window under the pointer
#define RX_WINDOW_SET_CURSOR     14u // flags = RX_WINDOW_CURSOR_*: the pointer's shape over the window's content
#define RX_WINDOW_SET_APP        15u // + text: the app the window belongs to (an app's ID, or a .app file's
                                     // name for the system's programs): the panel shows its icon (2026-11-27)
// A pop-up surface of the window (2026-12-04: menus no longer cut off by a
// small window): drawn above every window, anywhere on the screen, with no
// frame. x, y: where its top left goes, relative to the window's content
// (may be outside it; the compositor moves it onto the screen if it would
// leave it); w, h; the VMO attached. Pointer events over it come on the
// window's own channel, in the window's coordinates as if the pop-up were
// where it was asked to be (so they can fall outside the window); keys go
// to the window as before. A click anywhere else, the window losing the
// focus, moving or being minimised sends EV_POPUP_DISMISS (and hides it).
// One pop-up a window; SHOW again replaces it
#define RX_WINDOW_POPUP_SHOW     16u
#define RX_WINDOW_POPUP_COMMIT   17u // its buffer shown again (whole)
#define RX_WINDOW_POPUP_HIDE     18u
// A screenshot (2026-12-10, AP1), as a connection's first message, without
// a window: flags = RX_WINDOW_SHOT_*, x = a delay in ms first, + text: an
// app's ID whose windows are left out of it (the Screenshot app's own).
// The compositor takes it (WINDOW: the window clicked next; AREA: the
// rectangle dragged next; Esc cancels) and replies RX_WINDOW_SCREENSHOT |
// REPLY with w, h (0: cancelled) and a VMO of w x h pixels (0x00RRGGBB, a
// row is w pixels) attached
#define RX_WINDOW_SCREENSHOT     19u
#define RX_WINDOW_SHOT_SCREEN    0u
#define RX_WINDOW_SHOT_WINDOW    1u
#define RX_WINDOW_SHOT_AREA      2u
// (the panel, 2026-12-22, V4 and V6) a workspace shown (flags: 0 to 3), or
// with x = 1 the focused window moved there; the overview opened (flags
// 1), closed (0) or toggled (2)
#define RX_WINDOW_WORKSPACE      20u
#define RX_WINDOW_OVERVIEW       21u
// (2026-12-22) w, h: the content's smallest size; resizing, tiling and
// maximising never go below it (0, 0: none; at most the work area's size)
#define RX_WINDOW_SET_MIN_SIZE   22u
#define RX_WINDOW_AT_END         (-2) // CREATE's x or y: against the work area's right or bottom edge
#define RX_WINDOW_ROLE_PANEL     1u
#define RX_WINDOW_ROLE_DESKTOP   2u  // the desktop's icons: the work area, below every window; the buffer's top byte is premultiplied alpha
#define RX_WINDOW_EDGE_BOTTOM    0u
#define RX_WINDOW_EDGE_TOP       1u
#define RX_WINDOW_EDGE_LEFT      2u
#define RX_WINDOW_EDGE_RIGHT     3u

// Pointer shapes (SET_CURSOR); the compositor draws the resize shapes on
// windows' edges itself
#define RX_WINDOW_CURSOR_ARROW       0u
#define RX_WINDOW_CURSOR_HAND        1u  // a link
#define RX_WINDOW_CURSOR_TEXT        2u  // text that can be typed or selected
#define RX_WINDOW_CURSOR_WAIT        3u
#define RX_WINDOW_CURSOR_MOVE        4u
#define RX_WINDOW_CURSOR_RESIZE_H    5u
#define RX_WINDOW_CURSOR_RESIZE_V    6u
#define RX_WINDOW_CURSOR_RESIZE_NWSE 7u
#define RX_WINDOW_CURSOR_RESIZE_NESW 8u
#define RX_WINDOW_CURSOR_COUNT       9u

#define RX_WINDOW_MAX_TITLE      64
#define RX_WINDOW_MAX_RECTS      64
#define RX_WINDOW_MAX_CLIPBOARD  4000

// Events
#define RX_WINDOW_EV_CONFIGURE     101u  // w, h: the size the compositor wants
#define RX_WINDOW_EV_KEY           102u  // code (HID usage), mods, flags (input.h), text
#define RX_WINDOW_EV_POINTER       103u  // x, y in the content, buttons, wheel, flags below
#define RX_WINDOW_EV_FOCUS         104u  // flags 1 focused, 0 not
#define RX_WINDOW_EV_CLOSE_REQUEST 105u
#define RX_WINDOW_EV_FRAME         106u  // the last commit is on the screen
#define RX_WINDOW_EV_STATE         107u  // flags: RX_WINDOW_STATE_*
// To the panel: x -1 starts a new list, then one per window: x its id,
// flags 1 focused, 2 minimised, text its title (cut to 15 characters);
// info: its app (SET_APP), a 0 byte, then its whole title (cut to fit)
#define RX_WINDOW_EV_WINDOW_INFO   108u
// Not from the compositor: rx_window_wake was called (from another thread)
#define RX_WINDOW_EV_WAKE          109u
// The theme or the wallpaper changed (and once to every new window): text =
// the theme's name ("rustica", "forest", a user's own); n bytes follow, its
// colours as a theme file's text (key=#RRGGBB lines, SESSION.md "Themes"):
// rx_window_drop_text gives them; clients redraw in it
#define RX_WINDOW_EV_APPEARANCE    110u
// To the panel: the desktop's menu was used (flags 1 change the wallpaper,
// 2 the appearance settings)
#define RX_WINDOW_EV_DESKTOP       111u
// A drag (RX_WINDOW_DRAG_START) ended over this window: x, y in the content,
// flags 1 if it came from this same window, 2 Ctrl held (copy), 4 Shift
// held (with Ctrl: a link; 2026-12-21); n bytes of text follow (the
// paths, a line each): rx_window_drop_text gives them
#define RX_WINDOW_EV_DROP          112u
// The pop-up was dismissed by the compositor (a click outside it, focus
// lost, the window moved or minimised): it is hidden; the client closes
// its menu (2026-12-04)
#define RX_WINDOW_EV_POPUP_DISMISS 113u
// (to the panel, 2026-12-22, V6) flags: the workspace shown; x: how many;
// y: a bit for each that has windows; w: 1 if tiling is automatic; h: 1
// while the overview is open. A window's EV_WINDOW_INFO carries its
// workspace in flags' bits 8-11
#define RX_WINDOW_EV_WORKSPACE     114u
#define RX_WINDOW_DESKTOP_LAUNCHER 100u
#define RX_WINDOW_DESKTOP_SCREENSHOT 101u // EV_DESKTOP flags: Print Screen (the panel starts the Screenshot app) // EV_DESKTOP flags: the Super key alone (open or close the launcher)

// Pointer event flags
#define RX_WINDOW_PTR_MOTION  0x01u
#define RX_WINDOW_PTR_BUTTON  0x02u  // a button went down or up (see buttons)
#define RX_WINDOW_PTR_WHEEL   0x04u
#define RX_WINDOW_PTR_LEAVE   0x08u  // the pointer left the content
#define RX_WINDOW_PTR_MODS    0x10u  // mods holds the modifiers held now (0.3.0: Ctrl+click and Shift+click in a window without the keyboard)

// Window states
#define RX_WINDOW_STATE_MAXIMIZED  0x01u
#define RX_WINDOW_STATE_FULLSCREEN 0x02u
#define RX_WINDOW_STATE_MINIMIZED  0x04u

typedef struct {
    uint32_t op;
    int32_t status;     // replies
    int32_t x, y;
    uint32_t w, h;
    uint32_t code, mods, flags, buttons;
    int32_t wheel;
    uint32_t n;         // CLIPBOARD_GET reply: bytes of text that follow
    char text[16];      // EV_KEY: what the layout makes of a press
    uint64_t time;
    char info[112];     // EV_WINDOW_INFO: app, 0, title (2026-11-27)
} rx_window_event_t;

// ---- the client library (libc window.c) ----

typedef struct {
    rx_handle_t ch, vmo;
    uint32_t *pixels;       // the buffer, mapped: width x height, a row is `width` pixels
    uint32_t width, height;
    int focused, frame_pending;
    rx_window_event_t queue[64];
    int qhead, qlen;
} rx_window_t;

// A window of w x h pixels (at x, y on the screen, or -1, -1): 0 or a
// negative errno (ENOENT: no compositor)
int rx_window_create(rx_window_t *win, int x, int y, uint32_t w, uint32_t h, const char *title);
// Show these rectangles of the buffer (n 0: all of it)
int rx_window_commit(rx_window_t *win, const rx_window_rect_t *rects, int n);
// Wait for the FRAME of the last commit (other events are queued)
int rx_window_wait_frame(rx_window_t *win, uint64_t deadline);
// The next event, waiting until deadline (RX_TIME_INFINITE, or 0: do not
// wait): 1, 0 (none) or a negative errno (the compositor is gone)
int rx_window_next_event(rx_window_t *win, rx_window_event_t *ev, uint64_t deadline);
// After EV_CONFIGURE: a new buffer of w x h (cleared to black); draw and commit
int rx_window_resize(rx_window_t *win, uint32_t w, uint32_t h);
int rx_window_set_title(rx_window_t *win, const char *title);
int rx_window_set_fullscreen(rx_window_t *win, int on);
// The pointer's shape over the window (RX_WINDOW_CURSOR_*)
int rx_window_set_cursor(rx_window_t *win, uint32_t shape);
// The content's smallest size (RX_WINDOW_SET_MIN_SIZE); 0, 0 for none
int rx_window_set_min_size(rx_window_t *win, uint32_t w, uint32_t h);
// The app the window belongs to (its icon on the panel)
int rx_window_set_app(rx_window_t *win, const char *app);
int rx_window_clipboard_set(rx_window_t *win, const char *text);
// The clipboard's text into buf (0-terminated): its length or a negative errno
int rx_window_clipboard_get(rx_window_t *win, char *buf, size_t size);
// (win 0 for either: without a window, as the clip command; 2026-12-09)
void rx_window_destroy(rx_window_t *win);
// The desktop session (step F6)
int rx_window_set_role(rx_window_t *win, uint32_t role);
int rx_window_activate(rx_window_t *win, int id);
// (The panel) a workspace shown, or the focused window moved there; the
// overview opened (1), closed (0) or toggled (2)
int rx_window_workspace(rx_window_t *win, uint32_t ws, int move_focused);
int rx_window_overview(rx_window_t *win, uint32_t how);
// (The panel) ask a window to close, as its close button does
int rx_window_close_other(rx_window_t *win, int id);
// Start dragging text (file paths, a line each) while the left button is held
int rx_window_drag_start(rx_window_t *win, const char *text);
// The text of the last RX_WINDOW_EV_DROP or RX_WINDOW_EV_APPEARANCE read
// (into buf, NUL-terminated); returns its length
int rx_window_drop_text(char *buf, size_t size);
// (the panel) its edge (RX_WINDOW_EDGE_*), thickness and auto-hide
int rx_window_set_panel(rx_window_t *win, uint32_t edge, int size, int autohide);
int rx_window_lock(rx_window_t *win);
// A notification, with or without a window (win 0: a connection of its own)
int rx_window_notify(rx_window_t *win, const char *text);
// A screenshot (RX_WINDOW_SCREENSHOT): 0 with *pixels (malloc'd: free it),
// *w, *h; 1 cancelled; a negative errno (-EPERM: an app in its sandbox
// without the focus, 0.3.0, WINDOWS.md; -EBUSY: another one is being taken)
int rx_window_screenshot(uint32_t mode, uint32_t delay_ms, const char *hide_app, uint32_t **pixels, uint32_t *w, uint32_t *h);
// A pop-up surface (RX_WINDOW_POPUP_SHOW): its own buffer
typedef struct {
    rx_handle_t vmo;
    uint32_t *pixels;       // w x h, a row is `width` pixels
    uint32_t width, height;
    int shown;
} rx_window_popup_t;
// Show a pop-up of w x h at x, y relative to win's content (p's buffer made
// or remade at that size; draw into p->pixels, then commit): 0 or -errno
int rx_window_popup_show(rx_window_t *win, rx_window_popup_t *p, int x, int y, uint32_t w, uint32_t h);
int rx_window_popup_commit(rx_window_t *win, rx_window_popup_t *p);
// Hidden and its buffer freed
void rx_window_popup_hide(rx_window_t *win, rx_window_popup_t *p);
// From any thread: make the window's rx_window_next_event return
// RX_WINDOW_EV_WAKE (ch is the window's ch; step F7)
int rx_window_wake(rx_handle_t ch);

#ifdef __cplusplus
}
#endif

#endif

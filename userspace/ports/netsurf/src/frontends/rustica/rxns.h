/*
 * rxns: NetSurf's core for Rustica's browser (2026-12-04, W2; GPL 2, as
 * NetSurf). The browser (userspace/rust/browser) is a Rust program on
 * rustica-ui that draws its own toolbar, tabs and menus; this is what it
 * calls to load pages and draw them. Everything runs on the browser's one
 * thread: it calls rxns_poll each time round its loop, and waits at most
 * the time that returns.
 *
 * A tab is a NetSurf browser window. Pages are drawn into one buffer the
 * size of the content area (32 bits a pixel, 0x00RRGGBB), the active
 * tab's; the browser copies it into its window. Coordinates are the
 * content area's pixels.
 */
#ifndef RXNS_H
#define RXNS_H

#include <stdint.h>

struct gui_window;
typedef struct gui_window rxns_tab;

/** NetSurf with a content area of width x height; scale: the desktop's
 * (pages are shown zoomed by it). 0, or -1 if it failed (printed). */
int rxns_init(int width, int height, float scale);
/** Save the cookies and history; end */
void rxns_finish(void);
/** Run what is due: the milliseconds until something more is (-1:
 * nothing waits), 0 if a redraw is pending */
int rxns_poll(void);
/** The content area changed size */
void rxns_resize(int width, int height);

/** A new tab loading url (NULL: none), its opener parent (or NULL) */
rxns_tab *rxns_tab_new(const char *url, rxns_tab *parent);
/** A tab NetSurf opened itself (a link to a new window), each once, or
 * NULL */
rxns_tab *rxns_tab_opened(void);
void rxns_tab_close(rxns_tab *t);
/** The tab shown in the content area (redrawn whole) */
void rxns_set_active(rxns_tab *t);

/** Load url (an absolute URL, or a file's path): 0, or -1 if it is not a
 * URL */
int rxns_navigate(rxns_tab *t, const char *url);
void rxns_back(rxns_tab *t);
void rxns_forward(rxns_tab *t);
void rxns_reload(rxns_tab *t, int all);
void rxns_stop(rxns_tab *t);

/** The page's title, URL, status line (never NULL; valid until the next
 * call into rxns) */
const char *rxns_title(rxns_tab *t);
const char *rxns_url(rxns_tab *t);
const char *rxns_status(rxns_tab *t);

struct rxns_state {
	int loading;
	int can_back, can_forward;
	/** The pointer's shape over the page (rustica-window's Cursor) */
	int pointer;
	/** The last find: -1 none, 0 not found, 1 found */
	int found;
	/** The page's size and where it is scrolled to (pixels) */
	int width, height, scroll_x, scroll_y;
	float zoom;
	/** The tab has no page: what it opened was a download (WF2) */
	int download_only;
};
void rxns_state(rxns_tab *t, struct rxns_state *s);

/** Zoom by v (absolute: to v) */
void rxns_zoom(rxns_tab *t, float v, int absolute);

/** Mouse: kind 0 move, 1 press, 2 release; button 1 left, 2 right
 * (middle as 2); mods RXNS_MOD_* */
#define RXNS_MOD_SHIFT 1
#define RXNS_MOD_CTRL 2
#define RXNS_MOD_ALT 4
void rxns_mouse(rxns_tab *t, int kind, int button, int x, int y, int mods);
/** The wheel at x,y: by dx,dy pixels */
void rxns_wheel(rxns_tab *t, int x, int y, int dx, int dy);
/** A key: a character (Unicode) or NetSurf's NS_KEY_* (netsurf/keypress.h);
 * 1 if the page used it */
int rxns_key(rxns_tab *t, uint32_t key);
/** Scroll by (relative) or to (absolute) */
void rxns_scroll(rxns_tab *t, int x, int y, int absolute);

/** Find text in the page (flags: 1 match case, 2 backwards), all matches
 * highlighted; NULL or "" ends the search */
#define RXNS_FIND_CASE 1
#define RXNS_FIND_BACK 2
void rxns_find(rxns_tab *t, const char *text, int flags);

/** The content area's pixels (the active tab's page), and whether they
 * changed since the last call */
const uint32_t *rxns_pixels(int *width, int *height, int *stride, int *changed);
/** The page's text cursor (in the content area) for the browser to draw:
 * 1 if shown */
int rxns_caret(int *x, int *y, int *h);

/** The clipboard's text, given before a paste key (NS_KEY_PASTE) */
void rxns_clipboard_offer(const char *text);
/** Text the page copied, once (free with rxns_free), or NULL */
char *rxns_clipboard_take(void);
void rxns_free(void *p);

/** Addresses visited that start with prefix (after the scheme and
 * www.), at most max, best first, into out (free each with rxns_free):
 * how many */
int rxns_complete(const char *prefix, char **out, int max);

/** Downloads (since the browser started), the newest last */
struct rxns_download {
	const char *name;  /* the file's name in Downloads */
	const char *path;
	unsigned long long done, total; /* total 0: unknown */
	int state;         /* 0 running, 1 done, 2 failed, 3 cancelled, 4 paused */
	const char *error;
};
/** Download i: 1, or 0 past the last */
int rxns_download(int i, struct rxns_download *d);
/** A line to tell the user (a download finished...), once, or NULL */
const char *rxns_message(void);

/* ---- WF2 (2026-12-04) ---- */

/** Download i stopped, its part file removed (state 3): 1, or 0 if it was
 * not running */
int rxns_download_cancel(int i);
/** Pause download i (its part kept) and resume it (the rest asked for with
 * an HTTP range; a failed one too): 1, or 0 if it cannot (2026-12-23) */
int rxns_download_pause(int i);
int rxns_download_resume(int i);

/** What is at x, y of the page (the right-click menu); strings malloc'd,
 * freed by rxns_features_free */
struct rxns_features {
	char *link;        /* a link's address, or NULL */
	char *link_title;
	char *image;       /* a picture's (an object's) address, or NULL */
	int editable;      /* a text field */
	int can_copy, can_cut, can_paste;
};
int rxns_features(rxns_tab *t, int x, int y, struct rxns_features *f);
void rxns_features_free(struct rxns_features *f);

/** Download url (to ~/Downloads, as a link that downloads): 0 or -1 */
int rxns_save(rxns_tab *t, const char *url);
/** The page's source into the file path: 0 or -1 */
int rxns_source(rxns_tab *t, const char *path);

/** The pages visited (each with its last visit, seconds since 1970) */
struct rxns_visit {
	char *url;
	char *title;
	long long time;
	int visits;
};
/** All of them, in no order, into *out (rxns_history_free): how many */
int rxns_history(struct rxns_visit **out);
void rxns_history_free(struct rxns_visit *v, int n);
/** A page out of the history (its address kept for the cookies' sake) */
void rxns_history_forget(const char *url);
void rxns_history_clear(void);

/* ---- WF3 (2026-12-04) ---- */

/** Before rxns_init: a private window (on: no cookies or history read or
 * kept), and the cookies cleared when the browser ends */
void rxns_private(int on, int clear_cookies);
/** Set one of the browser's choices: "javascript", "images",
 * "do_not_track", "referer" (0 or 1), "font_size", "font_min_size" (tenths
 * of a point), "clear_cookies_on_exit": 0, or -1 if unknown. Pages loaded
 * from then on follow it */
int rxns_option(const char *name, int value);

/** How the page came: RXNS_PAGE_* */
#define RXNS_PAGE_UNKNOWN 0
#define RXNS_PAGE_INTERNAL 1  /* the browser's own (about:...) */
#define RXNS_PAGE_LOCAL 2     /* a file */
#define RXNS_PAGE_INSECURE 3  /* http */
#define RXNS_PAGE_OVERRIDE 4  /* https, a bad certificate let through */
#define RXNS_PAGE_MIXED 5     /* https, some of it not */
#define RXNS_PAGE_SECURE 6
int rxns_page_state(rxns_tab *t);

/** The cookies of host and the sites under it (NULL: all), used since
 * since (seconds since 1970; 0: any): how many; removed if remove */
int rxns_cookies(const char *host, long long since, int remove);
/** Pages and pictures kept in memory dropped (fetched again) */
void rxns_cache_clear(void);

#endif

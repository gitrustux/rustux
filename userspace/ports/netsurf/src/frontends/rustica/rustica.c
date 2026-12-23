/*
 * NetSurf's Rustica frontend (2026-12-04, W2; GPL 2, as NetSurf): the core
 * as a library for Rustica's browser, a Rust program on rustica-ui that
 * draws the toolbar, tabs and menus itself (userspace/rust/browser,
 * docs/BROWSER.md). The interface is rxns.h.
 *
 * Pages are drawn by the framebuffer frontend's plotters (framebuffer.c)
 * into a libnsfb RAM surface the size of the content area, the active
 * tab's page; text by its FreeType fonts. The rest of the framebuffer
 * frontend (its toolkit, fbtk) is not used. Much here is adapted from the
 * framebuffer frontend's gui.c (scrolling, clicks and drags) and Rustica's
 * download.c (downloads to ~/Downloads).
 */

#include <assert.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/stat.h>
#include <unistd.h>
#include <pthread.h>
#include <curl/curl.h>

#include <nsutils/time.h>
#include <libnsfb.h>
#include <libnsfb_plot.h>

#include "utils/utils.h"
#include "utils/nsoption.h"
#include "utils/filepath.h"
#include "utils/file.h"
#include "utils/log.h"
#include "utils/messages.h"
#include "utils/nsurl.h"
#include "netsurf/browser_window.h"
#include "netsurf/keypress.h"
#include "netsurf/plotters.h"
#include "netsurf/window.h"
#include "netsurf/misc.h"
#include "netsurf/netsurf.h"
#include "netsurf/cookie_db.h"
#include "netsurf/url_db.h"
#include "netsurf/clipboard.h"
#include "netsurf/download.h"
#include "netsurf/search.h"
#include "netsurf/mouse.h"
#include "desktop/browser_history.h"
#include "desktop/download.h"
#include "desktop/search.h"
#include "content/fetch.h"
#include "content/urldb.h"
#include "content/hlcache.h"
#include "content/llcache.h"
#include "content/handlers/html/html.h"
#include "netsurf/content.h"

#include "framebuffer/framebuffer.h"
#include "framebuffer/schedule.h"
#include "framebuffer/findfile.h"
#include "framebuffer/font.h"
#include "framebuffer/fetch.h"
#include "framebuffer/bitmap.h"

#ifdef __rustux__
#include <rustux/portal.h>
#include <rustux/window.h>
#endif

#include "rustica/rxns.h"

/* gui.h's name for libnsfb's box */
typedef struct nsfb_bbox_s bbox_t;

struct gui_window {
	struct browser_window *bw;
	struct gui_window *next;
	bool announced;		/* the browser knows of it */
	int scrollx, scrolly;
	/* the area to redraw (content area coordinates), if redraw */
	bool redraw;
	bbox_t box;
	char *title, *url, *status;
	bool loading;
	int pointer;		/* rustica-window's Cursor */
	int found;		/* the last find: -1, 0, 1 */
	bool caret;
	int cx, cy, ch;		/* the caret in the page */
	bool download_only;	/* its first page was a download */
};

static struct gui_window *windows;	/* all, newest first */
static struct gui_window *active;	/* the one shown */
static nsfb_t *surface;			/* the RAM surface pages are drawn on */
static int view_w, view_h;		/* the content area */
static float desktop_scale = 1.0f;
static bool pixels_changed;
static struct gui_window *last_created;
static char *clip_in, *clip_out;
static char message[512];
static bool have_message;
static char urls_path[PATH_MAX];	/* the addresses visited (urldb) */

static struct gui_drag {
	enum { GUI_DRAG_NONE, GUI_DRAG_PRESSED, GUI_DRAG_DRAG } state;
	int button;
	int x, y;
} gui_drag;

static void set_text(char **slot, const char *text)
{
	free(*slot);
	*slot = strdup(text != NULL ? text : "");
}

static void tell(const char *text)
{
	snprintf(message, sizeof message, "%s", text);
	have_message = true;
}

/* ---- redrawing ---- */

static void box_reset(struct gui_window *gw)
{
	gw->box.x0 = gw->box.y0 = INT_MAX;
	gw->box.x1 = gw->box.y1 = INT_MIN;
	gw->redraw = false;
}

/* Queue a redraw of an area of the content area */
static void queue_redraw(struct gui_window *gw, int x0, int y0, int x1, int y1)
{
	if (x0 < 0) x0 = 0;
	if (y0 < 0) y0 = 0;
	if (x1 > view_w) x1 = view_w;
	if (y1 > view_h) y1 = view_h;
	if (x0 >= x1 || y0 >= y1)
		return;
	gw->box.x0 = min(gw->box.x0, x0);
	gw->box.y0 = min(gw->box.y0, y0);
	gw->box.x1 = max(gw->box.x1, x1);
	gw->box.y1 = max(gw->box.y1, y1);
	gw->redraw = true;
}

static void queue_all(struct gui_window *gw)
{
	gw->box.x0 = gw->box.y0 = INT_MAX;
	gw->box.x1 = gw->box.y1 = INT_MIN;
	queue_redraw(gw, 0, 0, view_w, view_h);
}

static void redraw(struct gui_window *gw)
{
	struct rect clip;
	struct redraw_context ctx = {
		.interactive = true,
		.background_images = true,
		.plot = &fb_plotters
	};

	nsfb_claim(surface, &gw->box);
	clip.x0 = gw->box.x0;
	clip.y0 = gw->box.y0;
	clip.x1 = gw->box.x1;
	clip.y1 = gw->box.y1;
	if (!browser_window_redraw(gw->bw, -gw->scrollx, -gw->scrolly, &clip, &ctx)) {
		/* nothing to draw yet: the page's background */
		nsfb_plot_rectangle_fill(surface, &gw->box, 0xFFFFFFFF);
	}
	nsfb_update(surface, &gw->box);
	box_reset(gw);
	pixels_changed = true;
}

/* ---- scrolling ---- */

static void clamp_scroll(struct gui_window *gw, int *x, int *y)
{
	int w = 0, h = 0;
	browser_window_get_extents(gw->bw, true, &w, &h);
	if (*x > w - view_w) *x = w - view_w;
	if (*y > h - view_h) *y = h - view_h;
	if (*x < 0) *x = 0;
	if (*y < 0) *y = 0;
}

/* Scroll to x, y: what stays visible is moved, the rest redrawn */
static void scroll_to(struct gui_window *gw, int x, int y)
{
	int dx, dy;

	clamp_scroll(gw, &x, &y);
	dx = x - gw->scrollx;
	dy = y - gw->scrolly;
	if (dx == 0 && dy == 0)
		return;
	gw->scrollx = x;
	gw->scrolly = y;
	if (gw != active)
		return;
	if (dx != 0 || dy <= -view_h || dy >= view_h || gw->redraw) {
		queue_all(gw);
		return;
	}
	nsfb_bbox_t src = { 0, 0, view_w, view_h }, dst = { 0, 0, view_w, view_h };
	if (dy > 0) {
		src.y0 = dy;
		dst.y1 = view_h - dy;
		nsfb_plot_copy(surface, &src, surface, &dst);
		queue_redraw(gw, 0, view_h - dy, view_w, view_h);
	} else {
		src.y1 = view_h + dy;
		dst.y0 = -dy;
		nsfb_plot_copy(surface, &src, surface, &dst);
		queue_redraw(gw, 0, 0, view_w, -dy);
	}
	pixels_changed = true;
}

/* ---- the window table ---- */

static struct gui_window *
gui_window_create(struct browser_window *bw, struct gui_window *existing,
		gui_window_create_flags flags)
{
	struct gui_window *gw = calloc(1, sizeof *gw);
	(void)existing;
	(void)flags;
	if (gw == NULL)
		return NULL;
	gw->bw = bw;
	gw->found = -1;
	set_text(&gw->title, "");
	set_text(&gw->url, "");
	set_text(&gw->status, "");
	box_reset(gw);
	gw->next = windows;
	windows = gw;
	last_created = gw;
	return gw;
}

static void gui_window_destroy(struct gui_window *gw)
{
	struct gui_window **p;
	for (p = &windows; *p != NULL; p = &(*p)->next) {
		if (*p == gw) {
			*p = gw->next;
			break;
		}
	}
	if (active == gw)
		active = NULL;
	if (last_created == gw)
		last_created = NULL;
	free(gw->title);
	free(gw->url);
	free(gw->status);
	free(gw);
}

static nserror gui_window_invalidate(struct gui_window *gw, const struct rect *rect)
{
	if (rect == NULL)
		queue_all(gw);
	else
		queue_redraw(gw, rect->x0 - gw->scrollx, rect->y0 - gw->scrolly,
			     rect->x1 - gw->scrollx, rect->y1 - gw->scrolly);
	return NSERROR_OK;
}

static bool gui_window_get_scroll(struct gui_window *gw, int *sx, int *sy)
{
	*sx = gw->scrollx;
	*sy = gw->scrolly;
	return true;
}

static nserror gui_window_set_scroll(struct gui_window *gw, const struct rect *rect)
{
	scroll_to(gw, rect->x0, rect->y0);
	return NSERROR_OK;
}

static nserror gui_window_get_dimensions(struct gui_window *gw, int *width, int *height)
{
	(void)gw;
	*width = view_w;
	*height = view_h;
	return NSERROR_OK;
}

static void gui_window_set_title(struct gui_window *gw, const char *title)
{
	set_text(&gw->title, title);
}

static nserror gui_window_set_url(struct gui_window *gw, nsurl *url)
{
	set_text(&gw->url, nsurl_access(url));
	return NSERROR_OK;
}

static void gui_window_set_status(struct gui_window *gw, const char *text)
{
	set_text(&gw->status, text);
}

static void gui_window_set_pointer(struct gui_window *gw, gui_pointer_shape shape)
{
	int s;
	switch (shape) {
	case GUI_POINTER_POINT: s = 1; break;	/* a link: the hand */
	case GUI_POINTER_CARET: s = 2; break;	/* text */
	case GUI_POINTER_WAIT:
	case GUI_POINTER_PROGRESS: s = 3; break;
	case GUI_POINTER_MOVE: s = 4; break;
	case GUI_POINTER_LEFT:
	case GUI_POINTER_RIGHT: s = 5; break;
	case GUI_POINTER_UP:
	case GUI_POINTER_DOWN: s = 6; break;
	case GUI_POINTER_LU:
	case GUI_POINTER_RD: s = 7; break;
	case GUI_POINTER_LD:
	case GUI_POINTER_RU: s = 8; break;
	default: s = 0; break;
	}
	gw->pointer = s;
}

/* The caret is drawn by the browser over the page (rxns_caret) */
static void gui_window_place_caret(struct gui_window *gw, int x, int y, int height,
		const struct rect *clip)
{
	(void)clip;
	gw->caret = true;
	gw->cx = x;
	gw->cy = y;
	gw->ch = height;
}

static nserror gui_window_event(struct gui_window *gw, enum gui_window_event event)
{
	int x, y;
	switch (event) {
	case GW_EVENT_UPDATE_EXTENT:
		/* a shorter page: not scrolled past its end */
		x = gw->scrollx;
		y = gw->scrolly;
		clamp_scroll(gw, &x, &y);
		if (x != gw->scrollx || y != gw->scrolly)
			scroll_to(gw, x, y);
		break;
	case GW_EVENT_REMOVE_CARET:
		gw->caret = false;
		break;
	case GW_EVENT_START_THROBBER:
		gw->loading = true;
		break;
	case GW_EVENT_STOP_THROBBER:
		gw->loading = false;
		break;
	case GW_EVENT_NEW_CONTENT:
		gw->caret = false;
		gw->found = -1;
		break;
	default:
		break;
	}
	return NSERROR_OK;
}

#ifdef __rustux__
/*
 * A file for a form's file field (as the framebuffer frontend, 2026-12-02):
 * the system's file chooser (rx_portal_open); the file picked is copied
 * into the app's temporary folder, TMPDIR/netsurf-uploads-PID/N/NAME, and
 * the field given that copy. The copies are removed as the browser ends.
 */
static void uploads_clear(void)
{
	const char *tmp = getenv("TMPDIR");
	char top[PATH_MAX], sub[PATH_MAX], file[PATH_MAX];
	DIR *d, *e;
	struct dirent *de, *fe;

	snprintf(top, sizeof top, "%s/netsurf-uploads-%d", tmp != NULL ? tmp : "/tmp", (int)getpid());
	d = opendir(top);
	if (d == NULL)
		return;
	while ((de = readdir(d)) != NULL) {
		if (de->d_name[0] == '.')
			continue;
		snprintf(sub, sizeof sub, "%s/%s", top, de->d_name);
		e = opendir(sub);
		if (e != NULL) {
			while ((fe = readdir(e)) != NULL) {
				if (strcmp(fe->d_name, ".") != 0 && strcmp(fe->d_name, "..") != 0) {
					snprintf(file, sizeof file, "%s/%s", sub, fe->d_name);
					unlink(file);
				}
			}
			closedir(e);
		}
		rmdir(sub);
	}
	closedir(d);
	rmdir(top);
}

static void gui_window_file_gadget_open(struct gui_window *gw, struct hlcache_handle *hl,
		struct form_control *gadget)
{
	static unsigned int n;
	const char *tmp = getenv("TMPDIR");
	char name[256], path[PATH_MAX], buf[16384];
	int in, out, ok = 1;
	ssize_t r;

	(void)gw;
	in = rx_portal_open("Choose a file to upload", NULL, name, sizeof name);
	if (in < 0) {
		if (in != -ECANCELED)
			fprintf(stderr, "browser: no file chooser: %s\n", strerror(-in));
		return;
	}
	if (tmp == NULL)
		tmp = "/tmp";
	snprintf(path, sizeof path, "%s/netsurf-uploads-%d", tmp, (int)getpid());
	mkdir(path, 0700);
	snprintf(path, sizeof path, "%s/netsurf-uploads-%d/%u", tmp, (int)getpid(), ++n);
	mkdir(path, 0700);
	snprintf(path, sizeof path, "%s/netsurf-uploads-%d/%u/%s", tmp, (int)getpid(), n,
			name[0] != '\0' && strchr(name, '/') == NULL ? name : "file");
	out = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0600);
	if (out < 0) {
		close(in);
		return;
	}
	while ((r = read(in, buf, sizeof buf)) > 0) {
		if (write(out, buf, r) != r) {
			ok = 0;
			break;
		}
	}
	if (r < 0)
		ok = 0;
	close(in);
	close(out);
	if (!ok) {
		unlink(path);
		return;
	}
	printf("browser: upload: %s\n", name);
	fflush(stdout);
	html_set_file_gadget_filename(hl, gadget, path);
}
#endif

static struct gui_window_table window_table = {
	.create = gui_window_create,
	.destroy = gui_window_destroy,
	.invalidate = gui_window_invalidate,
	.get_scroll = gui_window_get_scroll,
	.set_scroll = gui_window_set_scroll,
	.get_dimensions = gui_window_get_dimensions,
	.event = gui_window_event,
	.set_title = gui_window_set_title,
	.set_url = gui_window_set_url,
	.set_status = gui_window_set_status,
	.set_pointer = gui_window_set_pointer,
	.place_caret = gui_window_place_caret,
#ifdef __rustux__
	.file_gadget_open = gui_window_file_gadget_open,
#endif
};

/* ---- the rest of the tables ---- */

/* WF3: a private window keeps nothing; cookies can go when it ends */
static int private_mode;
static int clear_cookies_on_exit;

static void gui_quit(void)
{
#ifdef __rustux__
	uploads_clear();
#endif
	if (!private_mode) {
		if (clear_cookies_on_exit)
			rxns_cookies(NULL, 0, 1);
		urldb_save_cookies(nsoption_charp(cookie_jar));
		if (urls_path[0] != '\0')
			urldb_save(urls_path);
	}
	framebuffer_finalise();
}

static nserror gui_launch_url(struct nsurl *url)
{
	char text[600];
	snprintf(text, sizeof text, "No app here opens %s", nsurl_access(url));
	tell(text);
	return NSERROR_OK;
}

static struct gui_misc_table misc_table = {
	.schedule = framebuffer_schedule,
	.quit = gui_quit,
	.launch_url = gui_launch_url,
};

static void gui_get_clipboard(char **buffer, size_t *length)
{
	*buffer = NULL;
	*length = 0;
	if (clip_in != NULL) {
		*length = strlen(clip_in);
		*buffer = malloc(*length + 1);
		if (*buffer == NULL) {
			*length = 0;
			return;
		}
		memcpy(*buffer, clip_in, *length + 1);
	}
}

static void gui_set_clipboard(const char *buffer, size_t length,
		nsclipboard_styles styles[], int n_styles)
{
	(void)styles;
	(void)n_styles;
	free(clip_out);
	clip_out = malloc(length + 1);
	if (clip_out == NULL)
		return;
	memcpy(clip_out, buffer, length);
	clip_out[length] = '\0';
	/* the page's own copy, for a paste without the browser's offer */
	free(clip_in);
	clip_in = strdup(clip_out);
}

static struct gui_clipboard_table clipboard_table = {
	.get = gui_get_clipboard,
	.set = gui_set_clipboard,
};

static void search_status(bool found, void *p)
{
	struct gui_window *gw = p;
	for (struct gui_window *w = windows; w != NULL; w = w->next)
		if (w == gw)
			gw->found = found ? 1 : 0;
}

static void search_hourglass(bool active_, void *p)
{
	(void)active_;
	(void)p;
}

static void search_add_recent(const char *string, void *p)
{
	(void)string;
	(void)p;
}

static void search_button_state(bool active_, void *p)
{
	(void)active_;
	(void)p;
}

static struct gui_search_table search_table = {
	.status = search_status,
	.hourglass = search_hourglass,
	.add_recent = search_add_recent,
	.forward_state = search_button_state,
	.back_state = search_button_state,
};

/* ---- downloads: into ~/Downloads (as Rustica's framebuffer frontend) ---- */

struct gui_download_window {
	struct gui_window *parent;
	download_context *ctx;	/* while running */
	FILE *f;
	char path[1024];	/* the file when complete */
	char part[1040];	/* while it is written */
	const char *name;	/* within path */
	unsigned long long total, done;
	int state;		/* 0 running, 1 done, 2 failed, 3 cancelled, 4 paused */
	char error[200];
	/* pause and resume (2026-12-23): Pause stops NetSurf's fetch and
	 * keeps the part file; Resume asks the server for the rest (an HTTP
	 * range) through libcurl on a thread of its own, since NetSurf's
	 * fetcher sends no ranges; the main thread (rxns_poll) finishes it */
	char *url, *cookie;
	pthread_t thread;
	int has_thread;
	volatile int stop;		/* 1 Pause, 2 Cancel while the thread runs */
	int thread_end;		/* the thread's result (atomic): 0 running, else a state */
	char thread_error[200];
	struct gui_download_window *next;
};

static struct gui_download_window *downloads, **downloads_end = &downloads;
static int downloads_count;

static void human(unsigned long long n, char *out, size_t size)
{
	if (n >= 1024ull * 1024 * 1024)
		snprintf(out, size, "%.1f GB", n / (1024.0 * 1024 * 1024));
	else if (n >= 1024 * 1024)
		snprintf(out, size, "%.1f MB", n / (1024.0 * 1024));
	else if (n >= 1024)
		snprintf(out, size, "%.0f KB", n / 1024.0);
	else
		snprintf(out, size, "%llu bytes", n);
}

static void notify(const char *text)
{
	tell(text);
#ifdef __rustux__
	rx_window_notify(0, text);
#endif
}

static struct gui_download_window *
download_create(download_context *ctx, struct gui_window *parent)
{
	struct gui_download_window *dw = calloc(1, sizeof *dw);
	const char *home = getenv("HOME");
	const char *name = download_context_get_filename(ctx);
	char dir[512], base[256], ext[64];
	struct stat st;

	if (dw == NULL)
		return NULL;
	dw->parent = parent;
	dw->ctx = ctx;
	{
		nsurl *u = download_context_get_url(ctx);
		dw->url = u != NULL ? strdup(nsurl_access(u)) : NULL;
	}
	if (parent != NULL && !browser_window_has_content(parent->bw))
		parent->download_only = true;
	dw->total = download_context_get_total_length(ctx);

	snprintf(dir, sizeof dir, "%s/Downloads", home && *home ? home : "/tmp");
	mkdir(dir, 0755);
	if (name == NULL || *name == '\0')
		name = "download";
	snprintf(base, sizeof base, "%s", name);
	for (char *c = base; *c; c++)
		if (*c == '/')
			*c = '_';
	/* a free name: NAME, then NAME (2).EXT, NAME (3).EXT, ... */
	ext[0] = '\0';
	char *dot = strrchr(base, '.');
	if (dot != NULL && dot != base) {
		snprintf(ext, sizeof ext, "%s", dot);
		*dot = '\0';
	}
	snprintf(dw->path, sizeof dw->path, "%s/%s%s", dir, base, ext);
	for (int n = 2; stat(dw->path, &st) == 0 && n < 1000; n++)
		snprintf(dw->path, sizeof dw->path, "%s/%s (%d)%s", dir, base, n, ext);
	dw->name = dw->path + strlen(dir) + 1;
	snprintf(dw->part, sizeof dw->part, "%s.part", dw->path);

	*downloads_end = dw;
	downloads_end = &dw->next;
	downloads_count++;

	dw->f = fopen(dw->part, "wb");
	if (dw->f == NULL) {
		char msg[1200];
		snprintf(dw->error, sizeof dw->error, "%s", strerror(errno));
		snprintf(msg, sizeof msg, "Cannot save %s: %s", dw->path, dw->error);
		dw->state = 2;
		notify(msg);
		return NULL;
	}
	char msg[1200], size[32] = "";
	if (dw->total)
		human(dw->total, size, sizeof size);
	snprintf(msg, sizeof msg, "Downloading %s%s%s%s to Downloads", dw->name,
		 dw->total ? " (" : "", size, dw->total ? ")" : "");
	tell(msg);
	printf("browser: download %s\n", dw->name);
	fflush(stdout);
	return dw;
}

static nserror download_data(struct gui_download_window *dw, const char *data, unsigned int size)
{
	if (dw->state == 3 || dw->state == 4 || dw->f == NULL)
		return NSERROR_OK;
	if (fwrite(data, 1, size, dw->f) != size)
		return NSERROR_SAVE_FAILED;
	dw->done += size;
	return NSERROR_OK;
}

static void download_error(struct gui_download_window *dw, const char *error_msg)
{
	char msg[1200];
	dw->ctx = NULL;
	if (dw->state == 3 || dw->state == 4)
		return;
	fclose(dw->f);
	dw->f = NULL;
	/* (the part kept when there is an address to resume from: Retry) */
	if (dw->url == NULL)
		unlink(dw->part);
	snprintf(dw->error, sizeof dw->error, "%s", error_msg ? error_msg : "error");
	dw->state = 2;
	snprintf(msg, sizeof msg, "Download of %s failed: %s", dw->name, dw->error);
	notify(msg);
}

static void download_done(struct gui_download_window *dw)
{
	char msg[1200], a[32];
	dw->ctx = NULL;
	if (dw->state == 3 || dw->state == 4)
		return;
	int ok = fclose(dw->f) == 0 && rename(dw->part, dw->path) == 0;
	dw->f = NULL;
	human(dw->done, a, sizeof a);
	if (ok) {
		dw->state = 1;
		snprintf(msg, sizeof msg, "Downloaded %s (%s) to Downloads", dw->name, a);
	} else {
		dw->state = 2;
		snprintf(dw->error, sizeof dw->error, "%s", strerror(errno));
		snprintf(msg, sizeof msg, "Could not save %s: %s", dw->path, dw->error);
	}
	printf("browser: downloaded %s %llu %s\n", dw->name, dw->done, ok ? "ok" : "failed");
	fflush(stdout);
	notify(msg);
}

static struct gui_download_table download_table = {
	.create = download_create,
	.data = download_data,
	.error = download_error,
	.done = download_done,
};

/* ---- options ---- */

static nserror set_defaults(struct nsoption_s *defaults)
{
	static const struct {
		enum nsoption_e nsc;
		colour c;
	} sys_colour_defaults[] = {
		{ NSOPTION_sys_colour_AccentColor, 0x00666666},
		{ NSOPTION_sys_colour_AccentColorText, 0x00ffffff},
		{ NSOPTION_sys_colour_ActiveText, 0x000000ee},
		{ NSOPTION_sys_colour_ButtonBorder, 0x00aaaaaa},
		{ NSOPTION_sys_colour_ButtonFace, 0x00dddddd},
		{ NSOPTION_sys_colour_ButtonText, 0x00000000},
		{ NSOPTION_sys_colour_Canvas, 0x00ffffff},
		{ NSOPTION_sys_colour_CanvasText, 0x00000000},
		{ NSOPTION_sys_colour_Field, 0x00f1f1f1},
		{ NSOPTION_sys_colour_FieldText, 0x00000000},
		{ NSOPTION_sys_colour_GrayText, 0x00777777},
		{ NSOPTION_sys_colour_Highlight, 0x00ee0000},
		{ NSOPTION_sys_colour_HighlightText, 0x00000000},
		{ NSOPTION_sys_colour_LinkText, 0x00ee0000},
		{ NSOPTION_sys_colour_Mark, 0x0000ffff},
		{ NSOPTION_sys_colour_MarkText, 0x00000000},
		{ NSOPTION_sys_colour_SelectedItem, 0x00e48435},
		{ NSOPTION_sys_colour_SelectedItemText, 0x00ffffff},
		{ NSOPTION_sys_colour_VisitedText, 0x008b1a55},
		{ NSOPTION_LISTEND, 0},
	};
	const char *data = getenv("XDG_DATA_HOME");
	char path[PATH_MAX];

	/* An app: cookies and the addresses visited in its data folder */
	if (data != NULL) {
		snprintf(path, sizeof path, "%s/Cookies", data);
		nsoption_setnull_charp(cookie_file, strdup(path));
		nsoption_setnull_charp(cookie_jar, strdup(path));
		snprintf(urls_path, sizeof urls_path, "%s/URLs", data);
	}
	nsoption_setnull_charp(cookie_file, strdup("/tmp/netsurf-Cookies"));
	nsoption_setnull_charp(cookie_jar, strdup("/tmp/netsurf-Cookies"));

	for (int i = 0; sys_colour_defaults[i].nsc != NSOPTION_LISTEND; i++)
		defaults[sys_colour_defaults[i].nsc].value.c = sys_colour_defaults[i].c;
	return NSERROR_OK;
}

static bool nslog_stream_configure(FILE *fptr)
{
	setbuf(fptr, NULL);
	return true;
}

/* ---- rxns.h ---- */

int rxns_init(int width, int height, float scale)
{
	static char arg0[] = "browser";
	static char *argv[] = { arg0, NULL };
	int argc = 1;
	char *options, *messages;
	nserror ret;
	/* kept: the core keeps a pointer to it */
	static struct netsurf_table table = {
		.misc = &misc_table,
		.window = &window_table,
		.clipboard = &clipboard_table,
		.download = &download_table,
		.search = &search_table,
	};
	table.fetch = framebuffer_fetch_table;
	table.utf8 = framebuffer_utf8_table;
	table.bitmap = framebuffer_bitmap_table;
	table.layout = framebuffer_layout_table;

	desktop_scale = scale > 0 ? scale : 1.0f;
	if (netsurf_register(&table) != NSERROR_OK) {
		fprintf(stderr, "browser: NetSurf's tables failed registration\n");
		return -1;
	}
	respaths = fb_init_resource_path(NETSURF_FB_RESPATH ":" NETSURF_FB_FONTPATH);
	nslog_init(nslog_stream_configure, &argc, argv);
	if (nsoption_init(set_defaults, &nsoptions, &nsoptions_default) != NSERROR_OK) {
		fprintf(stderr, "browser: options failed to initialise\n");
		return -1;
	}
	options = filepath_find(respaths, "Choices");
	nsoption_read(options, nsoptions);
	free(options);

	messages = filepath_find(respaths, "Messages");
	ret = messages_add_from_file(messages);
	free(messages);
	if (ret != NSERROR_OK)
		fprintf(stderr, "browser: no messages\n");

	if (netsurf_init(NULL) != NSERROR_OK) {
		fprintf(stderr, "browser: NetSurf failed to initialise\n");
		return -1;
	}
	/* selects' menus drawn by the core */
	nsoption_set_bool(core_select_menu, true);

	view_w = width > 1 ? width : 1;
	view_h = height > 1 ? height : 1;
	surface = framebuffer_initialise("ram", view_w, view_h, 32);
	if (surface == NULL) {
		fprintf(stderr, "browser: no drawing surface\n");
		return -1;
	}
	if (!fb_font_init()) {
		fprintf(stderr, "browser: no fonts\n");
		return -1;
	}
	if (!private_mode) {
		if (urls_path[0] != '\0')
			urldb_load(urls_path);
		urldb_load_cookies(nsoption_charp(cookie_file));
	}
	return 0;
}

void rxns_finish(void)
{
	while (windows != NULL)
		browser_window_destroy(windows->bw);
	netsurf_exit();
	fb_font_finalise();
	nsoption_finalise(nsoptions, nsoptions_default);
	nslog_finalise();
}

static void downloads_poll(void);

int rxns_poll(void)
{
	downloads_poll();
	int t = schedule_run();
	if (active != NULL && active->redraw)
		return 0;
	return t;
}

void rxns_resize(int width, int height)
{
	if (width < 1) width = 1;
	if (height < 1) height = 1;
	if (width == view_w && height == view_h)
		return;
	if (!framebuffer_resize(surface, width, height, 32))
		return;
	view_w = width;
	view_h = height;
	for (struct gui_window *gw = windows; gw != NULL; gw = gw->next) {
		browser_window_schedule_reformat(gw->bw);
		queue_all(gw);
	}
}

static nserror make_url(const char *text, nsurl **url)
{
	if (text[0] == '/')
		return netsurf_path_to_nsurl(text, url);
	return nsurl_create(text, url);
}

rxns_tab *rxns_tab_new(const char *text, rxns_tab *parent)
{
	nsurl *url = NULL;
	struct browser_window *bw = NULL;
	nserror ret;

	if (text != NULL && *text != '\0' && make_url(text, &url) != NSERROR_OK)
		url = NULL;
	last_created = NULL;
	ret = browser_window_create(BW_CREATE_HISTORY | BW_CREATE_TAB, url, NULL,
				    parent != NULL ? parent->bw : NULL, &bw);
	if (url != NULL)
		nsurl_unref(url);
	if (ret != NSERROR_OK || last_created == NULL)
		return NULL;
	last_created->announced = true;
	if (desktop_scale != 1.0f)
		browser_window_set_scale(bw, desktop_scale, true);
	return last_created;
}

rxns_tab *rxns_tab_opened(void)
{
	/* the oldest not yet announced */
	struct gui_window *found = NULL;
	for (struct gui_window *gw = windows; gw != NULL; gw = gw->next)
		if (!gw->announced)
			found = gw;
	if (found != NULL) {
		found->announced = true;
		if (desktop_scale != 1.0f)
			browser_window_set_scale(found->bw, desktop_scale, true);
	}
	return found;
}

void rxns_tab_close(rxns_tab *t)
{
	browser_window_destroy(t->bw);
}

void rxns_set_active(rxns_tab *t)
{
	if (active == t)
		return;
	active = t;
	if (t != NULL)
		queue_all(t);
}

int rxns_navigate(rxns_tab *t, const char *text)
{
	nsurl *url;
	nserror ret;

	if (make_url(text, &url) != NSERROR_OK)
		return -1;
	ret = browser_window_navigate(t->bw, url, NULL, BW_NAVIGATE_HISTORY, NULL, NULL, NULL);
	nsurl_unref(url);
	return ret == NSERROR_OK ? 0 : -1;
}

void rxns_back(rxns_tab *t)
{
	if (browser_window_history_back_available(t->bw))
		browser_window_history_back(t->bw, false);
}

void rxns_forward(rxns_tab *t)
{
	if (browser_window_history_forward_available(t->bw))
		browser_window_history_forward(t->bw, false);
}

void rxns_reload(rxns_tab *t, int all)
{
	browser_window_reload(t->bw, all != 0);
}

void rxns_stop(rxns_tab *t)
{
	browser_window_stop(t->bw);
}

const char *rxns_title(rxns_tab *t) { return t->title; }
const char *rxns_url(rxns_tab *t) { return t->url; }
const char *rxns_status(rxns_tab *t) { return t->status; }

void rxns_state(rxns_tab *t, struct rxns_state *s)
{
	s->loading = t->loading;
	s->can_back = browser_window_history_back_available(t->bw);
	s->can_forward = browser_window_history_forward_available(t->bw);
	s->pointer = t->pointer;
	s->found = t->found;
	s->width = s->height = 0;
	browser_window_get_extents(t->bw, true, &s->width, &s->height);
	s->scroll_x = t->scrollx;
	s->scroll_y = t->scrolly;
	s->zoom = browser_window_get_scale(t->bw);
	s->download_only = t->download_only && !browser_window_has_content(t->bw) && !t->loading;
}

void rxns_zoom(rxns_tab *t, float v, int absolute)
{
	float now = browser_window_get_scale(t->bw);
	float to = absolute ? v : now + v;
	if (to < 0.3f) to = 0.3f;
	if (to > 5.0f) to = 5.0f;
	browser_window_set_scale(t->bw, to, true);
}

static browser_mouse_state mods_of(int mods)
{
	browser_mouse_state m = 0;
	if (mods & RXNS_MOD_SHIFT) m |= BROWSER_MOUSE_MOD_1;
	if (mods & RXNS_MOD_CTRL) m |= BROWSER_MOUSE_MOD_2;
	if (mods & RXNS_MOD_ALT) m |= BROWSER_MOUSE_MOD_3;
	return m;
}

/* As the framebuffer frontend's fb_browser_window_click and _move */
void rxns_mouse(rxns_tab *t, int kind, int button, int x, int y, int mods)
{
	static struct {
		enum { CLICK_SINGLE, CLICK_DOUBLE, CLICK_TRIPLE } type;
		uint64_t time;
	} last_click;
	browser_mouse_state m = mods_of(mods), mouse = 0;
	uint64_t now;

	x += t->scrollx;
	y += t->scrolly;
	switch (kind) {
	case 0: /* move */
		if (gui_drag.state == GUI_DRAG_PRESSED &&
		    (abs(x - gui_drag.x) > 5 || abs(y - gui_drag.y) > 5)) {
			browser_window_mouse_click(t->bw, m | (gui_drag.button == 1 ?
					BROWSER_MOUSE_DRAG_1 : BROWSER_MOUSE_DRAG_2),
					gui_drag.x, gui_drag.y);
			gui_drag.state = GUI_DRAG_DRAG;
		}
		if (gui_drag.state == GUI_DRAG_DRAG)
			mouse = BROWSER_MOUSE_DRAG_ON | (gui_drag.button == 1 ?
					BROWSER_MOUSE_HOLDING_1 : BROWSER_MOUSE_HOLDING_2);
		browser_window_mouse_track(t->bw, m | mouse, x, y);
		break;
	case 1: /* press */
		browser_window_mouse_click(t->bw, m | (button == 1 ?
				BROWSER_MOUSE_PRESS_1 : BROWSER_MOUSE_PRESS_2), x, y);
		gui_drag.state = GUI_DRAG_PRESSED;
		gui_drag.button = button == 1 ? 1 : 2;
		gui_drag.x = x;
		gui_drag.y = y;
		break;
	case 2: /* release */
		nsu_getmonotonic_ms(&now);
		if (gui_drag.state == GUI_DRAG_DRAG) {
			gui_drag.state = GUI_DRAG_NONE;
			browser_window_mouse_track(t->bw, m, x, y);
			break;
		}
		if (gui_drag.state == GUI_DRAG_NONE)
			break;	/* pressed elsewhere */
		gui_drag.state = GUI_DRAG_NONE;
		mouse = button == 1 ? BROWSER_MOUSE_CLICK_1 : BROWSER_MOUSE_CLICK_2;
		if (now < last_click.time + 500) {
			if (last_click.type == CLICK_SINGLE) {
				mouse |= BROWSER_MOUSE_DOUBLE_CLICK;
				last_click.type = CLICK_DOUBLE;
			} else if (last_click.type == CLICK_DOUBLE) {
				mouse |= BROWSER_MOUSE_TRIPLE_CLICK;
				last_click.type = CLICK_TRIPLE;
			} else {
				last_click.type = CLICK_SINGLE;
			}
		} else {
			last_click.type = CLICK_SINGLE;
		}
		browser_window_mouse_click(t->bw, m | mouse, x, y);
		last_click.time = now;
		break;
	}
}

void rxns_wheel(rxns_tab *t, int x, int y, int dx, int dy)
{
	if (!browser_window_scroll_at_point(t->bw, x + t->scrollx, y + t->scrolly, dx, dy))
		scroll_to(t, t->scrollx + dx, t->scrolly + dy);
}

int rxns_key(rxns_tab *t, uint32_t key)
{
	return browser_window_key_press(t->bw, key) ? 1 : 0;
}

void rxns_scroll(rxns_tab *t, int x, int y, int absolute)
{
	if (absolute)
		scroll_to(t, x, y);
	else
		scroll_to(t, t->scrollx + x, t->scrolly + y);
}

void rxns_find(rxns_tab *t, const char *text, int flags)
{
	if (text == NULL || *text == '\0') {
		browser_window_search_clear(t->bw);
		t->found = -1;
		return;
	}
	search_flags_t f = SEARCH_FLAG_SHOWALL;
	if (flags & RXNS_FIND_CASE)
		f |= SEARCH_FLAG_CASE_SENSITIVE;
	f |= (flags & RXNS_FIND_BACK) ? SEARCH_FLAG_BACKWARDS : SEARCH_FLAG_FORWARDS;
	browser_window_search(t->bw, t, f, text);
}

const uint32_t *rxns_pixels(int *width, int *height, int *stride, int *changed)
{
	uint8_t *ptr = NULL;
	int linelen = 0;

	if (active != NULL && active->redraw)
		redraw(active);
	nsfb_get_buffer(surface, &ptr, &linelen);
	*width = view_w;
	*height = view_h;
	*stride = linelen / 4;
	*changed = pixels_changed;
	pixels_changed = false;
	return (const uint32_t *)ptr;
}

int rxns_caret(int *x, int *y, int *h)
{
	if (active == NULL || !active->caret)
		return 0;
	*x = active->cx - active->scrollx;
	*y = active->cy - active->scrolly;
	*h = active->ch;
	return 1;
}

void rxns_clipboard_offer(const char *text)
{
	free(clip_in);
	clip_in = text != NULL ? strdup(text) : NULL;
}

char *rxns_clipboard_take(void)
{
	char *t = clip_out;
	clip_out = NULL;
	return t;
}

void rxns_free(void *p)
{
	free(p);
}

static char **complete_out;
static int complete_n, complete_max;
static const char *complete_prefix;

static bool complete_one(struct nsurl *url, const struct url_data *data)
{
	(void)data;
	if (complete_n >= complete_max)
		return false;
	complete_out[complete_n] = strdup(nsurl_access(url));
	if (complete_out[complete_n] != NULL)
		complete_n++;
	return true;
}

int rxns_complete(const char *prefix, char **out, int max)
{
	complete_out = out;
	complete_n = 0;
	complete_max = max;
	complete_prefix = prefix;
	if (prefix != NULL && *prefix != '\0' && max > 0)
		urldb_iterate_partial(prefix, complete_one);
	return complete_n;
}

int rxns_download(int i, struct rxns_download *d)
{
	struct gui_download_window *dw = downloads;
	while (dw != NULL && i-- > 0)
		dw = dw->next;
	if (dw == NULL)
		return 0;
	d->name = dw->name;
	d->path = dw->path;
	d->done = dw->done;
	d->total = dw->total;
	d->state = dw->state;
	d->error = dw->error;
	return 1;
}

const char *rxns_message(void)
{
	if (!have_message)
		return NULL;
	have_message = false;
	return message;
}

/* ---- WF2 (2026-12-04): the right-click menu, history, downloads ---- */

int rxns_download_cancel(int i)
{
	struct gui_download_window *dw = downloads;
	while (dw != NULL && i-- > 0)
		dw = dw->next;
	if (dw == NULL || (dw->state != 0 && dw->state != 2 && dw->state != 4))
		return 0;
	int was = dw->state;
	dw->state = 3;
	snprintf(dw->error, sizeof dw->error, "cancelled");
	if (dw->has_thread) {
		dw->stop = 2;	/* downloads_poll removes the part when it stops */
	} else if (was != 0) {
		unlink(dw->part);	/* paused or failed: only its part */
	} else {
		if (dw->f != NULL) {
			fclose(dw->f);
			dw->f = NULL;
			unlink(dw->part);
		}
		if (dw->ctx != NULL) {
			download_context_abort(dw->ctx);
			dw->ctx = NULL;
		}
	}
	printf("browser: download cancelled %s\n", dw->name);
	fflush(stdout);
	return 1;
}

/* ---- pause and resume (2026-12-23) ---- */

struct resume_io {
	struct gui_download_window *dw;
	FILE *f;
	CURL *c;
	long long from;
	int first;
};

static size_t resume_write(char *data, size_t size, size_t n, void *arg)
{
	struct resume_io *r = arg;
	struct gui_download_window *dw = r->dw;
	size_t len = size * n;
	if (r->first) {
		long code = 0;
		curl_off_t cl = -1;
		r->first = 0;
		curl_easy_getinfo(r->c, CURLINFO_RESPONSE_CODE, &code);
		curl_easy_getinfo(r->c, CURLINFO_CONTENT_LENGTH_DOWNLOAD_T, &cl);
		if (code != 206 && r->from > 0) {
			/* the whole file instead of the rest: from the start */
			fflush(r->f);
			if (ftruncate(fileno(r->f), 0) != 0)
				return 0;
			rewind(r->f);
			r->from = 0;
			dw->done = 0;
		}
		if (cl > 0)
			dw->total = (unsigned long long)(r->from + cl);
	}
	if (fwrite(data, 1, len, r->f) != len)
		return 0;
	dw->done += len;
	return len;
}

static int resume_progress(void *arg, curl_off_t a, curl_off_t b, curl_off_t c, curl_off_t d)
{
	struct gui_download_window *dw = arg;
	(void)a; (void)b; (void)c; (void)d;
	return dw->stop != 0;
}

static void *resume_thread(void *arg)
{
	struct gui_download_window *dw = arg;
	struct resume_io r = { dw, NULL, NULL, 0, 1 };
	int end = 2;
	r.f = fopen(dw->part, "ab");
	if (r.f == NULL) {
		snprintf(dw->thread_error, sizeof dw->thread_error, "%s", strerror(errno));
		__atomic_store_n(&dw->thread_end, 2, __ATOMIC_RELEASE);
		return NULL;
	}
	fseek(r.f, 0, SEEK_END);
	r.from = ftell(r.f);
	if (r.from < 0)
		r.from = 0;
	dw->done = (unsigned long long)r.from;
	r.c = curl_easy_init();
	if (r.c == NULL) {
		fclose(r.f);
		snprintf(dw->thread_error, sizeof dw->thread_error, "no curl handle");
		__atomic_store_n(&dw->thread_end, 2, __ATOMIC_RELEASE);
		return NULL;
	}
	curl_easy_setopt(r.c, CURLOPT_URL, dw->url);
	curl_easy_setopt(r.c, CURLOPT_FOLLOWLOCATION, 1L);
	curl_easy_setopt(r.c, CURLOPT_RESUME_FROM_LARGE, (curl_off_t)r.from);
	curl_easy_setopt(r.c, CURLOPT_WRITEFUNCTION, resume_write);
	curl_easy_setopt(r.c, CURLOPT_WRITEDATA, &r);
	curl_easy_setopt(r.c, CURLOPT_NOPROGRESS, 0L);
	curl_easy_setopt(r.c, CURLOPT_XFERINFOFUNCTION, resume_progress);
	curl_easy_setopt(r.c, CURLOPT_XFERINFODATA, dw);
	curl_easy_setopt(r.c, CURLOPT_FAILONERROR, 1L);
	curl_easy_setopt(r.c, CURLOPT_CAINFO, "/etc/ssl/certs/ca-certificates.crt");
	curl_easy_setopt(r.c, CURLOPT_CONNECTTIMEOUT, 30L);
	curl_easy_setopt(r.c, CURLOPT_LOW_SPEED_LIMIT, 1L);
	curl_easy_setopt(r.c, CURLOPT_LOW_SPEED_TIME, 60L);
	curl_easy_setopt(r.c, CURLOPT_USERAGENT, "NetSurf");
	if (dw->cookie != NULL)
		curl_easy_setopt(r.c, CURLOPT_COOKIE, dw->cookie);
	CURLcode rc = curl_easy_perform(r.c);
	int closed = fclose(r.f) == 0;
	long code = 0;
	curl_easy_getinfo(r.c, CURLINFO_RESPONSE_CODE, &code);
	/* every byte in (its length known), even if a pause stopped the
	 * transfer before the connection closed */
	int whole = dw->total > 0 && dw->done >= dw->total;
	if (dw->stop == 2)
		end = 3;
	else if ((rc == CURLE_OK || whole) && closed)
		end = 1;	/* finished, even if a pause came at the end */
	else if (code == 416 && r.from > 0 && closed &&
		 (dw->total == 0 || (unsigned long long)r.from >= dw->total))
		end = 1;	/* nothing after the part: it was whole already (a
				 * pause as it finished, before the connection
				 * closed, with no length to tell) */
	else if (dw->stop == 1)
		end = 4;
	else
		snprintf(dw->thread_error, sizeof dw->thread_error, "%s",
			 rc == CURLE_OK ? strerror(errno) : curl_easy_strerror(rc));
	curl_easy_cleanup(r.c);
	__atomic_store_n(&dw->thread_end, end, __ATOMIC_RELEASE);
	return NULL;
}

/* Thread downloads that ended: their state, file and message, here on the
 * main thread */
static void downloads_poll(void)
{
	for (struct gui_download_window *dw = downloads; dw != NULL; dw = dw->next) {
		if (!dw->has_thread || __atomic_load_n(&dw->thread_end, __ATOMIC_ACQUIRE) == 0)
			continue;
		pthread_join(dw->thread, NULL);
		dw->has_thread = 0;
		int end = dw->thread_end;
		dw->thread_end = 0;
		char msg[1200], a[32];
		if (end == 3 || dw->state == 3) {
			unlink(dw->part);	/* rxns_download_cancel said so already */
			continue;
		}
		if (end == 4) {
			dw->state = 4;
			printf("browser: download paused %s %llu\n", dw->name, dw->done);
			fflush(stdout);
			continue;
		}
		if (end == 1 && rename(dw->part, dw->path) == 0) {
			dw->state = 1;
			human(dw->done, a, sizeof a);
			snprintf(msg, sizeof msg, "Downloaded %s (%s) to Downloads", dw->name, a);
			printf("browser: downloaded %s %llu ok\n", dw->name, dw->done);
		} else {
			dw->state = 2;
			snprintf(dw->error, sizeof dw->error, "%s", end == 1 ? strerror(errno) : dw->thread_error);
			snprintf(msg, sizeof msg, "Download of %s failed: %s", dw->name, dw->error);
			printf("browser: downloaded %s %llu failed\n", dw->name, dw->done);
		}
		fflush(stdout);
		notify(msg);
	}
}

static struct gui_download_window *download_at(int i)
{
	struct gui_download_window *dw = downloads;
	while (dw != NULL && i-- > 0)
		dw = dw->next;
	return dw;
}

int rxns_download_pause(int i)
{
	struct gui_download_window *dw = download_at(i);
	if (dw == NULL || dw->state != 0 || dw->url == NULL)
		return 0;
	/* every byte in (its length known): it is finishing, not paused */
	if (dw->total > 0 && dw->done >= dw->total)
		return 0;
	if (dw->has_thread) {
		dw->stop = 1;	/* downloads_poll makes it paused */
		return 1;
	}
	dw->state = 4;
	if (dw->f != NULL) {
		fclose(dw->f);
		dw->f = NULL;
	}
	if (dw->ctx != NULL) {
		download_context_abort(dw->ctx);
		dw->ctx = NULL;
	}
	printf("browser: download paused %s %llu\n", dw->name, dw->done);
	fflush(stdout);
	return 1;
}

int rxns_download_resume(int i)
{
	struct gui_download_window *dw = download_at(i);
	if (dw == NULL || (dw->state != 4 && dw->state != 2) || dw->url == NULL || dw->has_thread)
		return 0;
	/* the site's cookies, as NetSurf would send them */
	free(dw->cookie);
	dw->cookie = NULL;
	nsurl *u;
	if (nsurl_create(dw->url, &u) == NSERROR_OK) {
		dw->cookie = urldb_get_cookie(u, true);
		nsurl_unref(u);
	}
	dw->stop = 0;
	dw->thread_end = 0;
	dw->error[0] = '\0';
	dw->state = 0;
	if (pthread_create(&dw->thread, NULL, resume_thread, dw) != 0) {
		dw->state = 2;
		snprintf(dw->error, sizeof dw->error, "cannot start");
		return 0;
	}
	dw->has_thread = 1;
	printf("browser: download resumed %s from %llu\n", dw->name, dw->done);
	fflush(stdout);
	return 1;
}

static char *dup_url(nsurl *u)
{
	return u != NULL ? strdup(nsurl_access(u)) : NULL;
}

int rxns_features(rxns_tab *t, int x, int y, struct rxns_features *f)
{
	struct browser_window_features bf;
	memset(f, 0, sizeof *f);
	memset(&bf, 0, sizeof bf);
	if (browser_window_get_features(t->bw, x + t->scrollx, y + t->scrolly, &bf) != NSERROR_OK)
		return 0;
	f->link = dup_url(bf.link);
	if (bf.link != NULL && bf.link_title != NULL && bf.link_title_length > 0)
		f->link_title = strndup(bf.link_title, bf.link_title_length);
	if (bf.object != NULL)
		f->image = dup_url(hlcache_handle_get_url(bf.object));
	f->editable = bf.form_features == CTX_FORM_TEXT;
	browser_editor_flags ef = browser_window_get_editor_flags(t->bw);
	f->can_copy = (ef & BW_EDITOR_CAN_COPY) != 0;
	f->can_cut = (ef & BW_EDITOR_CAN_CUT) != 0;
	f->can_paste = (ef & BW_EDITOR_CAN_PASTE) != 0;
	return 1;
}

void rxns_features_free(struct rxns_features *f)
{
	free(f->link);
	free(f->link_title);
	free(f->image);
	memset(f, 0, sizeof *f);
}

int rxns_save(rxns_tab *t, const char *text)
{
	nsurl *url, *ref = NULL;
	nserror ret;
	if (make_url(text, &url) != NSERROR_OK)
		return -1;
	struct hlcache_handle *h = browser_window_get_content(t->bw);
	if (h != NULL)
		ref = hlcache_handle_get_url(h);
	ret = browser_window_navigate(t->bw, url, ref, BW_NAVIGATE_DOWNLOAD, NULL, NULL, NULL);
	nsurl_unref(url);
	return ret == NSERROR_OK ? 0 : -1;
}

int rxns_source(rxns_tab *t, const char *path)
{
	struct hlcache_handle *h = browser_window_get_content(t->bw);
	size_t n = 0;
	const uint8_t *data;
	FILE *f;
	if (h == NULL || (data = content_get_source_data(h, &n)) == NULL)
		return -1;
	f = fopen(path, "wb");
	if (f == NULL)
		return -1;
	if (n > 0 && fwrite(data, 1, n, f) != n) {
		fclose(f);
		return -1;
	}
	return fclose(f) == 0 ? 0 : -1;
}

static struct rxns_visit *visits;
static int visits_n, visits_cap;

static bool visit_one(struct nsurl *url, const struct url_data *data)
{
	if (data->visits == 0 || data->last_visit == 0)
		return true;
	if (visits_n == visits_cap) {
		int cap = visits_cap ? visits_cap * 2 : 256;
		struct rxns_visit *v = realloc(visits, cap * sizeof *v);
		if (v == NULL)
			return false;
		visits = v;
		visits_cap = cap;
	}
	struct rxns_visit *v = &visits[visits_n++];
	v->url = strdup(nsurl_access(url));
	v->title = strdup(data->title != NULL ? data->title : "");
	v->time = (long long)data->last_visit;
	v->visits = (int)data->visits;
	return true;
}

int rxns_history(struct rxns_visit **out)
{
	visits = NULL;
	visits_n = visits_cap = 0;
	urldb_iterate_entries(visit_one);
	*out = visits;
	return visits_n;
}

void rxns_history_free(struct rxns_visit *v, int n)
{
	for (int i = 0; i < n; i++) {
		free(v[i].url);
		free(v[i].title);
	}
	free(v);
}

void rxns_history_forget(const char *text)
{
	nsurl *url;
	if (nsurl_create(text, &url) != NSERROR_OK)
		return;
	urldb_reset_url_visit_data(url);
	nsurl_unref(url);
}

static bool forget_one(struct nsurl *url, const struct url_data *data)
{
	if (data->visits != 0)
		urldb_reset_url_visit_data(url);
	return true;
}

void rxns_history_clear(void)
{
	urldb_iterate_entries(forget_one);
}

/* ---- WF3 (2026-12-04) ---- */

void rxns_private(int on, int clear_cookies)
{
	private_mode = on;
	clear_cookies_on_exit = clear_cookies;
}

int rxns_option(const char *name, int value)
{
	if (strcmp(name, "javascript") == 0)
		nsoption_set_bool(enable_javascript, value != 0);
	else if (strcmp(name, "images") == 0) {
		nsoption_set_bool(foreground_images, value != 0);
		nsoption_set_bool(background_images, value != 0);
	} else if (strcmp(name, "do_not_track") == 0)
		nsoption_set_bool(do_not_track, value != 0);
	else if (strcmp(name, "referer") == 0)
		nsoption_set_bool(send_referer, value != 0);
	else if (strcmp(name, "font_size") == 0)
		nsoption_set_int(font_size, value);
	else if (strcmp(name, "font_min_size") == 0)
		nsoption_set_int(font_min_size, value);
	else if (strcmp(name, "clear_cookies_on_exit") == 0)
		clear_cookies_on_exit = value != 0;
	else
		return -1;
	return 0;
}

int rxns_page_state(rxns_tab *t)
{
	switch (browser_window_get_page_info_state(t->bw)) {
	case PAGE_STATE_INTERNAL:
		return RXNS_PAGE_INTERNAL;
	case PAGE_STATE_LOCAL:
		return RXNS_PAGE_LOCAL;
	case PAGE_STATE_INSECURE:
		return RXNS_PAGE_INSECURE;
	case PAGE_STATE_SECURE_OVERRIDE:
		return RXNS_PAGE_OVERRIDE;
	case PAGE_STATE_SECURE_ISSUES:
		return RXNS_PAGE_MIXED;
	case PAGE_STATE_SECURE:
		return RXNS_PAGE_SECURE;
	default:
		return RXNS_PAGE_UNKNOWN;
	}
}

/* The cookies matched: their domain, path and name copied out, so they can
 * be deleted after the walk (the list changes when one is) */
struct cookie_ref {
	char *domain, *path, *name;
};
static struct cookie_ref *crefs;
static int crefs_n, crefs_cap;
static const char *c_host;
static long long c_since;

/* host ends with domain (".example.com" or "example.com") at a dot */
static bool domain_matches(const char *host, const char *domain)
{
	if (*domain == '.')
		domain++;
	size_t h = strlen(host), d = strlen(domain);
	if (d > h)
		return false;
	if (strcasecmp(host + h - d, domain) != 0)
		return false;
	return h == d || host[h - d - 1] == '.';
}

static bool cookie_one(const struct cookie_data *c)
{
	if (c_host != NULL && !domain_matches(c_host, c->domain))
		return true;
	if (c_since > 0 && (long long)c->last_used < c_since)
		return true;
	if (crefs_n == crefs_cap) {
		int cap = crefs_cap ? crefs_cap * 2 : 64;
		struct cookie_ref *n = realloc(crefs, cap * sizeof *n);
		if (n == NULL)
			return false;
		crefs = n;
		crefs_cap = cap;
	}
	crefs[crefs_n].domain = strdup(c->domain);
	crefs[crefs_n].path = strdup(c->path);
	crefs[crefs_n].name = strdup(c->name);
	crefs_n++;
	return true;
}

int rxns_cookies(const char *host, long long since, int remove)
{
	crefs_n = 0;
	c_host = host != NULL && *host != '\0' ? host : NULL;
	c_since = since;
	urldb_iterate_cookies(cookie_one);
	int n = crefs_n;
	for (int i = 0; i < crefs_n; i++) {
		if (remove)
			urldb_delete_cookie(crefs[i].domain, crefs[i].path, crefs[i].name);
		free(crefs[i].domain);
		free(crefs[i].path);
		free(crefs[i].name);
	}
	crefs_n = 0;
	c_host = NULL;
	return n;
}

void rxns_cache_clear(void)
{
	llcache_clean(true);
}

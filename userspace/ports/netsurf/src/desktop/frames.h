/*
 * Copyright 2006 Richard Wilson <info@tinct.net>
 *
 * This file is part of NetSurf, http://www.netsurf-browser.org/
 *
 * NetSurf is free software; you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation; version 2 of the License.
 *
 * NetSurf is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU General Public License for more details.
 *
 * You should have received a copy of the GNU General Public License
 * along with this program.  If not, see <http://www.gnu.org/licenses/>.
 */

/**
 * \file
 * Frame and frameset creation and manipulation (interface).
 */

#ifndef NETSURF_DESKTOP_FRAMES_H_
#define NETSURF_DESKTOP_FRAMES_H_

struct scrollbar_msg_data;
struct content_html_iframe;
struct content_html_frames;

/**
 * Create and open iframes for a browser window.
 *
 * \param bw The browser window to create iframes for.
 * \return NSERROR_OK or error code on faliure.
 */
nserror browser_window_create_iframes(struct browser_window *bw);

/**
 * Recalculate iframe positions following a resize.
 *
 * \param bw The browser window to reposition iframes for
 */
void browser_window_recalculate_iframes(struct browser_window *bw);

/**
 * Invalidate an iframe causing a redraw.
 *
 * \param bw The browser window to invalidate
 */
nserror browser_window_invalidate_iframe(struct browser_window *bw);

/**
 * Destroy iframes opened in browser_window_create_iframes()
 *
 * \param bw The browser window to destroy iframes for.
 * \return NSERROR_OK
 */
nserror browser_window_destroy_iframes(struct browser_window *bw);

/**
 * Detach a window's iframes from its content's boxes, before the content
 * rebuilds its box tree (Rustica, 2026-11-30: a document changed by
 * JavaScript after it was laid out)
 */
void browser_window_unlink_iframes(struct browser_window *bw);

/**
 * Attach a window's iframes to its content's rebuilt boxes, before they are
 * laid out (the layout places them): when the content still has the same
 * iframes, in the same order with the same URLs, which are then kept, not
 * fetched again. Returns false, linking nothing, when they differ: the
 * caller destroys them and creates them again once laid out
 */
bool browser_window_relink_iframes(struct browser_window *bw);

/**
 * Create and open a frameset for a browser window.
 *
 * \param[in,out] bw The browser window to create the frameset for
 * \return NSERROR_OK or error code on faliure
 */
nserror browser_window_create_frameset(struct browser_window *bw);

void browser_window_recalculate_frameset(struct browser_window *bw);
bool browser_window_frame_resize_start(struct browser_window *bw,
		browser_mouse_state mouse, int x, int y,
		browser_pointer_shape *pointer);
void browser_window_resize_frame(struct browser_window *bw, int x, int y);

void browser_window_scroll_callback(void *client_data,
		struct scrollbar_msg_data *scrollbar_data);


/**
 * Create, remove, and update browser window scrollbars
 *
 * \param  bw    The browser window
 */
void browser_window_handle_scrollbars(struct browser_window *bw);

#endif

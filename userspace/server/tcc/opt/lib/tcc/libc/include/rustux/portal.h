// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// The file chooser (FoxDen step FD6, docs/FOXDEN.md "The file chooser").
//
// An app in its sandbox has no path to the user's files. It asks: the
// user is shown a file chooser (by appctl, which started the app), picks
// a file or says no, and the app gets a file descriptor for that file
// alone (not its folder, not its path). Without a files: permission this
// is the only way an app reaches the user's files.
//
//   int fd = rx_portal_open("Open a note", "*.txt *.md", name, sizeof name);
//   if (fd >= 0) { read(fd, ...); close(fd); }
//
// Both return the descriptor (rx_portal_open: read only; rx_portal_save:
// write only, the file emptied or made), with the file's name (no folder)
// in name; -ECANCELED when the user said no, -ENOSYS when the program was
// not started by appctl (no chooser to ask), another negative errno when
// the file could not be opened. One question at a time.

#pragma once

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

// patterns: "*.txt *.md" (what the chooser shows first), or 0 for any file
int rx_portal_open(const char *title, const char *patterns, char *name, size_t cap);
// A file dropped on the app's window (its path from the drop, 2026-12-22):
// the chooser opens on that file, so the user says Open to give it (the
// app's word for what was dropped is not enough); read only, as open
int rx_portal_drop(const char *title, const char *path, char *name, size_t cap);
// suggested: the name the chooser offers ("note.txt"), or 0
int rx_portal_save(const char *title, const char *suggested, char *name, size_t cap);
// A file in one of the folders the app was given (its files: permissions)
// opened with the app the user has for its type (launch), or shown in Files
// (reveal; a folder opened there): 0, or a negative errno (-EACCES outside
// those folders, -ENOENT, -ENOSYS without appctl). 2026-12-04, the
// browser's downloads.
int rx_portal_launch(const char *path);
int rx_portal_reveal(const char *path);
// Settings opened at one of its sections the user decides in for apps
// ("default apps"): 0, or a negative errno (-EACCES for another section)
int rx_portal_settings(const char *section);
// Another window of this app, started as any start (its own sandbox) with
// one argument (NULL or "": none): 0, or a negative errno
int rx_portal_again(const char *arg);
// An http:// or https:// address opened in the user's web browser (the
// default one), as a link clicked there (docs/WEBAPPS.md: a web app's link
// to another site): 0, or a negative errno (-EINVAL for another address)
int rx_portal_url(const char *url);

#ifdef __cplusplus
}
#endif

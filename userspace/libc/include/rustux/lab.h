// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// FoxLabs' assistant for apps (AI4, 2026-12-22; docs/LAB.md "Questions
// from apps"): one request to /svc/lab-app, which an app's sandbox holds
// when it has the lab permission (or the image's /usr/lib/sandbox/lab
// lists it). labd answers there with no tools: the model sees only what
// the app sends.
#ifndef RUSTUX_LAB_H
#define RUSTUX_LAB_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

// One request, a JSON object on one line ({"op":"status"} or
// {"op":"ask","text":"..."}); its answer into out (NUL-terminated): labd's
// events, a JSON object a line, the last {"event":"done",...} or
// {"event":"error","error":"..."}. The bytes written, or -1 with errno
// ENOENT (no /svc/lab-app here: the app has not the permission, or labd
// is not running), EIO (labd went away), ETIMEDOUT (no answer in
// `seconds`). An answer longer than cap is cut.
int rx_lab_app(const char *request, char *out, size_t cap, int seconds);

#ifdef __cplusplus
}
#endif

#endif

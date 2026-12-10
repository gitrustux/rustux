#!/usr/bin/env python3
# Copyright 2026 The Rustux Authors
#
# Use of this source code is governed by a MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT
#
# The icons of the apps added in AP1 (2026-12-10): the Clock, Notes,
# Screenshot and the Log Viewer, 64x64 PNGs in the style of the
# Calculator's (a rounded square of one color, a light drawing on it).
# Needs cairocffi (pip install cairocffi). Run from the repository's top:
#   python3 scripts/make-ap1-icons.py
import math
import cairocffi as cairo

S = 64


def base(bg):
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, S, S)
    c = cairo.Context(surf)
    r, x, y, w, h = 12, 4, 4, 56, 56
    c.new_sub_path()
    c.arc(x + w - r, y + r, r, -math.pi / 2, 0)
    c.arc(x + w - r, y + h - r, r, 0, math.pi / 2)
    c.arc(x + r, y + h - r, r, math.pi / 2, math.pi)
    c.arc(x + r, y + r, r, math.pi, 3 * math.pi / 2)
    c.close_path()
    c.set_source_rgb(*bg)
    c.fill()
    return surf, c


def rgb(h):
    return tuple(int(h[i:i + 2], 16) / 255 for i in (0, 2, 4))


def clock(path):
    surf, c = base(rgb("4F7BE8"))
    c.arc(32, 32, 19, 0, 2 * math.pi)
    c.set_source_rgb(1, 1, 1)
    c.fill()
    c.set_source_rgb(*rgb("24314F"))
    for i in range(12):
        a = i * math.pi / 6
        r0 = 15 if i % 3 else 13
        c.move_to(32 + r0 * math.sin(a), 32 - r0 * math.cos(a))
        c.line_to(32 + 17 * math.sin(a), 32 - 17 * math.cos(a))
        c.set_line_width(1.6 if i % 3 else 2.4)
        c.stroke()
    c.set_line_cap(cairo.LINE_CAP_ROUND)
    c.set_line_width(3)
    c.move_to(32, 32)
    c.line_to(32 + 9 * math.sin(math.radians(300)), 32 - 9 * math.cos(math.radians(300)))
    c.stroke()
    c.set_line_width(2.2)
    c.move_to(32, 32)
    c.line_to(32 + 14 * math.sin(math.radians(60)), 32 - 14 * math.cos(math.radians(60)))
    c.stroke()
    c.set_source_rgb(*rgb("E8544F"))
    c.arc(32, 32, 2.5, 0, 2 * math.pi)
    c.fill()
    surf.write_to_png(path)


def notes(path):
    surf, c = base(rgb("F2B53A"))
    c.set_source_rgb(1, 0.98, 0.9)
    c.rectangle(16, 12, 32, 40)
    c.fill()
    c.set_source_rgb(*rgb("C98A12"))
    c.rectangle(16, 12, 32, 7)
    c.fill()
    c.set_source_rgb(*rgb("7A6440"))
    c.set_line_width(2)
    for i, w in enumerate([22, 24, 18, 21]):
        y = 26 + i * 6.5
        c.move_to(21, y)
        c.line_to(21 + w, y)
        c.stroke()
    surf.write_to_png(path)


def screenshot(path):
    surf, c = base(rgb("2BA59A"))
    c.set_source_rgb(1, 1, 1)
    c.set_line_width(3.5)
    c.set_line_cap(cairo.LINE_CAP_ROUND)
    for (x, y, dx, dy) in [(14, 14, 1, 1), (50, 14, -1, 1), (14, 50, 1, -1), (50, 50, -1, -1)]:
        c.move_to(x, y + 9 * dy)
        c.line_to(x, y)
        c.line_to(x + 9 * dx, y)
        c.stroke()
    # a small camera in the middle
    c.rectangle(22, 27, 20, 14)
    c.fill()
    c.rectangle(28, 24, 8, 4)
    c.fill()
    c.set_source_rgb(*rgb("2BA59A"))
    c.arc(32, 34, 4.5, 0, 2 * math.pi)
    c.fill()
    surf.write_to_png(path)


def logviewer(path):
    surf, c = base(rgb("3A4255"))
    rows = [("8FD18B", 30), ("8FD18B", 24), ("F2C14E", 28), ("8FD18B", 20), ("EF6B6B", 26)]
    for i, (dot, w) in enumerate(rows):
        y = 16 + i * 8
        c.set_source_rgb(*rgb(dot))
        c.arc(16, y, 2.6, 0, 2 * math.pi)
        c.fill()
        c.set_source_rgb(0.86, 0.88, 0.93)
        c.set_line_width(2.4)
        c.set_line_cap(cairo.LINE_CAP_ROUND)
        c.move_to(23, y)
        c.line_to(23 + w, y)
        c.stroke()
    surf.write_to_png(path)


clock("userspace/apps/org.rustica.clock/icon.png")
notes("userspace/apps/org.rustica.notes/icon.png")
screenshot("userspace/apps/org.rustica.screenshot/icon.png")
logviewer("files/usr/share/icons/rustica/logviewer.png")
print("made the AP1 icons")

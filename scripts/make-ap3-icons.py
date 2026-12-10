#!/usr/bin/env python3
# Copyright 2026 The Rustux Authors
#
# Use of this source code is governed by a MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT
#
# The icons of AP3's apps (2026-12-10): the Document Viewer and Welcome,
# 64x64 PNGs in the style of make-ap1-icons.py. Needs cairocffi. Run from
# the repository's top: python3 scripts/make-ap3-icons.py
import math
import cairocffi as cairo

S = 64


def rgb(h):
    return tuple(int(h[i:i + 2], 16) / 255 for i in (0, 2, 4))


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
    c.set_source_rgb(*rgb(bg))
    c.fill()
    return surf, c


def documents(path):
    surf, c = base("C8402E")
    # a page with a folded corner and lines of text
    c.set_source_rgb(1, 1, 1)
    c.move_to(17, 11); c.line_to(39, 11); c.line_to(48, 20); c.line_to(48, 53); c.line_to(17, 53); c.close_path(); c.fill()
    c.set_source_rgb(*rgb("F2C2B8"))
    c.move_to(39, 11); c.line_to(39, 20); c.line_to(48, 20); c.close_path(); c.fill()
    c.set_source_rgb(*rgb("9A3324"))
    for i, w in enumerate((24, 24, 18, 24, 14)):
        c.rectangle(21, 25 + i * 5.5, w, 2.2); c.fill()
    surf.write_to_png(path)


def welcome(path):
    surf, c = base("2F7DD1")
    # a five-pointed star over a sun's rays
    c.set_source_rgba(1, 1, 1, 0.35)
    for i in range(12):
        a = i * math.pi / 6
        c.move_to(32 + 14 * math.cos(a), 32 + 14 * math.sin(a))
        c.line_to(32 + 24 * math.cos(a), 32 + 24 * math.sin(a))
    c.set_line_width(3); c.set_line_cap(cairo.LINE_CAP_ROUND); c.stroke()
    c.set_source_rgb(1, 1, 1)
    for i in range(10):
        r = 15 if i % 2 == 0 else 6.5
        a = -math.pi / 2 + i * math.pi / 5
        (c.move_to if i == 0 else c.line_to)(32 + r * math.cos(a), 33 + r * math.sin(a))
    c.close_path(); c.fill()
    surf.write_to_png(path)


documents("userspace/apps/org.rustica.documents/icon.png")
welcome("userspace/apps/org.rustica.welcome/icon.png")
print("made the AP3 icons")

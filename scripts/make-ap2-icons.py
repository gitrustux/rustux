#!/usr/bin/env python3
# Copyright 2026 The Rustux Authors
#
# Use of this source code is governed by a MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT
#
# The icons of AP2's apps (2026-12-10): Music and the Archive Manager,
# 64x64 PNGs in the style of make-ap1-icons.py. Needs cairocffi. Run from
# the repository's top: python3 scripts/make-ap2-icons.py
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


def music(path):
    surf, c = base("E0457B")
    c.set_source_rgb(1, 1, 1)
    # two notes joined by a beam
    c.save(); c.translate(24, 44); c.scale(1.25, 1); c.arc(0, 0, 5.5, 0, 2 * math.pi); c.restore(); c.fill()
    c.save(); c.translate(42, 40); c.scale(1.25, 1); c.arc(0, 0, 5.5, 0, 2 * math.pi); c.restore(); c.fill()
    c.rectangle(29, 16, 3, 28); c.fill()
    c.rectangle(47, 12, 3, 28); c.fill()
    c.move_to(29, 16); c.line_to(50, 12); c.line_to(50, 18); c.line_to(29, 22); c.close_path(); c.fill()
    surf.write_to_png(path)


def archives(path):
    surf, c = base("B07A3C")
    c.set_source_rgb(*rgb("F4E2C4"))
    c.rectangle(14, 20, 36, 30); c.fill()
    c.set_source_rgb(*rgb("E6CDA2"))
    c.rectangle(12, 14, 40, 9); c.fill()
    # the zip's teeth down the middle
    c.set_source_rgb(*rgb("6B4A22"))
    for i in range(6):
        y = 14 + i * 5
        c.rectangle(29 if i % 2 else 32, y, 3, 3); c.fill()
    c.rectangle(28, 44, 8, 6); c.fill()
    surf.write_to_png(path)


music("userspace/apps/org.rustica.music/icon.png")
archives("files/usr/share/icons/rustica/archives.png")
print("made the AP2 icons")

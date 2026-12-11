#!/usr/bin/env python3
# Copyright 2026 The Rustux Authors
#
# Use of this source code is governed by a MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT
#
# FoxLabs' icon (LB2, 2026-12-10): a beaker, for the menu (the panel draws its own),
# 64x64 PNGs in the style of make-ap1-icons.py. Needs cairocffi. Run from
# the repository's top: python3 scripts/make-lb2-icons.py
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


def foxlabs(path):
    surf, c = base("1F1B2E")
    # the liquid: violet to cyan, as BlackFox's fox
    g = cairo.LinearGradient(0, 36, 64, 54)
    g.add_color_stop_rgb(0, *rgb("BD93F9"))
    g.add_color_stop_rgb(1, *rgb("5FD4E6"))
    c.move_to(23, 36); c.line_to(41, 36); c.line_to(49, 52); c.line_to(15, 52); c.close_path()
    c.set_source(g); c.fill()
    # bubbles
    c.set_source_rgba(1, 1, 1, 0.8)
    for (x, y, r) in ((28, 46, 2.2), (35, 42, 1.6), (38, 48, 1.3)):
        c.arc(x, y, r, 0, 2 * math.pi); c.fill()
    # the glass
    c.set_source_rgb(*rgb("F2F0FA"))
    c.set_line_width(3.2); c.set_line_join(cairo.LINE_JOIN_ROUND)
    c.move_to(26, 12); c.line_to(38, 12); c.line_to(38, 27); c.line_to(52, 54); c.line_to(12, 54); c.line_to(26, 27); c.close_path(); c.stroke()
    c.set_line_cap(cairo.LINE_CAP_ROUND)
    c.move_to(22, 12); c.line_to(42, 12); c.stroke()
    surf.write_to_png(path)


foxlabs("files/usr/share/icons/rustica/foxlabs.png")
print("made the LB2 icon")

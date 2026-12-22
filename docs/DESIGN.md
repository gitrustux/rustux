# Rustica's design system

The values the desktop and its apps are drawn with (2026-12-22, plan
0.2.58's V1; `docs/design/plan-0.2.58.md` "The look"). The toolkit
(`userspace/rust/rustica-ui`) and the compositor
(`userspace/c-progs/compositor.c`) use them; an app that draws with the
toolkit follows them without code of its own. The style is the owner's
photos' (COSMIC's tiled desktop, KDE Plasma's overview): off-black
windows, Rustica's purple accent, flat rounded controls. Their icons and
artwork are not copied; Rustica's name, logo, fox and icons stay.

## Colours (the BlackFox theme, the default)

A theme is a file of tokens (`/usr/share/rustica/themes/NAME.theme`,
`docs/SESSION.md` "Themes"); BlackFox's since 2026-12-22:

| Token | Value | Used for |
|---|---|---|
| `bg` | `#1B1B1F` | a window's background; its title bar (merged with it) |
| `surface` | `#242428` | raised parts: cards, buttons, menus, dialogs, fields, toasts |
| `surface-raised` | `#2D2D32` | a part raised again (a card's header, an unfocused window's border) |
| `surface-hover` | `#37373D` | under the pointer; a title bar button's light |
| `border` | `#3A3A41` | lines between parts, a control's outline |
| `text` | `#F8F8F2` | text |
| `text-muted` | `#A3A3AD` | secondary text, an unfocused window's title |
| `primary` | `#BD93F9` | the accent: the focused window's outline (the active hint), the default button, a selected item's line, links |
| `primary-hover` | `#D0ADFF` | the accent under the pointer |
| `accent` | `#FF79C6` | a second accent (rare) |
| `selection` | `#3D2C63` | selected rows and text |
| `success`, `warning`, `danger`, `info` | `#50FA7B`, `#F1FA8C`, `#FF5555`, `#8BE9FD` | outcomes; `danger` also the close button's light |
| `taskbar` | `#131316` | the panel |
| `fox`, `fox-end` | `#E040FB`, `#29B6F6` | the fox (the menu button, FoxDen) |

The backgrounds are neutral greys (no purple in them, as before
2026-12-22's `#0B0A10`/`#16141E`); the purple is the accent's alone. The
other themes (Rustica, Dracula, Forest, Arctic, Sakura) keep their own
colours and get the same shapes.

## Shapes and sizes

At scale 1 (the toolkit's `u()` multiplies them by the scale):

- **Controls**: one height (`row_h()`: the line and 12 px), corners
  rounded 6 px, a 1 px outline in `border` (the accent when focused);
  flat: no gradients, no bevels. Hover: `surface-hover`; pressed:
  `selection`.
- **Spacing**: 8 px between controls, 12 px inside cards and dialogs,
  16-24 px around a page's content.
- **Menus and pop-ups**: rounded corners, a little space around their
  items.
- **Windows** (the compositor):
  - The title bar is 24 px, the window's own colour (`bg`), so it and the
    app's header read as one.
  - Corners are rounded 8 px.
  - A soft shadow reaches 14 px, 3 px down, at most about 40% dark.
  - The title bar buttons are flat symbols that light up under the
    pointer: a disc in `surface-hover`, the close button's in `danger`.
  - The focused window has a 1 px outline in `primary` (the active hint;
    `active_hint=0` in the appearance file turns it off).
  - Maximised and full-screen windows have no corners and no shadow.
- **Text**: the system font at 16 px (`font_px()`), bold for headings;
  muted text for what is secondary.
- **Cards** (0.2.61, A2): a page's settings in groups, each a rounded
  panel (`Ui::group(name, title, ...)`: corners 10 px, between `bg` and
  `surface`, a faint outline, 14 px inside, its title in bold) instead of
  lines between them; `Ui::note(text)` is a muted paragraph that wraps,
  for what a group does. Settings' pages (Appearance, Panel, Network) and
  System Monitor's use them. FoxDen's app cards (A1) are 92 px tall,
  rounded 10 px, with a 52 px icon, the badge beside the name and two
  lines of summary; under the pointer they light and take an accent
  outline.

## Where they live

- `files/usr/share/rustica/themes/blackfox.theme` and the built-in copy
  (`rustica-ui/src/ui.rs` `BLACKFOX`, `c-progs/themefile.h`
  `theme_builtin`): the colours.
- `rustica-ui/src/ui.rs`: the controls (`button`, `button_ex`,
  `text_field`, `table`, `checkbox`, `group`, `note`, ...); a table's
  `Icon::Dot(colour)` is a status dot (FoxLabs' outcomes, A4).
- `compositor.c`: the window frame (`draw_window`, `draw_shadow`,
  `corners_cut`), the title bar's buttons (`hot_win`, `disc`).

## Dialogs and the overflow check (0.2.62, G4)

The toolkit's `dialog` (every app's confirmations) makes its box wide
enough for the title, the message and the row of buttons (it made it as
wide as the message only, so FoxLabs' "Clear every report?" ran its three
buttons out of the box on the left); in a window too narrow for that the
message wraps by word and the buttons go on two rows.

`RX_UI_CHECK=overflow` in a program's environment turns on a check in the
toolkit: text that starts inside its layout's column or row and runs past
its right edge (or the window's), and a dialog's button outside its box,
each said once on stderr as `ui: overflow: PROGRAM: WHAT`. Text drawn in a
clip (lists, editors, the browser's page) is cut on purpose and not
counted. `scripts/run-ui-overflow-test.sh` starts the apps that come with
the system with it on, tiled to half the screen and maximized (`TESTS.md`).

## Tests

The tests that look for the theme's colours on the screen use the
values above (`scripts/run-*-test.sh`: `0x1B1B1F` a window's background,
`0x242428` a raised part such as a menu, the lock screen's box or a
toast).

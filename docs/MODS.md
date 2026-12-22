# Mods (0.2.62, P1)

A mod changes how the desktop looks. It is a package of its own kind,
`Kind: mod`, beside apps: data only (no program, no scripts), so it needs
no sandbox. The first slots a mod can fill are **themes** and
**wallpapers**.

## A mod package

```
my-mod/
  RPG/control
  themes/night.theme          the theme slot: NAME.theme files
  wallpapers/lake.jpg         the wallpaper slot: .png .jpg .jpeg .qoi
```

```
Package: io.github.alice.night
Version: 1.0-1
Architecture: all
Kind: mod
Mod-Slots: theme wallpaper
Mod-Name: Night
Maintainer: Alice <alice@example.org>
Description: A dark blue theme and a lake at night
 Longer text for FoxDen's page.
```

`rpg build my-mod` makes `io.github.alice.night_1.0-1_all.rpg`; its files
go to `/mods/ID/`. rpg (`userspace/rust/rpg/src/modpkg.rs`) refuses a mod
that:

- has a name that is not reverse DNS (as an app's ID);
- has relations to other packages, or scripts;
- has anything outside `/mods/ID`, links, or files with executable or
  set-user bits;
- names a slot this system does not read in `Mod-Slots`, or a slot whose
  folder is empty;
- has a file in a slot's folder that is not of that slot (a theme that is
  not `key=#RRGGBB` lines with an optional `name=`, a picture of another
  type).

A theme file is the system's format (`docs/SESSION.md` "Themes"): its file
name is the theme's ID, `name=` what Settings shows.

## Where they are used

| Slot | Read by |
|------|---------|
| theme | the toolkit (`rustica-ui` `theme_named`, `list_themes`), the C programs' `themefile.h` (`theme_load_system`: the compositor, `theme`, the console, appctl for sandboxed apps): a user's own theme of that name first, then the system's, then the mods' (by mod ID); Settings > Appearance lists them after the system's; `theme list` says "(from the mod ID)" |
| wallpaper | Settings > Appearance, "From mods": made into the wallpaper as a picture of the user's is (`settings --wallpaper FILE`) |

Removing a mod removes its themes from the lists; a desktop that used one
falls back to BlackFox, a wallpaper made from one stays (it is a copy in
the user's folder).

## Who installs them, and from where

Mods come from app sources, signed with an apps key, as apps do
(`rpg index` of an apps repository takes them; FoxDen lists them with the
apps, its "Open" being Settings > Appearance). The installer service lets
anyone install, update and remove one from an app source (as an app that
asks for no `files:home` or `system`); a mod from a package file needs an
administrator, as an app's does, unless `rpg config outside anyone`.
They are installed for everyone, in `/mods`: what a user picks stays that
user's (their `~/.config/rustica.conf`).

Publishing one: rpg before 2026-12-09 refused a whole index holding a kind
it did not know (later ones pass over it, `docs/FOXDEN.md`), so the first
mod in the apps repository stops app updates on a system that old. None
is published yet (`publish-apps.sh` publishes `userspace/apps/`, which has
no mod); the driver packages went to a repository of their own for the
same reason (`docs/DRIVERS.md`).

Changed with it: web apps (`Kind: webapp`) were counted as system packages
by the installer service, so installing one from FoxDen asked for an
administrator; they are apps there now, as in rpg.

## Not yet

- Fonts and icon packs (M2-M5): rpg refuses those slots until something
  reads them. Fonts need the browser's font list (`ports/servo`
  `rustux_font_list.rs`) and the sandbox's view to take `/mods`; icon
  packs need the desktop to look icons up by name, which it does not.
- Per-user installs (`~/.local/share/mods`): mods are installed for all.
- Automatic updates of mods in the background (apps' FD6): `rpg upgrade`
  and FoxDen's Update do it.
- A mod's preview picture in FoxDen.

## Test

`scripts/run-mod-test.sh` (`TESTS.md`): a mod built on the build machine
installed in QEMU; `theme list`; the desktop in its theme (the panel's
colour on the screen); its wallpaper on the desktop; removed.

# Web apps: a site in its own window (spec, 2026-12-22)

For Claude Code (the rxdev session). Written in the claude.ai session from
Guacable's existing wrappers (Capacitor for Android and iOS, Electron for
desktop, in `guacable.com/html/mobileApp`). Guacable (`com.guacable.app`,
the folder beside this file) is the first web app; the feature is general,
so any site can be packaged the same way.

## Why the browser has to do it

A Rustica app is a Rust program built by the store, with no crates, in a
sandbox. It cannot bring a web engine (Servo is about 100 MB and only the
browser has it), and a sandboxed app cannot start the browser with
arguments of its choosing. So a web app is **data, not a program**: a
`webapp` file, an icon and an optional bridge script, which the system
browser opens in an **app window**. Chrome's and Edge's "install as app"
work this way. It also means a web app has no code of its own to review,
build or sign as a program.

## The package: `Kind: webapp`

```
com.guacable.app/
  webapp        Id, Name, Summary, Version, Start-URL, Scope, Sign-In,
                Theme-Color, Icon, Categories, User-Agent-Append, Bridge,
                Window-Size, Window-Min-Size, Developer, Homepage, Support
  icon.png      square, 64x64 or larger (Guacable's is 256x256)
  bridge.js     optional: a script run on the app's own pages only
  RPG/control   Package (= Id), Version, Architecture: all, Kind: webapp,
                License, Maintainer, Description
```

- rpg installs it to `/apps/ID` like an app (no `bin/`, no build step),
  refuses any file but these (and screenshots), and refuses scripts.
- `Architecture: all`: one package for amd64, arm64 and riscv64.
- Applications and the panel list it with its icon and name; its entry
  starts `appctl webapp ID`, which runs the default browser
  (`browser --app ID`). If the default browser is not one that supports
  app windows (NetSurf), Servo's is used.
- FoxDen: the same signing and review as apps (FD7a), with checks fitted
  to data (`webapp` fields valid, `Start-URL` inside `Scope`, HTTPS only,
  `bridge.js` under 64 KiB). Until FoxDen takes web apps, Guacable can come
  with the system or install as "not from FoxDen" (FD7c).

## The app window (`browser --app ID`)

- **One window per app**, without tabs or an address bar: a slim toolbar
  with Back, Forward, Reload, Home (the `Start-URL`) and a menu (Copy page
  address, Open in web browser, Zoom, Find, About ID, the site's padlock and
  its information); the title is the page's; the window's and the panel's
  icon are the app's, grouped apart from the browser; `Theme-Color` tints
  the toolbar; `Window-Size` and `Window-Min-Size` as given, the size kept
  between starts. Starting the app again brings its window to the front.
- **Its own profile**, in the app's data folder
  (`~/.local/share/apps/ID/browser/`): cookies, local storage, IndexedDB,
  cache. Signing in to Guacable here does not sign the web browser in, and
  clearing the browser's data does not sign the app out. Settings > Apps >
  Guacable has "Clear the app's data".
- **Scope**: an address starting with one of `Scope`'s prefixes stays in the
  window. Any other address, whether a link, a redirect or `window.open`,
  opens in the default browser, **except `Sign-In` addresses** (below).
  `window.open` inside the Scope opens a second window of the app.
- **Sign-in providers stay in the window.** Google rejects sign-in from
  embedded web views (`Error 403: disallowed_useragent`, Guacable's
  `docs/google-oauth-fix.md`), which is why the Android wrapper sends it to
  Chrome. On Rustica the app window **is** the browser, and the app has its
  own cookies, so sending sign-in to another window would leave the app
  signed out. So addresses under `Sign-In` load in the app window, and the
  redirect back into the Scope stays there. **Every step between** stays
  too (0.2.62, G5): a sign-in that began at a `Sign-In` address keeps the
  window's addresses, whatever their host, until it comes back into the
  Scope (10 minutes at most); Google's comes back through
  `accounts.youtube.com`, which, sent to the web browser, gave "Error 400". The user agent stays the
  browser's own, with only `User-Agent-Append` added at the end, so Google
  sees the same browser as in a normal tab. **Check this first**: if Google
  refuses Servo's user agent in a normal tab too, that is a browser problem
  to solve there, not in the app window.
- **The bridge**: `bridge.js` runs on pages inside the Scope only, before
  the page's scripts (as `popover.js` does), and never on other sites. It
  gets no extra powers: it can only set up things the page itself could.
  The browser also sets `navigator.standalone = true` and makes
  `matchMedia('(display-mode: standalone)')` match, as other browsers do for
  installed apps, so a site can detect it without a bridge.
- **Not yet** (Rustica has none of them): camera, location, push
  notifications. A site falls back to its web version: a file picker for
  photos (which works through the browser's file chooser), a typed location.
- **Downloads and printing** as in the browser.
- **A Web App Manifest later**: `browser --install-site` could make the
  `webapp` file from a site's `manifest.json` (name, icons, start_url,
  scope, theme_color), so any site with one can be added from the browser's
  menu. That's not needed for Guacable.

## Tests (QEMU)

`run-webapp-test.sh`, with a local test site served over HTTPS as the
Scope and a second site outside it:

1. Install the test web app's package; Applications lists it with its icon.
2. Start it: one window, no address bar, the start page shown, the
   toolbar tinted with `Theme-Color`.
3. A link inside the Scope stays in the window; a link outside opens the
   default browser (a new browser window appears), the app's page unchanged.
4. A `Sign-In` address loads in the app window and its redirect back into
   the Scope stays there.
5. A cookie set in the app is not in the browser, and one set in the
   browser is not in the app.
6. `bridge.js` ran on the app's page (`window.GuacableNative.isRustica()`),
   and not on the outside site.
7. Starting the app a second time brings the same window forward.
8. Quit and start again: still signed in (the cookie kept), the window's
   size kept.

Then on the PC: Guacable itself, with Google sign-in, a listing with a
photo upload, and checkout.

## For Guacable's site (outside Rustica)

- The site already reads `window.GuacableNative`; adding `getPlatform() ==
  "rustica"` where it checks for `"macos"` or `"android"` is all it needs.
- If Google sign-in fails even in Rustica's normal browser, the site's
  email sign-in keeps working.

## As built (0.2.61, 2026-12-22)

What Rustica does now, and where it differs from the spec above.

- **The package.** rpg knows `Kind: webapp` (`app.rs`, `check_webapp`):
  Architecture all; in `/apps/ID` only `manifest`, `webapp`, the icon,
  the bridge and the screenshots, plain files, none executable, no links,
  no scripts; `webapp` checked (Id = the package, Start-URL https:// and
  inside the Scope, Scope and Sign-In https:// prefixes ending in `/`,
  Theme-Color `#RRGGBB`, the bridge at most 64 KiB, Window-Size not below
  Window-Min-Size, Developer as for apps). `rpg build` writes the
  **manifest** from `webapp` (Id, Name, Summary, `Kind: webapp`, Icon,
  Categories, Platform, Developer; no Exec) and refuses a folder that has
  one of its own, so the launcher, the panel, Settings and FoxDen read a
  web app as any app. Everything in rpg that took `Kind: app` takes both
  (`Control::is_app`); an older rpg skips a `webapp` in an index (an
  unknown kind).
- **Starting it.** `appctl webapp ID`, or `appctl run ID` on a web app
  (what Applications and the panel run), starts `/apps/org.rustica.browser`'s
  program with `--app ID` in the **browser's** sandbox and permissions (as
  the user narrowed them for the browser), with the web app's data folders
  (`~/.local/share/apps/ID` ...) and `APP_ID=ID` (so the window's and the
  panel's icon are the web app's), and `/apps/ID` read only. The browser
  keeps the app's profile in `DATA/browser`, `CONFIG/browser`,
  `CACHE/browser`. The app window is always the Rustica browser's (Servo),
  whichever browser is the default: it is the only one with app windows.
- **The window.** No tabs, no address bar: Back, Forward, Reload, Home,
  the site's padlock (its menu), the page's title (a page outside the
  Scope, such as a sign-in provider's: its address), the menu (Copy page
  address, Open in web browser, Find, Zoom, Downloads, About, Quit), in
  Theme-Color with light or dark text by its brightness. The window's
  title is the page's (the app's name while it has none). The size: as it
  was when the window last closed (`CONFIG/window`), else Window-Size,
  never below Window-Min-Size. **Not done:** the compositor has no minimum
  size for a window yet, so the user can still make it smaller while it
  is open (the kept size is then not used).
- **The Scope.** Servo's navigation requests (a link, a form, script)
  outside the Scope and Sign-In are refused and the address goes to the
  user's web browser through appctl's new `url` request
  (`rx_portal_url`: http(s) only, as `/bin/browser ADDRESS`). A page that
  ends up outside them otherwise (a server's redirect) is sent there too
  and the window goes back. **Differs:** a page the site opens with
  `window.open` inside the Scope or Sign-In stays in the **same window**,
  as a second page with a strip of pages (closed with its ×), not in a
  second window: a second window is another process, where
  `window.opener` is gone, and sign-in popups need it to hand the result
  back. One that goes outside opens in the web browser and the empty page
  closes.
- **The bridge.** One user script, before the page's own: on a page
  inside the Scope it sets `navigator.standalone`, makes
  `matchMedia('(display-mode: standalone)')` match, then runs `bridge.js`;
  on any other page (a Sign-In provider's included) it does nothing.
- **The user agent.** Servo's own, with User-Agent-Append after a space.
- **One window.** While the window is open the browser keeps
  `CACHE/webapp.running`; `appctl webapp ID` started again (with no
  argument) writes `CACHE/webapp.raise` and waits up to 1.5 s for the
  window to take it; the window then asks the compositor to bring it
  forward (`RX_WINDOW_ACTIVATE` with x = -1, new: any window may, except
  while another window has been typed in within the last 2 s, so typing
  never goes to a window that came forward by itself). No answer (a
  browser that crashed and left its file): a new window starts.
- **Settings > Apps** says what a web app is and has **Clear the app's
  data** (its three folders; refused while its window is open).
- **Comes with the system:** `userspace/apps/preinstalled` lists
  `com.guacable.app` (x86_64 images only, as the browser); build.rs and
  packagesd take a folder with a `webapp` file and no program.
- **The apps repository:** `scripts/build-apps.sh` builds a web app's
  folder as it is, so `publish-apps.sh` publishes Guacable with Rustica's
  own apps (signed with the apps key, as they are): an installed system
  gets a new Guacable version as an app update, and FoxDen lists it.
  `run-publish-test.sh` publishes all twelve.
- **Outside developers' web apps (foxden-apps):** not yet (the review
  checks for web apps, FD7a).
- **Tests:** `scripts/run-webapp-test.sh` (docs/TESTS.md), the eight
  checks above with a test site on the host; rpg's unit tests check the
  package rules. Guacable itself, Google's sign-in and checkout: on the PC.

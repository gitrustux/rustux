# The web browser (phase W)

Rustica's web browser draws pages with **Servo** (https://servo.org, MPL
2.0; since 2026-12-07, W4e): the web engine written in Rust, with
SpiderMonkey for JavaScript and WebRender for drawing, here drawing in
software (below, "Servo"). **NetSurf** (https://www.netsurf-browser.org,
GPL 2), ported 2026-11-26, a small browser written in C with its own
HTML, CSS and layout engine, stays as the lighter engine: Settings >
General > Page engine chooses (at the next start), `--netsurf` or
`--servo` for one window, and NetSurf draws if Servo cannot start. The
window around the pages (tabs, address bar, menus, library, settings:
below) is the same for both.

It is an **app** like the Text Editor: `org.rustica.browser`
(`userspace/apps/org.rustica.browser`, its program built from the port),
one of the apps that come with the system (installed once as the system
starts, updated from the apps repository, removable in Settings > Apps),
running in its sandbox with the permissions `network` (and so the
system's certificates, `/etc/ssl/certs`) and `files:downloads`. Its
cookies and choices are in its own folders (`~/.local/share/apps/ID`,
`~/.config/apps/ID`).

**The default browser.** "Web Browser" in the menu (Internet) is
`/bin/browser`, which starts the user's default browser: Settings >
Default apps chooses among the installed apps in the `WebBrowser` category
and the system's application files of that category; the choice is
`browser=ID` in `~/.config/rustica/defaults` (else `/etc/rustica/defaults`:
NetSurf). Files opens web pages (`.html`, `.htm`, `.xhtml`, `.shtml`) with
it too, so another browser installed and chosen opens everything.

```
browser [URL or /path/to/file.html]     # the default browser
browser --which                         # which one that is
appctl run org.rustica.browser URL      # NetSurf itself
```

A file given to `browser` goes into the app's sandbox with `appctl open`
(that file alone); a URL with `appctl run`.

## The window (W2, 2026-12-04)

The window around the pages is Rustica's own, drawn with rustica-ui in the
desktop's theme (and redrawn when the theme changes); NetSurf only draws
the pages:

- **Tabs** above the toolbar: `+` (Ctrl+T) opens one on the home page,
  `×` (Ctrl+W) closes one (the last closes the window), Ctrl+Tab and
  Ctrl+Shift+Tab go round them; a link that opens a new window opens a
  tab.
- **The toolbar**: Back, Forward (Alt+Left, Alt+Right), Reload, which is
  Stop while a page loads (Ctrl+R or F5; with Shift, everything again),
  Home (Alt+Home), the address bar, the star, the menu (≡). A line runs
  under the toolbar while the page loads.
- **The address bar** (Ctrl+L, F6 or Alt+D) takes an address or words to
  search for: `rustux.com` loads `https://rustux.com`, an IP address or
  `localhost` `http://`, a path a local file, anything else is searched
  for with the search engine chosen in the menu (DuckDuckGo's HTML page,
  which needs no JavaScript, unless another is chosen: Mojeek, Wikipedia;
  Google and Bing were left out 2026-12-04, as their results need far
  more JavaScript than Duktape's and show only a page saying so). As you type it suggests: going to the address, searching,
  the bookmarks that match and the addresses visited before (NetSurf's
  history of addresses, kept in the app's data folder as `URLs`); Up and
  Down choose, Enter goes, Esc closes the list.
- **Bookmarks**: the star (Ctrl+D) bookmarks the page or removes its
  bookmark; the **bookmarks bar** under the toolbar shows them (Ctrl+Shift+B
  hides it; those that do not fit are under `»`; right-click one to remove
  it). They are kept in `bookmarks.tsv` in the app's data folder (a title
  and an address a line), three to start with.
- **The start page**, the home page unless another is chosen ("Use this
  page as the home page" in the menu): a search box and the bookmarks as
  tiles, in the theme's colours (`start.html` in the app's data folder,
  made again when the bookmarks or the theme change).
- **Find in page** (Ctrl+F): a bar at the bottom; every match is
  highlighted as you type, Enter (or F3) goes to the next, Shift+Enter
  (Shift+F3) the one before, "Match case", "Not found"; Esc closes it.
- **Zoom**: Ctrl+= and Ctrl+− (or Ctrl and the wheel) in steps from 30% to
  300%, Ctrl+0 back to 100%; the address bar shows the zoom when it is not
  100% (click it for 100%). Pages start at the desktop's scale (Settings
  > Appearance).
- **Full screen**: F11, the page alone on the screen.
- **The status**: a link's address under the pointer, the page's progress
  while it loads, and notes (a download done, a bookmark added) at the
  bottom left; a thin scroll bar at the right shows where the page is and
  can be dragged.

Added in step WF2 (2026-12-04):

- **The right-click menu** on a page: for a link, open it in a new tab or
  behind this one, copy its address or its text, save it; for a picture,
  open it in a tab, copy its address, save it; Cut, Copy, Paste and Select
  all where they apply; Back, Forward, Reload; bookmark the page, save it,
  view its source. Items that cannot be used are dimmed, and every menu
  shows its shortcuts in a column of their own.
- **The mouse**: a middle click on a link opens it in a tab behind this
  one (on a tab: closes it); the mouse's back and forward buttons go back
  and forward; tabs are dragged to another place in the row. A tab opened
  for a link that turns out to be a download closes by itself.
- **Reopen a closed tab**: Ctrl+Shift+T (the last 25), also in the menu.
- **The library** (over the page; Esc or × closes it), with a search
  field:
  - **History** (Ctrl+H): the pages visited by day (Today, Yesterday,
    dates), newest first, with the time; a click opens one, a middle click
    in a tab behind, × forgets it, "Clear history..." forgets them all
    (NetSurf's database of addresses; cookies are kept);
  - **Downloads** (Ctrl+J, or the arrow that appears in the toolbar with
    the running downloads' progress under it): each file with its
    progress, Cancel while it downloads, then Open (with the app that
    opens its kind, as Files does) and Show in folder (Files with it
    selected), Remove from the list; "Open the Downloads folder";
  - **Bookmarks** (Ctrl+Shift+O): by folder, each edited (title,
    address, folder), moved up or down in its folder, removed; Add... for
    the page shown; **Import...** and **Export...** in the HTML format every
    browser imports and exports (Netscape's: folders as headings, nested
    folders joined with " / "), through the file chooser.
- **Bookmark folders**: a bookmark's folder is a name (empty: the
  bookmarks bar's own); the bar shows its own bookmarks, then a button
  for each folder with its bookmarks and "Open all in tabs"; the start
  page shows each folder under its name. `bookmarks.tsv` gained the folder
  as a third column.
- **View page source** (Ctrl+U): the page's source, as NetSurf received
  it, in a new tab as text (local `.txt`, `.md`, `.json`, `.log` and
  source files now show as text, WebP and icons as pictures).

Opening a downloaded file or showing it in Files goes through appctl's
portal (`<rustux/portal.h>`: `rx_portal_launch`, `rx_portal_reveal`;
`FOXDEN.md`): the browser's sandbox cannot start other programs, so appctl
does it for files in the folders the app was given, with `files --open
FILE` or `files DIR --select NAME`.

Added in step WF3 (2026-12-04):

- **Settings** (the menu's Settings, over the page as the library is; Esc
  or × closes them), in three tabs:
  - **General**: what a start opens (the home page, or the tabs from last
    time), the home page (Rustica's start page, a blank page, or an
    address: typed, or "Use the current page"), the search engine (the
    menu's list moved here), the Downloads folder (opened in Files), and
    "Open Settings > Default apps" (the system's Settings, where the
    default browser is chosen: appctl's portal opens it for the app,
    `rx_portal_settings`, that one section only);
  - **Privacy**: **clear browsing data** (Ctrl+Shift+Delete, also in the
    menu and the site's menu) for the last hour, day, week, 4 weeks or all
    time: the pages visited, cookies (by when they were last used), the
    pages and pictures kept in memory, the downloads list; cookies kept or
    deleted when the browser closes, with how many there are; JavaScript
    and pictures on or off; Do Not Track; the referrer; the sites with a
    zoom of their own, each forgotten with a click;
  - **Appearance**: the default zoom (50% to 200%), the size of text pages
    do not size themselves (NetSurf's `font_size`), the bookmarks bar.
- **Zoom kept per site** (`zoom.tsv` in the data folder: the host without
  `www.`, the percent): zooming a page keeps it for its site, every page
  of the site opens at it, Ctrl+0 goes back to the default (and forgets
  the site's). The badge in the toolbar shows a zoom other than the
  default.
- **The site's icon** left of the address: a padlock for HTTPS, a circled
  i otherwise (dimmed for HTTP or a certificate let through). Its menu
  says how the page came (secure, partly insecure, not secure, a file, the
  browser's own), the site, its cookies (deleted with a click), its zoom
  (forgotten), and leads to clearing data and the settings.
- **A private window** (Ctrl+Shift+N, the menu): another start of the app
  (`netsurf --private`, through appctl's portal, `rx_portal_again`, so in
  a sandbox of its own as any start; run outside appctl, the browser
  starts itself), which reads and keeps no cookies, history, session or
  site zoom; its toolbar is tinted and says Private, its title "NetSurf
  (private)". Downloads are kept, as in other browsers.
- **The session**: the open tabs are written as they change
  (`session.tsv`: "running" or "ended", the current tab, an address a
  line; the start page as `start`, a page's source as its page). A start
  after a crash (the file still says "running") opens them again with a
  note; with "Open the tabs from last time" every start does. Since
  0.2.58 "running" carries when the boot started: found in a later boot,
  the system went down with the browser open (the PC's lockup, 0.2.57),
  and the note says so; it is not counted as the browser's crash
  (FoxLabs' reports count "restored N tabs after a crash" only, with the
  browser's last log lines before it).

**W4, a modern engine: Servo** (decided 2026-12-04). Servo is Rust
(the `servo` crate, embedded with its software rendering context); its
parts, in order: the system's groundwork (W4c, 2026-12-07: `epoll`,
`eventfd`, file `mmap`, threads closing fds under `poll`, tokio checked
by `iotest`, `USERSPACE.md`), SpiderMonkey on W3's C++, software GL for
WebRender, then Servo with this window (tabs, the address bar and the
rest kept) and NetSurf kept as a fallback.

**SpiderMonkey runs on Rustica** (W4d, 2026-12-07): SpiderMonkey 153
through the mozjs crate (Servo's own bindings), built by cargo with its
configure and Rustux's compilers (`ports/mozjs`: the crate fetched from
crates.io and patched into `build/mozjs_sys`; clang 19 on the build
machine), at first without its JIT (the portable baseline interpreter;
the JIT since W6, below) and without ICU. `jstest` (`rust/jstest`, the `jstest` package in `/opt/bin`, 8 MB,
kept out of the boot image) runs 25 checks of the language from ES5 to
ES2023, then fib(25) in about half a second and a million objects through
the garbage collector in about two (QEMU); the server test installs and
runs it. Next: software GL for WebRender, then Servo itself.

Servo runs as **one process**
at first (ipc-channel's in-process backend): descriptors over Unix
sockets and shared memory between processes wait for its multi-process
mode.

Added in W4 (2026-12-04): the menus (the toolbar's, the site's, a
right-click on the page) are no longer cut off by a small window: one
that does not fit is shown as the window's pop-up, over other windows
(`WINDOWS.md`, `GUI.md`); and the caret in a page's text field is drawn
white on a dark field, black on a light one (by the brightness of the
pixels around it).

Not in WF3: the certificate's details (NetSurf's `about:certificate`
decodes certificates with OpenSSL; Rustica's curl uses mbedTLS, so the
chain is not collected). Pausing and resuming downloads came with Servo
(2026-12-09, "Downloads" below).

Settings (`browser.conf` in the app's config folder): `home=` (`start`,
`blank` or an address), `search=` (an engine's name), `bookmarks_bar=`,
and since WF3 `startup=` (`home` or `last`), `javascript=`, `images=`,
`cookies=` (`keep` or `session`), `do_not_track=`, `referer=` (1 or 0),
`zoom=` (percent), `font_size=` (tenths of a point). The browser prints `browser: ...` lines (pages loaded, searches, tabs,
bookmarks) for the tests.

## Servo (W4e, 2026-12-07)

Servo 0.8 (crates.io) is built for Rustux like any Rust program (the
`x86_64-unknown-linux-musl` target over Rustux's C library, `RUST.md`),
its C++ (SpiderMonkey, SWGL's shaders, HarfBuzz) with LLVM's libc++
(`CXX.md`). It runs **in the browser's process**: Servo's threads, no
content processes (its IPC channels are in-process ones, ipc-channel's
`force-inprocess`; Rustux has no `SCM_RIGHTS` or shared memory for its
own). What it took:

- **WebRender on SWGL.** Rustux has no GPU driver and no OpenGL.
  WebRender, Servo's renderer, draws through OpenGL; SWGL is WebRender's
  own software OpenGL (its shaders compiled to C++ by glsl-to-cxx, what
  Firefox uses without a GPU). `swgl_context.rs` is Servo's
  `RenderingContext` on it: the default framebuffer is memory the
  browser copies into its window (rows flipped: OpenGL counts from the
  bottom). Two choices of Firefox's for software rendering, in
  `ports/servo` (servo-paint): cached pictures cleared with `glClear`,
  not quads (SWGL has no `GL_ALWAYS` depth test), and gradients not
  dithered (SWGL's shaders lack that variant). No WebGL (it would need
  far more OpenGL than SWGL gives).
- **SpiderMonkey** (`ports/mozjs`, W4d; `jstest`), with its JIT since W6
  (below).
- **Fonts without fontconfig**: `ports/servo` changes servo-fonts to read
  `/usr/share/fonts` (and `~/.local/share/fonts`) itself
  (`rustux_font_list.rs`); the generic families are the Noto fonts and
  Inter. FreeType is the freetype port's (NetSurf's too).
- The C library: `epoll`, `eventfd` (W4c), `clock_nanosleep`, `exp2f`,
  `sched_setaffinity` (accepted, ignored), `RNDGETENTCNT`, long double
  functions, `prctl`; programs up to 512 MB (spawn's limit was 64 MB);
  `rxld.sh` finds the ports' libraries (`-lz`) in their sysroot. SQLite
  inside Servo built as the sqlite port (`LIBSQLITE3_FLAGS`).

The browser's side is `sv.rs`, the same interface as `ns.rs` (NetSurf's),
`engine.rs` choosing between them. What NetSurf's core kept and Servo
leaves to the embedder is there: the addresses visited (for the address
bar's suggestions and History, `servo-history` in the app's data folder),
downloads (libcurl on a thread each, into `~/Downloads`; Servo shows
pages and pictures, so a link to an archive, an image file, a PDF... is
downloaded), find in page and the right-click menu's questions (asked of
the page in JavaScript), the scroll bar's numbers (likewise, a few times
a second). A `<select>`'s list and `confirm()` are the window's menus;
`alert()` is a line in the window; file fields use the system's file
chooser. Servo's cookies and sites' storage are in the app's data folder
(`servo/`), not kept for private windows; Servo shuts down properly when
the window closes, which writes them.

The browser with Servo is about 95 MB (NetSurf alone was 7 MB), and it is
one of the apps in the boot image: the kernel is about 180 MB, the live
image 512 MB. `rust/servotest` checks Servo without a window
(`servotest`: a page loaded, laid out, scripted and drawn, pixel by
pixel; `servotest URL OUT.png` saves a page's picture).

CSS masks (`mask-image`) are not drawn by Servo 0.8: an icon drawn as a
colour under a mask (Wikipedia's toolbar and menus) was a black square.
`ports/servo` changes Stylo to draw the mask's picture as the element's
background instead (the icon in its own colours, usually black) and
leaves the colour out; masks are parsed (`layout.css.masking.enabled`).
Panics unwind in the browser (and servotest): Servo catches a panic in a
page's threads and reports that page as crashed, which the window shows
("A page stopped working"); with aborting panics one page's bug ended the
browser.

Lines that never broke (2026-12-08): Wikipedia's lists of languages
(items `white-space: nowrap`, side by side in a list that wraps) ran off
the page in one line. Servo puts bidi isolates around such inline boxes,
and the break before the next item lay on those control characters, in
no text run, and was lost; and an inline box whose content was all in
its children (`li > a`) counted as empty, so the list's own wrapping was
never taken up again after it. Both are changed in `ports/servo`
(servo-layout); servotest checks such a list wraps.

### Video and audio (W5, 2026-12-08)

Servo plays `<video>` and `<audio>` through a media backend; on Linux
that is GStreamer, far too large to port. The browser has its own
(`src/media.rs`), set before Servo starts (Servo's then goes unused):

- **Containers:** MP4 (the `mp4` crate) and WebM/Matroska
  (`matroska-demuxer`); audio files (MP3, M4A, FLAC, Ogg, WAV) through
  Symphonia.
- **Video:** AV1 (rav1d, dav1d in Rust, built without its assembly) and
  H.264 (OpenH264, Cisco's decoder, built from source). Pictures are
  decoded on a thread of their own, in the order they are shown
  (B-frames reordered), turned from YUV into BGRA and handed to Servo,
  which draws them like an image.
- **Audio:** AAC, MP3, Vorbis, FLAC, PCM (Symphonia) and Opus
  (opus-decoder), played through the sound service (`SOUND.md`; the
  app has the `audio` permission). The picture follows the clock;
  volume and mute apply as the samples are written.
- `canPlayType()` answers "probably" for these and "" for the rest
  (VP8, VP9, Theora...), so sites that offer several sources pick one
  that plays.

A file given as a video's `src` is played once all of it has arrived (no
streaming of plain files yet).

**Media Source Extensions** (W5b), which YouTube and most video sites
use: the page fetches the video in pieces itself and appends them to a
`SourceBuffer`. Servo 0.8 has no MSE, and rather than change Servo's DOM
the browser puts its own into every page (`src/mse.js`, a user script):
`MediaSource`, `SourceBuffer` and `SourceBufferList` in JavaScript. What
a page appends goes to the browser as a console message (the embedder
reads it, `mse_message` in `media.rs`), which parses it and answers with
the time ranges now held, through a script it runs in the page. A
MediaSource's object URL is a blob holding its id: the `<video>` fetches
it as usual and the player plays from that source, waiting where the data
has not come yet. Fragmented MP4 with H.264 and AAC only, up to 1080p
(720p at 60 frames a second): `isTypeSupported()` says no to WebM, VP9,
AV1 and larger, so sites choose what plays.

Seeking with MSE (2026-12-09): the seek is done at once and its picture
shown when the page has appended the data for it (waiting for it held the
player up to 5 s, and YouTube, seeing no progress, seeked again, the
spinner that stayed); the decoder starts from a key frame before the
place only if the packets from it are all there, else from the data the
page appends; and a gap of up to 1.5 s in what is held (after a seek the
audio a page appends often starts a little after the video) is stepped
over, as other browsers do. Pictures are turned into BGRA only when they
are shown, on up to four threads, so a late picture the player skips
costs nothing.

**The media log** (2026-12-09, for YouTube's stalls): `logs | grep media`
shows what a page appends, summed up every 2 s per stream (`media: video
37 pieces (1210 KB) appended: held 0.0-12.4`; at once when a gap
appears), what it removes, each seek and what was held then, when
playing stops for data (`media: waiting at 31.20 for data: held ...`) and
how long until it came, and every 5 s of playing the pictures shown,
those skipped because they came late, and how long one takes to show. The browser's log never blocks it
(2026-12-10): a thread of its own writes the lines, and when the system
log falls behind they are dropped and counted. 4.1.0-5 logged every
piece YouTube appended (hundreds a second) and waited on the log for
each, which stalled YouTube's page.

Not yet: VP9 (libvpx) and AV1 through MSE, WebM through MSE, plain files
streamed while they download, encrypted media (EME: Netflix and the
like).

servotest plays a short AV1/Opus WebM and an H.264/AAC MP4
(`rust/servotest/media`), and the latter cut as DASH segments appended
through MSE as YouTube does: their size and length, the first picture,
the time going on and a later picture, the end.

### JavaScript's JIT and WebAssembly (W6, 2026-12-08)

SpiderMonkey ran without its JIT until W6 (its portable baseline
interpreter): pages' scripts ran some ten times slower than in Firefox,
and there was no WebAssembly (it needs compiled code). Now Servo is built
with `js_jit`: the baseline compiler and Ion compile hot code into memory
the C library's `mmap` allows to become executable (`mprotect`), and
WebAssembly is on (`typeof WebAssembly`, modules compiled, run and
streamed). WebAssembly's traps (an `unreachable`, a load past its memory
into the guard region, a division by zero) are faults SpiderMonkey's
signal handler turns into `WebAssembly.RuntimeError`: the kernel hands a
program its faults now (`docs/SYSCALL.md` "Exceptions") and the C library
makes them signals. A VMO may be 64 GiB (the JIT reserves 2 GiB for code,
each WebAssembly memory 8 GiB with its guard; only what is used is
memory). `jstest`: a hot loop of 20 million rounds in about half a second
(fib(25) 75 ms, was 500), WebAssembly with its traps; servotest checks
both in a page. A crash found on the way (about one browser start in
eight, a bad pointer in the garbage collector): mmap's `MAP_FIXED` unmapped
the range and then mapped it, and another thread's mmap could take the
gap meanwhile (the JIT and the GC remap memory often); the kernel now
replaces a mapping in one step (`SPECIFIC_OVERWRITE`). Canvas 2D was already there (Servo's own, drawn in
software); WebGL waits for the GPU.

Not yet with Servo: the pointer's shape over a page (the hand over
links) follows only once the page has had a click (Servo takes no
notice of the pointer's moves before; not understood yet), `prompt()`
(answered "no"), pages following the
desktop's dark theme (`prefers-color-scheme`: Servo 0.8 then draws a
page's unstyled text pale on pages with white backgrounds), encrypted
video (EME), WebGL, the site menu's
certificate details. Pages draw in software, so big or animated pages
are slower than on a GPU.

## How it is built

The browser is a Rust program (`userspace/rust/browser`, on rustica-ui)
that links NetSurf's core as a C library. NetSurf has a **frontend of
ours**, `rustica` (`frontends/rustica` in the port: `rustica.c`, its
interface `rxns.h`): the core's window, scheduler, clipboard, download and
search tables, and functions for the Rust side to open tabs, load
addresses, pass the mouse and keys, and get the pages' pixels. Pages are
drawn by the framebuffer frontend's plotters and FreeType fonts (the files
of `frontends/framebuffer` it reuses: `framebuffer.c`, `font_freetype.c`,
`bitmap.c`, `fetch.c`, `schedule.c`, `findfile.c`) into a libnsfb **RAM
surface** the size of the page's area, which the program copies into its
window; scrolling moves what stays visible and redraws the rest. The
program runs NetSurf on its one thread: each time round its loop it runs
NetSurf's timers and fetches, and it draws a frame only when the page or
what the window shows changed (rustica-ui's `Control::tick`).

The netsurf port's recipe builds NetSurf with `TARGET=rustica` (`nsrx`, a
small program that shows everything links), archives it as
`libnetsurf-rustica.a` with the libraries it needs listed in
`netsurf-rustica.ldflags` (both in the ports' sysroot), then builds the
browser (`userspace/build-rust.sh browser`) into
`userspace/apps/bin/netsurf`. Until 2026-12-04 NetSurf ran on its
framebuffer frontend over libnsfb's Rustica surface (a compositor window
as the framebuffer, its own toolbar); that surface remains in libnsfb.

Everything it needs is ported in `userspace/ports/` (`README.md` there):
libcurl over mbedTLS for HTTP and HTTPS (with nghttp2 for HTTP/2, and
Brotli's and Zstandard's decoders), FreeType for text, libpng,
libjpeg-turbo, NetSurf's own libraries (HTML parser, DOM, CSS, images).
`ports/build-ports.sh` builds them and NetSurf (with NetSurf's own Makefile
and `tools/rx-cc`); the program goes to `userspace/apps/bin/netsurf`.

**The program is not in git** (2026-12-08). At about 100 MB it reached
GitHub's limit for a file (100 MiB), and every version committed stayed in
the repository's history (14 by then, 30-40 MB each compressed). Git keeps
one line of `userspace/apps/prebuilt` instead: the program's name, its app,
size and SHA-256. `userspace/build-rust.sh` writes that line when it builds
the browser; the program travels in the app's package
(`https://rustux.com/download/apps`) or, for a version not published yet,
with a handoff (`netsurf.gz.part00`, `01`, ...). `scripts/fetch-prebuilt.sh`
puts it in `userspace/apps/bin/` from the handoff (`--from DIR`), from the
apps repository on the server, or from rustux.com, and uses it only if its
SHA-256 is the one git names; `scripts/release.sh` and the handoffs'
`apply.sh` run it before the kernel is built, and `build.rs` refuses a
program of another size. A new browser build therefore always gets a new
app Version (a published package never changes).

Our changes to NetSurf are in `userspace/ports/netsurf/rustica.patch`
(applied in `src/`):

- `frontends/framebuffer/fetch.c`: text files as `text/plain`, WebP and
  icons as pictures (2026-12-04);
- `frontends/rustica` (new, 2026-12-04): Rustica's frontend (above), and
  `rustica` among the targets NetSurf's Makefile accepts
  (`frontends/Makefile.hts`);
- `frontends/framebuffer/download.c` (new): downloads, which the
  framebuffer frontend did not have (below);
- the layout's text for key presses (`fbtk/event.c`);
- the surface with the lowest type chosen by default, as intended (the
  frontend never kept the lowest it had seen, so the last one registered
  won); the Rustica surface comes first in libnsfb;
- a window of 1100x680 instead of the whole screen; a file's path as the
  argument becomes its `file:` URL;
- the root element's overflow, and the body's when the root's is
  visible, belong to the viewport (CSS 2.1 11.1.1): such a page scrolls
  with the window's scrollbar, not one of its own inside it (pages that
  set `overflow` on `body` had two; `box_overflow_x`/`_y` in
  `html/box_inspect.c`);
- the pointer's shape: the hand over links, the text cursor over text,
  and the rest, drawn by the compositor (`framebuffer_set_cursor_shape`,
  libnsfb's `nsfb_rustica_cursor_shape`: `RX_WINDOW_SET_CURSOR`,
  `WINDOWS.md`);
- an app's paths: its resources in `/apps/org.rustica.browser/share`,
  the user's choices in the app's config folder, cookies in its data
  folder;
- no POSIX regex (only "save complete page" used it) and no `mmap` of
  files (Rustux's `mmap` does not map files): NetSurf's own fallbacks;
- the build's configuration (`Makefile.config`): JavaScript (Duktape)
  on, FreeType with the Noto fonts;
- JavaScript and a page that changes after it was laid out, XMLHttpRequest,
  the polyfills (below);
- HTTP/2 over TLS (ALPN) and `Accept-Encoding` with every encoding libcurl
  has (gzip, deflate, Brotli, Zstandard) in the curl fetcher;
- the clipboard through the compositor's (the frontend's clipboard table;
  rustica-ui's clipboard), and file fields through the system's file
  chooser (`gui_window_file_gadget_open`, below);
- a click's position sent with it: the first click into a window that was
  behind another went to where the pointer had last been in it.

## JavaScript

NetSurf's JavaScript engine, **Duktape 2.7** (ECMAScript 5.1: no arrow
functions, `let`, `const` or classes), is built with its bindings, which
NetSurf's generator **nsgenbind** makes from WebIDL at build time
(`userspace/ports/tools/nsgenbind`, vendored, built with bison and flex by
the recipe). It is on by default (`enable_javascript`).

- **Scripts that change the page.** NetSurf lays a page out once, after it
  loads; ours notices the document changing afterwards (an element added,
  removed or changed, its text or attributes, DOM mutation events) and
  rebuilds the boxes and the layout, 50 ms later at the earliest and never
  more often than three times its own cost apart (`html_schedule_relayout`
  in `content/handlers/html/html.c`). Frames, form fields (their text, the
  focus and the selection), pictures and image maps survive the rebuild.
- **Polyfills** (`javascript/duktape/polyfill.js`): `querySelector`,
  `querySelectorAll`, `getElementsByClassName`, `matches`, `closest`,
  `children`, `remove`, `requestAnimationFrame`, `localStorage` and
  `sessionStorage` (in memory, for the page's life).
- **XMLHttpRequest**: asynchronous, `GET` and `POST`, to the page's own
  origin only (no CORS yet), the status, headers and text of the answer,
  `responseType = 'json'`, `timeout`, `abort`; over NetSurf's fetchers
  (`__nsFetch` in `javascript/duktape/dukky.c`), with the user's cookies.
- **Errors and `console.log`** go to the browser's standard error
  (`netsurf: console: ...`), for `browser URL 2> log`.

Not yet: `fetch()`, promises, ES2015 and later syntax (most of today's
large sites send it, and they stay as NetSurf shows them without scripts),
WebSockets, `canvas`.

## The clipboard and file uploads

Copy and paste (Ctrl+C, Ctrl+X, Ctrl+V; Ctrl+A selects all) use the
compositor's clipboard, so text goes between the browser and every other
app. A form's file field opens the system's **file chooser** (FoxDen's
`rx_portal_open`): the browser, in its sandbox, has no path to the user's
files, only the one the user picks, which it copies into its temporary
folder for the upload (removed when the browser quits).

## Fonts

Noto Sans, Noto Serif and Noto Sans Mono, with bold and italic, in
`/usr/share/fonts/noto` (OFL, `OFL.txt` there), for sans-serif, serif and
monospace (cursive and fantasy use Noto Serif Italic and Noto Sans Bold).

Other scripts (2026-12-07): Noto Sans Arabic, Armenian, Bengali,
Devanagari, Ethiopic, Georgian, Gujarati, Gurmukhi, Hebrew, Kannada,
Khmer, Lao, Malayalam, Myanmar, Sinhala, Tamil, Telugu and Thai, Noto
Sans Math, Symbols and Symbols 2 (regular weight, about 4 MB) come with
the system; Servo picks them by script. Chinese, Japanese and Korean are
the package `fonts-cjk` (Noto Sans CJK, 19 MB, in `/opt/share/fonts`,
which apps see read-only): `sudo rpg install fonts-cjk`. Without it those
characters are empty boxes.

## Downloads

A link to something NetSurf does not show (or a download a site asks for)
is saved in `~/Downloads`: written as `NAME.part`, renamed `NAME` when it
is complete (`NAME (2).EXT` and so on if the name is taken). The status
says it started; a notification says when it is done or failed; the
library's Downloads (Ctrl+J) lists them (WF2).

**Pause and resume** (2026-12-09, Servo's downloads, which libcurl makes on
a thread each): Pause stops the transfer and keeps what came; Resume asks
the server for the rest (an HTTP range, `CURLOPT_RESUME_FROM_LARGE`), and a
server that sends the whole file instead starts it again from the
beginning; a download that failed (a dropped connection) has Retry, which
resumes the same way; Cancel on a paused one deletes its part. NetSurf's
downloads the same since 2026-12-23 (Web Browser 4.1.0-19): NetSurf's core
fetches a download until Pause, which stops its fetch and keeps the part;
Resume (and Retry) go on with libcurl on a thread of the frontend
(frontends/rustica/rustica.c), with the site's cookies from NetSurf's own
store; the main loop finishes it (the file renamed, the notification).
A pause as it finishes: with its length known and every byte in, Pause
does nothing (it is finishing) and a resumed transfer stopped then counts
as done; with no length (the server closes the connection to end it), a
pause after the last byte keeps the whole part, and Resume's range past
its end gets 416, which means done, not failed.
`NETSURF=1 scripts/run-browser-extras-test.sh` checks it over HTTP, over
HTTPS (a test CA; the cookie the server asks for sent again with the
range) and that pause at the end.

## Web fonts, WebSockets and storage (with Servo; checked 2026-12-09)

Servo loads **WOFF2** and WOFF web fonts (`@font-face`; WOFF2 through the
`wuff` decoder), and **WebSockets** work (`ws:` and `wss:`, text and binary,
long messages, closing). A site's **local storage** (`localStorage`) is
kept on disk in the profile (`servo/` in the app's data folder) and is
there after the browser is started again (Servo writes it as it shuts
down; a private window keeps none). `run-browser-extras-test.sh` checks
all three, the downloads' Pause and Resume, and a video playing.

## HTTPS

libcurl with mbedTLS (TLS 1.2 and 1.3); the certificates it trusts are
Mozilla's (`/etc/ssl/certs/ca-certificates.crt`, from certifi 2026.10.18,
MPL 2.0). Entropy comes from the C library's `getrandom` (the CPU's RDRAND
mixed with the clocks).

## Saved passwords (2026-12-09)

When a page's form with a password is sent (or its button pressed, or
Enter in the password field), the browser offers, in a bar under the
page, to keep it: **Save** (**Update** when it keeps another password for
that user there), **Never for this site**, **Not now**. On that site's
pages with a password field it then fills in the user name and password
(the one for the user name already typed, if any). **Library >
Passwords** (the menu's Passwords) lists them by site and user, each
shown on request (Show) and removable.

How: a script of the browser's in every page (`src/passwords.js`, as
`mse.js`) watches the forms and talks to the browser through console
messages; `src/passwords.rs` keeps them. The site is always taken from
the address of the page itself, never from what the page says, and only
the top page is watched (not frames). Passwords are filled in on https
sites (and http on this computer) only, and nothing is offered or filled
in a private window. They are kept in `passwords.tsv` in the browser's
own data folder (its sandbox's; the file 0600), not encrypted: whoever
can read your files can read them, as with other browsers without a main
password. Servo only (not the NetSurf engine).

Since 4.1.0-20 (0.3.0) nothing is offered unless **Settings > Privacy >
Offer to save passwords** is on (`save_passwords=1` in `browser.conf`; off
by default, the reason under it: they are not encrypted). Passwords
saved before still fill in, and Library > Passwords still lists them.
`run-browser-test.sh` step 13 checks both: no offer by default, then with
the setting on Save, and the next start fills them in.

## Search results through a redirect (2026-12-04)

DuckDuckGo's HTML page links each result through its redirect,
`https://duckduckgo.com/l/?uddg=RESULT`, a page that sends the browser on
with `window.parent.location.replace(...)` and keeps its fallback (a
`<meta refresh>`) in a `<noscript>`, ignored while scripts run: NetSurf's
window had no `parent`, the script failed, and the page stayed white.
Two fixes: `browser_window_navigate` (desktop/browser_window.c, Rustica's
change) goes straight to the result of such a link (also keeping the click
from the search engine), and the polyfills give `window.self`, `parent`,
`top`, `frames` (the window itself) and `opener` (null).

## When a page is stuck (2026-12-10)

- Servo's own warnings and errors go to the log (`logs | grep servo`), at
  most 20 lines a second. `BROWSER_LOG=info browser` shows more,
  `BROWSER_LOG=info:net browser` only the network's.
- `threads netsurf` lists the browser's threads by name (Servo's
  `Constellation`, `ScriptThread`, `tokio-runtime-N`, `ImageCache` and
  so on): which are waiting, on what and for how long.

## Seeking where nothing is held yet (2026-12-11, LB6)

The PC's FoxLabs report (YouTube, 4.1.0-8) had a seek to 146.11 s with
nothing held there, the player waiting, the data for it appended within a
second (video 143.1-150.1, audio 139.8-149.8), and then no line at all:
not "data came", no pictures, nothing of the player. In QEMU the same
pattern plays on (the extras test's section 7: 0-20 s held and playing, a
seek to 146.11 s, the page appending the rest of the old range and then,
0.8 s later, the far audio and video). So 4.1.0-9 logs what was missing:

- what the page asks of an MSE player: `media: page: play|pause|stop|closed
  (at T, playing|paused, held ...)`;
- every 3 s while waiting: `media: still waiting at T (N s): held ...,
  held from here to T2`;
- the player's end: a panic in its thread is caught and logged
  (`media: the player stopped at T: panic: ...`) and reported to the page
  as an error, where before the thread ended without a word;
- Servo's errors are never held back by the 20-lines-a-second limit (its
  warnings still are).

The next report on the PC (FoxLabs > Reports > Browser, with the
password) says which of these happened.

### 4.1.0-10 (LB7)

The PC's next report had two YouTube tabs' lines mixed: every media line
now says its player (`media #3: ...`, the appends too); the player
pausing itself at the end of what the page said there is (`the end at
T ... paused`) and Servo's suspend are logged; a watcher thread says when
a playing player's loop has not gone round for 2 s and where it stands
(`the player stands at T: waiting for data for 2.5 s`, one of: at the
top, a seek, the first picture of a seek, starting to play, waiting for
data, showing a picture, the end of what is held, sending to the page),
and when it goes on.

The right-click menu (Servo's pages) finds links and pictures inside web
components (YouTube's thumbnails: `elementFromPoint` into shadow roots,
`closest` up through them), waits up to 1.5 s for a busy page (400 ms
left no items on YouTube), and has a video's items: **Open video in new
tab**, Copy video address, Save video for a video with an address; for a
stream a page feeds (YouTube's, MSE) **Open video page in new tab** and
**Copy video address at this time** (the page with `t=123s` on YouTube,
`#t=123` elsewhere). Links: Open link in new tab, Open link behind this
tab; pictures: Open image in new tab (as before, now found on YouTube).

Since 0.2.58 (Web Browser 4.1.0-16; B1, 2026-12-21) a right click goes to the page first, as
in other browsers: Servo fires the page's `contextmenu` event, and the
browser's menu shows only when the page does not cancel it. Sites with
menus of their own (Google Drive's files, Gmail's messages) show theirs.
Before, the right button never reached the page, so those menus never
opened. (The owner's "no right-click menu": the browser's menu did open,
4 times in the report's log, one used for View page source.) A page whose
script is busy shows the menu late, as in other browsers.

### 4.1.0-11 (LB8): the seek hang was a deadlock

The PC's Browser report with 4.1.0-10 showed it: YouTube paused, sought
far ahead, the data came, and then nothing at all from the page (no more
appends, no play) until the tab was reloaded or the browser closed; once
the watcher said `the player stands at NaN: at the top for 2.4 s (its
state is locked)`. Two threads took the same two locks in opposite
orders:

- the audio reader, in `Store::next`, held the store's lock while it asked
  `live()`, which takes the player's lock;
- the page's thread (Servo's script thread), in `buffered()` (which
  YouTube's player asks many times a second) and in the log's notes, held
  the player's lock and then took the store's.

When they met, each waited for the other for good: the page's script
thread stopped (so the whole tab), and the player with it. A seek makes
it likely, since it starts a new audio reader while the page asks for
`buffered` the most. Now no code holds one of these locks while taking
the other: `Store::next` asks `live()` before taking the store's lock,
and `buffered()`, the notes and the player's end copy what they need from
the player's state and let it go first.

The extras test's section 8 reproduces it in QEMU (a page asking for
`video.buffered` 50 times a millisecond while the sound plays and it
seeks every 0.7 s): with 4.1.0-10 the player stood locked within seconds
and the page froze; with 4.1.0-11 it runs its 20 s, every time.

## Sites' storage and SQLite (2026-12-10, DG2)

Servo keeps the sites' storage (localStorage, IndexedDB and the rest) in
SQLite databases under `~/.local/share/apps/org.rustica.browser/servo`. SQLite is built
without its write-ahead log (its index is shared file memory, which the C
library gives as a private copy: `rust/browser/rustux-build`).

Until DG2 it locked with dot files: a `NAME.lock` directory beside a
database. A browser that crashed or was killed left them, and every use of
that database then waited 5 s and failed ("database is locked" in the
log); the storage thread, serving every site, waited meanwhile, and pages
using storage (YouTube's, Wikipedia's) crawled. Now:

- SQLite uses the usual unix locks, which end with the process; the
  browser removes stale `.lock` directories when it starts
  (`storage: removed a stale lock` in the log).
- Those locks are not yet kept between processes (the C library accepts
  `fcntl` locks without keeping them), so two browsers must not share the
  databases: the running one touches `servo/in-use` every 10 s, and a
  second one started meanwhile keeps no storage on disk (`storage: another
  browser has the sites' storage` in the log).

## B1: rich editors, popovers, container queries (2026-12-17, Web Browser 4.1.0-12 and -13)

The PC's list (2026-12-16): rustux.com's reply box took no typing, Google's
results had a panel over them, Gmail froze after a click, YouTube's seeks.

- **Rich editors.** A reply box such as rustux.com's (Froala), Gmail's
  compose, ProseMirror's and Quill's editors are `contenteditable`
  elements, not text fields. Servo 0.8 types into them through its
  execCommand implementation (inserttext, delete, insertparagraph...),
  which is behind a preference, off by default:
  `dom_exec_command_enabled` is now on (`sv.rs`). Clicking places the
  caret; typing, Backspace, Delete and Enter (a new paragraph) work, with
  the `beforeinput` and `input` events editors listen to.
- **Popovers.** Servo 0.8 has no popover API and no rule hiding a closed
  popover, so a page's menus and panels marked `popover` were drawn in the
  page. `popover.css` (a user stylesheet: the standard's rules, a closed
  popover not drawn, an open one fixed and above everything) and
  `popover.js` (a user script: `popover`, `showPopover()`,
  `hidePopover()`, `togglePopover()`, `beforetoggle` and `toggle`,
  `popovertarget` buttons, light dismiss, `:popover-open` in `matches()`,
  `closest()` and `querySelector*()`). An open popover carries
  `data-rx-popover-open`; the page's own `:popover-open` rules do not
  apply (Servo's selectors never match it).
- **Google's results under their left rail** (B1c, Web Browser 4.1.0-13):
  not a popover. The PC saved the results page (Chrome, a single .mhtml);
  turned into a page served to QEMU it showed the same: the rail (fixed,
  64 px) over the results. Google's results are a grid whose columns
  (64 px or more first, for the rail) are set only in container queries,
  `@container srp (min-width: ...)`, on `.srp { container: srp /
  inline-size }`. Servo 0.8 has them for Gecko only: the `@container`
  rule, the `container` shorthand and the `cq*` units are not parsed for
  Servo, and its layout never measures a container (`todo!()`). So
  (`ports/servo/patch.py`, `layout.css.container-queries.enabled` in
  `sv.rs`): all three parsed, and a query container is taken as the size
  of its document's viewport (each frame its own: a hidden 0x0 frame in
  Google's page first made every query fail). That is right for page-wide
  containers as Google's; a smaller one (a card) gets the wide rules.
  The saved page now lays out as in Chrome (the rail, then the results,
  the knowledge panel at the right).

## B2: YouTube's seeks, Google's search box, cookies, reports (2026-12-17, Web Browser 4.1.0-14)

From the PC's FoxLabs reports of 2026-12-17 (0.2.52):

- **YouTube's seeks.** The report's media log showed a seek to 2:39, the
  data there 3 s later, the page pausing, and 18 s later YouTube throwing
  its player away and making a new one at the same place, over and over
  (the spinner, "progress for a split second"). The page was never told
  the player was waiting: Servo's media element kept `HAVE_ENOUGH_DATA`
  from the first data on, and fired `waiting` only with an error (a
  condition the wrong way round). Now the player (`media.rs`) tells the
  page, for Media Source Extensions, whether it holds the data for the
  current place: `Buffering` lowers `readyState` to `HAVE_CURRENT_DATA`
  (`waiting` when playing), `Playing`/`Paused` raise it again (`canplay`,
  `canplaythrough`, `playing`); servo-script is patched to do so
  (`ports/servo/patch.py`). A seek while paused leaves `readyState` low
  until the data comes, and `play()` waits for it, as in other browsers.
- **Google's "Ask anything" cut off at the bottom.** Its search box is a
  `<textarea rows="1">` with `line-height: 22px` and 14 px above; Servo
  made rows into ems (16 px), so the words fell below the box, cut by its
  overflow and fading mask. Rows are now lines (`rows × line-height`,
  the standard's), servo-script patched.
- **Cookies kept while the browser runs.** Servo wrote its cookies only
  as it shut down, so a browser killed (a restart, a crash) lost every
  cookie set since it started: YouTube showed its user signed out until a
  reload signed them in again. servo-net now writes the jar at most every
  15 s while there are requests (beside, then renamed over). And the
  "storage in use" mark of a browser that was killed (written every 3 s)
  is taken over once it stops changing, not after 30 s: a browser started
  again at once had none of its storage.
- **Not a crash: a restart.** The browser's "ended unexpectedly" crash
  reports of 2026-12-16/17 were each the computer restarting with the
  browser open (each made a minute after boot). The desktop now asks every
  window to close, as its close button does, when the session ends (log
  out, restart, power off: `desktop.svc`'s `stop_signal=TERM`); the
  browser ends as when closed, keeping its tabs and cookies, and its next
  start is not a crash (docs/SESSION.md).
- **Pages' errors in reports.** The Gmail report could not say why Gmail
  stopped after a click: the browser was idle, the page's own script had
  failed, and pages' errors were thrown away. Uncaught exceptions and
  `console.error` are kept now (`page-errors.txt` in the browser's data
  folder: the time, the site, the message, an address's query and
  fragment left out, a repeated line counted; the newest 64 KB), and a
  FoxLabs browser report holds the newest 150 (reviewed before sending,
  as all of it).

## YT1: IntersectionObserver for YouTube (2026-12-19, Web Browser 4.1.0-15)

The PC (2026-12-18): on YouTube the thumbnails were missing, and a video's
page had no related videos at the right and no comments. Not a regression
of 4.1.0-12 to -14: in QEMU, against today's YouTube, 4.1.0-11 (built
again from LB8's commit), -12, -13, -14 and the current code all showed
the same, and switching off popover.js, popover.css or container queries
in the current code changed nothing. The pages' errors (page-errors.txt)
had one, on every YouTube page: `TypeError: ki` from YouTube's
`ytmainappweb` script, `if (window.IntersectionObserver) return new ...;
throw new TypeError("ki")`, as each lazily shown part (a visibility
root) is attached. Servo 0.8 has IntersectionObserver but keeps it off
(`dom_intersection_observer_enabled`, experimental), and no version of
ours turned it on; YouTube has evidently begun to require it (4.0.0-2 of
2026-12-07 showed the page whole; its old scripts cannot be had to
compare).

Now on (`sv.rs`), with a way back without a new build: `browser.conf`'s
`intersection_observer=0` turns it off (the browser's log says which:
`IntersectionObserver on` or `off (browser.conf)`); there is no switch
in the settings' page. Nothing of B1 or B2 is undone: popovers,
container queries and the media element's readyState stay as they were.

What it was checked against (2026-12-19), before it may be handed off:

- **The fix, offline:** a YouTube watch page recorded once
  (`scripts/web-replay.py`, kept out of git: a copy of YouTube's pages)
  and served to QEMU with the network cut off: the related videos'
  thumbnails show, no page error; with `intersection_observer=0` the
  column is empty, as on the PC (`run-browser-yt1-test.sh`, part C).
- **IntersectionObserver itself:** the first callbacks, scrolling into
  view, rootMargin, thresholds, unobserve, disconnect, an observed
  element removed, 300 observers (part A); YouTube's pattern in a page of
  our own, on and off (part B).
- **Live YouTube:** its search and a video page, 10 times each with a
  fresh profile: the browser never ended, no page error. The video page
  is whole (title, related videos with thumbnails, comments). Once,
  before that, a browser ended on the search page while a second one was
  being started (the test's doing: it did not wait for the first to
  close); not seen again.
- **Unchanged:** run-browser-b1-test (editors, popovers, Google's rail),
  -b2 (YouTube's seeks, readyState and waiting; the search box; cookies
  kept), -extras (storage, its stale lock; LB8's deadlock check),
  servotest (Wikipedia's language lists wrap, masks), the command tests
  (threadtest among them); live, Google's results beside the rail with
  the search box, Wikipedia's icons.

Not yet: **YouTube's search results** stay empty (the filter chips and
Filters show, no result list, no page error): a second thing missing,
not IntersectionObserver; turning on Servo's IndexedDB, Web Animations,
adoptedStyleSheets and FontFace too (an experiment) did not bring them. And the home page's thumbnails were seen only
signed out (YouTube's home is then nearly empty): the PC, signed in, is
the check.

## Rumble's videos: no player, the page needs IndexedDB (2026-12-20, investigated, not fixed)

The PC on 0.2.55 (Web Browser 4.1.0-15; FoxLabs report
`20261220-7c01368098a3e8a3`): YouTube plays, a Rumble video page shows a
black box where the player should be and never finishes. Found:

- **Not Cloudflare's check** (as on 2026-12-10, "Performing security
  verification"): the video page loads with its title (`browser: loaded
  https://rumble.com/v7k4x8q-... "Everyone Is Missing The Point ..."` in
  the report), Rumble's header and the cookie banner; no challenge page.
  The front page works too (thumbnails, titles), on the PC and in QEMU.
- **The player never starts**: after the video page loads, the report's
  log has no `media #` line at all (none created, none played); the
  browser's threads are all waiting, nothing busy. Reproduced live in
  QEMU (the same browser, two video pages): the poster picture shows
  under the title, no player over it, 0 media lines.
- **The page's error, live in QEMU, both video pages**: `rumble.com:
  Unhandled promise rejection: (new ReferenceError("indexedDB is not
  defined", "https://rumble.com/v7...html", 5268))`. Line 5268 of the
  page is its inline bundle (a Svelte app): its database helpers call
  `indexedDB.open(...)` and `indexedDB.deleteDatabase(...)`. Servo 0.8
  has IndexedDB behind `dom_indexeddb_enabled`, off by default
  (`servo-config` `prefs.rs`), so `window.indexedDB` does not exist; the
  browser does not turn it on (`rust/browser/src/sv.rs`).
- The report's `page-errors.txt` has no rumble.com line (its newest are
  2026-12-19's YouTube and Gmail), though the same build logs one in
  QEMU every time. Not explained yet; the PC's browser may have been a
  private window, or the error not kept. Its next report, or a fresh
  profile there, says.

Likely, not yet proved: the player waits on that rejected promise.
Proving it needs IndexedDB on (a build: `prefs.dom_indexeddb_enabled`,
with a browser.conf switch as for IntersectionObserver); without a
build, a browser with `window.indexedDB` removed would show it, but this
server has none (no Chromium or Playwright here). Servo's IndexedDB is
experimental: it was on once already, in the YouTube search experiment
above, without trouble seen; its storage is the SQLite above.

## Group 2: page errors, IndexedDB, drops, the blocker, reader view (2026-12-22, Web Browser 4.1.0-17)

The browser part of the plan after 0.2.57 (`docs/design/plan-0.2.58.md`,
group 2).

- **B3, page errors in the log.** A page's `console.error` and its
  uncaught errors ("Error at FILE:LINE:COL MSG", as Servo hands them on)
  were kept in the page's error list only; now each also goes to the
  browser's log as `browser: page error KEY` (the address without its
  query, the times it happened). FoxLabs' site suite counts those lines
  per site (a PAGE column in the report, the lines listed with the other
  problems, a Page column in the app). This is what Google Drive's and
  Gmail's stops need: the next try on the PC says why.
- **B4, B5, Drive and Gmail**: not done. They need a Google account; the
  owner's is to be used on the PC later. B3 is what to look at then.
- **B6, IndexedDB** is on (`prefs.dom_indexeddb_enabled`, Servo's own
  store, in the profile's folder); `indexeddb=no` in `browser.conf` turns
  it off. Rumble's page asked for it; whether its pre-roll ad's player now
  shows is for the PC (the blocker below may also clear the ad).
- **B7, files dropped on a page.** A file dragged from Files or the
  desktop onto a page goes through the file portal first (the chooser
  opens on that file with the title "Send NAME, dropped on the page, to
  the site": the user's Open confirms it, Cancel sends nothing), so a
  site never gets a file the user did not choose. Then, under the
  pointer: a file input gets it in `.files` with `input` and `change`
  events; anything else gets `dragenter`, `dragover` and `drop` with a
  `DataTransfer` holding it (Servo has no embedder drop, but these work
  from script). One file at a time (the first), up to 32 MB. The log:
  `browser: dropped on the page: NAME (input|drop|ignored)`; a page that
  takes nothing says so in the browser's notice.
- **B8, images behind a sign-in.** The local test (an image answered 403
  without its cookie, before and after a restart) passes. The browser
  test's long "known failure" of a lasting cookie was the test's own: its
  heavy page's browser was never closed (Alt+F4 went to the console), so
  the next browser found the profile in use. Since then a closing browser
  marks its profile `PID closing`, and a new one waits for it (up to 30
  s, or takes over a mark 8 s old), so a quick restart gets the cookies.
  rustux.com's forum images are for the PC to confirm.
- **The ad and tracker blocker** (Servo; on by default): requests to about
  90 known ad and tracking hosts, and to the hosts in
  `~/.config/netsurf/blocklist.txt` (one a line; `@@host` never blocks),
  are cancelled when they are third-party and not the page itself. The
  site menu says how many were blocked and has "allow ads here" (kept in
  `~/.local/share/netsurf/ads-allowed.txt`); Settings > Privacy has the
  switch (`block_ads=` in `browser.conf`). The log: `browser: blocker:
  HOST blocked on SITE (N so far)` at the first and each doubling.
- **Reader view** (Ctrl+Alt+R, and the menu): the part of the page with
  the most paragraph text, cleaned of scripts, forms and asides, shown
  alone in a plain column; again (or Reload) gives the page back. Logs
  `browser: reader view on|off|none`.

## App windows for web apps (2026-12-22, Web Browser 4.1.0-17)

`browser --app ID` (`webapp.rs`; `appctl webapp ID` starts it, in the
browser's sandbox with the web app's folders) shows the web app
`/apps/ID` (`WEBAPPS.md`, "As built"): always Servo; no tabs or address
bar, a slim toolbar in the app's Theme-Color, the page's title as the
window's; the app's own profile (`DATA/browser`: cookies, storage,
history, cache), no session restore; Scope and Sign-In addresses stay,
others go to the web browser (`rx_portal_url`; refused in
`request_navigation`, or sent back after a redirect); its bridge and
`navigator.standalone` on the Scope's pages only (a user script); the
user agent with User-Agent-Append; the window's size kept; one window,
brought forward when started again. It prints `browser: app ...` lines
(`app ID "NAME" WxH`, `app: URL opened in the web browser`, `app: started
again, the window brought forward`). `scripts/run-webapp-test.sh`.

## 0.2.62 group 1: stacks, the tab menu, sign-in, a second browser (2026-12-22, Web Browser 4.1.0-18)

From the PC's report of 0.2.61 (`~rxdev/incoming/20261222-5038bd8a632c048b`,
`docs/design/plan-0.2.62.md`):

- **Pages' errors keep their stacks (G1).** Gmail and Drive both stop on
  `Error: int64` from Google's protobuf code (`if(!wca(a))throw
  Error("int64")`: a 64-bit field got a value that is neither a BigInt,
  a finite number nor a decimal string); which value, the log could not
  say: Servo reports an uncaught error without its stack, and the 400
  characters kept held less than one of Google's script addresses.
  `errors.js`, put into every page and frame, sends each uncaught error
  and unhandled rejection with its stack (`\u0001rxerr`, as the
  passwords' messages); the log and `page-errors.txt` say `error: MESSAGE
  at [1]:LINE:COL | stack: f@[1]:L:C < g@[2]:L:C | scripts: [1] ADDRESS
  [2] ADDRESS`, each script's address once (queries still left out). The
  log gets the first four frames, the file up to 40 (6000 characters).
  The next report from the PC names the caller; Google's scripts are
  public, so the code around it can then be read.
- **The tab's menu (G2).** A right click on a tab: New tab, Reload,
  Duplicate, Mute tab (Unmute tab), Bookmark tab (Remove bookmark),
  Close tab, Close other tabs, Close tabs to the right, Reopen closed
  tab (each only where it applies). Not in an app window. A tab whose
  page plays shows a speaker before its close button (Servo's media
  session: `PlaybackStateChange`), struck through when muted; a click on
  it mutes or unmutes. Muting is `mute.js` in every page and frame: the
  page's audio and video elements muted, those that start later too, and
  passed on to its frames (directly when they are of the same origin, by
  `postMessage` otherwise; a frame made later asks its parent); what the
  page had muted itself stays muted. **Frames had no user scripts at all**
  (found with the test): Servo's script thread makes a frame's first
  document itself and gave it no `UserContentManager`, so `mute.js`,
  `errors.js` and the passwords' script ran in top-level pages only.
  `ports/servo/patch.py` (servo-script) now gives a frame its page's (the
  manager whose scripts the parent window holds), so all three run in
  frames too. **Not covered:
  Web Audio** (it does not go through the elements). The toolkit's
  `open_popup` now spends the right press that opened it: a menu opened
  below the pointer took that press for one outside itself and closed in
  the same frame.
- **Sign-in through other addresses (G5).** Google's sign-in comes back
  through `https://accounts.youtube.com/accounts/SetSID`; Guacable's
  `Sign-In` had only accounts.google.com, so the app sent that step to the
  web browser, where it arrived without what the sign-in had sent: Google
  answered "Error 400 (Bad Request)", the window the owner closed (the app
  was signed in already). An app window now keeps every address of a
  sign-in that began at a `Sign-In` address until it is back in the
  Scope (`webapp.rs` `route`; 10 minutes at most); Guacable 1.0.1 lists
  accounts.youtube.com as well.
- **No crash for a second browser (G6).** That step started a second
  browser while the first was open; it found the first's session marked
  `running`, took it for a crash, restored the first's tab and FoxLabs
  sent a crash report. A browser that finds another one's mark on the
  storage (its "in-use" file, fresh) now neither restores nor saves the
  session ("session: another browser is open; this one keeps no
  session"), as it already kept none of the storage.

Seen in the same report, not changed: "SecurityError: The operation is
insecure" from four scripts in the second a page was being left
(Cloudflare's beacon at `window.location.origin`, Google's bar at
`clearTimeout`); Alpine.js from unpkg failing to parse on Guacable's login
page (`cdn.min.js:3:36 unexpected token ':'`).

## Not yet

- **Modern JavaScript** in NetSurf: Duktape is ES5.1 (above); Servo
  (above) is the engine for today's sites. Video plays with Servo
  (above), YouTube's through Media Source Extensions; none in NetSurf.
- The certificate's details in the site's menu (needs the chain from
  curl's mbedTLS), blocking third-party
  cookies, asking where to save each download.
- SVG and WebP images in NetSurf.

## Test

`scripts/run-browser-yt1-test.sh` (YT1): IntersectionObserver's own cases,
YouTube's pattern with it on and off (`browser.conf`), and with
`YT_REPLAY=DIR` (or `YT_RECORD=DIR` to record first) a recorded YouTube
watch page served offline: its related videos' thumbnails, on and off.

`scripts/run-browser-tabs-test.sh` (0.2.62 group 1): an error thrown three
calls deep and a rejection logged with their stacks and the script once; a
second browser opened while one is (no tabs restored, no crash counted); a
page and its frame playing a tone (the tab known to play); the tab's
right-click menu, Mute and Unmute (the page and its frame), Duplicate,
Close other tabs, Reopen closed tab.

`scripts/run-browser-b2-test.sh` (B2): the textarea's rows as lines, a
YouTube-like page's seeks while playing (it appends only on `waiting`)
and while paused (`readyState` low until the data, then `canplay`), a
page's error kept without its query, a cookie kept by a browser killed
20 s later (and the stale mark taken over), the desktop stopped: the
browser ends as when closed and its next start is no crash.

`scripts/run-browser-test.sh`: QEMU with the desktop and web servers on
the host (HTTP and HTTPS with a test CA): the app installed at start and
the default browser, a page rendered (its colours), the hand over a link,
a link clicked downloads a file with the same bytes, a URL typed in the
address bar loads over HTTPS, a local file by its path, a page whose body
scrolls with one scrollbar, an unknown CA refused, a heavy page, hundreds
of sockets, JavaScript (scripts run and change the page, a timer, a click
handler, XMLHttpRequest), the clipboard both ways with another window, a
file upload through the file chooser, a file dropped on a page, IndexedDB, page errors in the log, reader view and the blocker, a cookie and a cookie-guarded picture kept across a restart;
Rustica's window: the start page, zoom, find in page, a bookmark kept,
tabs, the address bar's suggestions from an earlier run's history and its
searches, full screen; the right-click menu and its "Copy link address", a
middle click opening a tab behind (a download: the tab closes), the
library's downloads and history, Ctrl+Shift+T, the page's source; zoom
kept per site, the site's menu, clearing browsing data in the settings, a
private window that keeps nothing, the tabs back after the browser was
killed. The network test also checks libcurl (`curltest`): HTTPS, HTTP/2, Brotli and
Zstandard.

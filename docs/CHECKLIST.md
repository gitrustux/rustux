# Rustux and Rustica: what is left

Written 2026-12-23 from the old `CHECKLIST.md` (2026-10-31 to 12-23) and
`LABS.md` (FoxLabs' plan). Only what is not done is here; what is done is
in `INFO.md` (release notes). Items the old files still listed as open but
that were done meanwhile were checked against the code and docs and left
out (noted at the end). Details of each area stay in its own page in
`docs/` (named in brackets).

**On hold** (the owner, until said otherwise): work on the PC or the
laptop, anything that needs buying, GitHub pushes, the build service,
Wi-Fi, GPU, Bluetooth, rustc on Rustica, JH7110 (RISC-V board) work.
Items under a hold are marked **(hold: ...)**.

---

## 1. Before the next handoff

- [x] The branch: every release since 0.2.57 was built from `riscv64-r1`
  and handed off as the bundles' `main`; the local `main` (in
  `~/work/rustux`) is fast-forwarded to `riscv64-r1` after each commit
  (no merge, nothing rewritten), and `_step63` is built from it.
- [x] Release checks (2026-12-23, at 53a1d385; the commits after it are
  docs only): `release.sh --test` with real images on amd64, arm64 and
  riscv64, 0.2.62 with a boot driver in each; the install test (A1-A4)
  on all three images; `run-release-migrate-test.sh` from the published
  0.2.11 (old layout, migrated) and 0.2.61 (boot partition). Run again
  if code changes before the handoff.
- [x] Release checks for 0.2.63 (2026-12-25, at d40b40e6, `_step63`'s
  code; the commit after it is docs only): `release.sh --test --version
  0.2.63 --arm64 --riscv64` rc 0 (`source/0.2.63/`, its PACKAGES.txt the
  rebuilt server packages, the third-party archive from the handoff's
  copy, releases.json `source` for all three images); the install test
  on amd64 (all parts), arm64 and riscv64 (A1-A4);
  `run-release-migrate-test.sh` from the published 0.2.11 and 0.2.62;
  `run-arm64-test.sh` and `run-riscv64-test.sh`. All passed.
- [x] Release checks for 0.3.0 (2026-12-24, at 96c210f6): `release.sh
  --test --version 0.3.0 --arm64 --riscv64` rc 0 (`source/0.3.0/` with
  PACKAGES.txt, the third-party archive kept, releases.json `source` for
  all three images); the install test on amd64 (all parts), arm64 and
  riscv64 (A1-A4); `run-release-migrate-test.sh` from the published
  0.2.11 and 0.2.62; `run-arm64-test.sh` and `run-riscv64-test.sh` at the
  same commit. One failure, the test's: amd64's F1 typed
  `rustica-migrate-boot --yes` while the start's rpg still ran, and it
  refused, as it should ("rpg is changing the system"). The four
  migrations in the install and migrate tests now wait for rpg's lock to
  go; F, G and H pass with it against the same image, and the migrate
  test from 0.2.62 again. (The test number was 0.3.0; the owner chose
  0.2.63 first, the plan above.) ap2 too once ffmpeg was installed
  (2026-12-24): all checks passed.
- [x] The owner's decisions of 2026-12-24 (second round):
  - No "-rc1": the candidate is 0.2.63 (testing), then 0.3.0 from the
    same commit (section 1b). `release.sh` took its series from a fixed
    0.2, so the build after 0.3.0 would have been 0.2.64, refused as not
    higher; the series is now the newest published build's (0.3.1 next).
  - Outside apps are kept by default: `publish-apps.sh --drop ID` or
    `--drop ID=VERSION` is the only way one leaves (with its sources);
    an outside version without sources stops the run instead of being
    left out. "Outside" is an app this tree does not build: Guacable
    (com.guacable.app, in `userspace/apps`) is the project's, whatever
    its namespace, so its 1.0.0-1 (no sources) is left out as before.
    `run-publish-test.sh`: all checks passed. For the first publish
    with sources: the one outside app published, the dice 1.0.0, has
    none yet, so that run needs `--outside` (its current version's
    sources) or `--drop io.github.gitrustux.dice`, or it stops.
  - Found building from the published sources alone (the owner's item
    4 of 2026-12-24): `build-ports.sh` built `netsurf`, whose recipe builds
    the browser, before `libcxx`, `mozjs` and `servo`, which it needs; a
    tree with an earlier build hid it. Now after them. MariaDB's recipe
    printed "tail: option used in invalid context" instead of its logs
    when its host step failed (`tail -20` with two files): `tail -n 20`.
  - Rustica built from the published sources alone (0.3.0's test release,
    96c210f6; `BUILDING.md` "Building from the published sources"): it
    does not build as published. Missing: the permissive crates.io crates
    (1,675 with the toolchain's), the original mozjs_sys and Servo
    `.crate` files, Helix's grammars, PHP's re2c-made
    `mysql_sql_parser.c`. With those supplied (scratchpad only), all but
    MariaDB built offline; the C programs match git's byte for byte, the
    Rust programs (build paths), the server programs (built before the
    C library changed) and the kernel (git hash, date) do not. No
    container without network here (no user namespaces, no docker).
    Fixed in the tree: `build-rust.sh`'s size check outside git. Open:
    the archive's contents, PHP's parser, rebuilding the server
    programs at the release commit, `libgnutls28-dev` and `re2c` on the
    build machine (the owner's choices).
  - The owner's answers (2026-12-24, third round): the third-party
    archive now carries every crates.io crate (`vendor/`, 1,675, made
    with a CARGO_HOME of its own: cargo's registry here unchanged), the
    original mozjs_sys and Servo `.crate` files (`downloads/`) and
    Helix's grammars (`helix-grammars/`): 585 MB,
    `rustux-thirdparty-7b6eaf3dce36f942`. A server package built at an
    older commit gets that commit's tree beside the build's
    (`make-sources.sh`; MariaDB, not rebuilt: 2fa52056's). nginx,
    SQLite and TinyCC rebuilt with the current C library (nginx
    1.30.8-8, sqlite3 3.54.1-5, tcc 0.9.28~rc-3; run-server-test and
    run-tcc-test pass). PHP: its parser made with re2c 3.1 and
    committed, PHP rebuilt (8.5.13-10, with zlib, nghttp2, brotli, zstd,
    mbedtls, curl, sqlite and pcre2 built again: nginx and sqlite3 came
    out the same); run-server-test passes. Open: path-independent builds
    (after 0.3.0).
  - `scripts/build-from-sources.sh` and, for the owner as root,
    `scripts/source-build/run.sh` (Docker, `--network none`; BUILDING.md).
    Tried here without Docker (all three architectures, from
    make-sources' files and the new archive): all built but PHP's port
    (no parser) and MariaDB's (no GnuTLS here) and their packages; no
    download tried. The owner's run of run.sh in Docker (0.2.63's
    sources): the same, MariaDB failing on the build machine's
    `/usr/include` (GnuTLS, PCRE2, zstd found there): its recipe now
    looks in the sysroot alone (`CMAKE_FIND_ROOT_PATH`, `CONC_WITH_SSL`),
    needs no GnuTLS, and names the socket the published one has built in
    (`/run/mysqld/mysqld.sock`, from a CMake cache before). Its first
    start in run-server-test then often outlasted the test's wait: not a
    lock (the C library's fcntl locks are unchanged since 2026-12-09) but
    the TLS key MariaDB makes on its first start, in wolfSSL's 32-bit
    big-number code, which MariaDB's bundled build picks on x86-64 (the
    main thread in `sp_2048_*`, read from QEMU's monitor while it ran).
    With `-DHAVE___UINT128_T` (64-bit words): run-server-test passes 3
    of 3. The owner's choice: rebuilt from this recipe as 12.3.4-5
    (12.3.4-4 was only in git, never in the pool: the pool has -1 to -3,
    and -5 takes -4's place in the next release). run-server-test 10 of
    10 with it; `run-mariadb-upgrade-test.sh` (new) from the pool's -3
    and from git's -4: the data (InnoDB, Aria, MyISAM), a user, root's
    password and the socket kept, the service up again with the new
    mariadbd, a restart after it, no errors: all checks pass both ways.
  - The owner's Docker run of 0.2.63's sources (at 275924fd): every
    step built (84), no download. Compared with git's programs: the C
    library's archive differed only in its members' order (a glob in
    the builder's locale), so every program linked with it did. Option
    A, the owner's: `LC_ALL=C` in `userspace/build.sh` and
    `build-ports.sh`, the ports (all but the browser's) and the server
    programs built again: the C library, the 116 C programs, nginx,
    sqlite3, curltest and TinyCC's libc.a are now Docker's byte for
    byte; PHP, tcc and MariaDB differ only by their build paths (and
    the Rust programs). New versions: nginx 1.30.8-9, sqlite3 3.54.1-6,
    php 8.5.13-11, tcc 0.9.28~rc-4, mariadb 12.3.4-6, jstest 153.8.0-7
    (jstest's own warning, an unneeded `mut`, fixed; mozjs_sys's are
    upstream's).
    The old archive (a4cdb83e) moved from `~/handoff/src` to the
    scratchpad, the new one and its six 100 MB parts in its place.
  - The third-party archive moved from the scratchpad to
    `~/handoff/src/` (and its three parts to `~/handoff/src/parts/`),
    SHA-256 checked.
- [x] The handoff: `_step62` and `_step62b` applied (2026-12-23); 0.2.62
  published on testing for all three architectures (2026-12-24T01:19Z,
  rustux 9a3f16ce), the apps (Web Browser 4.1.0-19 and eleven others),
  jstest 153.8.0-5, the drivers repository's empty indexes. The published
  amd64 image passes the install test (A1-A4).
- [x] For the next handoff (fixed, committed at 4366a914; in `_step63`): release.sh
  takes the split kernels' system image from the build's output (the
  second run at one commit had none: the owner cleared cargo's
  fingerprint by hand), and the builder's self-test reads only SDK
  folders (it took the tarballs for versions and failed after 0.2.62).
- [x] **0.3.0 released** (2026-12-25T10:59Z, the owner's checks):
  built from b5ea2e6c (rustica da04aac) for all three architectures,
  promoted to stable; releases.json lists 0.3.0 under stable for amd64,
  arm64 and riscv64, each with `source/0.3.0/`, and testing's 0.2.63
  with `source/0.2.63/`; blackfox lists rustica-system 0.2.11, 0.2.62
  and 0.3.0 (0.2.10 gone). The next build is 0.3.1.
- [x] `CONTRIBUTING.md` (2026-12-25, for the 0.3.0 announcement): the
  repositories, AI-assisted work permitted and encouraged when each
  commit says so (a trailer naming the model or tool), the licence, what
  a pull request needs (no warnings, the tests, docs in the same commit,
  LF, what was not tested), hardware reports through FoxLabs, apps
  through foxden-apps. Security reports: GitHub's private vulnerability
  reporting (the owner turns it on in each repository's settings). In
  `_step64`.
- [x] The PC on 0.2.63 (2026-12-25, its "all" report
  20261225-8b531e19a57810c7): updated by itself from 0.2.62 (03:15),
  restarted into 0.2.63; MariaDB 12.3.4-3 -> 12.3.4-6, nginx 1.30.8-9,
  php 8.5.13-11, sqlite3 3.54.1-6 upgraded, each started again at once;
  every service running; MariaDB's start logs three warnings and no
  error (no MAC address to read; max_open_files held at 1024, its table
  cache 421 for it). Not in the reports: the databases' contents, the
  startup sound, choosing several items, the licence folders, the
  source pages.
- [x] `_step63` applied (2026-12-25, checked from the files): rustux
  68f8ddfe and rustica 87772f5 in production, the apps published with
  their sources (02:12), 0.2.63 built for all three architectures
  (BUILDS.txt 2026-12-25T08:32Z), `--withdraw-testing 0.2.63` (testing
  holds 0.2.63 alone), `--sources 0.2.11` and `--sources 0.2.62`
  (`source/` 0.2.11, 0.2.62, 0.2.63, thirdparty; each SHA256SUMS
  checks; runtests in 0.2.63's tarball). `step/src`'s archive removed.
- [ ] The stable images (2026-12-25): the owner removed them by hand at
  02:43-02:44 (0.2.11, old, before arm64; and 0.2.62's), and will not
  remove stable copies by hand again; 0.2.62's are not put back (the
  owner: the download page fixed instead). `release.sh --index` does
  that, but its `sources_prune` kept a build's sources only while one of
  its images was published: it would have removed `source/0.2.11` and
  `source/0.2.62` while blackfox and redfox still offer both builds'
  packages (and testing 0.2.62's). Fixed: kept while an image is or a
  suite lists its rustica-system version (`--sources V` takes the same
  test). Tried on a copy of production's `html/rustica` and suites:
  releases.json lists 0.2.63 alone, 0.2.11's dead links gone,
  `rustica-live-amd64.img` to testing's 0.2.63, both sources kept; the
  release.sh before the fix removed them. In `_step63b`, which runs
  `--index`. 0.2.10, offered by the stable suites, has no sources: it
  leaves them when 0.3.0 is promoted.
- [x] The handoff `_step63` (prepared 2026-12-24, `~/handoff/_step63`):
  release 0.2.63, the candidate for 0.3.0. rustux from 9a3f16ce to this
  commit, rustica's kernel submodule bumped; the third-party archive
  (613 MB, 24 MB parts: apply.sh joins them, checks git's SHA-256 and
  puts it in `step/src`); Web Browser 4.1.0-20's program
  (`netsurf.gz.part*`); the apps published with their sources; the lab
  builder's setup again (setup.sh changed). Then, by hand:
  `release.sh --version 0.2.63 --arm64 --riscv64`, `--withdraw-testing
  0.2.63`, `--sources 0.2.11`, `--sources 0.2.62`; the PC's checks
  (apply.sh's end). The release checks at d40b40e6 passed (section 1,
  2026-12-25). After them, from the owner's second Docker run:
  `make-sources.sh` keeps the scripts in `userspace/bin` (runtests) in
  the tarball; at 93eff94e `release.sh --test --version 0.2.63 --arm64
  --riscv64` passed again (runtests in `source/0.2.63`'s tarball, no
  built program); the install and migrate tests not run again for it. Found rehearsing it: a web app
  (Guacable) was packaged from the checkout's own folder, so a
  development account's umask (775) went into it and publish-apps
  refused Guacable 1.0.1-1 as "published with other contents";
  build-apps.sh now copies it first, as the other apps. Built as rxdev,
  Guacable is the published file and the eleven others new versions.
- [x] On the PC: the 7 checks of `_step62`'s apply.sh passed, and
  FoxDen's drivers section found (2026-12-24).
- [x] Publishing (the owner's): 0.2.62 promoted to stable (2026-12-24):
  `dists/blackfox` signed (Release, Release.sig), rustica-system 0.2.10,
  0.2.11 and 0.2.62 in its index, the stable images and BUILDS.txt at
  0.2.62; a fresh client on blackfox finds 0.2.62.

## 1b. Towards 0.3.0, the first public stable release (agreed 2026-12-23)

The path, in order:
1. Fast-forward `main`, the final checks (section 1), the handoff, the
   next build (0.2.62, everything since 0.2.61) to testing.
2. The PC hold lifted for one session: install it, update to it, and one
   real install **alongside Windows on a spare disk** with the boot
   partition (`_step19` has never run on real hardware); Guacable,
   MariaDB and a few big sites.
3. A pre-release review on the final code, in a fresh session: security,
   licences, secrets in git history; what is critical fixed.
4. The candidate as 0.2.63 to testing (the owner, 2026-12-24: no
   "-rc1"; `release.sh --arm64 --riscv64`, the number its own), then
   `--withdraw-testing 0.2.63` (the testing images before it, which have
   no sources); used a few days. If it holds, 0.3.0 built from the same
   commit (`release.sh --version 0.3.0 --arm64 --riscv64`), promoted to
   stable, the source published. (The number after 0.3.0 is 0.3.1:
   `release.sh` takes the series from the newest published build.)
5. 0.3.0 announced, with the known issues and arm64 and riscv64 marked
   previews.

Blockers before 0.3.0:
- [x] The stable channel published (`dists/blackfox`, 0.2.62, 2026-12-24).
- [x] A real install alongside Windows (step 2 above). The owner,
  2026-12-24: installed alongside Windows 11 on the laptop (C: shrunk,
  "alongside"), and it boots; rboot's menu starts Windows; the clock is
  right in both. Found: igc's "no link yet" lines over the installer's
  questions; fixed (drivers' output off the screen, INFO.md 0.3.0). Left
  as it is (the owner, for now): the PC and the laptop start Windows
  unless F12 picks Rustica, though the installer put Rustica first in
  BootOrder (Windows or the firmware puts Windows back; not looked into).
  Upgraded desktops keep their saved panel list without the workspaces
  (the owner: fine as it is).
- [ ] Source beside the binaries: NetSurf (GPL-2) and Servo (MPL-2.0),
  and every other port whose licence asks for it, either through GitHub
  (hold: GitHub, to lift for the release) or as source tarballs beside
  the images. Made 2026-12-24 (b78680bb): `scripts/make-sources.sh`,
  `release.sh` step 2b, `RELEASES.md` "Sources". The first
  `release.sh --test` run (0.2.63, 2026-12-24) made them, then the index
  removed them (`sources_prune`: one `ls` of three patterns, failing as
  stable and archive had no 0.2.63); fixed, checked with `--index` on that
  tree (0.2.63 kept, a version without images removed, releases.json
  `source/0.2.63/`), and release.sh now stops if the build's sources are
  gone after the index. The whole `release.sh --test --arm64 --riscv64`
  run again at 68675e34 (2026-12-24): rc 0, `source/0.2.63/` (65 MB
  tarball, README, SHA256SUMS) and the third-party archive kept,
  releases.json `source/0.2.63/` for all three images; the install tests
  (amd64 all parts, arm64 and riscv64 A1-A4) and the upgrades from 0.2.11
  and 0.2.62 pass. To do: the next handoff carries the third-party
  archive (270 MB, in parts) into `step/src`. Not tested: a build from the
  tarballs alone.
  The owner (2026-12-24, decision 2), done the same day:
  - stable 0.2.11 and 0.2.62's sources from BUILDS.txt's commits:
    `release.sh --sources V` (`make-sources.sh --commit C`). 0.2.11
    fetched nothing (no Servo, SpiderMonkey or MariaDB, no copyleft
    crate; its ports in git): its README names no archive. 0.2.62 has
    HEAD's third-party inputs (the same ports and Cargo.lock files): HEAD's
    archive. Made into the scratchpad: 38 MB and 65 MB. Refused again
    after MariaDB's recipe changed (f1dec006, 82cede8a; found making
    _step63): the check now compares what MariaDB's port fetches (its
    version, SHA-256s, addresses), not its build flags; both made again
    at e1486ed0's successor.
  - the testing images before the first build with sources withdrawn:
    `release.sh --withdraw-testing 0.2.63`, after the 0.2.63 build (the
    owner's plan of 2026-12-24; 0.3.0 before it).
  - server-package versions without sources out of the pool:
    `publish-repo.sh --sources` (release.sh passes it), each build's
    `PACKAGES.txt`; at 0.3.0 the versions older than 0.2.62's go (0.2.11's
    nginx 1.30.8-3, php 8.5.13-3 and sqlite3 3.54.1-1 stay).
  - `publish-apps.sh` publishes each app's sources and requires them
    (`source/ID/VERSION/`): the tree and the third-party archive for the
    project's apps, the signed folder for outside ones; a version
    published before without them is left out (so after 0.3.0's handoff
    each app has one version, its newest).
  Tested: `run-publish-test.sh`, `run-outside-test.sh`,
  `run-version-order-test.sh` (which the sources requirement of 61c29e33
  had broken: its stand-in builds had none; they have stand-in sources
  now), and the new modes in a `--test` folder with stand-in images (the
  sources of both builds made and in releases.json, the withdrawal of 4
  images, none of 0.3.0's). Not run on the server: the handoff does that.
- [ ] The pre-release review (step 3 above). Done 2026-12-24 in a fresh
  session: `~/incoming/REVIEW-0.3.0.md`, "ship after fixes". Each finding
  checked against the code here:
  - L1 (channel_read's peek, then take): a real bug, worse than "low":
    two threads reading one channel could be given a message past their
    buffers. Fixed (one lock), `threadtest` checks it.
  - H1 (drivers' DMA not confined): true, by design: the IOMMU is on only
    in the Lab or with `iommu=on`, so passing `RX_BTI_CONFINED` to every
    driver (the review's fix) would only be refused. Confining every
    driver means the IOMMU on for every machine: not for 0.3.0 (the
    owner to decide); the notes say so. The owner (2026-12-24): yes,
    with `iommu=on`, off by default. Done: devmgr asks a confined BTI
    for every driver when the command line has `iommu=on` (not for
    `lab`, which still confines only the candidate); `run-lb13-test.sh`
    and `run-lb13-vtd-test.sh` check the network and edu confined (edu
    from the start, bound by hand and restored: its stray write blocked
    3 times), both pass, and `run-lb12-test.sh` still passes. Not tested
    on real hardware.
  - M1 (no licence texts or source pointer in the image): true; the
    owner to decide the form.
  - M2 (no Valid-Until): true; an old index is already refused, so what
    is left is holding a machine at its current version; turning it on
    means signing the repositories again on a schedule. The owner to
    decide.
  - M3 (http:// sources accepted): true, the defaults are all https.
  - M4 (labd sends the key to an http:// api= root set): true, the tests
    use http://10.0.2.2; a warning line at most.
  - M5 (apps repo: 19151 files of an old target/ tracked): true, only
    /root/.cargo paths in them, nothing secret.
  - M6 (`--yes`): already safe: without `--disk` the installer stops, and
    INSTALL.md says what `--yes` skips.
  - The review's notes items 2 and 5 are wrong: passwords saved before
    still fill in; labd's key is kept in a 0600 file, not encrypted.
  - The owner's decisions (2026-12-24): M1 done as licence folders from
    each component's own files (`make-licenses.sh`, RELEASES.md
    "Licences"; MuPDF is not shipped: Document Viewer is hayro), sources
    required for publishing and promoting; M2 off and H1 as it is, both
    in the notes (INFO.md); M3 and M4 warnings done.
    The licence texts gone over again (2026-12-24, item 6): 125 entries
    said "no copy here" (MPL-2.0 for 120 crates, LGPL-2.1-or-later 3,
    BSL-1.0 2); the standard texts are now in `scripts/licence-texts/`
    and copied, so none is left. ICU in SpiderMonkey (the browser,
    jstest) is ICU 78's own `LICENSE` with its data notices, not the
    Rust crate's. The wallpapers are credited as made with Claude for the
    project; the startup sound as Pixabay's "Startup sound variation (6)"
    under the Pixabay Content License, then (the owner, 2026-12-24)
    replaced by one `make-system-sounds.py` makes, as that licence forbids
    passing the sound on by itself: all the sounds are the project's now
    (a rising chime over a soft chord, 3.2 s, kept as MP3 through ffmpeg;
    `run-sound-test.sh` all checks passed with it, 2026-12-24). The
    builds published before carry Pixabay's (0.2.3 to 0.2.62), and so
    will their sources (`release.sh --sources 0.2.11`, `0.2.62`).
  - The race search the owner asked for (2026-12-24; there are no ports,
    FIFOs or futexes in this kernel):
    - Every copy to or from user memory (52 checks, then a copy): another
      thread unmapping or protecting the buffer in between made the
      kernel fault in kernel mode, which stops the machine. Any program
      could; `threadtest` stopped QEMU 2 runs of 2. Fixed: one copy
      routine per architecture whose faults fail the call
      (`arch::usercopy`, `SYSCALL.md`); passes 3 of 3, about 950 faults
      caught a run.
    - `vmar_protect` from no access back put the pages in the page tables
      after letting go of the lock: an unmap in between left entries,
      for pages its VMO could then free (a use-after-free a program could
      read and write). `threadtest` found 95 and 142 of 4000 ranges left
      without the fix; fixed (under the lock), 0 with it.
    - Two threads starting one thread at once: the loser's id stayed in
      the process's list, so the process never ended. Fixed by reading
      (`forget_thread`). `threadtest` checks it (300 rounds in a child
      that must then end): the child never ended without the fix (not
      even killed), it passes with it.
    - Sockets, channel writes (handles taken under the table's lock),
      waits (registered before looking; a wake-up is kept until the
      block), interrupts (the table's slot cleared under its lock before
      the object goes), the display claim, VMO read/write (now through
      the copy above): no race found.
    - Left, low: a timer `set` while an old deadline fires may signal
      once early; after a copy-on-write fault another CPU may read the
      old page until the shootdown (a moment); `process_set_creds` of another process checks "not started"
      before setting (root only).
    - Fixed after the report (the owner, 2026-12-24, item 7): a driver
      that forked with pages pinned shared them copy-on-write, so its
      next write moved its page to a copy while the device kept the old
      one, now the child's. A VMO with pins is now copied at once at a
      fork (the pin counted under the pages' lock). `edutest` checks it
      (11 checks): it failed on the old kernel, passes now.
  - The compositor review: the messages are bounds-checked throughout,
    but nothing told apps in their sandbox apart. Any app could become
    the panel (close, hide and list every window), read or set the
    clipboard at any time and take full-screen screenshots silently.
    Fixed: the kernel marks a message from a sandboxed job
    (`RX_SENDER_SANDBOXED`, in the padding of `rx_sender_t`); the
    compositor refuses `SET_ROLE` from one, gives it the clipboard and
    screenshots only while one of its windows has the focus or in the
    10 s after Print Screen, and 8 windows at most. `run-sandbox-test.sh`
    checks it (the window limit too: each app opens 9 more, 7 come). Left: a sandboxed app can still go full screen (and draw
    what it likes there) and lock the screen.
    Changed for the user: `appctl run org.rustica.screenshot --now`
    typed in a terminal is refused (no window, no Print Screen); Print
    Screen and the app's own window work (`run-ap1-test.sh`). A
    `screen` permission for apps would let it from a terminal too: the
    owner to decide.
  - Found on the way: `run-network-test.sh` gave QEMU 512 MB, and since
    the licence files (61c29e33) the firmware no longer loads the tests'
    kernel there, the full one with its 221 MB image inside: no boot at
    all. Now 1 GB (every other test has 1 GB or more). The images are not
    affected: they carry the split kernel (B6; 0.2.62's amd64 image:
    `rustux.efi` 0.5 MB, `system.img` 208 MB), and 0.2.62's boots to its
    shell in 512 MB. The minimum written down (the owner, 2026-12-24): 1 GB,
    2 GB recommended (`INSTALL.md`). Its connection to the guest's Rust server is
    tried again while it resets (a 3 s race, seen with the old kernel
    too); its other failures in four runs were keys lost by QEMU's
    sendkey (`fe;:2`, `ht://`), the last run all 66 checks. Since (item
    9): each line is typed, its echo awaited, and erased with Ctrl+U and
    typed again if a key is missing (up to 3 times); lines too long for
    the screen (2, over 140 characters: the editor redraws them) are not
    checked. Three runs passed; one line was typed again in one of them.
    `run-riscv64-test.sh` rebuilds the C programs first, as the aarch64
    test does (it used stale ones).
- [x] Selecting several items, as other desktops do (the owner, on the PC,
  2026-12-24). Done 2026-12-24: the desktop and Files, `scripts/run-select-test.sh`
  (19 checks); the shell-ui, desktop, ui and window tests pass with it:
  - The desktop's icons: only one selected at a time today (`desk.rs`:
    `sel: Option<usize>`). Wanted: a selection rectangle (marquee) by
    dragging on empty desktop; Ctrl+click adds or removes one, Shift+click
    takes the range from the last one clicked; Shift+arrows extend from
    the keyboard, Ctrl+A selects all. Then the actions on all of them:
    Open, Copy, Cut, move to the trash, dragging them together.
  - Files: Ctrl+click, Shift+click, Shift+arrows and Ctrl+A work in its
    list (rustica-ui's table, since 2026-12-09); the marquee from empty
    space below or beside the rows is missing.
  - Which button draws the marquee: the left button, as GNOME, KDE, macOS
    and Windows all do; the right button keeps opening the menu (the
    owner's decision, 2026-12-24).

In the release notes, or fixed first:
- [x] Saved browser passwords are plain text: saving off by default until
  they are encrypted (section 6), or a clear warning. Done 2026-12-24:
  Web Browser 4.1.0-20, Settings > Privacy > "Offer to save passwords",
  off, the reason beside it (`run-browser-test.sh` 96 checks).
- [ ] arm64 and riscv64: `getrandom` is not strong enough for keys
  (section 8): the images called previews. The 0.3.0 notes drafted in
  `INFO.md` "0.3.0" (this item, the next and the rough spots). Done in 0.2.62 (2026-12-23):
  `sshd` refuses to run there (exit 78, not restarted, no host key made)
  until `RNDR`/`Zkr` are read; the notes must say so, and that sshd is
  off by default on the Desktop edition, on for the Server.
- [ ] The notes must also say: systems installed before 0.2.62 keep
  their sshd setting (`/etc/svc/enabled/sshd`, the old unit), so sshd
  stays on there, Desktop included, until `svc disable sshd`; on an older
  arm64 or riscv64 install the old unit starts the refusing sshd again
  until its start limit, then shows it failed (`svc disable sshd` ends
  it). A host key made before 0.2.62 on arm64 or riscv64 came from the
  weak source: remove `/etc/ssh/ssh_host_ed25519_key*` there.
- [ ] Known rough spots: the app hang after the Image Viewer; the
  browser's Gmail and Drive, YouTube's freezes and blank search (the
  owner, 2026-12-25: GPU support needed, not before 0.3.0; three
  reports in `~/incoming`, 20261225-*). MariaDB's error at every start:
  gone (below).

## 2. Waiting for the PC (hold: PC)

- [ ] Browser: Google Drive does not start; Gmail's reply shows only the
  background (both fail on Google's `int64` check; plan-0.2.62 G1, B4,
  B5 with the owner's test account).
- [ ] Browser: Rumble's video still black (an 8 s silent clip: likely
  the pre-roll ad); check with IndexedDB and the blocker.
- [ ] Guacable: Google's sign-in "Error 400" (G5, read from the log, not
  reproduced); a listing with a photo and checkout.
- [ ] MariaDB: "Fatal error in defaults handling" at every start (the
  `conf.d` fix in 0.2.62 to confirm).
- [ ] Google's, Bing's and Mojeek's results show with Servo.
- [ ] USB hubs' port changes with the PC's KVM switch (S4).
- [ ] FoxLabs' done-whens on the PC: AI2b (a Linux and a Rustica capture
  of a port compared; a forced panic's last lines at the next boot,
  whether the firmware keeps RAM; network boot through the firmware's
  HTTP Boot); AI7 (a hardware test of the rtl8125).
- [ ] AI4: System Monitor's Explain clicked through with the desktop.
- [ ] The second monitor on the board's own outputs with the Ryzen's
  integrated graphics enabled (a second GOP would need no new driver).
- [ ] arm64 and riscv64 images on real hardware (hold: buying, JH7110).

## 3. Waiting for the laptop (hold: laptop)

- [ ] The steps' laptop checks, with a known-good USB stick: `_step15b`
  (the stick's bulk-transfer timeouts on 32 KiB writes; check the stick
  on Windows first), `_step16` (ext4 root, power off while writing),
  `_step17`, `_step18`, `_step19` (rboot boots Rustica and Windows),
  `_step20` (the live menu, the installer's dry run; no installation on
  the laptop until decided).
- [ ] The two early crashes (a stack overflow, an unbacked mapping):
  `dmesg | grep FAULT` names them now.
- [ ] AI4: the laptop's headphones checked with the owner's key.
- [ ] Proxmox: the phase D and E checks (a real `curl
  https://rustux.com`, ssh from another machine).

## 4. Kernel and system

- [ ] `fsd` restarted when it ends (designed 2026-12-22, deferred: the
  state outside fsd and the C library reconnecting; plan-0.2.58 L3).
- [ ] `fsd` serving more than one request at a time.
- [ ] A userspace compatibility library over handles (as Fuchsia's
  `fdio`), so `spawn` can go away.
- [ ] Per-CPU run queues with stealing; device interrupts spread; wake-up
  latency.
- [ ] The kernel's xHCI driver moved to userspace (with USB storage).
- [ ] PCI: hot-plug and power management; segments other than 0.
- [ ] INTx through the IOAPIC (needs `_PRT`: the AML interpreter, phase P).
- [ ] Kernel stacks committed on demand (128 KiB a thread today); more
  than 256 threads and processes.
- [ ] Shell and terminal: a raw-mode program's mode given back after
  `fg`; process groups.
- [ ] Commands: `awk`, `sed`, `vi`; `--json` for the uutils commands not
  yet covered.
- [ ] An app started right after the Image Viewer closes can hang (a
  timing race; seen in `run-openwith-test.sh`, about two runs in three,
  2026-11-27).
- [ ] Later sounds: errors and warnings, a device plugged in or out, the
  trash emptied, a screenshot.
- [ ] Updates without a restart for most of the system (only the changed
  services restarted; apps told they were updated).

## 5. Desktop and apps

- [ ] The desktop's menu: Align to grid, icon size, Show desktop icons.
- [ ] Files: "Always use it" in Open with, Open in a new window, sort by
  type, icons or list view.
- [ ] Menus elsewhere: Move in the title bar's menu; a taskbar button's
  recent files.
- [ ] Settings > Apps and the panel's Updates show apps, services and
  drivers apart; on Rustica Server the same through `rpg`; a service's
  log in FoxDen > Server.
- [ ] FoxDen's review of web apps for publishing (FD7a's checks, for
  data).
- [ ] **M2-M5, mods** (`MODS.md`): the mod manager (Settings > Mods, load
  order, conflicts, profiles, safe mode); widgets and applets as mods
  over a documented protocol; deeper slots (sounds, lock screen, window
  decorations, shortcuts, the menu, whole shells); an SDK and FoxDen
  pages for mod makers. Icon packs and fonts as mods.
- [ ] **T3, Rustica Studio**, the IDE (TCC first).
- [ ] The build service on rustux.com (`docs/design/app-build-service.md`)
  (hold: the build service).
- [ ] Helix: YAML (C++ scanner), the git gutter, language servers.
- [ ] **L, languages and keyboards**: message catalogues, a language in
  the installer and Settings, locale formats, fonts and shaping,
  right-to-left, input methods, more keymaps, a layout switcher.
- [ ] **Printing**: IPP Everywhere first, a print service, a Print
  dialog, Settings > Printers; USB printers later.

## 6. Browser

- [ ] The certificate's details in the site menu (needs the chain from
  curl's mbedTLS); NetSurf's bad-certificate page with a way through.
- [ ] Blocking third-party cookies; asking where to save each download.
- [ ] Saved passwords encrypted with the user's key (kept in plain text
  in the app's folder today).
- [ ] Extensions and user scripts, as mods of the browser.
- [ ] NetSurf engine only: WebSockets, WOFF2, local storage on disk, SVG
  and WebP (Servo has them).

## 7. Hardware and drivers

- [ ] **P, power**: the ACPI AML interpreter in userspace, the lid, the
  power button and battery events, suspend (S3), hibernate (S4).
- [ ] More drivers: USB audio (isochronous xHCI transfers; USB headsets),
  HDMI and DisplayPort sound, the I2C touchpad (needs P), webcams.
- [ ] Wi-Fi: the PC's Qualcomm FastConnect 7800, the laptop's Intel
  AX201 class (hold: Wi-Fi).
- [ ] GPU drivers: AMD (the PC's RX 9070 XT, display engine DCN 4 first,
  which also gives the second monitor), NVIDIA (the laptop), then Mesa
  (hold: GPU).
- [ ] Bluetooth: an HCI host stack over USB, HID, A2DP (hold: Bluetooth).
- [ ] Drivers in bulk: the 50-100 chips that cover most PCs, family by
  family; a compatibility layer for GPUs and Wi-Fi to weigh.
- [ ] Games: SDL2, a Linux binary compatibility layer, then Wine and DXVK
  on a GPU driver.

## 8. Ports

- [ ] **A9, aarch64**: the ports (libc++, the browser's) and the apps'
  packages for aarch64; INTx from `_PRT` and IORT; the text console on a
  machine without a firmware framebuffer.
- [ ] riscv64 on a board (U-Boot's UEFI on the VisionFive 2: the menu,
  the framebuffer) (hold: buying, JH7110).
- [ ] The CPU's random generator on aarch64 (`RNDR`) and riscv64 (`Zkr`):
  `getrandom` there is not enough for keys yet; `sshd` refuses to run
  there until then (lift it in `random_strong_enough()`, `rust/sshd`).
- [ ] The ACPI PLIC path on riscv64 is untested (kept).
- [ ] **G, mobile**: on the ARM64 port (touch, power, phone hardware;
  long term).

## 9. FoxLabs (from `LABS.md`)

- [ ] **AI0**: `hwdiag` as a separate root service (`/svc/hwdiag`); the
  inventory itself is done.
- [ ] **AI1**: ACPI devices (needs the AML interpreter, phase P).
- [ ] **AI2b**: each driver's own `DUMP` op with named registers
  (`devctl dump` reads the BARs today); a serial console on the PC and a
  remote reset (hold: buying, R4 and R7); the nightly site suite's cron
  line installed.
- [ ] **AI2c, recording and replaying devices** (later): trace mode in the
  driver library; a recording replayed as a scripted fake device (on
  Linux or in QEMU); regression tests from the PC's and the laptop's
  recordings.
- [ ] **AI6**: small C candidates built on Rustica with TCC (optional).
- [ ] **AI7**: the model's hardware-test tool.
- [ ] **AI7b**: interrupt remapping; PCI segments other than 0; AI7's
  tests on an installed system (still only in a Lab session); the
  IOMMU on both machines with it on in the firmware (hold: PC, laptop).
- [ ] **AI8, submissions**: the submission folder; licence and
  provenance (a sign-off); sending as a pull request to
  `gitrustux/drivers`; CI with the GPL similarity check; the maintainer's
  review; later the rustux.com API (accounts, tokens, submissions,
  diagnostics, the catalogue) (hold: GitHub).
- [ ] **AI9**: the drivers repository's own release workflow with a
  provenance attestation (rustux's `fetch-drivers.sh` builds them today);
  the first real driver package from `gitrustux/drivers`; the archive
  key's rotation as a tested procedure, and two signatures.
- [ ] **AI10, the hardware testing network**: Settings > Developer >
  Hardware testing, test requests, anonymous results, compatibility pages
  per device on rustux.com, `hwdb` updates, results compared by the
  model, a privacy policy and removal.
- [ ] **AI11, later**: other providers, local models, Rustica Studio's
  register viewer, app development the same way, the workspace and
  builder for aarch64 and riscv64.

## 10. Later, not scheduled

- [ ] **T4, rustc on Rustica** (LLVM, lld, dynamic loading for proc
  macros), then cargo and rust-analyzer (hold: rustc).
- [ ] **Keyway** (`KEYWAY.md`): the key-addressed overlay network, K1-K6;
  the name's legal checks.
- [ ] **FD7b**: ratings, reviews and the web storefront on rustux.com.

---

### Listed as open before, found done (left out above)

Kind: service and driver with `rpg --kind` and FoxDen > Server (FD8,
2026-12-08); W4, Servo (2026-12-07); AHCI (LB6, 2026-12-11); symbolic
links on tmpfs and ext2 (step 15); the IOMMU, AMD-Vi and Intel VT-d
(2026-12-16 and 23; interrupt remapping left, above); WebSockets, WOFF2
and local storage on disk with Servo (2026-12-09); a password manager
(Servo, 2026-12-09; encryption left, above); AI9's driver packages
(0.2.62); the igc driver and the laptop's network (the port is faulty);
the "Report a bug" button (LB4 and LB5; sending to the project is AI8).

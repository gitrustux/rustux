# Building Rustica on rustux.com

How a new build of Rustica is made and published on the server, written
for whoever does it: the owner, or Claude Code working on the server.
Since 2026-12-03 every build is numbered in sequence (0.2.N until the
first public release, 0.3.0), and that number is
what installed systems compare when they check for updates.

## The short version

After a handoff has been applied (`step/_stepXX/apply.sh --yes`; before
2026-12-05 the step folders were in `prod/`):

```sh
cd /var/www/rustux.com/prod
scripts/release.sh --dry-run    # shows the number this build will get
scripts/release.sh              # builds it and publishes it to testing
```

Every build goes to the **testing** channel first (2026-12-05,
`docs/RELEASES.md` "Channels"). Once you have tried it (an installed
Rustica with Settings > Updates > *Get test builds* on, or the image from
`html/rustica/testing/amd64/`), make it the stable build that every installed
Rustica gets:

```sh
scripts/release.sh --promote --dry-run   # which build (the newest testing one)
scripts/release.sh --promote             # the same build to stable: nothing rebuilt
```

The way to 0.3.0 (the owner, 2026-12-24): the candidate goes to testing
as an ordinary build, 0.2.63 (`scripts/release.sh --arm64 --riscv64`),
and the testing images before it, which have no sources, go
(`scripts/release.sh --withdraw-testing 0.2.63`). If it holds, 0.3.0 is
built from the same commit and promoted:

```sh
scripts/release.sh --version 0.3.0 --arm64 --riscv64
scripts/release.sh --promote 0.3.0
```

The build after it is 0.3.1 (the series is the newest published build's).

That is all. Do not run `build-live-image.sh` by itself for a release, and
do not set `RUSTUX_VERSION` or `PKG_VERSION` by hand: `release.sh` does
both, with the same number.

## What `scripts/release.sh` does

1. **Picks the number**: `0.2.N`, where N is one more than the newest
   `0.2.x` system already published in the repository
   (`/var/www/rustux.com/html/download/rustica`). The first is `0.2.1`, then
   `0.2.2`, `0.2.3`, and so on. It refuses a number that is not higher than
   everything published, because installed systems only take a higher one.
2. **Checks**: rustux is on `main` with nothing uncommitted (a build is of
   what is committed), the archive key is readable
   (`/root/keys/rustux-archive-2026.key`, or `--key PATH`), OpenSSL 3.
3. **Builds** rboot and the kernel.
4. **Publishes the system packages** as that version in the testing
   suite (`scripts/publish-repo.sh --suite testing`: signed, checked as a
   client would, the newest five versions kept).
5. **Builds the live image** `html/rustica/testing/amd64/rustica-live-amd64-0.2.N.img`
   (its system packages have the same version) and its `.sha256`. Each
   architecture has its folder in each channel (2026-12-20): `testing/`
   and `stable/` hold `amd64/` and `arm64/` (`archive/` too; `riscv64/`
   once there is a riscv64 image), named as the images are; the first run
   moves older images there and leaves links at their old addresses.
6. **Notes the build** in `html/rustica/testing/BUILDS.txt`: number, date,
   the rustux and rustica commits, the image and its SHA-256; keeps the
   newest five test images (three stable ones); writes each image
   folder's `SHA256SUMS` and `html/rustica/releases.json`, which the
   site's download page reads (docs/RELEASES.md "releases.json"; the page
   itself is the site's, `index.html` is not written any more).

If the image fails after the packages were published, fix the cause and
run `scripts/release.sh --version 0.2.N` with the same number: the
published packages are left as they are and only the image is built.

## A test release (`--test`, 2026-12-18)

A development account (no root, no archive key, no web root) can make a
whole release, to try it before the real one:

```sh
scripts/release.sh --test ~/work/release-test [--arm64]
```

Everything goes into that folder: the signed repository
(`html/download/rustica`), the images and the page (`html/rustica`), the
SDK (`sdk/`). It is signed with a throwaway key made there (`key/`); the
archive key is never used (`--key` and `RUSTUX_ARCHIVE_KEY` are refused),
so an installed Rustica trusts it only after `rpg key add
key/test-archive.pem`. Nothing is published: every output path is resolved
first and the run refuses one outside the folder or under `/var/www`, and
FoxLabs' builder is not touched. The number is the one the real build
would get (the published repository is only read). Without `--test`
nothing changes. Since 2026-12-18 the live image needs no root either
(parted on the file, `mkfs.fat --offset`, mtools): the same partition
table, boot sector and files as the loop device made (compared on 0.2.54
rebuilt from its own parts), and the packages' modes no longer depend on
the builder's umask.

`scripts/run-install-test.sh` takes such an image: `LIVE_IMG=FILE` boots
it (a copy, its menu set to the server entry) and installs from it; the
upgrades are the next two numbers, made from the kernel given.

## Why 0.2 and not 0.1.1

Before numbered builds, each publish was numbered `0.1.<commits so far>`
(the PC's installed system is `0.1.9x`). An update is offered only when its
number is higher than the installed one, so a new series starting at
`0.1.1` would never reach those systems. `0.2.1` is higher than every
`0.1.x`, and from there each build is one more.

## Testing a build with the system update

On an installed Rustica (not the live stick: the live system runs from
memory and only its apps update):

1. Settings > Updates checks by itself once the network is up after a
   start (and daily), or press **Check now** (`updates check` in a terminal).
2. It should list `rustica-system-0.2.N` (and any app updates) and ask:
   **Install updates** (or `sudo updates install`). With *Install updates
   automatically* turned on (off by default) it installs by itself.
3. Restart: the boot menu starts the new build first and keeps the previous
   one. If the new one fails to start twice, the previous one starts by
   itself (boot counting).
4. Report what you see, with `rpg boot status` and `logs -t packagesd`.

## Building from the published sources (tried 2026-12-24)

As root, on a machine with Docker (the server):

```
scripts/source-build/run.sh                     # the newest build in html/rustica/source
scripts/source-build/run.sh --version 0.3.0 --arch x86_64
```

It checks the build's files (SHA256SUMS, and the third-party archive
against the SHA-256 its README gives), builds the image
`rustica-source-build` (`scripts/source-build/Dockerfile`: Ubuntu 24.04's
tools and the Rust that the tarball's `rust-toolchain.toml` names; the only
step that uses the network), and runs, with `--network none`, the
tarball's own `scripts/build-from-sources.sh`: the third-party archive put
in place (`vendor/` as cargo's crates.io, offline), then each part on its
own (the C library and programs with their tests, each port, each Rust
package, rboot, the kernels and system image of each architecture, each
app, each server package), going on past a part that fails. Its
`REPORT.txt` (in `/var/tmp/rustica-source-build/V/report/`, with a log
for each part) says what built and what did not, any download tried, and,
against `html/download`, which packages, kernels and system images are
the same as the published ones. The work folder takes about 60 GB.
Builds from before 2026-12-24 have no `build-from-sources.sh` and an
archive without `vendor/`. `--compare-only` makes the comparison again
from an earlier run's report folder.

Tried 2026-12-24 on this machine with `build-from-sources.sh` (not in
Docker: none for this account; cargo offline, a fresh `HOME`, dead
proxies), from `make-sources.sh`'s files at the commit that has it and
the archive `rustux-thirdparty-7b6eaf3dce36f942`: all three
architectures, about 75 minutes. Everything built but PHP (its parser:
re2c, below) and MariaDB (`libgnutls28-dev` is not on this machine; the
image has it), and so their two server packages; no download was tried.
Then the owner ran `run.sh` in Docker (0.2.63's sources made here): all
built but PHP and MariaDB. MariaDB's Rustux build had found the build
machine's GnuTLS, PCRE2 and zstd and compiled with `/usr/include`, which
fails; its recipe now looks in the sysroot alone and needs no GnuTLS
(also on the build machine). Its result, with today's C library, does not
yet pass run-server-test (below in `userspace/ports/mariadb/recipe.sh`);
the published MariaDB is not rebuilt.

**The same files, not only a build** (2026-12-24, the owner's Docker
run): the builds run in the C locale (`LC_ALL=C` in `userspace/build.sh`
and `userspace/ports/build-ports.sh`). Before, a glob's order followed
the builder's locale, so the C library's archive, and every program
linked with it, came out different in Docker's C locale than with this
machine's `en_US.UTF-8`. Since then the C library, the 116 C programs,
nginx, sqlite3 and TinyCC's `libc.a` are byte for byte what the Docker
build makes. Still different: PHP, TinyCC and MariaDB (their source
files' paths, by `__FILE__`) and the Rust programs (their paths too):
path-independent builds come after 0.3.0.

The owner's second Docker run (2026-12-25, the same sources, made at
e1486ed0): every step built, no download tried; the C library (all
three architectures), 117 files of `userspace/bin` (the C programs and
curltest), nginx, sqlite3 and TinyCC's `libc.a` git's byte for byte.
It found one file missing: `userspace/bin/runtests`, a script committed
beside the programs, which the tarball left out with them, so the image
built from it had no `runtests` (build.rs takes what is there). Since
then `make-sources.sh` leaves out only the built programs, not the
scripts (`#!`) beside them. Web apps (Guacable) were packaged with
`git archive`'s 775 folders: `build-apps.sh` copies them first now.

The first try, by hand:

`html/rustica/source/V/rustux-V-src.tar.gz` and the third-party archive
its README names are meant to be enough to build the release again. Tried
with 0.3.0's test release (commit 96c210f6), on this machine with cargo
offline (a fresh `CARGO_HOME`) and a dead proxy for everything else: a
container without network was not possible here (no user namespaces, no
docker for this account). The third-party archive goes in as its README
says (`servo-crates` and `mozjs_sys` in `userspace/build/`, the archives
in `userspace/build/src/`); then `userspace/build.sh`,
`userspace/ports/build-ports.sh`, `userspace/build-rust.sh`, rboot, the
kernels (`RUSTICA_VERSION=V`), `scripts/build-apps.sh` and
`scripts/make-server-packages.sh`.

What the published files lacked then, each found by the build stopping
(the first three are in the third-party archive since 2026-12-24,
`rustux-thirdparty-7b6eaf3dce36f942`; `scripts/build-from-sources.sh`
puts them in place and runs the whole build):

- the crates from crates.io under a permissive licence (1,675 crates
  with the toolchain's own and the SpiderMonkey glue crates' lock files;
  about 270 MB as `.crate` files): only the copyleft ones are in the
  archive. Supplied here with `cargo vendor` and a source replacement.
- the original `.crate` files of mozjs_sys and Servo's seven crates
  (43 MB): their recipes fetch them again (servo always, mozjs because
  the tarball's `rustux.patch` is newer than the archive's stamp).
- Helix's tree-sitter grammars (`fetch-grammars.sh`, 5.5 MB from GitHub).
- PHP's `ext/pdo_mysql/mysql_sql_parser.c`: made by re2c and never
  committed, unlike the port's other generated files; this machine's own
  PHP build tree lacks it too. Taken from PHP 8.5.13's release tarball
  (SHA-256 as php.net gives it; re2c 4.1's, the tree's others are 3.1's).
  Committed since 2026-12-24 (re2c 3.1, as the others; PHP 8.5.13-10).

What the build machine needed then: `libgnutls28-dev` (MariaDB's host
step; no longer since 2026-12-24) and `re2c` (above; no longer either). Fixed in the tree: `build-ports.sh` built the browser
before the C++ library and SpiderMonkey it needs, and `build-rust.sh`'s
GitHub size check failed outside a git checkout.

With those supplied, everything but MariaDB built offline (the browser
with Servo and SpiderMonkey included). Against what git and the release
hold: the C programs of `userspace/bin` are byte for byte the same (116
of them); the Rust programs and apps are not (they carry their build
paths: the vendor folder's and the tree's); the server programs are not
either, as git's were built before the C library last changed (nginx on
2026-12-08, SQLite 12-03, PHP 12-09, TinyCC 12-22; the C library 12-24),
so the release's sources are not exactly theirs; the kernel carries its
git hash and build date. Not built: MariaDB, and the tests
(`SKIP_TESTS=1`).

## Apps

Apps keep their own version numbers (in each app's `RPG/control`) and are
published by the handoff's `apply.sh` (`scripts/publish-apps.sh`), not by
`release.sh`. A changed app must get a new version; publishing the same
version with different contents is refused.

The browser's program is not in git (it is about 100 MB): git keeps its
size and SHA-256 in `userspace/apps/prebuilt`, and `release.sh` runs
`scripts/fetch-prebuilt.sh`, which takes it out of the browser's package
in the apps repository (`/var/www/rustux.com/html/download/apps`) and
checks it. If it says the version is not published, apply the handoff that
brought it (its `apply.sh` gives the program with `--from`).

## Rules

- Never publish two different builds under one number, and never reuse or
  lower a number.
- The private keys stay in `/root/keys` (never in git, never under
  `/var/www`).
- One release per handoff is the normal rhythm; a release without a
  handoff (to retest) is fine, it just gets the next number.

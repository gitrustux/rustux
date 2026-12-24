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

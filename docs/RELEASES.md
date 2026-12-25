# Releases and the repository (package step E5)

How Rustica's packages get from the build to the computers that run it.
The package format, rpg and the repository layout are in `PACKAGES.md`;
this is the publishing side.

## Names and versions

- **Rustica** is the system, on the **Rustux** kernel. A release has a
  codename, which is also the repository's stable suite: the first is
  **BlackFox** (`dists/blackfox`; 2026-12-02, it was redfox before, and
  `dists/redfox` is still published for the systems installed then: see
  "The stable suite's rename" below).
- **A version per build:** `0.1.N`, N the number of commits in the rustux
  repository (`git rev-list --count HEAD`). Every system package of one
  build has it: `rustica-system-0.1.N`, `rustica-system`, `rboot`,
  `rustica-server`, `rustica-desktop` (`scripts/make-system-packages.sh`).
  The live image built from the same tree carries the same version in
  `\rustica\packages`, so an installation from it and the repository agree.
- **A published version never changes.** Publishing a version that is
  there already does nothing; a package file of that name with other
  contents is refused. Clients cache packages by name and checksum.
- `0.1` becomes `0.2` (and so on) when a release is made, by hand, in
  `make-system-packages.sh`'s default; the codename changes with the
  release (below).

## The repository

`https://rustux.com/download/rustica`, which the image's
`/etc/rpg/sources.list` names, is on the server at
`/var/www/rustux.com/html/download/rustica`: static files, served by the
web server as they are (nothing runs there):

```
download/rustica/
  dists/redfox/Release                  Origin, Suite, Date, the index's size and SHA-256
  dists/redfox/Release.sig              its Ed25519 signature (64 bytes)
  dists/redfox/main/x86_64/Packages.gz  every package: name, version, depends, size, SHA-256, path
  pool/main/r/rustica-system-0.1.N/rustica-system-0.1.N_0.1.N_x86_64.rpg
  pool/main/r/rboot/rboot_0.1.N_x86_64.rpg ...
```

The **newest three versions** are in the index and the pool (`--keep`): a
client that read the index a moment before a publish still finds its
packages, and rpg upgrade always has the newest. "Newest" is rpg's order
everywhere (2026-12-23: `scripts/rpg-host.sh`, `PACKAGES.md`): the kept
versions, the build number's check, `--promote`'s choice and check, the
fixed image names, releases.json (newest first) and SHA256SUMS (oldest
first). A version older than the newest `--keep` already listed is
refused by `publish-repo.sh` (it would leave at once; before, it was
indexed beside them).

## Publishing

Each handoff's `apply.sh` publishes after building and pushing (from step
E5 on); by hand:

```
cd /var/www/rustux.com/prod
scripts/publish-repo.sh --key /root/keys/rustux-archive-2026.key /var/www/rustux.com/html/download/rustica
```

`scripts/publish-repo.sh` (needs OpenSSL 3, cargo, the kernel and rboot
built; `SYSTEM_KERNEL_AMD64` and `SYSTEM_KERNEL_ARM64` name the kernel each
architecture's image package carries, by default
`target/TRIPLE/release/rustux.efi`. `release.sh` gives it the split kernel,
B6 2026-12-18: about 0.5 MB, its `system.img` beside it, both in the
package as `rustux-V.efi` and `system-V.img`; BOOT.md "The boot
partition"):

1. checks the key: its public half must be the archive key the image
   trusts (`files/etc/rpg/keys/rustux-archive-2026.pub`), and it must not
   be inside the web root or `/var/www`;
2. makes this version's packages and puts them into `pool/` (new files
   only);
3. makes the index of the newest three versions in a staging folder
   (`.staging`, hard links to the pool), signs `Release` with the key
   (`openssl pkeyutl -sign -rawin`), and checks it as a client would:
   `rpg update` from that folder with only the public key; it must read
   every package;
4. only then puts the new `dists/` in place of the old one (two renames:
   a client in that instant fails once and succeeds on its next update),
   and removes the pool files of older versions.

Nothing is published if any step fails; the previous index stays. Then
`apply.sh` reads `Release` back over HTTPS and runs `rpg update` against
`https://rustux.com/download/rustica` with the image's public key, as a
Rustica would.

## Channels: stable and testing (2026-12-05)

Every build goes to **testing** first; a build the owner has tried on the
hardware is **promoted** to **stable**. One pool, one archive key, an
index per suite:

| Channel | Suite (`dists/`) | Download folder | Kept | Who gets it |
|---|---|---|---|---|
| stable | `blackfox` and `redfox` (the same build in both, until redfox is dropped) | `html/rustica/stable/ARCH/` | newest 3 (older images to `html/rustica/archive/ARCH/`) | every installed Rustica (the default `sources.list`) |
| testing | `testing` | `html/rustica/testing/ARCH/` | newest 5 | systems with Settings > Updates > *Get test builds* on (`sudo updates set channel testing`) |

ARCH is `amd64` or `arm64` (2026-12-20: one folder per architecture,
named as the images are, `rustica-live-ARCH-V.img`, each with its
`.sha256` and the folder's `SHA256SUMS`; each channel's `BUILDS.txt` stays
at its top; `riscv64/` is made with the first riscv64 image). Installed
systems never read these folders: they update from the package
repository.

The old addresses (before 2026-12-20, x86-64 only) stay as symbolic
links, at least until 0.3.0: `testing/rustica-live-amd64-V.img`,
`stable/rustica-live-amd64-V.img` and their `.sha256` lead to the image
in its `amd64/` folder (to `archive/amd64/` once it moves there; gone with
it); `testing/rustica-live-amd64.img` to the newest test build and
`rustica/rustica-live-amd64.img` to the newest stable build (the newest
test build while there is none). release.sh keeps them on every run.

Moving production's images to this layout is the first run's work
(`scripts/release.sh --index` is enough; a build or `--promote` does it
too): it only moves files and makes links; nothing is deleted (the one
link it replaces is `rustica/rustica-live-amd64.img`, which pointed at
0.2.10, long gone). Each image gets its new name first (a hard link:
nothing copied, no space needed), then its old name becomes a symbolic
link to it in one rename, so every old address works at every moment.
Run again with nothing new, it changes nothing: no file or link is
rewritten. Stopped anywhere, the next run finishes the move (a stray
`.NAME.link` beside an image is from a run stopped between those two
steps; the next run uses it).
Later runs delete only what they always did: images past the number
kept, and the links of images gone.

Both channels share
one number sequence, `0.2.N` until the first public release (0.3.0):
`scripts/release.sh` gives each build the next number and publishes it to
testing (`publish-repo.sh --suite testing`); `scripts/release.sh --promote
[V]` (the newest testing build by default) adds that same build to stable
(`publish-repo.sh --suite stable --promote`, into each stable suite: nothing rebuilt, the same
package files and image), so a stable system is never offered a build that
was not tried. A version's files leave the pool when no suite lists it.

`scripts/release.sh --arm64` (off unless given; PORTING.md A8) builds the
same number for aarch64 too: its system packages go into the same pool
and signed index (each architecture has its own index; an installed
system reads its own), and its image is a preview,
`testing/arm64/rustica-live-arm64-V.img`, the newest five kept, listed in
`releases.json`; `--promote` takes it to `stable/arm64/`
too when that number has one. It needs the aarch64 Rust targets, clang,
lld and the aarch64 libgcc, and stops before building anything when one is
missing. A build without `--arm64` leaves the aarch64 index as it was:
aarch64 systems stay on the last aarch64 build. Promotion to stable is
x86-64 only for now.

`scripts/release.sh --riscv64` (PORTING.md R8) does the same for
riscv64: `testing/riscv64/rustica-live-riscv64-V.img`, a preview until an
image has run on a real board. Its kernel and rboot are built for
`targets/riscv64gc-unknown-uefi-elf.json` and made UEFI applications by
`scripts/elf2efi.py`; everything for riscv64 is built with
`-Zbuild-std`, so it needs rust-src (no rustup target), clang, lld,
python3 and the riscv64 libgcc (`libgcc-13-dev-riscv64-cross`), checked before anything
is built. `--arm64` and `--riscv64` go together.

### releases.json

The download page is the site's (2026-12-20; `release.sh` wrote
`html/rustica/index.html` before and no longer touches it).
`release.sh` writes `html/rustica/releases.json` for it at every build and
promotion (`scripts/release.sh --index` writes only it and the
`SHA256SUMS`): for each channel, `stable`, `testing` and `archive` (the
older stable images), and each architecture folder there, the folder's
`SHA256SUMS` path and its images newest first. Paths are from
`html/rustica` (the site's `/rustica/`):

    {
      "generated": "2026-12-20T14:05Z",
      "channels": {
        "stable": {
          "amd64": {
            "sha256sums": "stable/amd64/SHA256SUMS",
            "images": [
              { "version": "0.2.55", "date": "2026-12-20",
                "file": "rustica-live-amd64-0.2.55.img",
                "path": "stable/amd64/rustica-live-amd64-0.2.55.img",
                "size": 536870912, "sha256": "…",
                "sha256_file": "stable/amd64/rustica-live-amd64-0.2.55.img.sha256",
                "boot_drivers": null, "source": null }
            ]
          },
          "arm64": { "sha256sums": "stable/arm64/SHA256SUMS", "images": [] }
        },
        "testing": { … },
        "archive": { … }
      }
    }

`date` is the build's (its channel's `BUILDS.txt`; the file's date if it
is not listed), `size` in bytes. `boot_drivers` (2026-12-23): the
boot-critical driver packages built into the image (`DRIVERS.md`
"Drivers needed to boot"), `[{"name": "...", "version": "..."}]`, `[]`
for none, `null` for a build noted before; from the build's line in
`BUILDS.txt`, which ends `boot-drivers amd64:NAME=VERSION,... arm64:-
riscv64:...` (each architecture built; `-` for none). `source` (0.3.0):
the build's sources' folder (`source/V/`, "Sources" below), `null` for a
build before. An architecture appears once its folder
exists. A test build no newer than the stable one is still listed: the
page decides what to offer.

Switching on a Rustica: the installer service (`config channel
stable|testing`, an administrator's) sets the suite of the Rustica lines
in `/etc/rpg/sources.list` (`redfox` or `testing` for now, `blackfox`
read as stable too; the apps' lines are not touched), notes `channel` in `/etc/rpg/updates.conf`, and checks at once.
A system that goes back to stable keeps what it has and is offered the
next stable build higher than it (no downgrade). Images, whichever folder
they come from, install systems that follow stable.

The apps repository has one channel for now.

### The stable suite's rename: redfox to blackfox (2026-12-20)

The codename changed to BlackFox on 2026-12-02, but the stable suite stayed
`redfox`; the one installed system (the owner's) follows it. The move,
with nothing to do on an installed system:

1. **Now:** stable builds are published into both suites
   (`publish-repo.sh --suite stable`, which `release.sh --promote` uses:
   `blackfox` and `redfox`, each indexed, signed and checked on its own,
   from one pool; `--suite blackfox` or `--suite redfox` publishes to one).
   An empty `dists/blackfox` gets every version redfox has on the first
   promote. rpg (from this build on), on `rpg update`, tries `blackfox`
   for an official `redfox` line and, if blackfox's index is there and
   signed, rewrites the line in its own file (`URL blackfox: N packages
   (the stable suite's new name: FILE says blackfox now, not redfox)`);
   otherwise it reads redfox as before. The installer service
   (packagesd) and the image's default `sources.list` still write
   `redfox`, so a system whose rpg is older keeps working.
2. **The update after the next one:** packagesd's stable, the default
   `sources.list` and the suite Settings > Updates > Sources suggests
   (`settings.rs`, "Add a source…") say `blackfox`; release.sh stops publishing redfox
   (`publish-repo.sh --suite blackfox`), and `dists/redfox` can be
   deleted. A system that never ran `rpg update` in between would be left
   behind: there is one, and it will have.

## The archive key

`rustux-archive-2026` (Ed25519; key ID `65527118d2c1e504`). The public key
is in the image (`/etc/rpg/keys/rustux-archive-2026.pub`). The private key
is the owner's: on the server outside the web root (by default
`/root/keys/rustux-archive-2026.key`, mode 600), never in git, never in
`/var/www`. Losing it means a new key and a new image for everyone;
keeping an offline copy is worth it.

Replacing it (later): the next key goes out in a `rustica-keyring` package
signed with the current one, well before the current one is retired.

## Official, test and custom builds (2026-12-17)

What a build is comes from **the key that signed it**, not the address it
came from (an address can be a mirror; a signature cannot be made without
the key). rpg records, for each system package it installs from a source,
`Signed: SUITE KEYID KEYNAME URL` (the key that signed that source's
Release at its last `rpg update`). Settings > About, "Build":

- signed by a key in `/usr/share/rpg/official-keys` (Rustux's archive key,
  `65527118d2c1e504`): **Rustux's own build**, stable (suite `redfox`) or
  a **test build** (suite `testing`);
- signed by any other key: **not Rustux's**, with that key's name and ID;
- nothing recorded (installed from the image, or updated before 0.2.53):
  said so.

Settings > Updates > Sources lists each source with whose key signs it,
removes one, and adds one (an administrator's): its address, suite and
sections, and its key's file (its ID and name shown before it is
trusted; `rpg key show FILE`). The keys trusted are listed; Rustux's own
cannot be removed there. A source's updates run as root, so the page says
to add only one whose builder is trusted.

Making builds of your own (a fork, a test of a change):

    openssl genpkey -algorithm ed25519 -out me.key          # keep it private
    openssl pkey -in me.key -pubout -out me.pub.pem
    scripts/publish-repo.sh --key me.key --pub me.pub.pem \
        --suite redfox --version 0.2.52+me.1 REPODIR

Serve REPODIR over HTTPS, then on the Rustica: Settings > Updates > Add a
source (its address, `redfox main`, `me.pub.pem`), or `sudo rpg key add
me.pub.pem me && sudo rpg source add URL redfox main`. A version
`0.2.52+me.1` sorts after Rustux's 0.2.52 and before 0.2.53 (Debian's
order), so the next official build still replaces it unless the custom
source is removed. Packages of the same name from two sources: the higher
version wins, whoever signed it (rpg has no pinning yet); remove the
other source to keep to one.

## The apps repository (FoxDen step FD3)

`https://rustux.com/download/apps` (on the server
`/var/www/rustux.com/html/download/apps`), the source line
`apps https://rustux.com/download/apps platform 1` in the image: static
files too, laid out by **platform level** instead of release (an app
keeps working across releases with the same level, so nothing of it moves
to archive.rustux.com):

```
download/apps/
  platform/1/Release, Release.sig       signed with the apps key
  platform/1/x86_64/Apps.gz             every app: its control fields, Filename, Size,
                                        SHA256, App-Name, App-Summary, Categories,
                                        Permissions, Platform, Icon
  platform/1/x86_64/Apps.json.gz        the same as JSON (web pages, later)
  pool/o/org.rustica.calculator/org.rustica.calculator_1.0.0_x86_64.rpg
  media/org.rustica.calculator/icon.png
```

The apps are the folders of `userspace/apps/` (control file, manifest,
icon; programs from `userspace/rust/foxden-apps`, built into
`userspace/apps/bin/`; the browser's is kept out of git, see
`userspace/apps/prebuilt` and `scripts/fetch-prebuilt.sh`, `BROWSER.md`):
`scripts/build-apps.sh OUTDIR` makes their packages. Each handoff's `apply.sh` publishes them after the system's;
by hand:

```
cd /var/www/rustux.com/prod
scripts/publish-apps.sh --key /root/keys/rustux-apps-2026.key /var/www/rustux.com/html/download/apps
```

It works as `publish-repo.sh` does (the key checked, a staging folder, the
index signed and read back by `rpg update` with only the public key, then
put in place), with two differences: an app is published when its
`Version` changes (a published version never changes: the same version
with other contents is refused), and each app's newest **two** versions
are kept.

Each app's **sources** (0.3.0), published with it and required:

```
download/apps/source/ID/VERSION/README.txt, SHA256SUMS
download/apps/source/rustux-COMMIT-src.tar.gz      the tree (git archive of HEAD), once a commit
download/apps/source/thirdparty/rustux-thirdparty-FP.tar.gz   Servo, SpiderMonkey, the copyleft crates
download/apps/source/io.github.alice.dice/1.0.0/io.github.alice.dice-1.0.0-src.tar.gz
```

A project app's README names the tree it was built from and the
third-party archive (from where `make-sources.sh` finds it: the step's
`src/`, or the system's `html/rustica/source/thirdparty/`); an outside
app's is its folder as its developer signed it
(`fetch-outside-apps.sh` makes `ID_VERSION-src.tar.gz` beside the
package; `--add` refuses a package without one). An app version
published already without sources (every one before 0.3.0) gets them if
this commit builds it again (the same file); one of the project's own
that it does not is left out of the index, said so. An outside app's
version without sources stops the run instead (nothing published): its
sources come with `--outside` (each app's current version only), and
`--drop ID=VERSION` takes out one that cannot have them. Outside apps
are kept by default (2026-12-24): `--drop ID` or `--drop ID=VERSION` is
the only way one leaves. Sources leave with their version, and an archive
when no README names it. Uncommitted changes are refused (the sources are
HEAD).

**The apps key**, `rustux-apps-2026` (Ed25519; key ID
`2f06e52fed979364`), signs the apps repository only: the image trusts it
in `/etc/rpg/keys/apps/`, where rpg looks for app sources' keys and
nowhere else, so it can never sign a system package, and the archive key
can never sign an app. Its private key is kept as the archive key's is:
`/root/keys/rustux-apps-2026.key` (mode 600) by default, never in git or
`/var/www`.

## The drivers repository (FoxLabs AI9, 2026-12-22)

`https://rustux.com/download/drivers` (on the server
`/var/www/rustux.com/html/download/drivers`): the driver packages
(`Kind: driver`) and the hardware database (`hwdb`), signed by the
archive key, with the suites `testing` and `blackfox` (the channels').
The image reads it through `/etc/rpg/sources.list.d/drivers.list`. It is
a repository of its own because rpg before 2026-12-09 refused a whole
index with a kind it did not know: `publish-repo.sh` keeps the system's
to system and app kinds. `release.sh` runs `scripts/publish-drivers.sh`
after publishing the system, with nothing to add: the first time, it makes
the signed, empty indexes, so that a 0.2.62 image's line finds them;
after that it changes nothing. Driver packages are published by hand:

```
scripts/fetch-drivers.sh --arch x86_64 --arch aarch64 --arch riscv64 ~/drivers-checkout /tmp/drv
scripts/publish-drivers.sh --key /root/keys/rustux-archive-2026.key --add /tmp/drv /var/www/rustux.com/html/download/drivers
scripts/publish-drivers.sh --key /root/keys/rustux-archive-2026.key --promote NAME=VERSION /var/www/rustux.com/html/download/drivers
```

(`docs/DRIVERS.md` "Driver packages": the checkout's layout, the checks,
rollback.)

## Sources (0.3.0)

The images and packages carry programs whose licences ask for their
source beside them: NetSurf and MariaDB (GPL-2.0), the browser (GPL-2.0,
with NetSurf), TinyCC (LGPL-2.1), Servo, SpiderMonkey, Helix and the
crates they use (MPL-2.0). With GitHub on hold, every build publishes its
sources beside its images (`scripts/make-sources.sh`, from `release.sh`
before anything of the build is published):

    html/rustica/source/V/rustux-V-src.tar.gz    this repository at the build's
                                                 commit (git archive, without
                                                 the built programs)
    html/rustica/source/V/README.txt, SHA256SUMS what is where; README.txt
                                                 names the third-party archive
                                                 and its SHA-256
    html/rustica/source/V/PACKAGES.txt           the server packages built
                                                 from it (name, version)
    html/rustica/source/V/rustux-COMMIT12-src.tar.gz
        for a server package whose programs were built at an older commit
        (the C library or a port it uses changed since; MariaDB,
        not rebuilt): that commit's tree, named in README.txt
    html/rustica/source/thirdparty/rustux-thirdparty-FP.tar.gz
        what the build fetches and git does not keep: Servo's crates with
        our changes, SpiderMonkey (rustux.patch applied), MariaDB's and
        fmt's release archives, the crates.io crates under a copyleft
        licence a build used, and (2026-12-24, so that the build needs no
        network) every crates.io crate (vendor/, cargo vendor), the
        original mozjs_sys and Servo .crate files (downloads/) and
        Helix's grammars (helix-grammars/): about 585 MB, shared by the
        builds whose README.txt names it

About 65 MB a build, and the third-party archive once until it changes.
A build's folder stays while one of its images does (testing, stable or
the archive) or a suite of the package repository offers its packages
(rustica-system V: 2026-12-25, the stable images removed by hand while
blackfox still offers 0.2.11 and 0.2.62); a third-party archive while a
build names it
(`release.sh`'s index step removes the rest). `releases.json` gives each
image's `source`.

The third-party archive is made where the browser and MariaDB are built
(this machine, not production, which takes their programs prebuilt):
`scripts/make-sources.sh --thirdparty DIR` writes it and its line in
`userspace/ports/thirdparty-sources` (name, bytes, SHA-256), committed as
`userspace/apps/prebuilt` is. When that line changes, the handoff carries
the archive (in parts) and its `apply.sh` puts it in
`/var/www/rustux.com/step/src/`, where `release.sh` takes it from, checked
against git's SHA-256. If it is missing, `release.sh` stops before
anything is built (`--dry-run` says so too).

Nothing is published without them (0.3.0): `release.sh` checks
`source/V` after making it (the tarball as its SHA256SUMS says, the
third-party archive its README names) before publishing the packages,
again after the index, and `--promote V` refuses a V whose sources are not
there.

**The builds before 0.3.0** (the owner, 2026-12-24). The stable ones get
their sources from the rustux commit their `BUILDS.txt` line names:

```
scripts/release.sh --sources 0.2.11
scripts/release.sh --sources 0.2.62
```

(`make-sources.sh --commit C`.) A commit from before the third-party
list either fetched nothing (0.2.11: no Servo, SpiderMonkey or MariaDB
port, no copyleft crate in its Cargo.lock files; its ports' sources are
in git, and its README says it names no archive) or must have HEAD's
third-party inputs (0.2.62: the same Servo and SpiderMonkey ports and
Cargo.lock files, and MariaDB's port fetching the same two archives: its
recipe's build flags changed after 0.2.62, which the archive does not
hold), and then shares HEAD's archive; anything else is refused. The testing images
before the first build with sources (0.2.63, the candidate for 0.3.0)
are withdrawn once it is built (the stable and archive copies stay, and
BUILDS.txt keeps their lines):

```
scripts/release.sh --withdraw-testing 0.2.63 [--dry-run]
```

**The server packages** keep their own versions (`make-server-packages.sh`),
and every version used to stay in the pool. Since 0.3.0 `release.sh`
passes `publish-repo.sh --sources html/rustica/source`: a server
package's version stays only while a build's `PACKAGES.txt` lists it (or
this run makes it). The others leave the index at once and the pool when
no index lists them; at 0.3.0 that is every version older than 0.2.62's
and 0.2.11's.

**The apps** have sources of their own in the apps repository
(`publish-apps.sh`, "The apps repository" below).

## Licences (0.3.0)

Every component's own licence files go where it is installed, with a
list of them (`COMPONENTS.txt`) and where the sources are (`SOURCES.txt`):

    /usr/share/licenses/NAME/           the system image (files/usr/share/licenses)
    /apps/ID/licenses/NAME/             each app (userspace/apps/ID/licenses),
                                        in its package and the image's copy
    /opt/share/licenses/PKG/NAME/       each server package
                                        (userspace/server/PKG/opt/share/licenses/PKG:
                                        a folder per package, as rpg lets no two
                                        packages own one file)

`scripts/licenses.toml` lists the components: the licence, where it
ships, its files (a port's COPYING, a folder's licence files, lines of a
header, a member of a third-party archive, a font's own notice, the Rust
standard library's, or every crate a set of Cargo.lock files names that
was built here). `scripts/make-licenses.sh` writes them all from it (on
the development machine: cargo's registry, the ports' build folders, the
third-party archive) and `scripts/licenses.sha256`, the hashes of its
inputs and of what it wrote; the output is committed. Crates: each
distinct licence text once (`rust-crates/texts/`), `CRATES.txt` naming
each crate's (and, for the 21 crates without licence files, the texts of
their licence from another crate or the toolchain). About 13 MB in all,
12.8 MB of it in the system image (most of it the apps' crates).

`release.sh` runs `make-licenses.sh --check` before anything is built
(`--dry-run` too): an input changed since (a Cargo.lock, a port's licence
file, a recipe's version, the toolchain) or an output changed or missing
stops it, to be written again on the development machine and committed.
An app or server package whose licence files change needs a new version
(release.sh and publish-apps.sh refuse a published version with other
contents).

## Retiring a release: archive.rustux.com

When a release is followed by the next (redfox, then another codename),
the old one moves, as Ubuntu's old releases move to old-releases.ubuntu.com:

1. its `dists/redfox` and its pool are copied to
   `https://archive.rustux.com/download/rustica` (the same layout; the
   same signatures stay valid, since the files do not change);
2. a last update of the old release points its sources there (a
   `rustica-release` package owning `/etc/rpg/sources.list.d/`: not made
   yet);
3. `rustux.com/download/rustica` then serves only the new release's suite.

## Mirrors

Later. The layout is plain files and the signature covers everything, so a
mirror needs nothing but a copy (rsync); clients trust the key, not the
server.

## Not done (yet)

- `Valid-Until` on rustux.com's own repositories: rpg checks it since
  2026-12-22 (`rpg index --valid-days N`) and refuses a `Release` older
  than the one it has; `scripts/publish-repo.sh` does not pass
  `--valid-days` yet, because the repositories would then need signing
  again on a schedule (before each expiry), not only at each release.
- `by-hash` index files (Debian's way to make the switch to a new index
  atomic for clients in the middle of an update).
- The `rustica-release` and `rustica-keyring` packages.
- Reproducible builds: the same commit built twice gives other bytes, so
  the repository's packages and the live image's are the same version but
  not the same files.

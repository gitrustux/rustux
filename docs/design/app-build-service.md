# The app build service on rustux.com (design, for review)

Status: **a proposal (2026-12-21); nothing of it is built.** CHECKLIST T,
"Until T4": an app's source sent from Rustica comes back as a signed
developer package, built the way foxden-apps' checks build it. This page
says what runs where, how it is isolated, and exactly what reaches the
server. No code until the owner approves it; the questions at the end
need answers first.

## What it is for, and what it is not

Rustica cannot compile Rust yet (T4: rustc needs LLVM, a C++ library and
dynamic loading). A developer writing an app on Rustica (Rustica Studio
later, `rpg dev` now) needs the program built somewhere else. The service
does that one thing: **folder in, package out, for the developer's own
computer.**

It is **not** a way to publish. A package from it installs as a
developer package on the computer that asked for it. Publishing stays as
it is (FOXDEN.md "Outside developers", step FD7a): a pull request to foxden-apps,
its checks, its GitHub build with an attestation, the owner's handoff.

## What runs where

| Where | What | Notes |
|---|---|---|
| Rustica (the developer's computer) | `rpg dev build --remote DIR` (and later Studio's Build button, through the same command) | checks the folder locally first (layout, manifest, source rules: the same as `ci/check.py`'s), signs it (`rpg dev digest`, the developer's key, as today), packs it, sends it, waits, fetches the result, checks it (`rpg dev check-package`: the package is the folder built, plus only the program), signs it with this computer's **developer-package key** and installs it in developer mode |
| rustux.com, the web server (PHP, www-data) | `web/app-builder/api.php` | forwards HTTPS to the daemon on 127.0.0.1, as `web/lab-builder/api.php` does; enforces the upload limit before anything is stored; cannot start containers |
| rustux.com, the daemon | `labbuildd` with a second kind of job, `app` (or a twin, see question 1) | as user `labbuild`, with its own rootless Docker; queues, limits, tokens, results kept a day |
| rustux.com, one container per build | `scripts/build-outside-app.sh` from a pinned rustux commit, in the image `rustica-app-builder` | Debian, the Rust toolchain the release builds with, the C library and `rustica-ui` with every crate it needs **vendored in the image** (cargo `--offline --frozen`), one image per platform version |

Why the computer signs the result and not the server: the server then
holds **no signing key**, so there is nothing on it worth stealing, and
a package from it can never install anywhere but where it was asked
for. The local check proves everything about the package except the
program itself; the program is trusted as far as the service is, and
runs in the same sandbox as every app.

## Isolation

On the server, the same as the driver builder (LAB.md AI6), which was
reviewed and is running:

- **The container**: no network (`--network none`), read-only root,
  `/work` in memory (tmpfs, 2 GiB), no capabilities, `no-new-privileges`,
  a process limit, 4 CPUs, 6 GB, **20 minutes**, two builds at a time,
  one per token. Nothing of the host is mounted but the image's toolchain;
  never `/root/keys`, `/var/www`, a home folder or the Docker socket.
- **Unpacking happens inside the container**, not on the host: the daemon
  stores the upload as one opaque file and hands it in. Limits: 20 MiB
  packed, 100 MiB and 2 000 files unpacked, paths without `..`, no links
  or devices.
- **Nothing of the developer's runs while it builds**, by the source rules
  foxden-apps already enforces: no build scripts, no crates but
  `rustica-ui`, no procedural macros, no `include!`, `env!`, `#[path]`,
  `extern crate` or unstable features. The container checks them again
  (the client's check is a convenience, not the guard).
- **A build that broke out** of its container would be `labbuild`, an
  unprivileged user (rootless Docker), with no keys and no write access
  to the web server's files.
- **The daemon** listens on 127.0.0.1 only; the web server's user reaches
  it through the forwarding script.

On Rustica: the client runs as the developer (no privilege), the token is
kept 0600 in the developer's home, the developer-package key 0600 under
`/var/lib/rpg/` (made at first use, like labd's lab key), and a developer
package installs only with developer mode on, for that user, sandboxed
with the permissions its manifest asks.

## What reaches the server

| Sent | Why |
|---|---|
| The app's folder: `manifest`, `control`, `src/`, its assets, `SIGNATURE` | the thing to build; the signature says the developer meant exactly this |
| The platform version (e.g. `1`) and the system's version (`0.2.57`) | which image builds it |
| The token (a header) | who may build |

Never sent: anything outside the folder, the user's other files or apps,
the machine's name, hardware or address book, any private key.

Kept on the server: the upload and the build's work folder **only until
the build ends**; the result (package, `build.log`, `result.json`) for a
day, then deleted; a log line per build (time, token name, app ID and
version, sizes, result, duration) for 90 days, for abuse and quotas.
The web server's ordinary access log as for every page.

`result.json` says the rustux commit, the toolchain's version, the image's
digest and the SHA-256 of the package and program, so the same build can
be repeated by foxden-apps' CI.

## Tokens and abuse

Tokens as the driver builder's: `labbuildd.py token new NAME`, shown once,
listed and revoked by the owner. At first only the owner's. A token may be
**bound to a developer key**: then the folder's `SIGNATURE` must verify
with it (so a leaked token alone builds nothing but that developer's
signed folders). A daily quota per token (e.g. 50 builds, 5 hours of
build time), refused with a clear message when reached.

## Steps, once approved

1. **B1, the server side**: the `app` job in the daemon, the image,
   `api.php`, `setup.sh --self-test` building the example app. A test that
   runs the daemon locally without Docker's isolation, as run-lb11 does.
2. **B2, the client**: `rpg dev build --remote` (the token through
   `rpg dev builder set URL`, on stdin), the local check, the
   developer-package key, developer-mode install. `run-appbuild-test.sh`:
   a folder built and installed in QEMU; a broken source comes back with
   the compiler's messages; a changed package is refused by the check.
3. **B3, Rustica Studio's Build button** (with T3), through B2.

## Decided (the owner, 2026-12-22)

1. **One service, two job types**: the `app` kind inside `labbuildd`, with
   result folders and build caches separate per type. The driver
   builder's tests must pass unchanged.
2. **Tokens tied to developer keys from the start**; a token allows
   building only (no publishing, no reading other builds).
3. **No signing key on the server**: the service returns the unsigned
   package and its SHA-256; the developer checks the hash and signs
   locally (`rpg dev build --remote` does both, refusing a package whose
   hash differs).
4. **Retention**: results 1 day; one log line kept 90 days (developer,
   app, version, the source's and the package's hashes, time). No source
   is kept.
5. **Quotas from the start**: one build at a time per developer;
   per-build CPU, memory and time limits; the daily count a setting of
   the service, set high for now.

The questions these answer, as they were asked:

1. **One daemon or two?** The `app` kind inside `labbuildd` (one user,
   one Docker, one token list) is the least to run; a twin `appbuildd`
   with its own user keeps app builds and driver builds apart. I lean to
   one daemon, two kinds, separate result folders, unless you want the
   driver builder untouched.
2. **Tokens bound to developer keys from the start**, or later? Binding
   needs the developer's public key at token time (the foxden-apps
   `developers/` file has it).
3. **Who signs**: the computer, as proposed, or a service key that every
   Rustica trusts for developer packages (simpler for the developer
   installing on two computers, but then the server holds a key)?
4. **Retention**: a day for results and 90 days for the log line, or
   other numbers?
5. **Quotas**: the daily numbers above, or none while only you have a
   token?

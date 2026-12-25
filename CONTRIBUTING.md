# Contributing to Rustux and Rustica

Thank you for helping. Rustux is the kernel; Rustica is the operating
system built on it. Code, tests, hardware reports, documentation and apps
are all welcome. New here? `docs/README.md` is the way in: it is written
so that a person or an AI arriving with no context can find their way.

## Where things are

| Repository | What it holds |
|---|---|
| [gitrustux/rustux](https://github.com/gitrustux/rustux) | the kernel, the C library, the system's programs, drivers, desktop and apps, the ports, the build and release scripts, the docs (this one) |
| [gitrustux/rustica](https://github.com/gitrustux/rustica) | the OS around it (rustux as its `repo/kernel` submodule) |
| [gitrustux/apps](https://github.com/gitrustux/apps) | the earlier application suite (command-line tools, GUI components, libraries) |
| [gitrustux/foxden-apps](https://github.com/gitrustux/foxden-apps) | apps from outside developers, by pull request (its README is the developers' guide; `docs/FOXDEN.md` "Outside developers") |

Discussion: [r/Rustux](https://www.reddit.com/r/Rustux/) (the kernel) and
[r/RusticaOS](https://www.reddit.com/r/RusticaOS/) (the system); bugs and
changes as GitHub issues and pull requests.

## AI-assisted contributions

Using AI to develop for Rustux and Rustica is permitted and encouraged.
The project itself was built with AI assistance (Claude), and FoxLabs
(`docs/LAB.md`) puts AI tools for diagnosing hardware and writing drivers
into the system.

One rule: **say in each commit that AI was used.** Add a trailer at the end
of the commit message naming the model or tool, for example

    Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
    Assisted-by: <the tool and model>

A commit without such a trailer says that no AI wrote any of it. (This is
about telling, not about GPG or SSH commit signatures, which are welcome
but not required.)

AI-assisted changes go through the same review and the same tests as any
other, and you are responsible for what you submit: read it, run it,
and be ready to explain it. Never paste secrets (keys, tokens, passwords)
into an AI tool or a commit.

## Licence

Rustica's own code is under the MIT licence (`LICENSE`); the ported
programs and libraries keep their own (`userspace/ports/README.md`). A
contribution to this repository is made under the MIT licence; one to a
port, under that port's.

## Before a pull request

- **It builds, with no compiler warnings** in the project's own code
  (warnings in third-party crates are theirs). Building: `docs/TESTS.md`
  "Prerequisites" and "Build"; the user programs and the C library:
  `docs/USERSPACE.md`; everything from the published sources:
  `BUILDING.md`.
- **The tests pass.** `./build.sh` runs the command tests in QEMU at its
  end. Then the tests for what you changed: `docs/TESTS.md` has one
  section per area, each naming its `scripts/run-*-test.sh`. A change to
  the kernel or anything architecture-specific also runs
  `scripts/run-arm64-test.sh` and `scripts/run-riscv64-test.sh`. A bug
  fix comes with a check that fails without it.
- **The docs change in the same commit** as the code they describe.
- **Line endings are LF**, text files end with a newline.
- **Say what you did not test** in the pull request: real hardware, an
  architecture, a part of a test you skipped. An honest "not tested on
  hardware" is better than a guess.

### Commit messages

A first line that says what changed (about 70 characters), a blank line,
then why, and what you tried and found. Then the trailers (above).

## Hardware reports

A report from a computer Rustica runs on, or does not run well on, helps
even if you write no code. In Rustica: **FoxLabs > Reports**, make one
(by topic: all, network, audio, USB, display, storage, boot, browser),
read it, then **Send to Rustica's developers...**, or `diagreport` and
`diagreport --send FILE.tar.gz` on the command line. A report replaces
private values (addresses, serial numbers, user names) before you see it,
is sent only when you choose to, is kept for 180 days, and comes with a
delete link (`docs/LAB.md` "Sending a report").

## Security problems

Please do not open a public issue for a security problem. Report it
privately on GitHub: the repository's **Security** tab, **Report a
vulnerability** (only the maintainers see it). We will answer, fix it,
and credit you if you wish.

## Apps

An app for FoxDen goes through
[gitrustux/foxden-apps](https://github.com/gitrustux/foxden-apps): a pull
request with its source, checked and built on GitHub, reviewed, then
signed into the apps repository. Its README says how; `docs/README.md`
"Writing an app for FoxDen" and `docs/FOXDEN.md` say how apps are
written and sandboxed.

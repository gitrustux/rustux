# The development account on the server (rxdev)

Development moves from Anthropic's cloud container (43 GB, 2 cores) to
the server, in an unprivileged account `rxdev` driven by Claude Code's
Remote Control (2026-12-18). This page is the plan and every command, for
the owner to review and run. Nothing here touches production.

What `rxdev` can and cannot do:

| | rxdev |
|---|---|
| Build, test, run QEMU, install its own toolchains (rustup, ~/opt) | yes |
| Its own clones of the repositories, in `~/work` | yes |
| Read `/root/keys` | **no** (root's home is 0700) |
| Write anything under `/var/www` (production, repositories, step/) | **no** |
| Read the FoxLabs inbox `/var/www/rustux.com/diag-inbox` | **no** (0700, PHP's user) |
| sudo, the docker group (= root), www-data | **no** |
| Push to GitHub, sign, publish, release | **no**: no keys, no credentials; the owner's `apply.sh` and `release.sh` stay the only way |

Steps marked **(you, root)** are for the owner; **(rxdev)** steps can be
done by the owner logged in as rxdev, or by Claude in the rxdev session
once Claude Code runs there.

## 1. Look first (you, root)

```bash
cat /etc/os-release | head -3       # Debian 12 "bookworm"? 13 "trixie"?
nproc; free -g; df -h /home /var/www
ls -l /dev/kvm                       # present: QEMU can use KVM for x86-64 later
ls -ld /root /root/keys; ls -l /root/keys
ls -ld /var/www /var/www/rustux.com /var/www/rustux.com/prod /var/www/rustux.com/diag-inbox
rustc -V 2>/dev/null; cargo -V 2>/dev/null   # what production builds with (root's)
```

Send the output back: the next steps depend on the release (package
names, QEMU's version) and on the core count (the limits in step 3).

## 2. The account (you, root)

```bash
adduser --disabled-password --gecos "Rustux development" rxdev
# KVM, if /dev/kvm exists (faster x86-64 QEMU later; harmless otherwise)
getent group kvm && usermod -aG kvm rxdev
# Keys: root only
chmod 700 /root /root/keys
chmod 600 /root/keys/*
# SSH: your own key into rxdev, so you can log in as it (no password set)
install -d -m 700 -o rxdev -g rxdev /home/rxdev/.ssh
cp /root/.ssh/authorized_keys /home/rxdev/.ssh/authorized_keys   # or only the key you want
chown rxdev:rxdev /home/rxdev/.ssh/authorized_keys; chmod 600 /home/rxdev/.ssh/authorized_keys
```

Do **not** add rxdev to `sudo`, `docker`, `www-data`, `adm` or `labbuild`.

## 3. Limits, so development never slows the web server (you, root)

Builds and QEMU use every core they get. A cap for the whole account
(adjust to the core count from step 1; here for 8 cores: at most 6 of
them and 24 GB of memory):

```bash
systemctl set-property user-$(id -u rxdev).slice CPUQuota=600% MemoryMax=24G
```

## 4. Check the isolation (you, root)

Each line must print nothing (or "Permission denied"):

```bash
sudo -u rxdev ls /root/keys
sudo -u rxdev cat /root/keys/rustux-archive-2026.key
sudo -u rxdev find /var/www -writable -print -quit 2>/dev/null
sudo -u rxdev ls /var/www/rustux.com/diag-inbox
sudo -u rxdev sudo -n true
id rxdev          # only rxdev (and kvm)
```

rxdev may **read** production's checkouts (step 8 clones from them), so
nothing secret may be readable there either. Check the remotes for
embedded tokens and look for readable secret files (the lab builder's
token, PHP configuration, labd's AI key):

```bash
grep -H url /var/www/rustux.com/prod/.git/config /var/www/rustux.com/prod/*/.git/config 2>/dev/null
sudo -u rxdev grep -rlsI --exclude-dir=.git --exclude-dir=target -E 'token|secret|api[_-]?key|password' \
  /var/www/rustux.com --include='*.php' --include='*.env' --include='*.conf' --include='*.json' | head -50
```

A URL of the form `https://user:TOKEN@github.com/...` must be changed to a
credential helper in root's home (`git config credential.helper store`
keeps it in `/root/.git-credentials`, 0600). Any file that the second
command lists and that holds a real secret gets `chmod o-r` (keep its
group for PHP). If you would rather rxdev not read `/var/www` at all, clone
from GitHub instead in step 8 (needs read access there, e.g. a read-only
deploy key for rxdev).

## 5. System packages (you, root)

```bash
apt update
apt install -y git build-essential clang lld llvm make cmake ninja-build pkg-config \
  python3 python3-venv nasm mtools dosfstools e2fsprogs socat openssl curl ca-certificates \
  xz-utils zstd unzip file tmux qemu-system-x86 qemu-system-arm ovmf qemu-efi-aarch64
# the aarch64 libgcc (userspace/build.sh ARCH=aarch64): its version is in the name
apt-cache search 'libgcc-[0-9]*-dev-arm64-cross'   # then install the one listed, e.g.
apt install -y libgcc-12-dev-arm64-cross             # Debian 12 (13: libgcc-14-...)
qemu-system-x86_64 --version
```

**QEMU must be 8.2 or newer** (Debian 12 has 7.2, which aborts on the
`edu` test device). On Debian 12:

```bash
apt-cache policy -t bookworm-backports qemu-system-x86   # a newer one there?
apt install -y -t bookworm-backports qemu-system-x86 qemu-system-arm   # if so
```

If backports has none, rxdev builds QEMU itself into `~/opt/qemu` (step 7);
for that install its build packages:

```bash
apt install -y meson libglib2.0-dev libpixman-1-dev libslirp-dev libfdt-dev
```

## 6. Rust and Claude Code (rxdev)

```bash
curl -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain none
. ~/.cargo/env
# the checkout's rust-toolchain.toml names nightly-2026-01-03 (production's),
# with rust-src and both UEFI targets; rustup installs it on first use
(cd ~/work/rustux && rustup show active-toolchain)
curl -fsSL https://claude.ai/install.sh | bash      # Claude Code (into ~/.local)
claude --version
```

## 7. QEMU from source, only if step 5 found no 8.2+ (rxdev)

```bash
mkdir -p ~/src && cd ~/src
curl -LO https://download.qemu.org/qemu-9.2.0.tar.xz && tar xf qemu-9.2.0.tar.xz && cd qemu-9.2.0
./configure --prefix=$HOME/opt/qemu --target-list=x86_64-softmmu,aarch64-softmmu --enable-slirp
make -j"$(nproc)" && make install
echo 'export PATH=$HOME/opt/qemu/bin:$PATH' >> ~/.bashrc
```

## 8. The clones (rxdev)

From production's checkouts (read only for rxdev), then the development
commits not yet handed off, which come as a bundle the owner places in
`~rxdev/incoming` (from `H:\...\step\_dev-YYYYMMDD`):

```bash
mkdir -p ~/work ~/handoff ~/incoming && cd ~/work
# git refuses to read repositories owned by another user unless named
for d in "" /rustica /apps /foxden-apps; do git config --global --add safe.directory /var/www/rustux.com/prod$d; done
git clone /var/www/rustux.com/prod rustux
git clone /var/www/rustux.com/prod/rustica rustica
git clone /var/www/rustux.com/prod/apps apps
git clone /var/www/rustux.com/prod/foxden-apps foxden-apps
cd rustux && git fetch ~/incoming/rustux-dev.bundle main:dev && git merge --ff-only dev
git config user.name gitrustux; git config user.email gitrustux@users.noreply.github.com
# no push: the remote is production's checkout, which rxdev cannot write
```

Then the first build and a quick test, to see the toolchain works:

```bash
cd ~/work/rustux
(cd userspace && SKIP_TESTS=1 ./build.sh) && scripts/fetch-prebuilt.sh
(cd rboot && cargo build --release --target x86_64-unknown-uefi)
cargo build --release --bin rustux --features uefi_kernel --target x86_64-unknown-uefi
bash scripts/run-command-tests.sh
```

## 9. Remote Control (rxdev)

```bash
tmux new -s rustux            # survives SSH disconnects; reattach: tmux attach -t rustux
cd ~/work/rustux
claude                        # first time: /login (your claude.ai account), then /exit
claude remote-control         # answers: trust this folder (y), enable Remote Control (y)
```

It prints a URL (and a QR code with the space bar): open it, or find the
session at claude.ai/code or in the Claude app. Remote Control needs a
Pro, Max, Ultra, Team or Enterprise plan and a claude.ai login (not an
API key). Leave tmux with Ctrl+B then D; the session keeps running.

## 10. The first message to the new session

> Read docs/HANDOVER.md and docs/DEV-SERVER.md in ~/work/rustux. You are
> the rxdev development session: build and test here; never write under
> /var/www, never try to read /root/keys, never push or publish. Handoffs
> go to ~/handoff/_stepXX only when I say so. Then report the state of the
> boot partition work (B4-B6) and continue with it.

## Handoffs from rxdev

`apply.sh` and the bundles go to `~rxdev/handoff/_stepXX`. The owner reads
`apply.sh`, then copies the folder to `/var/www/rustux.com/step/` (or runs
it in place with `RX_STEPS=/home/rxdev/handoff`) and runs it as before.

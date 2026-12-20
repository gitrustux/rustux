#!/bin/bash
# Build a release of Rustica (2026-12-03, docs/BUILDING.md): every build
# gets the next number, its system packages are published under it, and
# the live image is named by it, so an installed Rustica's update check
# finds each build and the image says which one it is.
#
#   scripts/release.sh [--key KEYFILE] [--version V] [--arm64] [--dry-run]
#   scripts/release.sh --promote [V] [--key KEYFILE] [--dry-run]
#   scripts/release.sh --page
#   scripts/release.sh --test DIR [--version V] [--arm64] [--promote [V]]
#
# --test DIR (2026-12-18): a release made as a development account can,
# into DIR and nothing else: the signed repository in
# DIR/html/download/rustica, the images and the page in DIR/html/rustica,
# the SDK in DIR/sdk. It is signed with a throwaway key made for the test
# (DIR/key: never the archive key; --key and RUSTUX_ARCHIVE_KEY are
# refused), so nothing it makes is trusted by an installed Rustica unless
# that key is added (rpg key add DIR/key/test-archive.pem). Nothing is
# published: the web root and FoxLabs' builder (/var/lib/labbuild) are not
# touched. The number is the one the real build would get (the published
# repository is only read), unless --version. DIR must not be under
# /var/www.
#
# Two channels (2026-12-05, docs/RELEASES.md "Channels"):
#   testing  every build goes here first: the repository's suite
#            `testing`, the images in html/rustica/testing/ARCH/
#   stable   a build the owner has tried, promoted from testing with
#            --promote (the newest testing build, or V): the same build and
#            number, nothing rebuilt; the suite `redfox` that installed
#            systems follow, the images in html/rustica/stable/ARCH/
# Installed systems get stable builds only, unless Settings > Updates >
# "Get test builds" (updates set channel testing) is on.
#
# The number: 0.2.N, N one more than the newest 0.2.x system published in
# the repository (0.2.1 the first); 0.2 until the first public release
# (0.3.0). --version V forces one (it must be higher than the newest).
#
# A build:
# 1. checks: on main, no uncommitted changes, the archive key readable
# 2. builds rboot and the kernels, the build's number in their
#    /etc/os-release (Settings > About, rpg, uname's users): the split
#    kernel and its system.img for the packages and the live image, the
#    full kernel for FoxLabs' SDK (B6: docs/BOOT.md "The boot partition")
# 3. publishes the system packages as version V into `testing`
#    (scripts/publish-repo.sh: the signed repository, newest five kept)
# 4. builds the live image testing/amd64/rustica-live-amd64-V.img
#    (build-live-image.sh, its packages the same version), its SHA-256
# 5. notes the build in testing/BUILDS.txt (number, date, commits, image)
# 6. writes html/rustica/index.html from both channels (--page alone does
#    only this), keeps the newest five testing images and three stable
#    ones (older stable images move to html/rustica/archive/ARCH/)
#
# The images' folders (2026-12-20, the owner's layout): one per
# architecture in each channel, named as the images are (Debian's names):
#   html/rustica/testing/{amd64,arm64,riscv64}/rustica-live-ARCH-V.img
#   html/rustica/stable/{amd64,arm64,riscv64}/  html/rustica/archive/ARCH/
# Each channel's BUILDS.txt stays at its top (testing/BUILDS.txt). The
# first run moves images from the old places (testing/, stable/,
# archive/ themselves) into amd64/. riscv64/ is made empty, for the
# RISC-V port's images (docs/PORTING.md). Installed systems update from
# the package repository (html/download/rustica), not from these.
#
# Needs what publish-repo.sh and build-live-image.sh need (openssl 3,
# cargo, parted, dosfstools, mtools; no root since 2026-12-18), and to
# write the web root (not with --test).
#
# --arm64 (PORTING.md A8; off unless given): the same build for aarch64
# too: its programs, rboot and kernel, its system packages published under
# the same number in the same signed index (rpg picks its architecture's),
# and testing/arm64/rustica-live-arm64-V.img, a preview on the page;
# --promote also takes it to stable/arm64/ when it was built.
# Needs: rustup target add aarch64-unknown-uefi; rustup component add
# rust-src; clang, lld and the aarch64 libgcc (Debian/Ubuntu: apt install
# clang lld libgcc-13-dev-arm64-cross). Checked before anything is built.
set -euo pipefail
cd "$(dirname "$0")/.."
PROD=$PWD
SERIES=0.2
REPO_DIR="${RX_REPO:-/var/www/rustux.com/html/download/rustica}"
OUTPUT_DIR="${OUTPUT_DIR:-/var/www/rustux.com/html/rustica}"
KEY="${RUSTUX_ARCHIVE_KEY:-/root/keys/rustux-archive-2026.key}"
KEEP_TESTING=5
KEEP_STABLE=3
V=""
DRY=0
ARM=0
MODE=build
TEST=""
KEY_GIVEN=0
[ -n "${RUSTUX_ARCHIVE_KEY:-}" ] && KEY_GIVEN=1
while [ $# -gt 0 ]; do
    case $1 in
        --key) KEY=${2:-}; KEY_GIVEN=1; shift 2 ;;
        --test) TEST=${2:-}; [ -n "$TEST" ] || { echo "release.sh: --test DIR"; exit 2; }; shift 2 ;;
        --version) V=${2:-}; shift 2 ;;
        --dry-run) DRY=1; shift ;;
        --arm64) ARM=1; shift ;;
        --promote) MODE=promote; shift; case ${1:-} in [0-9]*) V=$1; shift ;; esac ;;
        --page) MODE=page; shift ;;
        -h|--help) sed -n "2,/^set -euo/p" "$0" | sed "\$d"; exit 0 ;;
        *) echo "release.sh: $1? (--key PATH, --version V, --arm64, --promote [V], --page, --dry-run, --test DIR)"; exit 2 ;;
    esac
done
# The published repository: where the number comes from (only read in a test)
PUBLISHED_REPO=$REPO_DIR
PUB_ARGS=()
say() { printf '\n\033[1;36m==> %s\033[0m\n' "$*"; }
die() { printf '\033[1;31mrelease.sh: %s\033[0m\n' "$*"; exit 1; }

# --- a test build (--test DIR): everything in DIR, a throwaway key
if [ -n "$TEST" ]; then
    [ $KEY_GIVEN -eq 0 ] || die "--test signs with a throwaway key of its own: --key and RUSTUX_ARCHIVE_KEY are refused"
    # Every output path, resolved (symbolic links followed, before anything
    # is made): under DIR, never under /var/www; else nothing is done
    TEST=$(realpath -m "$TEST")
    REPO_DIR="$TEST/html/download/rustica"
    OUTPUT_DIR="$TEST/html/rustica"
    KEY="$TEST/key/test-archive.key"
    for o in "$TEST" "$REPO_DIR" "$REPO_DIR/.staging" "$OUTPUT_DIR" "$OUTPUT_DIR/testing" "$OUTPUT_DIR/testing/amd64" "$OUTPUT_DIR/testing/arm64" "$OUTPUT_DIR/testing/riscv64" "$OUTPUT_DIR/stable" "$OUTPUT_DIR/stable/amd64" "$OUTPUT_DIR/stable/arm64" "$OUTPUT_DIR/stable/riscv64" "$OUTPUT_DIR/archive" "$OUTPUT_DIR/archive/amd64" "$TEST/key" "$KEY" "$TEST/sdk"; do
        r=$(realpath -m "$o")
        case $r/ in /var/www/*) die "--test: $o is $r, under /var/www: refused, nothing done" ;; esac
        case $r/ in "$TEST"/*) ;; *) die "--test: $o is $r, outside $TEST (a symbolic link?): refused, nothing done" ;; esac
    done
    mkdir -p "$TEST"
    if [ ! -f "$KEY" ]; then
        mkdir -p "$TEST/key"; chmod 700 "$TEST/key"
        (umask 077; openssl genpkey -algorithm ed25519 -out "$KEY") || die "openssl could not make the test key"
    fi
    openssl pkey -in "$KEY" -pubout -out "$TEST/key/test-archive.pem" 2>/dev/null || die "$KEY: not a key openssl reads"
    echo "rpg-ed25519 $(openssl pkey -in "$KEY" -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n') test-archive" > "$TEST/key/test-archive.pub"
    PUB_ARGS=(--pub "$TEST/key/test-archive.pub")
    echo "release.sh: a TEST build into $TEST (signed with the throwaway key $KEY; nothing published)"
fi
TESTING="$OUTPUT_DIR/testing"
STABLE="$OUTPUT_DIR/stable"
ARCHIVE="$OUTPUT_DIR/archive"
ARCHES="amd64 arm64 riscv64"

# --- the download folders (2026-12-05): images and BUILDS.txt that were
# in html/rustica itself are stable builds (everything went to everyone)
layout() {
    local f d a
    for d in "$TESTING" "$STABLE"; do
        for a in $ARCHES; do mkdir -p "$d/$a"; chmod 755 "$d/$a"; done
    done
    for f in "$OUTPUT_DIR"/rustica-live-amd64-*.img "$OUTPUT_DIR"/rustica-live-amd64-*.img.sha256; do
        [ -e "$f" ] || continue
        mv -f "$f" "$STABLE/amd64/"
    done
    # (2026-12-20: the images of each folder itself go to its amd64/; the
    # arm64 ones were in testing/arm64/ already)
    for d in "$TESTING" "$STABLE" "$ARCHIVE"; do
        for f in "$d"/rustica-live-amd64-*.img "$d"/rustica-live-amd64-*.img.sha256; do
            [ -e "$f" ] || continue
            mkdir -p "$d/amd64"
            mv -f "$f" "$d/amd64/"
        done
        rm -f "$d/rustica-live-amd64.img"
    done
    if [ -f "$OUTPUT_DIR/BUILDS.txt" ]; then
        cat "$OUTPUT_DIR/BUILDS.txt" >> "$STABLE/BUILDS.txt"
        rm -f "$OUTPUT_DIR/BUILDS.txt"
    fi
    touch "$TESTING/BUILDS.txt" "$STABLE/BUILDS.txt"
    chmod 644 "$TESTING/BUILDS.txt" "$STABLE/BUILDS.txt"
    chmod 755 "$TESTING" "$STABLE"
}

# --- keep the newest N images of a folder (by number); older ones go to
# the folder $3, or are deleted (-)
prune() {   # DIR KEEP TO [ARCH: amd64]
    local dir=$1 keep=$2 to=$3 a=${4:-amd64} v
    for v in $(ls "$dir" 2>/dev/null | sed -n "s/^rustica-live-$a-\(.*\)\.img\$/\1/p" | sort -V | head -n -"$keep"); do
        if [ "$to" = - ]; then
            rm -f "$dir/rustica-live-$a-$v.img" "$dir/rustica-live-$a-$v.img.sha256"
        else
            mkdir -p "$to"
            mv -f "$dir/rustica-live-$a-$v.img" "$dir/rustica-live-$a-$v.img.sha256" "$to/" 2>/dev/null || true
        fi
    done
}

# --- index.html, from both channels' BUILDS.txt (the builds whose image
# is still there)
rows() {   # DIR: NUMBER DATE IMAGE SHA MB, newest first (the x86-64
    # images, in DIR/amd64; IMAGE is that path from DIR)
    local dir=$1 v d img sum
    [ -f "$dir/BUILDS.txt" ] || return 0
    awk '{ print $1, $2, $7, $9 }' "$dir/BUILDS.txt" | sort -u -k1,1Vr | while read -r v d img sum; do
        [ -f "$dir/amd64/$img" ] || continue
        echo "$v ${d%%T*} amd64/$img $sum $(du -m "$dir/amd64/$img" | cut -f1)"
    done
}
card() {   # CLASS LABEL DIR ROW BUTTON-CLASS
    local cls=$1 label=$2 dir=$3 v d img sum mb
    read -r v d img sum mb <<< "$4"
    echo "<div class=\"card $cls\">"
    [ "$cls" = testing ] && echo "<p class=\"warn\">A test build: the newest work, not yet tried on real hardware. It may have bugs; use the stable build unless you want to help test.</p>"
    echo "<div class=\"ver\">$label $v</div>"
    echo "<div class=\"meta\">Built $d &middot; $mb MB &middot; UEFI, x86-64 (AMD64)</div>"
    echo "<a class=\"btn${5:-}\" href=\"$dir/$img\">Download ${img##*/}</a><a class=\"btn alt\" href=\"$dir/$img.sha256\">SHA-256</a>"
    echo "<p class=\"meta sum\">SHA-256: $sum</p>"
    echo "</div>"
}
older() {   # DIR ROWS: all but the first
    local dir=$1 v d img sum mb n=0
    [ "$(printf '%s\n' "$2" | sed '/^$/d' | wc -l)" -gt 1 ] || return 0
    echo "<h3 class=\"meta\">Earlier builds</h3><table>"
    while read -r v d img sum mb; do
        n=$((n + 1)); [ $n -eq 1 ] && continue
        echo "<tr><td>$v</td><td>$d</td><td><a href=\"$dir/$img\">${img##*/}</a> ($mb MB)</td><td><a href=\"$dir/$img.sha256\">SHA-256</a></td></tr>"
    done <<< "$2"
    echo "</table>"
}
page() {
    local out="$OUTPUT_DIR/index.html.new" st te stv tev
    st=$(rows "$STABLE")
    te=$(rows "$TESTING")
    stv=$(head -n 1 <<< "$st" | cut -d' ' -f1)
    tev=$(head -n 1 <<< "$te" | cut -d' ' -f1)
    # A testing build no newer than the stable one is not offered as one
    if [ -n "$tev" ] && [ -n "$stv" ] && [ "$(printf '%s\n%s\n' "$stv" "$tev" | sort -V | tail -n 1)" = "$stv" ]; then
        te=""
    fi
    {
        cat <<'EOF'
<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Download Rustica</title>
<style>
  :root { --bg:#0B0A10; --panel:#16141E; --raised:#201D2B; --border:#2E2A3D; --text:#F8F8F2; --dim:#A7A3B8; --violet:#BD93F9; --pink:#FF79C6; --yellow:#F1FA8C; }
  * { box-sizing: border-box; }
  body { margin: 0; background: var(--bg); color: var(--text); font: 16px/1.55 system-ui, -apple-system, "Segoe UI", sans-serif; }
  main { max-width: 860px; margin: 0 auto; padding: 32px 16px 64px; }
  h1 { font-size: 2rem; margin: 0 0 4px; color: var(--violet); }
  h2 { font-size: 1.25rem; margin: 40px 0 12px; }
  h3 { font-size: 1rem; margin: 20px 0 6px; }
  .lead { color: var(--dim); margin: 0 0 24px; }
  .card { background: var(--panel); border: 1px solid var(--border); border-radius: 10px; padding: 20px; }
  .card.testing { border-color: #6B5A1E; }
  .ver { font-size: 1.5rem; font-weight: 600; }
  .meta { color: var(--dim); font-size: .9rem; }
  .btn { display: inline-block; margin: 14px 12px 0 0; padding: 10px 18px; border-radius: 8px; background: var(--violet); color: #0B0A10; font-weight: 600; text-decoration: none; }
  .btn.alt { background: var(--raised); color: var(--text); border: 1px solid var(--border); }
  .warn { background: #2A2410; border: 1px solid #6B5A1E; color: var(--yellow); border-radius: 8px; padding: 10px 14px; margin: 0 0 14px; font-size: .95rem; }
  code, pre { font-family: ui-monospace, "Cascadia Mono", Consolas, monospace; font-size: .85rem; }
  pre { background: var(--raised); border: 1px solid var(--border); border-radius: 8px; padding: 12px; overflow-x: auto; }
  .sum { word-break: break-all; }
  table { width: 100%; border-collapse: collapse; font-size: .9rem; }
  td { padding: 8px 6px; border-top: 1px solid var(--border); vertical-align: top; word-break: break-all; }
  a { color: var(--pink); }
  ol { padding-left: 20px; }
</style>
</head>
<body>
<main>
<h1>Rustica</h1>
<p class="lead">An operating system on the Rustux microkernel, written in Rust. The live image runs from a USB stick without touching your disks, and installs Rustica from its boot menu.</p>
EOF
        echo "<h2>Stable</h2>"
        if [ -n "$st" ]; then
            card stable "Rustica" stable "$(head -n 1 <<< "$st")"
            older stable "$st"
        else
            echo "<p class=\"meta\">No stable build yet.</p>"
        fi
        echo "<h2>Testing</h2>"
        if [ -n "$te" ]; then
            card testing "Test build" testing "$(head -n 1 <<< "$te")" " alt"
            older testing "$te"
        else
            echo "<p class=\"meta\">No test build newer than the stable one right now.</p>"
        fi
        # The aarch64 preview (release.sh --arm64): its newest image
        local arm
        arm=$(ls "$TESTING/arm64" 2>/dev/null | sed -n 's/^rustica-live-arm64-\(.*\)\.img$/\1/p' | sort -V | tail -n 1)
        if [ -n "$arm" ]; then
            echo "<h3>ARM64 preview</h3>"
            echo "<p class=\"meta\">Build $arm for 64-bit ARM with UEFI firmware (tested in QEMU's virt machine; no web browser yet): <a href=\"testing/arm64/rustica-live-arm64-$arm.img\">rustica-live-arm64-$arm.img</a> (<a href=\"testing/arm64/rustica-live-arm64-$arm.img.sha256\">SHA-256</a>)</p>"
        fi
        cat <<'EOF'
<h2>Writing it to a USB stick</h2>
<ol>
<li>Check the download: <code>sha256sum FILE.img</code> (Linux) or <code>certutil -hashfile FILE.img SHA256</code> (Windows) must give the SHA-256 shown above.</li>
<li>Write the image to a stick of 512 MB or more (everything on it is erased): on Windows with <a href="https://rufus.ie/">Rufus</a> (choose the file; DD image mode if it asks) or balenaEtcher; on Linux:
<pre>sudo dd if=FILE.img of=/dev/sdX bs=4M status=progress conv=fsync</pre></li>
<li>Start the computer from the stick (its boot menu key, often F12, F11 or Esc) in UEFI mode, with Secure Boot off. Choose <em>Try Rustica Desktop</em>, or <em>Install Rustica</em>.</li>
</ol>
<h2>Updates on an installed Rustica</h2>
<p>Installed systems update from the stable channel (Settings &gt; Updates). To get test builds too, turn on <em>Get test builds</em> there, or run <code>sudo updates set channel testing</code>; <code>sudo updates set channel stable</code> goes back.</p>
<p class="meta">Every build: <a href="stable/BUILDS.txt">stable/BUILDS.txt</a>, <a href="testing/BUILDS.txt">testing/BUILDS.txt</a> (number, date, the rustux and rustica commits, SHA-256).</p>
</main>
</body>
</html>
EOF
    } > "$out"
    chmod 644 "$out"
    mv -f "$out" "$OUTPUT_DIR/index.html"
}

if [ "$MODE" = page ]; then
    layout
    page
    echo "Wrote $OUTPUT_DIR/index.html"
    exit 0
fi

# --- promote: the newest testing build (or V) to stable
if [ "$MODE" = promote ]; then
    layout
    [ -n "$V" ] || V=$(awk '{ print $1 }' "$TESTING/BUILDS.txt" | sort -V | tail -n 1)
    [ -n "$V" ] || die "no testing build to promote"
    line=$(awk -v v="$V" '$1 == v' "$TESTING/BUILDS.txt" | tail -n 1)
    [ -n "$line" ] || die "$V is not a testing build (testing/BUILDS.txt)"
    IMG="rustica-live-amd64-$V.img"
    [ -f "$TESTING/amd64/$IMG" ] || die "$TESTING/amd64/$IMG is gone (only the newest $KEEP_TESTING testing images are kept)"
    newest=$(awk '{ print $1 }' "$STABLE/BUILDS.txt" | sort -V | tail -n 1)
    if [ -n "$newest" ]; then
        if [ "$newest" = "$V" ] || [ "$(printf '%s\n%s\n' "$newest" "$V" | sort -V | tail -n 1)" != "$V" ]; then
            die "$V is not newer than the stable $newest"
        fi
    fi
    echo "Promote $V to stable (the stable now: ${newest:-none})"
    echo "  $line"
    [ $DRY -eq 1 ] && { echo "(--dry-run: nothing changed)"; exit 0; }
    [ -r "$KEY" ] || die "no archive key at $KEY (--key PATH)"
    say "Publishing $V in the stable channel"
    scripts/publish-repo.sh --key "$KEY" "${PUB_ARGS[@]}" --suite redfox --keep "$KEEP_STABLE" --promote --version "$V" "$REPO_DIR" || die "publishing failed; the stable index is as it was"
    # each architecture's image of V that was built (amd64 always)
    for a in $ARCHES; do
        i="rustica-live-$a-$V.img"
        [ -f "$TESTING/$a/$i" ] || continue
        ln -f "$TESTING/$a/$i" "$STABLE/$a/$i" 2>/dev/null || cp -f "$TESTING/$a/$i" "$STABLE/$a/$i"
        cp -f "$TESTING/$a/$i.sha256" "$STABLE/$a/$i.sha256"
        prune "$STABLE/$a" "$KEEP_STABLE" "$ARCHIVE/$a" "$a"
        echo "  stable/$a/$i"
    done
    echo "$line" >> "$STABLE/BUILDS.txt"
    page
    say "$V is the stable build"
    echo "  installed systems on the stable channel are offered it at their next check"
    exit 0
fi

# --- the number
# (a test: the published repository's numbers and the test's own)
# (a folder that is not there yet, the test's own: nothing from it)
nums() { { find "$PUBLISHED_REPO/pool" "$REPO_DIR/pool" -name "$1" -printf '%f\n' 2>/dev/null || true; } | cut -d_ -f2 | sort -u -V | tail -n 1; }
newest=$(nums "rustica-system-${SERIES}.*_*_*.rpg")
any=$(nums 'rustica-system-*_*_*.rpg')
if [ -z "$V" ]; then
    if [ -n "$newest" ]; then V="${SERIES}.$(( ${newest##*.} + 1 ))"; else V="${SERIES}.1"; fi
fi
if [ -n "$any" ] && [ "$(printf '%s\n%s\n' "$any" "$V" | sort -V | tail -n 1)" != "$V" ] || [ "$any" = "$V" ]; then
    # (the same number again is allowed only to build a missing image of
    # a published build, as the image step's message says)
    if ! { [ "$any" = "$V" ] && [ ! -f "$TESTING/amd64/rustica-live-amd64-$V.img" ]; }; then
        die "version $V is not higher than the newest published ($any): installed systems would not take it"
    fi
fi
echo "This build: $V, for the testing channel (the newest published: ${any:-none})"
echo "  rustux  $(git -C "$PROD" log --oneline -1)"
echo "  rustica $(git -C "$PROD/rustica" log --oneline -1 2>/dev/null || echo '(none)')"
echo "  image   $TESTING/amd64/rustica-live-amd64-$V.img"
echo "  (once tried: scripts/release.sh --promote $V makes it the stable build)"
[ $DRY -eq 1 ] && { echo "(--dry-run: nothing built or published)"; exit 0; }

# --- 1. checks
say "Checks"
[ "$(git -C "$PROD" rev-parse --abbrev-ref HEAD)" = main ] || die "rustux is not on main"
git -C "$PROD" diff --quiet HEAD -- || die "rustux has uncommitted changes (a build is of what is committed)"
[ -r "$KEY" ] || die "no archive key at $KEY (--key PATH)"
command -v openssl >/dev/null && openssl version | grep -q '^OpenSSL 3' || die "OpenSSL 3 is needed to sign"
if [ $ARM -eq 1 ]; then
    missing=""
    [ -d "$(rustc --print target-libdir --target aarch64-unknown-uefi 2>/dev/null)" ] || missing="$missing rustup-target:aarch64-unknown-uefi"
    [ -d "$(rustc --print sysroot)/lib/rustlib/src/rust/library" ] || missing="$missing rustup-component:rust-src"
    command -v clang >/dev/null || missing="$missing clang"
    command -v ld.lld >/dev/null || missing="$missing lld"
    ls /usr/lib/gcc-cross/aarch64-linux-gnu/*/libgcc.a >/dev/null 2>&1 || missing="$missing libgcc-13-dev-arm64-cross"
    [ -z "$missing" ] || die "--arm64 needs:$missing (see the top of this script); nothing was built"
fi
layout

# --- 2. rboot and the kernels (B6, 2026-12-18; docs/BOOT.md "The boot
# partition"): the split kernel (split_image: about 0.5 MB, its system
# image beside it as system.img) is what releases ship, in the packages and
# on the live image; the full kernel (the image built in) is for FoxLabs'
# SDK, whose emulated tests start a kernel directly, and stays in target/
# for the QEMU tests. Both builds write target/TRIPLE/release/rustux.efi,
# so the split pair is kept in target/release-kernels/TRIPLE/ first.
kernels() {   # TRIPLE
    local t=$1 k=target/release-kernels/$1
    rm -rf "$k"; mkdir -p "$k"
    # RUSTICA_VERSION: the build's number in /etc/os-release (build.rs)
    RUSTICA_VERSION="$V" cargo build --release --bin rustux --features "uefi_kernel split_image" --target "$t" || die "the $t kernel (split_image) did not build"
    cp target/"$t"/release/rustux.efi target/"$t"/release/system.img "$k/" || die "no $t split kernel and system.img"
    [ "$(stat -c %s "$k/rustux.efi")" -lt $((32 * 1024 * 1024)) ] || die "the $t split kernel still carries its image"
    RUSTICA_VERSION="$V" cargo build --release --bin rustux --features uefi_kernel --target "$t" || die "the $t kernel did not build"
    # (the full build leaves the split build's system.img: not beside a full kernel)
    rm -f target/"$t"/release/system.img
    cp target/"$t"/release/rustux.efi "$k/rustux-full.efi"
}
say "Building rboot and the kernels"
# The programs kept out of git (the browser: userspace/apps/prebuilt)
scripts/fetch-prebuilt.sh || die "a program kept out of git is missing (above)"
(cd rboot && cargo build --release --target x86_64-unknown-uefi) || die "rboot did not build"
kernels x86_64-unknown-uefi
if [ $ARM -eq 1 ]; then
    say "Building for aarch64: the programs, rboot and the kernels"
    # (into userspace/build/aarch64: nothing committed changes)
    (cd userspace && ARCH=aarch64 ./build.sh >/dev/null) || die "the aarch64 C programs did not build"
    (cd userspace && ARCH=aarch64 ./build-rust.sh >/dev/null) || die "the aarch64 Rust programs did not build"
    (cd rboot && cargo build --release --target aarch64-unknown-uefi) || die "rboot did not build for aarch64"
    kernels aarch64-unknown-uefi
fi
# What the packages and the live images take (make-system-packages.sh and
# build-live-image.sh read KERNEL and SYSTEM_IMG)
KX=target/release-kernels/x86_64-unknown-uefi
KA=target/release-kernels/aarch64-unknown-uefi

# --- 3. the system packages, published as V in the testing channel
say "Publishing the system as $V (testing)"
SYSTEM_KERNEL_AMD64="$KX/rustux.efi" SYSTEM_KERNEL_ARM64="$KA/rustux.efi" \
    scripts/publish-repo.sh --key "$KEY" "${PUB_ARGS[@]}" --suite testing --keep "$KEEP_TESTING" --version "$V" $([ $ARM -eq 1 ] && echo --arm64) "$REPO_DIR" || die "publishing failed; the previous index is still in place"

# --- 4. the live image
say "Building the live image $V"
KERNEL="$KX/rustux.efi" RUSTUX_VERSION="$V" PKG_VERSION="$V" OUTPUT_DIR="$TESTING/amd64" ./build-live-image.sh || die "the live image did not build (the packages are published: run this again with --version $V)"
IMG="$TESTING/amd64/rustica-live-amd64-$V.img"
[ -f "$IMG" ] || die "no $IMG"
SUM=$(sha256sum "$IMG" | cut -d' ' -f1)
echo "$SUM  rustica-live-amd64-$V.img" > "$IMG.sha256"
if [ $ARM -eq 1 ]; then
    say "Building the aarch64 live image $V (preview)"
    mkdir -p "$TESTING/arm64"
    if KERNEL="$KA/rustux.efi" RUSTUX_ARCH=arm64 RUSTUX_VERSION="$V" PKG_VERSION="$V" OUTPUT_DIR="$TESTING/arm64" ./build-live-image.sh; then
        AIMG="$TESTING/arm64/rustica-live-arm64-$V.img"
        echo "$(sha256sum "$AIMG" | cut -d' ' -f1)  rustica-live-arm64-$V.img" > "$AIMG.sha256"
        prune "$TESTING/arm64" "$KEEP_TESTING" - arm64
    else
        echo "release: the aarch64 image did not build (above); the x86-64 build goes on"
    fi
fi

# --- 4b. the SDK for FoxLabs' builder (AI6, docs/LAB.md), when the builder
# is installed (scripts/lab-builder/setup.sh): this build's SDK and system
# for its emulated tests, the newest three kept; then its self-test (a
# failure there does not undo the release)
if [ -n "$TEST" ]; then
    # (a test: the SDK in DIR/sdk; the builder and its self-test untouched)
    say "The SDK $V (test: $TEST/sdk)"
    [ -f userspace/build/libc.a ] || { (cd userspace && SKIP_TESTS=1 ./build.sh >/dev/null) && git checkout -q -- userspace/bin; }
    scripts/make-sdk.sh --version "$V" --efi "$KX/rustux-full.efi" "$TEST/sdk" || echo "release: the SDK was not made (above)"
elif [ -d /var/lib/labbuild/sdk ]; then
    say "The SDK $V for FoxLabs' builder"
    # (the C library it carries: built here if missing; the programs it
    # rebuilds on the way are put back as committed)
    if [ ! -f userspace/build/libc.a ]; then
        (cd userspace && SKIP_TESTS=1 ./build.sh >/dev/null) && git checkout -q -- userspace/bin
    fi
    # (the full kernel: the builder's QEMU starts it directly, with no
    # boot partition to read an image from)
    if scripts/make-sdk.sh --version "$V" --efi "$KX/rustux-full.efi" /var/lib/labbuild/sdk; then
        ls -d /var/lib/labbuild/sdk/rustica-sdk-*/ 2>/dev/null | sort -V | head -n -3 | xargs -r rm -rf
        rm -f /var/lib/labbuild/sdk/rustica-sdk-*.tar.gz.old
        bash /var/lib/labbuild/bin/setup.sh --self-test "$PROD" || echo "release: the builder's self-test failed (above); the release itself is fine"
    else
        echo "release: the SDK was not made (above); the release itself is fine"
    fi
fi

# --- 5. the note
printf '%s  %s  rustux %s  rustica %s  %s  sha256 %s\n' "$V" "$(date -u +%Y-%m-%dT%H:%MZ)" \
    "$(git -C "$PROD" rev-parse --short HEAD)" "$(git -C "$PROD/rustica" rev-parse --short HEAD 2>/dev/null || echo -)" \
    "rustica-live-amd64-$V.img" "$SUM" >> "$TESTING/BUILDS.txt"

# --- 6. the page, and the old images
prune "$TESTING/amd64" "$KEEP_TESTING" -
page

say "Build $V done (testing)"
if [ -n "$TEST" ]; then
    echo "  A TEST build: nothing was published. Signed with $KEY (throwaway)."
    echo "  image:  $IMG ($(du -h "$IMG" | cut -f1))"
    echo "  repository: $REPO_DIR (suite testing); to try it on a Rustica: rpg key add $TEST/key/test-archive.pem"
    exit 0
fi
echo "  image:  $IMG ($(du -h "$IMG" | cut -f1))"
echo "  sha256: $SUM"
echo "  published: rustica-system-$V in $REPO_DIR, suite testing"
echo "  To try the update: on an installed Rustica, Settings > Updates > Get test builds on"
echo "  (sudo updates set channel testing), then Check now: it should offer rustica-system-$V."
echo "  When it works: scripts/release.sh --promote $V (the stable channel and stable/ download)."

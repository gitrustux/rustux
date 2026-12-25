#!/bin/bash
# Build a release of Rustica (2026-12-03, BUILDING.md): every build
# gets the next number, its system packages are published under it, and
# the live image is named by it, so an installed Rustica's update check
# finds each build and the image says which one it is.
#
#   scripts/release.sh [--key KEYFILE] [--version V] [--arm64] [--riscv64] [--dry-run]
#   scripts/release.sh --promote [V] [--key KEYFILE] [--dry-run]
#   scripts/release.sh --index
#   scripts/release.sh --sources V [--dry-run]
#   scripts/release.sh --withdraw-testing V [--dry-run]
#   scripts/release.sh --test DIR [--version V] [--arm64] [--riscv64] [--promote [V]]
#
# --test DIR (2026-12-18): a release made as a development account can,
# into DIR and nothing else: the signed repository in
# DIR/html/download/rustica, the images and releases.json in DIR/html/rustica,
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
#            number, nothing rebuilt; the suite blackfox (and, until
#            installed systems have moved, redfox: publish-repo.sh's
#            --suite stable) that installed
#            systems follow, the images in html/rustica/stable/ARCH/
# Installed systems get stable builds only, unless Settings > Updates >
# "Get test builds" (updates set channel testing) is on.
#
# The number: X.Y.N, N one more than the newest X.Y.x system published in
# the repository, X.Y the newest published build's (0.2 before any: 0.2.1
# the first). --version V forces one (it must be higher than the newest):
# --version 0.3.0 starts 0.3, and the build after it is 0.3.1 (2026-12-24:
# the series was fixed at 0.2, which would have numbered it 0.2.64 and
# refused it). The plan (the owner, 2026-12-24): the candidate as 0.2.63
# to testing; if it holds, 0.3.0 built from the same commit.
#
# A build:
# 1. checks: on main, no uncommitted changes, the archive key readable
# 2. builds rboot and the kernels, the build's number in their
#    /etc/os-release (Settings > About, rpg, uname's users): the split
#    kernel and its system.img for the packages and the live image, the
#    full kernel for FoxLabs' SDK (B6: docs/BOOT.md "The boot partition")
# 2b. (0.3.0) makes the build's sources (scripts/make-sources.sh):
#    html/rustica/source/V/ (rustux-V-src.tar.gz: this commit; README.txt,
#    SHA256SUMS) and the third-party archive git names
#    (userspace/ports/thirdparty-sources: Servo, SpiderMonkey, MariaDB,
#    the copyleft crates) in source/thirdparty/, taken from there or from
#    /var/www/rustux.com/step/src where a handoff put it; checked before
#    anything is built (--dry-run too), with the licence files the image,
#    the apps and the server packages carry (make-licenses.sh --check).
#    Nothing is published, and no image promoted, unless source/V is
#    complete (its tarball as SHA256SUMS says, the third-party archive its
#    README names). A build's sources are kept while one of its images is
#    (testing, stable, archive) or a suite offers its packages
#    --sources V (0.3.0): the sources of a build published before
#    builds had them (the owner: stable 0.2.11 and 0.2.62), made from the
#    rustux commit its BUILDS.txt line names (make-sources.sh --commit),
#    into source/V; an image of V must be published. Then the index.
#    --withdraw-testing V (0.3.0): every testing image older than V
#    removed, every architecture (the stable and archive copies stay);
#    their sources go with them unless another channel still has the
#    build. BUILDS.txt keeps its lines. Then the index.
# 3. publishes the system packages as version V into `testing`
#    (scripts/publish-repo.sh: the signed repository, newest five kept)
# 4. builds the live image testing/amd64/rustica-live-amd64-V.img
#    (build-live-image.sh, its packages the same version), its SHA-256
# 5. notes the build in testing/BUILDS.txt (number, date, commits, image,
#    and since 2026-12-23 "boot-drivers ARCH:NAME=VERSION,... ..." for each
#    architecture built: the driver packages built into its image, "-" for
#    none; boot-drivers.sh)
# 6. keeps the newest five testing images and three stable ones (older
#    stable images move to html/rustica/archive/ARCH/), writes each
#    image folder's SHA256SUMS and html/rustica/releases.json (--index
#    alone does only this), and points the old addresses at the new ones
#
# The images' folders (2026-12-20, the owner's layout): one per
# architecture in each channel, named as the images are (Debian's names):
#   html/rustica/testing/{amd64,arm64}/rustica-live-ARCH-V.img (and .sha256)
#   html/rustica/stable/{amd64,arm64}/  html/rustica/archive/ARCH/
# riscv64/ is made with the first riscv64 image (docs/PORTING.md), not
# before. Moving production's images (the first run after 2026-12-20,
# --index is enough) only moves files and makes links; a run with
# nothing to move or list differently changes nothing (no file or link
# is rewritten; "generated" in releases.json is the last change's time). Each channel's BUILDS.txt stays at its top (testing/BUILDS.txt).
# Installed systems update from the package repository
# (html/download/rustica), not from these.
#
# The download page is the site's (2026-12-20: the owner's): release.sh
# no longer writes html/rustica/index.html (one already there is left as
# it is). It writes html/rustica/releases.json for the page to read: per
# channel (stable, testing; archive: the older stable images) and
# architecture, the images newest first, each with its version, build
# date, file name, path from html/rustica, size in bytes, SHA-256, the
# path of its .sha256 file and boot_drivers (the driver packages built
# into it, [{"name", "version"}], from BUILDS.txt; null for a build noted
# before 2026-12-23), source (its sources' folder, "source/V/"; null for a
# build before 0.3.0); and each folder's SHA256SUMS path.
#
# The old addresses (the layout before 2026-12-20), kept as symbolic links
# at least until 0.3.0: an image in testing/, stable/ or archive/ itself
# (or in html/rustica itself) is moved into its amd64/ folder with a link
# left at the old name, pointed again at archive/amd64/ when the image
# moves there and removed when it is deleted; the fixed names
# testing/rustica-live-amd64.img (the newest test build) and
# html/rustica/rustica-live-amd64.img (the newest stable build, else the
# newest test build) point at the newest amd64 image.
#
# Needs what publish-repo.sh and build-live-image.sh need (openssl 3,
# cargo, parted, dosfstools, mtools; no root since 2026-12-18), and to
# write the web root (not with --test).
#
# --arm64 (PORTING.md A8; off unless given): the same build for aarch64
# too: its programs, rboot and kernel, its system packages published under
# the same number in the same signed index (rpg picks its architecture's),
# and testing/arm64/rustica-live-arm64-V.img (in releases.json);
# --promote also takes it to stable/arm64/ when it was built.
# Needs: rustup target add aarch64-unknown-uefi; rustup component add
# rust-src; clang, lld and the aarch64 libgcc (Debian/Ubuntu: apt install
# clang lld libgcc-13-dev-arm64-cross). Checked before anything is built.
#
# --riscv64 (PORTING.md R8; off unless given): the same for riscv64:
# testing/riscv64/rustica-live-riscv64-V.img, a preview until an image
# has run on a real board. The kernel and rboot are built for
# targets/riscv64gc-unknown-uefi-elf.json and the Rust programs for
# riscv64gc-unknown-linux-musl, all with -Zbuild-std (no rustup target
# to add), the kernel and rboot made UEFI applications by
# scripts/elf2efi.py. Needs: rustup component add rust-src; clang, lld,
# python3 and the riscv64 libgcc (apt install clang lld
# libgcc-13-dev-riscv64-cross). Checked before anything is built.
set -euo pipefail
cd "$(dirname "$0")/.."
PROD=$PWD
# (versions in rpg's order only: rpg_sort, rpg_newest, rpg_newer; RPG for
# the scripts it runs too)
. scripts/rpg-host.sh
export RPG
SERIES=0.2  # (before any build is published; then the newest's)
REPO_DIR="${RX_REPO:-/var/www/rustux.com/html/download/rustica}"
# The driver packages' repository (FoxLabs AI9: publish-drivers.sh), beside it
DRIVERS_DIR="${RX_DRIVERS_REPO:-$(dirname "$REPO_DIR")/drivers}"
OUTPUT_DIR="${OUTPUT_DIR:-/var/www/rustux.com/html/rustica}"
KEY="${RUSTUX_ARCHIVE_KEY:-/root/keys/rustux-archive-2026.key}"
KEEP_TESTING=5
KEEP_STABLE=3
V=""
DRY=0
ARM=0
RV=0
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
        --riscv64) RV=1; shift ;;
        --promote) MODE=promote; shift; case ${1:-} in [0-9]*) V=$1; shift ;; esac ;;
        # (--page: its name before releases.json replaced the page)
        --index|--page) MODE=index; shift ;;
        --sources) MODE=sources; V=${2:-}; [ -n "$V" ] || { echo "release.sh: --sources V"; exit 2; }; shift 2 ;;
        --withdraw-testing) MODE=withdraw; V=${2:-}; [ -n "$V" ] || { echo "release.sh: --withdraw-testing V"; exit 2; }; shift 2 ;;
        -h|--help) sed -n "2,/^set -euo/p" "$0" | sed "\$d"; exit 0 ;;
        *) echo "release.sh: $1? (--key PATH, --version V, --arm64, --riscv64, --promote [V], --index, --sources V, --withdraw-testing V, --dry-run, --test DIR)"; exit 2 ;;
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
    DRIVERS_DIR="$TEST/html/download/drivers"
    OUTPUT_DIR="$TEST/html/rustica"
    KEY="$TEST/key/test-archive.key"
    for o in "$TEST" "$REPO_DIR" "$REPO_DIR/.staging" "$DRIVERS_DIR" "$DRIVERS_DIR/.staging" "$OUTPUT_DIR" "$OUTPUT_DIR/testing" "$OUTPUT_DIR/testing/amd64" "$OUTPUT_DIR/testing/arm64" "$OUTPUT_DIR/testing/riscv64" "$OUTPUT_DIR/stable" "$OUTPUT_DIR/stable/amd64" "$OUTPUT_DIR/stable/arm64" "$OUTPUT_DIR/stable/riscv64" "$OUTPUT_DIR/archive" "$OUTPUT_DIR/archive/amd64" "$TEST/key" "$KEY" "$TEST/sdk"; do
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
# Each build's sources (0.3.0, make-sources.sh): source/V/, and the
# third-party archive they share in source/thirdparty/
SOURCES="$OUTPUT_DIR/source"
ARCHES="amd64 arm64 riscv64"

# --- the download folders (2026-12-05): images and BUILDS.txt that were
# in html/rustica itself are stable builds (everything went to everyone);
# 2026-12-20: the images of testing/, stable/ and archive/ themselves go
# to their amd64/, a link left at each old name (old_links)
# moved FILE REL: FILE into the folder REL (beside it: amd64, or
# stable/amd64), a link left at its old name. The old name works at every
# moment: the image gets its new name first (a hard link, nothing
# copied), then the old name becomes the link in one rename; a run
# stopped anywhere is finished by the next.
moved() {
    local f=$1 rel=$2 d=${1%/*} n=${1##*/}
    mkdir -p "$d/$rel"; chmod 755 "$d/$rel"
    if [ -e "$d/$rel/$n" ] && [ ! "$d/$rel/$n" -ef "$f" ]; then
        die "$d/$rel/$n and $f are different files: not moved (look at both)"
    fi
    [ -e "$d/$rel/$n" ] || ln "$f" "$d/$rel/$n" || die "could not link $f into $d/$rel"
    ln -sfn "$rel/$n" "$d/.$n.link"
    mv -fT "$d/.$n.link" "$f"
}
layout() {
    local f d a
    for d in "$TESTING" "$STABLE"; do
        for a in amd64 arm64 riscv64; do mkdir -p "$d/$a"; chmod 755 "$d/$a"; done
    done
    for f in "$OUTPUT_DIR"/rustica-live-amd64-[0-9]*.img "$OUTPUT_DIR"/rustica-live-amd64-[0-9]*.img.sha256; do
        [ -f "$f" ] && [ ! -L "$f" ] || continue
        moved "$f" stable/amd64
    done
    for d in "$TESTING" "$STABLE" "$ARCHIVE"; do
        for f in "$d"/rustica-live-amd64-[0-9]*.img "$d"/rustica-live-amd64-[0-9]*.img.sha256; do
            [ -f "$f" ] && [ ! -L "$f" ] || continue
            moved "$f" amd64
        done
    done
    if [ -f "$OUTPUT_DIR/BUILDS.txt" ]; then
        cat "$OUTPUT_DIR/BUILDS.txt" >> "$STABLE/BUILDS.txt"
        rm -f "$OUTPUT_DIR/BUILDS.txt"
    fi
    for f in "$TESTING/BUILDS.txt" "$STABLE/BUILDS.txt"; do [ -e "$f" ] || touch "$f"; done
    chmod 644 "$TESTING/BUILDS.txt" "$STABLE/BUILDS.txt"
    chmod 755 "$TESTING" "$STABLE"
}

# --- the old addresses (before 2026-12-20) as links: a moved image's old
# name follows it to archive/amd64/ and goes when it is deleted; the
# fixed names point at the newest amd64 image
link() {   # TARGET NAME: NAME a link to TARGET, unless it is one already
    [ "$(readlink "$2" 2>/dev/null)" = "$1" ] || ln -sfn "$1" "$2"
}
newest() {   # DIR ARCH: the newest image's file name in DIR (none: empty)
    ls "$1" 2>/dev/null | sed -n "s/^rustica-live-$2-\(.*\)\.img\$/\1/p" | rpg_newest | sed "s/.*/rustica-live-$2-&.img/"
}
old_links() {
    local f d t n
    for d in "$OUTPUT_DIR" "$TESTING" "$STABLE" "$ARCHIVE"; do
        for f in "$d"/rustica-live-amd64-[0-9]*.img "$d"/rustica-live-amd64-[0-9]*.img.sha256; do
            [ -L "$f" ] || continue
            [ -e "$f" ] && continue
            # (gone from where it pointed: to the archive, or deleted)
            t=$(realpath -m --relative-to="$d" "$ARCHIVE/amd64/${f##*/}")
            if [ -f "$ARCHIVE/amd64/${f##*/}" ]; then link "$t" "$f"; else rm -f "$f"; fi
        done
    done
    n=$(newest "$TESTING/amd64" amd64)
    if [ -n "$n" ]; then link "amd64/$n" "$TESTING/rustica-live-amd64.img"; else rm -f "$TESTING/rustica-live-amd64.img"; fi
    n=$(newest "$STABLE/amd64" amd64)
    if [ -n "$n" ]; then
        link "stable/amd64/$n" "$OUTPUT_DIR/rustica-live-amd64.img"
    else
        n=$(newest "$TESTING/amd64" amd64)
        if [ -n "$n" ]; then link "testing/amd64/$n" "$OUTPUT_DIR/rustica-live-amd64.img"; fi
    fi
    # (an old link to an image long gone stays only if there is none)
    [ -e "$OUTPUT_DIR/rustica-live-amd64.img" ] || rm -f "$OUTPUT_DIR/rustica-live-amd64.img"
}

# --- keep the newest N images of a folder (by number); older ones go to
# the folder $3, or are deleted (-)
prune() {   # DIR KEEP TO [ARCH: amd64]
    local dir=$1 keep=$2 to=$3 a=${4:-amd64} v
    for v in $(ls "$dir" 2>/dev/null | sed -n "s/^rustica-live-$a-\(.*\)\.img\$/\1/p" | rpg_sort | head -n -"$keep"); do
        if [ "$to" = - ]; then
            rm -f "$dir/rustica-live-$a-$v.img" "$dir/rustica-live-$a-$v.img.sha256"
        else
            mkdir -p "$to"
            mv -f "$dir/rustica-live-$a-$v.img" "$dir/rustica-live-$a-$v.img.sha256" "$to/" 2>/dev/null || true
        fi
    done
}

# --- the sources kept (0.3.0): a build's while one of its images is
# published (testing, stable or the archive); a third-party archive while
# a build's README.txt names it
# sources_complete V: V's sources as published: source/V's tarball as its
# SHA256SUMS says, and the third-party archive its README names (0.3.0: no
# image is published or promoted without them)
sources_complete() {
    local d="$SOURCES/$1" t
    [ -f "$d/rustux-$1-src.tar.gz" ] && [ -f "$d/README.txt" ] || { echo "release: no $d/rustux-$1-src.tar.gz or README.txt" >&2; return 1; }
    (cd "$d" && sha256sum --quiet -c SHA256SUMS) || { echo "release: $d: the checksums do not match" >&2; return 1; }
    t=$(grep -o 'rustux-thirdparty-[0-9a-f]*\.tar\.gz' "$d/README.txt" | head -n 1)
    # (a build that fetched nothing names no archive: make-sources.sh
    # --commit says so, 0.2.11)
    [ -z "$t" ] && grep -qF "(no third-party archive: this build fetched no sources;" "$d/README.txt" && return 0
    [ -n "$t" ] && [ -f "$SOURCES/thirdparty/$t" ] || { echo "release: the third-party archive ${t:-?} $d/README.txt names is not in $SOURCES/thirdparty" >&2; return 1; }
}

# The system versions the package repository's suites list (rustica-system
# V): a build whose packages are offered keeps its sources, with or without
# an image (2026-12-25: the owner removed the stable images by hand; the
# stable suites still offer 0.2.11's and 0.2.62's packages)
offered_versions() {
    find "$REPO_DIR/dists" -name Packages.gz -exec zcat {} + 2>/dev/null |
        awk '/^Package: / { p = ($2 == "rustica-system") } p && /^Version: / { print $2; p = 0 }' | sort -u
}
# One image of v anywhere, or its packages in a suite
build_published() {   # V
    local i
    for i in "$TESTING"/*/rustica-live-*-"$1".img "$STABLE"/*/rustica-live-*-"$1".img "$ARCHIVE"/*/rustica-live-*-"$1".img; do
        [ -f "$i" ] && return 0
    done
    offered_versions | grep -qxF "$1"
}

sources_prune() {
    local d v f
    [ -d "$SOURCES" ] || return 0
    for d in "$SOURCES"/*/; do
        v=$(basename "$d")
        [ "$v" = thirdparty ] && continue
        # (one image of v anywhere, or its packages in a suite, keeps them)
        build_published "$v" && continue
        echo "  the sources of $v: no image of it left and no suite offers it, removed"
        rm -rf "${SOURCES:?}/${v:?}"
    done
    for f in "$SOURCES"/thirdparty/rustux-thirdparty-*.tar.gz; do
        [ -f "$f" ] || continue
        grep -qsF "${f##*/}" "$SOURCES"/*/README.txt && continue
        echo "  ${f##*/}: no build names it, removed"
        rm -f "$f"
        sed -i "/ ${f##*/}\$/d" "$SOURCES/thirdparty/SHA256SUMS"
    done
}

# --- releases.json and each folder's SHA256SUMS, from the images there
# (the date from the channel's BUILDS.txt; an image it does not list: the
# file's date). The site's download page reads releases.json.
index() {
    local d a WORK
    sources_prune
    WORK=$(mktemp -d)   # (where the new files are made and compared)
    for d in "$TESTING" "$STABLE" "$ARCHIVE"; do
        for a in $ARCHES; do
            [ -d "$d/$a" ] || continue
            # (an image without its .sha256: made, as build-live-image.sh does)
            for f in "$d/$a"/rustica-live-$a-*.img; do
                [ -f "$f" ] && [ ! -L "$f" ] || continue
                [ -f "$f.sha256" ] || (cd "$d/$a" && sha256sum "${f##*/}" > "${f##*/}.sha256")
            done
            find "$d/$a" -maxdepth 1 -type f -name "rustica-live-$a-*.img.sha256" -printf '%f\n' \
                | sed -n "s/^rustica-live-$a-\(.*\)\.img\.sha256\$/\1/p" | rpg_sort \
                | while IFS= read -r v; do cat "$d/$a/rustica-live-$a-$v.img.sha256"; done > "$WORK/sums"
            # (written only when it changes: a second run touches nothing,
            # not even the folder)
            if ! cmp -s "$WORK/sums" "$d/$a/SHA256SUMS"; then
                cp "$WORK/sums" "$d/$a/SHA256SUMS.new"
                chmod 644 "$d/$a/SHA256SUMS.new"
                mv -f "$d/$a/SHA256SUMS.new" "$d/$a/SHA256SUMS"
            fi
        done
    done
    python3 -I - "$OUTPUT_DIR" "$RPG" $ARCHES > "$WORK/releases.json" <<'PY' || die "releases.json was not written"
import datetime, json, os, re, subprocess, sys
root, rpg, arches = sys.argv[1], sys.argv[2], sys.argv[3:]
# (a deb architecture's name: BUILDS.txt's boot-drivers say amd64, arm64, riscv64)
boots = {}
def builds(channel):
    dates = {}
    try:
        for line in open(os.path.join(root, channel, 'BUILDS.txt')):
            w = line.split()
            if len(w) >= 2:
                dates.setdefault(w[0], w[1])
            if 'boot-drivers' in w:
                per = boots.setdefault(w[0], {})
                for t in w[w.index('boot-drivers') + 1:]:
                    arch, _, lst = t.partition(':')
                    per[arch] = [] if lst in ('', '-') else [
                        {'name': n, 'version': v} for n, _, v in (x.partition('=') for x in lst.split(','))]
    except OSError:
        pass
    return dates
def rpg_order(vs):
    # (rpg's order, oldest first: rpg newest --all)
    if not vs:
        return []
    return subprocess.run([rpg, 'newest', '--all'] + vs, check=True, capture_output=True, text=True).stdout.split()
out = {'generated': datetime.datetime.now(datetime.timezone.utc).strftime('%Y-%m-%dT%H:%MZ'),
       'channels': {}}
for channel in ('stable', 'testing', 'archive'):
    # (the archive holds older stable builds: stable's BUILDS.txt)
    dates = builds('stable' if channel == 'archive' else channel)
    per = {}
    for arch in arches:
        folder = os.path.join(root, channel, arch)
        if not os.path.isdir(folder):
            continue
        images = []
        for name in os.listdir(folder):
            m = re.fullmatch(r'rustica-live-%s-(.+)\.img' % re.escape(arch), name)
            path = os.path.join(folder, name)
            if not m or os.path.islink(path) or not os.path.isfile(path):
                continue
            v = m.group(1)
            try:
                sha = open(path + '.sha256').read().split()[0]
            except (OSError, IndexError):
                sha = None
            date = dates.get(v)
            date = date[:10] if date else datetime.datetime.fromtimestamp(os.path.getmtime(path), datetime.timezone.utc).strftime('%Y-%m-%d')
            images.append({'version': v, 'date': date, 'file': name,
                           'path': '%s/%s/%s' % (channel, arch, name),
                           'size': os.path.getsize(path), 'sha256': sha,
                           'sha256_file': '%s/%s/%s.sha256' % (channel, arch, name),
                           'boot_drivers': boots.get(v, {}).get(arch),
                           # (its sources, make-sources.sh: null for a build before 0.3.0)
                           'source': ('source/%s/' % v) if os.path.isdir(os.path.join(root, 'source', v)) else None})
        rank = {v: k for k, v in enumerate(rpg_order([i['version'] for i in images]))}
        images.sort(key=lambda i: rank[i['version']], reverse=True)
        per[arch] = {'sha256sums': '%s/%s/SHA256SUMS' % (channel, arch), 'images': images}
    out['channels'][channel] = per
json.dump(out, sys.stdout, indent=2)
sys.stdout.write('\n')
PY
    # (rewritten only when what it lists changes, "generated" aside)
    if python3 -I -c 'import json, sys
a, b = (json.load(open(f)) for f in sys.argv[1:])
sys.exit(0 if a.get("channels") == b.get("channels") else 1)' "$WORK/releases.json" "$OUTPUT_DIR/releases.json" 2>/dev/null; then
        :
    else
        cp "$WORK/releases.json" "$OUTPUT_DIR/releases.json.new"
        chmod 644 "$OUTPUT_DIR/releases.json.new"
        mv -f "$OUTPUT_DIR/releases.json.new" "$OUTPUT_DIR/releases.json"
    fi
    rm -rf "$WORK"
    old_links
}

if [ "$MODE" = index ]; then
    layout
    index
    echo "releases.json: $OUTPUT_DIR/releases.json"
    exit 0
fi

# --- the sources of a build published before builds had them (0.3.0)
if [ "$MODE" = sources ]; then
    layout
    if sources_complete "$V" 2>/dev/null; then
        echo "The sources of $V are published already: $SOURCES/$V"
        exit 0
    fi
    line=$(cat "$STABLE/BUILDS.txt" "$TESTING/BUILDS.txt" 2>/dev/null | awk -v v="$V" '$1 == v' | tail -n 1)
    [ -n "$line" ] || die "$V is in neither BUILDS.txt: no such build"
    c=$(awk '{ for (i = 1; i < NF; i++) if ($i == "rustux") { print $(i + 1); exit } }' <<< "$line")
    [ -n "$c" ] || die "$V's BUILDS.txt line names no rustux commit: $line"
    build_published "$V" || die "no image of $V is published and no suite offers its packages: its sources would be removed again at once (sources_prune)"
    git -C "$PROD" cat-file -e "$c^{commit}" 2>/dev/null || die "rustux commit $c (of $V) is not in $PROD"
    echo "The sources of $V: rustux $c -> $SOURCES/$V"
    [ $DRY -eq 1 ] && { echo "(--dry-run: nothing made)"; exit 0; }
    scripts/make-sources.sh --commit "$c" "$SOURCES/$V" "$V" "$SOURCES/thirdparty" || die "the sources of $V were not made (above)"
    sources_complete "$V" || die "the sources of $V are not complete (above)"
    index
    say "The sources of $V are published: $SOURCES/$V"
    exit 0
fi

# --- withdraw the testing images older than V (0.3.0: the builds before
# 0.3.0, which have no sources of their own)
if [ "$MODE" = withdraw ]; then
    layout
    n=0
    for a in $ARCHES; do
        for f in "$TESTING/$a"/rustica-live-"$a"-*.img; do
            [ -f "$f" ] && [ ! -L "$f" ] || continue
            v=${f##*/rustica-live-$a-}
            v=${v%.img}
            rpg_newer "$V" "$v" || continue
            echo "  testing/$a/${f##*/}"
            n=$((n + 1))
            [ $DRY -eq 1 ] || rm -f "$f" "$f.sha256"
        done
    done
    [ $DRY -eq 1 ] && { echo "(--dry-run: $n images would go; nothing changed)"; exit 0; }
    index
    say "$n testing images older than $V withdrawn"
    exit 0
fi

# --- promote: the newest testing build (or V) to stable
if [ "$MODE" = promote ]; then
    layout
    [ -n "$V" ] || V=$(awk '{ print $1 }' "$TESTING/BUILDS.txt" | rpg_newest)
    [ -n "$V" ] || die "no testing build to promote"
    line=$(awk -v v="$V" '$1 == v' "$TESTING/BUILDS.txt" | tail -n 1)
    [ -n "$line" ] || die "$V is not a testing build (testing/BUILDS.txt)"
    IMG="rustica-live-amd64-$V.img"
    [ -f "$TESTING/amd64/$IMG" ] || die "$TESTING/amd64/$IMG is gone (only the newest $KEEP_TESTING testing images are kept)"
    sources_complete "$V" || die "the sources of $V are not published (above): not promoted (a build before 0.3.0 has none)"
    newest=$(awk '{ print $1 }' "$STABLE/BUILDS.txt" | rpg_newest)
    if [ -n "$newest" ] && ! rpg_newer "$V" "$newest"; then
        die "$V is not newer than the stable $newest"
    fi
    echo "Promote $V to stable (the stable now: ${newest:-none})"
    echo "  $line"
    [ $DRY -eq 1 ] && { echo "(--dry-run: nothing changed)"; exit 0; }
    [ -r "$KEY" ] || die "no archive key at $KEY (--key PATH)"
    say "Publishing $V in the stable channel"
    scripts/publish-repo.sh --key "$KEY" "${PUB_ARGS[@]}" --sources "$SOURCES" --suite stable --keep "$KEEP_STABLE" --promote --version "$V" "$REPO_DIR" || die "publishing failed; the stable index is as it was"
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
    index
    say "$V is the stable build"
    echo "  installed systems on the stable channel are offered it at their next check"
    exit 0
fi

# --- the number
# (a test: the published repository's numbers and the test's own)
# (a folder that is not there yet, the test's own: nothing from it)
nums() { { find "$PUBLISHED_REPO/pool" "$REPO_DIR/pool" -name "$1" -printf '%f\n' 2>/dev/null || true; } | cut -d_ -f2 | rpg_newest; }
any=$(nums 'rustica-system-*_*_*.rpg')
if [ -n "$any" ]; then
    SERIES=$(sed -n 's/^\([0-9][0-9]*\.[0-9][0-9]*\)\..*/\1/p' <<< "$any")
    [ -n "$SERIES" ] || die "the newest published system version ($any) is not X.Y.N"
fi
newest=$(nums "rustica-system-${SERIES}.*_*_*.rpg")
if [ -z "$V" ]; then
    if [ -n "$newest" ]; then V="${SERIES}.$(( ${newest##*.} + 1 ))"; else V="${SERIES}.1"; fi
fi
if [ -n "$any" ] && ! rpg_newer "$V" "$any"; then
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
# The server packages keep their own versions (make-server-packages.sh):
# one already published must be that same file, or publish-repo.sh
# refuses it at the very end. Checked here, before anything is built
# (--dry-run too), against the published repository even in a test
# (2026-12-23: jstest 153.8.0-4 rebuilt, its version not raised, found
# only after the kernels and images of 0.2.62's first run)
SRV=$(mktemp -d)
scripts/make-server-packages.sh "$SRV" > /dev/null || { rm -rf "$SRV"; die "the server packages were not made"; }
twice=""
for r in "$PUBLISHED_REPO" "$REPO_DIR"; do
    listed=$(find "$r/dists" -name Packages.gz -exec zcat {} + 2>/dev/null | sed -n 's/^Filename: //p' || true)
    for f in "$SRV"/*.rpg; do
        rel=$("$RPG" pool-path "$f")
        if printf '%s\n' "$listed" | grep -qxF "$rel" && ! cmp -s "$f" "$r/$rel"; then
            case " $twice " in *" $rel "*) ;; *) twice="$twice $rel" ;; esac
        fi
    done
done
rm -rf "$SRV"
[ -z "$twice" ] || die "published already with other contents:$twice (a version is never published twice): raise its version in userspace/server/NAME/RPG/control (the -N); nothing built"
echo "  the server packages: each new, or the published file itself"
# The sources go out with the build (0.3.0): the third-party archive git
# names must be at hand (published already, or brought by the handoff
# into /var/www/rustux.com/step/src), checked before anything is built
scripts/make-sources.sh --check "$SOURCES/thirdparty" || die "the build's third-party sources are missing (above); nothing built"
# The licence files the image, the apps and the server packages carry
# (make-licenses.sh, 0.3.0): as written for these inputs
scripts/make-licenses.sh --check || die "the licence files are out of date (above); nothing built"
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
if [ $RV -eq 1 ]; then
    missing=""
    [ -d "$(rustc --print sysroot)/lib/rustlib/src/rust/library" ] || missing="$missing rustup-component:rust-src"
    command -v clang >/dev/null || missing="$missing clang"
    command -v ld.lld >/dev/null || missing="$missing lld"
    command -v python3 >/dev/null || missing="$missing python3"
    ls /usr/lib/gcc-cross/riscv64-linux-gnu/*/libgcc.a >/dev/null 2>&1 || missing="$missing libgcc-13-dev-riscv64-cross"
    [ -z "$missing" ] || die "--riscv64 needs:$missing (see the top of this script); nothing was built"
fi
layout

# --- 2. rboot and the kernels (B6, 2026-12-18; docs/BOOT.md "The boot
# partition"): the split kernel (split_image: about 0.5 MB, its system
# image beside it as system.img) is what releases ship, in the packages and
# on the live image; the full kernel (the image built in) is for FoxLabs'
# SDK, whose emulated tests start a kernel directly, and stays in target/
# for the QEMU tests. Both builds write target/TRIPLE/release/rustux.efi,
# so the split pair is kept in target/release-kernels/TRIPLE/ first.
# The boot-critical driver packages (FoxLabs AI9, docs/DRIVERS.md "Drivers
# needed to boot"): the drivers repository's testing suite's "Boot: yes"
# ones, checked and unpacked by boot-drivers.sh, in each image as
# /boot/drivers/NAME (build.rs: RUSTUX_BOOT_DRIVERS)
boot_drivers() {   # ARCH: sets BOOT_DRIVERS
    BOOT_DRIVERS=$PWD/target/boot-drivers/$1
    scripts/boot-drivers.sh "${PUB_ARGS[@]}" --arch "$1" "$DRIVERS_DIR" "$BOOT_DRIVERS" || die "the boot drivers for $1 (above): nothing was built"
}
# split_build IMAGE CARGO-ARGS...: cargo build of the split kernel, its
# system image copied to IMAGE from the build script's OUT_DIR
# (bootfs.img: the bytes build.rs writes beside the kernel as system.img).
# cargo names that OUT_DIR even when the kernel is up to date, while the
# system.img beside it comes only when build.rs runs (2026-12-23: the
# second release.sh run at one commit, after the first stopped at
# publishing, found the split kernel fresh and no system.img)
split_build() {
    local img=$1 od
    shift
    od=$(cargo build "$@" --message-format=json-render-diagnostics | python3 -I -c '
import json, sys
out = ""
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if m.get("reason") == "build-script-executed" and "#rustux@" in m.get("package_id", ""):
        out = m["out_dir"]
print(out)') || return 1
    [ -n "$od" ] && [ -s "$od/bootfs.img" ] || { echo "release: no system image in the kernel build's output (${od:-cargo named none})"; return 1; }
    cp "$od/bootfs.img" "$img"
}
kernels() {   # TRIPLE
    local t=$1 k=target/release-kernels/$1 BOOT_DRIVERS
    rm -rf "$k"; mkdir -p "$k"
    boot_drivers "${t%%-*}"
    export RUSTUX_BOOT_DRIVERS=$BOOT_DRIVERS
    # RUSTICA_VERSION: the build's number in /etc/os-release (build.rs)
    RUSTICA_VERSION="$V" split_build "$k/system.img" --release --bin rustux --features "uefi_kernel split_image" --target "$t" || die "the $t kernel (split_image) did not build"
    cp target/"$t"/release/rustux.efi "$k/" || die "no $t split kernel"
    [ "$(stat -c %s "$k/rustux.efi")" -lt $((32 * 1024 * 1024)) ] || die "the $t split kernel still carries its image"
    RUSTICA_VERSION="$V" cargo build --release --bin rustux --features uefi_kernel --target "$t" || die "the $t kernel did not build"
    # (the full build leaves the split build's system.img: not beside a full kernel)
    rm -f target/"$t"/release/system.img
    cp target/"$t"/release/rustux.efi "$k/rustux-full.efi"
    unset RUSTUX_BOOT_DRIVERS
}
# riscv64 (R8): the kernel for the target file, with -Zbuild-std, made a
# UEFI application by elf2efi (rustux.efi beside the ELF), as kernels does
RV_T=riscv64gc-unknown-uefi-elf
RV_BUILD=(--release --target "$PWD/targets/$RV_T.json" -Zbuild-std=core,alloc,compiler_builtins -Zbuild-std-features=compiler-builtins-mem)
kernels_riscv64() {
    local k=target/release-kernels/$RV_T r=target/$RV_T/release BOOT_DRIVERS
    rm -rf "$k"; mkdir -p "$k"
    boot_drivers riscv64
    export RUSTUX_BOOT_DRIVERS=$BOOT_DRIVERS
    RUSTICA_VERSION="$V" RUSTC_BOOTSTRAP=1 split_build "$k/system.img" "${RV_BUILD[@]}" --bin rustux --features "uefi_kernel split_image" || die "the riscv64 kernel (split_image) did not build"
    python3 scripts/elf2efi.py "$r/rustux" "$k/rustux.efi" >/dev/null || die "elf2efi: the riscv64 split kernel"
    [ "$(stat -c %s "$k/rustux.efi")" -lt $((32 * 1024 * 1024)) ] || die "the riscv64 split kernel still carries its image"
    RUSTICA_VERSION="$V" RUSTC_BOOTSTRAP=1 cargo build "${RV_BUILD[@]}" --bin rustux --features uefi_kernel || die "the riscv64 kernel did not build"
    rm -f "$r/system.img"
    python3 scripts/elf2efi.py "$r/rustux" "$k/rustux-full.efi" >/dev/null || die "elf2efi: the riscv64 kernel"
    unset RUSTUX_BOOT_DRIVERS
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
if [ $RV -eq 1 ]; then
    say "Building for riscv64: the programs, rboot and the kernels"
    # (into userspace/build/riscv64: nothing committed changes)
    (cd userspace && ARCH=riscv64 ./build.sh >/dev/null) || die "the riscv64 C programs did not build"
    (cd userspace && ARCH=riscv64 ./build-rust.sh >/dev/null) || die "the riscv64 Rust programs did not build"
    (cd rboot && RUSTC_BOOTSTRAP=1 cargo build "${RV_BUILD[@]}") || die "rboot did not build for riscv64"
    python3 scripts/elf2efi.py rboot/target/$RV_T/release/rboot rboot/target/$RV_T/release/rboot.efi >/dev/null || die "elf2efi: rboot for riscv64"
    kernels_riscv64
fi
# What the packages and the live images take (make-system-packages.sh and
# build-live-image.sh read KERNEL and SYSTEM_IMG)
KX=target/release-kernels/x86_64-unknown-uefi
KA=target/release-kernels/aarch64-unknown-uefi
KR=target/release-kernels/$RV_T

# --- 2b. the sources (0.3.0, make-sources.sh): source/V/ (this commit,
# git archive) and the third-party archive, before any of the build is
# published (the tree was checked clean in 1.: what the builds rewrote
# since is not in the archive, HEAD is)
say "The sources $V"
RX_SOURCES_DIRTY=1 scripts/make-sources.sh "$SOURCES/$V" "$V" "$SOURCES/thirdparty" || die "the sources were not made (above); nothing published"
sources_complete "$V" || die "the sources of $V are not complete (above); nothing published"

# --- 3. the system packages, published as V in the testing channel
say "Publishing the system as $V (testing)"
SYSTEM_KERNEL_AMD64="$KX/rustux.efi" SYSTEM_KERNEL_ARM64="$KA/rustux.efi" SYSTEM_KERNEL_RISCV64="$KR/rustux.efi" \
    scripts/publish-repo.sh --key "$KEY" "${PUB_ARGS[@]}" --sources "$SOURCES" --suite testing --keep "$KEEP_TESTING" --version "$V" $([ $ARM -eq 1 ] && echo --arm64) $([ $RV -eq 1 ] && echo --riscv64) "$REPO_DIR" || die "publishing failed; the previous index is still in place"
# The drivers' repository: its signed indexes made if there are none (the
# image's sources.list.d/drivers.list reads it); driver packages are published
# apart (scripts/publish-drivers.sh --add, docs/DRIVERS.md)
scripts/publish-drivers.sh --key "$KEY" "${PUB_ARGS[@]}" "$DRIVERS_DIR" || die "the drivers repository's indexes were not made (the system is published as $V: run this again with --version $V)"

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
if [ $RV -eq 1 ]; then
    say "Building the riscv64 live image $V (preview)"
    mkdir -p "$TESTING/riscv64"; chmod 755 "$TESTING/riscv64"
    if KERNEL="$KR/rustux.efi" RUSTUX_ARCH=riscv64 RUSTUX_VERSION="$V" PKG_VERSION="$V" OUTPUT_DIR="$TESTING/riscv64" ./build-live-image.sh; then
        RIMG="$TESTING/riscv64/rustica-live-riscv64-$V.img"
        echo "$(sha256sum "$RIMG" | cut -d' ' -f1)  rustica-live-riscv64-$V.img" > "$RIMG.sha256"
        prune "$TESTING/riscv64" "$KEEP_TESTING" - riscv64
    else
        echo "release: the riscv64 image did not build (above); the x86-64 build goes on"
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
        for v in $(ls -d /var/lib/labbuild/sdk/rustica-sdk-*/ 2>/dev/null | sed -n 's|.*/rustica-sdk-\(.*\)/$|\1|p' | rpg_sort | head -n -3); do
            rm -rf "/var/lib/labbuild/sdk/rustica-sdk-$v"
        done
        rm -f /var/lib/labbuild/sdk/rustica-sdk-*.tar.gz.old
        bash /var/lib/labbuild/bin/setup.sh --self-test "$PROD" || echo "release: the builder's self-test failed (above); the release itself is fine"
    else
        echo "release: the SDK was not made (above); the release itself is fine"
    fi
fi

# --- 5. the note (with the boot drivers each image carries: boot_drivers)
boot_list() {   # ARCH: NAME=VERSION,... of target/boot-drivers/ARCH, or -
    local d=target/boot-drivers/$1 out="" n
    for n in $(ls "$d" 2>/dev/null | sort); do
        [ -f "$d/$n/VERSION" ] || continue
        out="${out:+$out,}$n=$(head -n 1 "$d/$n/VERSION")"
    done
    echo "${out:--}"
}
BD="amd64:$(boot_list x86_64)"
[ $ARM -eq 1 ] && BD="$BD arm64:$(boot_list aarch64)"
[ $RV -eq 1 ] && BD="$BD riscv64:$(boot_list riscv64)"
printf '%s  %s  rustux %s  rustica %s  %s  sha256 %s  boot-drivers %s\n' "$V" "$(date -u +%Y-%m-%dT%H:%MZ)" \
    "$(git -C "$PROD" rev-parse --short HEAD)" "$(git -C "$PROD/rustica" rev-parse --short HEAD 2>/dev/null || echo -)" \
    "rustica-live-amd64-$V.img" "$SUM" "$BD" >> "$TESTING/BUILDS.txt"

# --- 6. the old images, then releases.json
prune "$TESTING/amd64" "$KEEP_TESTING" -
index
# (the index keeps this build's sources: 0.2.63's test run found them pruned)
sources_complete "$V" || die "the sources of $V are gone after the index (sources_prune)"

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

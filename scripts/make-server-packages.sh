#!/bin/bash
# The server packages (2026-12-03, the server stack: docs/SERVER.md):
# programs ported to Rustux (userspace/ports), installed into /opt (/bin
# and /usr are the read-only boot image) with their configuration in /etc
# and their services:
#
#   sqlite3   /opt/bin/sqlite3
#   nginx     /opt/bin/nginx, /etc/nginx, the nginx service
#   mariadb   /opt/bin/mariadbd, mariadb, mariadb-dump, /etc/mariadb, the
#             mariadb service (SV3, UX1)
#   php       /opt/bin/php, /opt/bin/php-cgi, /etc/php, the php-cgi service,
#             /etc/nginx/default.d/php.conf
#   jstest    /opt/bin/jstest: SpiderMonkey's checks (W4, 2026-12-07)
#   fonts-cjk /opt/share/fonts/noto-cjk: Chinese, Japanese and Korean fonts
#             for the browser (2026-12-07; no programs)
#   tcc       /opt/bin/tcc, /opt/lib/tcc: TinyCC with the C library and its
#             headers (0.2.62, P3, docs/TCC.md)
#   web-server nginx, php and sqlite3 together (FoxDen step FD8: a bundle,
#             FoxDen > Server; no files of its own)
#
# Each is userspace/server/NAME (RPG/control, its scripts, its files) plus
# its programs from userspace/server/bin (built by
# userspace/ports/build-ports.sh and committed). A package's version is
# its program's, then -N for our changes: a changed package needs a new
# -N, since publish-repo.sh refuses to publish a version twice.
#
#   scripts/make-server-packages.sh OUTDIR [NAME...]   (NAMEs: those alone)
#
# Uses rpg built for this computer ($RPG, else built here with cargo).
set -eu
# A package's modes are what its files have here: the same for every
# builder (root's 022, a development account's 002: 2026-12-18)
umask 022
cd "$(dirname "$0")/.."
OUT=${1:?usage: scripts/make-server-packages.sh OUTDIR [NAME...]}
shift
ONLY=" $* "
S=userspace/server
if [ -z "${RPG:-}" ]; then
    HOSTT=$(rustc -vV | sed -n 's/^host: //p')
    (cd userspace/rust/rpg && cargo build -q --release --target "$HOSTT" --target-dir "$PWD/../../build/rpg-host")
    RPG=$PWD/userspace/build/rpg-host/$HOSTT/release/rpg
fi
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT

# make NAME PROGRAM... : the package NAME_VERSION_x86_64.rpg in OUTDIR
make() {
    local name=$1 d=$T/$1 p v
    shift
    [ "$ONLY" = "  " ] || [[ $ONLY == *" $name "* ]] || return 0
    cp -a "$S/$name" "$d"
    mkdir -p "$d/opt/bin"
    for p in "$@"; do
        install -m 755 "$S/bin/$p" "$d/opt/bin/$p"
    done
    # git keeps no empty folders
    case $name in
        php) mkdir -p "$d/etc/php/conf.d" ;;
        nginx) mkdir -p "$d/etc/nginx/conf.d" "$d/etc/nginx/default.d" ;;
        mariadb) mkdir -p "$d/etc/mariadb/conf.d" ;;
    esac
    # rpg's files are root's: the tree's modes (git keeps 644 and 755)
    find "$d" -type d -exec chmod 755 {} +
    # (files as git has them, 755 or 644: cp -a keeps the checkout's
    # modes, 664 in a checkout made with umask 002)
    find "$d" -type f -perm /111 -exec chmod 755 {} +
    find "$d" -type f ! -perm /111 -exec chmod 644 {} +
    v=$(sed -n 's/^Version: //p' "$d/RPG/control")
    "$RPG" build "$d" -o "$OUT/${name}_${v}_x86_64.rpg" > /dev/null
    echo "  ${name}_${v}_x86_64.rpg"
}

echo "Server packages in $OUT:"
make sqlite3 sqlite3
make nginx nginx
make php php php-cgi
make mariadb mariadbd mariadb mariadb-dump
make web-server
make jstest jstest
make fonts-cjk
make tcc tcc

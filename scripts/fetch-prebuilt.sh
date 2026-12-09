#!/bin/bash
# Programs kept out of git (2026-12-08): the web browser is about 100 MB,
# at GitHub's limit for a file, and every version committed stayed in the
# repository's history for good. userspace/apps/prebuilt names each such
# program with its size and SHA-256; git keeps that line, the program
# itself travels as the app package it belongs to (the apps repository,
# https://rustux.com/download/apps) or with a handoff.
#
#   scripts/fetch-prebuilt.sh [--from DIR] [--check]
#
# For each line of userspace/apps/prebuilt (NAME APP-ID BYTES SHA256) it
# makes sure userspace/apps/bin/NAME is that program:
#  1. already there with that SHA-256: nothing to do;
#  2. --from DIR: DIR/NAME, or DIR/NAME.gz, or DIR/NAME.gz.part00, 01, ...
#     (joined), as a handoff brings a program that is not published yet;
#  3. the app's published package of the version in its RPG/control, from
#     the apps repository on this machine ($RX_APPS, default
#     /var/www/rustux.com/html/download/apps) or else over the web
#     ($RX_APPS_URL, default https://rustux.com/download/apps); the
#     program taken out of it (an .rpg is a gzipped tar).
# Whatever the source, the program is used only if its SHA-256 is the one
# git has: so git still decides what is built, and a package or handoff
# file cannot change it.
# --check: only says whether each program is in place (exit 1 if not).
set -euo pipefail
cd "$(dirname "$0")/.."
FROM="" CHECK=0
while [ $# -gt 0 ]; do
    case $1 in
        --from) FROM=${2:?--from DIR}; shift 2 ;;
        --check) CHECK=1; shift ;;
        *) echo "usage: scripts/fetch-prebuilt.sh [--from DIR] [--check]"; exit 2 ;;
    esac
done
LIST=userspace/apps/prebuilt
APPS_DIR=${RX_APPS:-/var/www/rustux.com/html/download/apps}
APPS_URL=${RX_APPS_URL:-https://rustux.com/download/apps}
die() { echo "fetch-prebuilt: $*" >&2; exit 1; }
sha() { sha256sum "$1" | cut -d' ' -f1; }
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
mkdir -p userspace/apps/bin
FAIL=0
while read -r name id bytes want rest; do
    case $name in ''|'#'*) continue ;; esac
    [ -n "$want" ] || die "$LIST: \"$name\": NAME APP-ID BYTES SHA256"
    dest=userspace/apps/bin/$name
    if [ -f "$dest" ] && [ "$(stat -c %s "$dest")" = "$bytes" ] && [ "$(sha "$dest")" = "$want" ]; then
        echo "fetch-prebuilt: $name: in place"
        continue
    fi
    if [ $CHECK -eq 1 ]; then
        echo "fetch-prebuilt: $name: missing or another build (scripts/fetch-prebuilt.sh gets it)"
        FAIL=1
        continue
    fi
    got=""
    # 2. a handoff's copy
    if [ -n "$FROM" ]; then
        if [ -f "$FROM/$name" ]; then
            cp "$FROM/$name" "$T/p"; got="$FROM/$name"
        elif [ -f "$FROM/$name.gz" ] || ls "$FROM/$name.gz.part"* >/dev/null 2>&1; then
            if [ -f "$FROM/$name.gz" ]; then gzip -dc "$FROM/$name.gz" > "$T/p"
            else cat "$FROM/$name.gz.part"* | gzip -dc > "$T/p"; fi || true
            got="$FROM/$name.gz"
        fi
        if [ -n "$got" ] && [ "$(sha "$T/p")" != "$want" ]; then
            echo "fetch-prebuilt: $got is not the $name git names (SHA-256 differs): not used"
            got=""
        fi
    fi
    # 3. the published package
    if [ -z "$got" ]; then
        ctl=userspace/apps/$id/RPG/control
        [ -f "$ctl" ] || die "$name: no $ctl"
        v=$(sed -n 's/^Version: *//p' "$ctl"); a=$(sed -n 's/^Architecture: *//p' "$ctl")
        exe=$(sed -n 's/^Exec: *//p' "userspace/apps/$id/manifest" | awk '{ print $1 }')
        rel=pool/${id:0:1}/$id/${id}_${v}_${a}.rpg
        if [ -f "$APPS_DIR/$rel" ]; then
            cp "$APPS_DIR/$rel" "$T/pkg"; src=$APPS_DIR/$rel
        else
            src=$APPS_URL/$rel
            echo "fetch-prebuilt: $name: downloading $src"
            curl -fsSL "$src" -o "$T/pkg" || { echo "fetch-prebuilt: $name: $id $v is not published at $APPS_URL (nor in $APPS_DIR); a handoff brings it: --from DIR"; FAIL=1; continue; }
        fi
        tar -xzOf "$T/pkg" "data/apps/$id/$exe" > "$T/p" 2>/dev/null || { echo "fetch-prebuilt: $src has no data/apps/$id/$exe"; FAIL=1; continue; }
        if [ "$(sha "$T/p")" != "$want" ]; then
            echo "fetch-prebuilt: $src holds another build of $name than git names (SHA-256 differs): not used"
            echo "  (a new build of $id must raise its Version, and a handoff brings it: --from DIR)"
            FAIL=1; continue
        fi
        got=$src
    fi
    install -m 755 "$T/p" "$dest"
    echo "fetch-prebuilt: $name: from $got ($bytes bytes, SHA-256 checked)"
done < "$LIST"
exit $FAIL

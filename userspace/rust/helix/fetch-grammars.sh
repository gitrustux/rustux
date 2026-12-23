#!/bin/bash
# Fetch the tree-sitter grammars that hx links in (grammars.list: GitHub's
# tarball of each commit, checked against its sha256) into
# userspace/build/helix-grammars/OWNER_REPO-COMMIT/, once. build-rust.sh
# runs it before building Helix (rustux-build); rustica-grammars/build.rs
# compiles from there.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out=${HELIX_GRAMMARS_DIR:-$here/../../build/helix-grammars}
mkdir -p "$out"
grep -v '^\s*\(#\|$\)' "$here/grammars.list" | while read -r name repo rev sub sum; do
    dir="$out/${repo//\//_}-$rev"
    [ -f "$dir/.done" ] && continue
    tgz="$out/${repo//\//_}-$rev.tar.gz"
    if [ ! -f "$tgz" ] || ! echo "$sum  $tgz" | sha256sum -c --quiet - 2>/dev/null; then
        echo "fetch-grammars: $name ($repo $rev)"
        curl -sSfL --retry 3 -o "$tgz.part" "https://codeload.github.com/$repo/tar.gz/$rev"
        mv "$tgz.part" "$tgz"
    fi
    if ! echo "$sum  $tgz" | sha256sum -c --quiet - 2>/dev/null; then
        echo "fetch-grammars: $tgz is not the expected file (sha256 $sum)" >&2
        exit 1
    fi
    rm -rf "$dir.tmp" && mkdir "$dir.tmp"
    # Only what the parsers are built from: their C, headers and licence
    tar -xzf "$tgz" -C "$dir.tmp" --strip-components=1
    find "$dir.tmp" -type f ! \( -name '*.c' -o -name '*.h' -o -name '*.cc' -o -name 'LICENSE*' \) -delete
    find "$dir.tmp" -depth -type d \( -name test -o -name bindings -o -name examples \) -exec rm -rf {} +
    touch "$dir.tmp/.done"
    rm -rf "$dir" && mv "$dir.tmp" "$dir"
done

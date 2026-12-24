#!/bin/bash
# The publishing test (package step E5, docs/RELEASES.md), on this computer
# only: scripts/publish-repo.sh into a web root of its own, with a test key.
#   - a key inside the web root, and a key that is not the trusted one,
#     are refused, nothing published;
#   - 0.1.1 published; a client (rpg --root, only the public key) reads it
#     and installs the system from it; publishing 0.1.1 again does nothing;
#   - a pool file left by a run that failed (never in the index) does not
#     block the next one;
#   - 0.1.2-0.1.4 published: three versions kept, 0.1.1's files gone; the
#     client's rpg upgrade brings 0.1.4 (and keeps two images); the server
#     packages (make-server-packages.sh) published with each and kept;
#   - channels: 0.1.5 to testing only, promoted to stable (nothing built),
#     files of versions no suite lists removed;
#   - the stable suite under both names (2026-12-20): blackfox and redfox
#     signed alike, a client on either; an empty dists/blackfox (as made
#     on the server before the first publish into it) gets redfox's
#     versions with the next promotion;
#   - a package changed on the server is refused by the client;
#   - --sources (0.3.0): an old server package version (sqlite3 0.0.1-1,
#     published before) whose sources no build lists leaves the index and
#     the pool; the versions a build's PACKAGES.txt lists stay;
#   - the apps repository (FoxDen step FD3, scripts/publish-apps.sh): its
#     own key (the archive key refused), a client installs and upgrades an
#     app from it, two versions of each app kept, a published version
#     never changes; each app's sources published beside it (0.3.0), gone
#     with its version, and a version without them left out;
#   - an outside developer's app (2026-12-24): published with --add and
#     its sources, kept by later runs without --add; published without
#     its sources it stops the run (nothing changed); --drop ID=VERSION
#     and --drop ID take it out with its sources; a --drop naming nothing
#     published, or one of the project's own apps, is refused.
# Needs openssl, cargo, the kernel and rboot built.
set -u
cd "$(dirname "$0")/.."
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
fail=0
ok() { echo "  ok   $1"; }
bad() { echo "  FAIL $1"; fail=1; }
check() { if eval "$1"; then ok "$2"; else bad "$2"; fi; }
HOSTT=$(rustc -vV | sed -n 's/^host: //p')
(cd userspace/rust/rpg && cargo build -q --release --target "$HOSTT" --target-dir "$PWD/../../build/rpg-host") || { echo "rpg did not build"; exit 2; }
export RPG=$PWD/userspace/build/rpg-host/$HOSTT/release/rpg
export PATH=$(dirname "$RPG"):$PATH
openssl genpkey -algorithm ed25519 -out "$W/test.key" 2>/dev/null; chmod 600 "$W/test.key"
openssl genpkey -algorithm ed25519 -out "$W/other.key" 2>/dev/null
echo "rpg-ed25519 $(openssl pkey -in "$W/test.key" -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n') rpg-test" > "$W/archive-key"
R=$W/www/html/download/rustica
mkdir -p "$W/www/html/keys"; cp "$W/test.key" "$W/www/html/keys/"
cp "$W/archive-key" "$W/test.pub"
# The counts: the system's 5 packages a version, the server's (as many as
# make-server-packages.sh makes, all kept), the apps in userspace/apps
scripts/make-server-packages.sh "$W/srv" > /dev/null || { echo "make-server-packages.sh failed"; exit 2; }
SRV=$(ls "$W"/srv/*.rpg | wc -l)
P1=$((5 + SRV)) P3=$((15 + SRV))
NA=$(ls -d userspace/apps/*.*/ | wc -l)   # (org.rustica and com.guacable.app, a web app)
# (the public key's file name need not end in .pub)
pub() { scripts/publish-repo.sh --key "$1" --pub "$W/archive-key" --version "$2" "$R" > "$W/out" 2>&1; }

pub "$W/www/html/keys/test.key" 0.1.1; check 'grep -q "inside the web root" "$W/out" && [ ! -d "$R/dists" ]' "a key inside the web root is refused"
pub "$W/other.key" 0.1.1; check 'grep -q "is not the archive key" "$W/out" && [ ! -d "$R/dists" ]' "a key that is not the trusted one is refused"
pub "$W/test.key" 0.1.1; check 'grep -q "0.1.1 published in .*: $P1 packages, versions 0.1.1$" "$W/out"' "0.1.1 published (with the server packages)"; cat "$W/out" | grep -v '^publish-repo: 0.1.1 published' | head -5
# A client with only the public key, the server edition from the repository
C=$W/client
mkdir -p "$C/etc/rpg/keys" "$C/etc/rustica" "$C/boot/efi"
cp "$W/test.pub" "$C/etc/rpg/keys/"
echo "file://$R  redfox  main" > "$C/etc/rpg/sources.list"
echo "options root=UUID=test quiet" > "$C/etc/rustica/boot.conf"
rpg --root "$C" update > "$W/out" 2>&1; check 'grep -q "redfox: $P1 packages" "$W/out"' "the client reads the signed index (the system's 5 and the server's)"
CB=$W/client-blackfox
mkdir -p "$CB/etc/rpg/keys"; cp "$W/test.pub" "$CB/etc/rpg/keys/"
echo "file://$R  blackfox  main" > "$CB/etc/rpg/sources.list"
rpg --root "$CB" update > "$W/out" 2>&1; check 'grep -q "blackfox: $P1 packages" "$W/out" && diff <(grep -v "^Suite:" "$R/dists/redfox/Release" | grep -v "^Date:") <(grep -v "^Suite:" "$R/dists/blackfox/Release" | grep -v "^Date:") > /dev/null' "the stable suite as blackfox too: the same indexes, signed for its name"
rpg --root "$C" install -y rustica-server > "$W/out" 2>&1; check 'rpg --root "$C" list --installed 2>/dev/null | grep -q "rustica-system-0.1.1 "' "the client installs the system from it"
pub "$W/test.key" 0.1.1; check 'grep -q "published in blackfox,redfox already" "$W/out"' "publishing 0.1.1 again does nothing"
stray="$R/pool/main/r/rboot/rboot_0.1.2_x86_64.rpg"; echo "left by a run that failed" > "$stray"
pub "$W/test.key" 0.1.2; check 'grep -q "0.1.2 published" "$W/out" && ! grep -q "left by a run" "$stray"' "a file a failed run left in the pool does not block publishing"; grep -v "0.1.2 published" "$W/out" | head -3
for v in 0.1.3 0.1.4; do pub "$W/test.key" $v || cat "$W/out"; done
check 'grep -q "0.1.4 published in .*: $P3 packages, versions 0.1.2,0.1.3,0.1.4; 5 package files of older versions removed" "$W/out"' "three versions kept, 0.1.1's files gone (the server packages kept)"; tail -1 "$W/out"
check '[ -z "$(find "$R/pool" -name "*_0.1.1_*")" ] && [ ! -e "$R/.staging" ] && [ ! -e "$R/dists.old" ]' "nothing left behind (0.1.1's files, the staging folder)"
rpg --root "$C" update > "$W/out" 2>&1; check 'grep -q "redfox: $P3 packages" "$W/out"' "the client sees the three versions and the server packages"
rpg --root "$C" upgrade -y > "$W/out" 2>&1; check 'grep -q "rustica-system: 0.1.1 -> 0.1.4" "$W/out" && rpg --root "$C" list --installed 2>/dev/null | grep -q "rustica-system-0.1.4 "' "rpg upgrade brings 0.1.4"
check 'grep -q "two system images are kept" "$W/out" || [ "$(rpg --root "$C" list --installed | grep -c "^rustica-system-")" -le 2 ]' "the client keeps two images"
# Channels (2026-12-05): a testing build stays out of the stable suite
# until promoted; a promotion builds nothing; files go when no suite lists them
pubs() { scripts/publish-repo.sh --key "$W/test.key" --pub "$W/archive-key" "$@" "$R" > "$W/out" 2>&1; }
pubs --suite testing --keep 5 --version 0.1.5; check 'grep -q "0.1.5 published in .* (testing): $P1 packages, versions 0.1.5$" "$W/out"' "channels: 0.1.5 published to testing only"; tail -1 "$W/out"
rpg --root "$C" update > "$W/out" 2>&1; check 'grep -q "redfox: $P3 packages" "$W/out" && [ -n "$(find "$R/pool" -name "*_0.1.2_*")" ]' "channels: the stable suite unchanged (0.1.2-0.1.4 still listed)"
CT=$W/client-testing
mkdir -p "$CT/etc/rpg/keys"; cp "$W/test.pub" "$CT/etc/rpg/keys/"
echo "file://$R  testing  main" > "$CT/etc/rpg/sources.list"
rpg --root "$CT" update > "$W/out" 2>&1; check 'grep -q "testing: $P1 packages" "$W/out" && rpg --root "$CT" search rustica-system 2>/dev/null | grep -q "0.1.5"' "channels: a testing client sees 0.1.5"
pubs --suite stable --promote --version 0.1.9; check 'grep -q "not in the pool" "$W/out"' "channels: promoting a version never published to testing is refused"
# (blackfox as on the server before its first publish: an empty folder)
rm -rf "$R/dists/blackfox"; mkdir "$R/dists/blackfox"
pubs --suite stable --promote --version 0.1.5; check 'grep -q "0.1.5 published in .* (blackfox,redfox): $P3 packages, versions 0.1.3,0.1.4,0.1.5; 5 package files" "$W/out" && [ -z "$(find "$R/pool" -name "*_0.1.2_*")" ]' "channels: 0.1.5 promoted to stable (both its suites), 0.1.2's files gone (no suite lists it)"; tail -1 "$W/out"
rpg --root "$CB" update > "$W/out" 2>&1; check 'grep -q "blackfox: $P3 packages" "$W/out"' "the empty blackfox got redfox's versions with the promotion (0.1.3-0.1.5)"
rpg --root "$C" update > /dev/null 2>&1; rpg --root "$C" upgrade -y > "$W/out" 2>&1; check 'grep -q "rustica-system: 0.1.4 -> 0.1.5" "$W/out"' "channels: the stable client's rpg upgrade brings the promoted 0.1.5"
rpg --root "$CT" update > "$W/out" 2>&1; check 'grep -q "testing: $P1 packages" "$W/out"' "channels: the testing suite unchanged by the promotion"
# A package changed on the server after signing
f=$(find "$R/pool" -name 'rboot_0.1.5_*.rpg'); printf 'x' >> "$f"
rm -rf "$C/var/cache/rpg"
rpg --root "$C" download rboot > "$W/out" 2>&1; check 'grep -qi "differs\|refused\|SHA-256" "$W/out"' "a package changed on the server is refused"

# --sources (0.3.0): server package versions without published sources
# leave the index, then the pool. An old sqlite3 published as before:
O=$W/old-srv
mkdir -p "$O/RPG" "$O/opt/share/doc/sqlite3"
echo old > "$O/opt/share/doc/sqlite3/README"
printf 'Package: sqlite3\nVersion: 0.0.1-1\nArchitecture: x86_64\nSection: server\nMaintainer: The Rustux Authors\nDescription: an old version\n' > "$O/RPG/control"
rpg build "$O" -o "$W/sqlite3_0.0.1-1_x86_64.rpg" > /dev/null || echo "rpg build failed for the old sqlite3"
orel=$(rpg pool-path "$W/sqlite3_0.0.1-1_x86_64.rpg")
mkdir -p "$R/$(dirname "$orel")"; install -m 644 "$W/sqlite3_0.0.1-1_x86_64.rpg" "$R/$orel"
pubs --suite testing --keep 5 --version 0.1.6
check 'zcat "$R"/dists/testing/main/x86_64/Packages.gz | grep -q "sqlite3_0.0.1-1_x86_64.rpg"' "without --sources every server version is kept (the old sqlite3 indexed)"
mkdir -p "$W/src/0.1.7"
for c in userspace/server/*/RPG/control; do awk '/^Package: /{p=$2} /^Version: /{v=$2} END{print p, v}' "$c"; done > "$W/src/0.1.7/PACKAGES.txt"
pubs --suite testing --keep 5 --sources "$W/src" --version 0.1.7
check 'grep -q "1 server package versions without published sources left out of the index" "$W/out" && ! zcat "$R"/dists/testing/main/x86_64/Packages.gz | grep -q "sqlite3_0.0.1-1" && [ ! -e "$R/$orel" ] && [ -n "$(find "$R/pool" -name "sqlite3_$(sed -n "s/^Version: //p" userspace/server/sqlite3/RPG/control)_*")" ]' "--sources: the old sqlite3 (no sources) left the index and the pool, the current one stays"; tail -1 "$W/out"

# The apps repository (FoxDen step FD3): scripts/publish-apps.sh with an
# apps key of its own, from a copy of userspace/apps (versions raised there)
openssl genpkey -algorithm ed25519 -out "$W/apps.key" 2>/dev/null; chmod 600 "$W/apps.key"
echo "rpg-ed25519 $(openssl pkey -in "$W/apps.key" -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n') apps-test" > "$W/apps-key"
A=$W/www/html/download/apps
cp -r userspace/apps "$W/apps-src"
export APPS_SRC=$W/apps-src
# (RX_SOURCES_TEST: no third-party archive here; the tree as it is)
apub() { RX_SOURCES_TEST=1 RX_SOURCES_DIRTY=1 scripts/publish-apps.sh --key "$1" "${@:2}" --pub "$W/apps-key" "$A" > "$W/out" 2>&1; }
cp "$W/apps.key" "$W/www/html/keys/apps.key"
apub "$W/www/html/keys/apps.key"; check 'grep -q "inside the web root" "$W/out" && [ ! -d "$A/platform" ]' "apps: a key inside the web root is refused"
apub "$W/test.key"; check 'grep -q "is not the apps key" "$W/out" && [ ! -d "$A/platform" ]' "apps: the archive key is refused for apps"
apub "$W/apps.key"; check 'grep -q "published in .*: $NA packages ($NA new)" "$W/out" && [ -f "$A/media/org.rustica.calculator/icon.png" ]' "apps: published ($NA apps, their icons)"; tail -1 "$W/out"
CA=$W/apps-client
mkdir -p "$CA/etc/rpg/keys/apps"
cp "$W/apps-key" "$CA/etc/rpg/keys/apps/apps.pub"
echo "apps file://$A  platform 1" > "$CA/etc/rpg/sources.list"
rpg --root "$CA" update > "$W/out" 2>&1; check 'grep -q "platform 1: $NA apps" "$W/out"' "apps: a client reads the signed apps index"
rpg --root "$CA" install -y org.rustica.calculator > "$W/out" 2>&1; check 'grep -q "asks for: nothing" "$W/out" && [ -x "$CA/apps/org.rustica.calculator/bin/calculator" ]' "apps: the client installs the Calculator from it"
CS=$A/source/org.rustica.calculator/$(sed -n 's/^Version: *//p' userspace/apps/org.rustica.calculator/RPG/control)
TREE=$(grep -o 'rustux-[0-9a-f]*-src\.tar\.gz' "$CS/README.txt" 2>/dev/null | head -1)
check '[ -n "$TREE" ] && [ -f "$A/source/$TREE" ] && (cd "$CS" && sha256sum --quiet -c SHA256SUMS) && [ "$(ls -d "$A"/source/*/*/ | wc -l)" = "$NA" ]' "apps: each app's sources (source/ID/VERSION: README, the tree it was built from)"
apub "$W/apps.key"; check 'grep -q "published already" "$W/out"' "apps: publishing again does nothing"
V0=$(sed -n 's/^Version: *//p' userspace/apps/org.rustica.calculator/RPG/control)
sed -i 's/^Version: .*/Version: 9.0.1/' "$W/apps-src/org.rustica.calculator/RPG/control"
apub "$W/apps.key"; check 'grep -q "$((NA + 1)) packages (1 new)" "$W/out"' "apps: a new version of one app is added"
sed -i 's/^Version: .*/Version: 9.0.2/' "$W/apps-src/org.rustica.calculator/RPG/control"
apub "$W/apps.key"; check 'grep -q "$((NA + 1)) packages (1 new).*1 files of older or dropped versions removed" "$W/out" && [ -z "$(find "$A/pool" -name "*calculator_${V0}_*")" ]' "apps: two versions of each app kept, the oldest gone"; tail -1 "$W/out"
check '[ ! -e "$CS" ] && [ -d "$A/source/org.rustica.calculator/9.0.2" ]' "apps: the oldest version's sources gone with it"
rpg --root "$CA" update > /dev/null 2>&1; rpg --root "$CA" upgrade -y > "$W/out" 2>&1; check 'grep -q "org.rustica.calculator $V0 -> 9.0.2" "$W/out"' "apps: the client's rpg upgrade brings the new version"
# A version published without sources (before 0.3.0) is left out: 9.0.2's
# taken away, 9.0.3 published: 9.0.3 and 9.0.1 kept
rm -rf "$A/source/org.rustica.calculator/9.0.2"
sed -i 's/^Version: .*/Version: 9.0.3/' "$W/apps-src/org.rustica.calculator/RPG/control"
apub "$W/apps.key"; check 'grep -q "org.rustica.calculator 9.0.2 has no sources: left out" "$W/out" && [ -z "$(find "$A/pool" -name "*calculator_9.0.2_*")" ] && [ -n "$(find "$A/pool" -name "*calculator_9.0.1_*")" ] && [ -n "$(find "$A/pool" -name "*calculator_9.0.3_*")" ]' "apps: a version without its sources is left out (9.0.3 and 9.0.1 kept)"; tail -1 "$W/out"
# An outside developer's app: the Calculator under another ID, its
# sources beside it as fetch-outside-apps.sh leaves them
OS=$W/outside-src OX=io.example.calc
mkdir -p "$OS"
cp -r userspace/apps/org.rustica.calculator "$OS/$OX"
ln -s "$PWD/userspace/apps/bin" "$OS/bin"
sed -i "s/^Id: .*/Id: $OX/" "$OS/$OX/manifest"
outside() { # VERSION: the package and its sources into $W/add-VERSION
    sed -i "s/^Package: .*/Package: $OX/; s/^Version: .*/Version: $1/" "$OS/$OX/RPG/control"
    mkdir -p "$W/add-$1"
    APPS_SRC=$OS scripts/build-apps.sh "$W/add-$1" "$OX" > /dev/null
    tar -czf "$W/add-$1/${OX}_$1-src.tar.gz" -C "$OS" "$OX"
}
ox_pool() { find "$A/pool" -name "${OX}_$1_*" | grep -q .; }
outside 1.0.0
apub "$W/apps.key" --add "$W/add-1.0.0"; check 'grep -q "$OX 1.0.0" "$W/out" && ox_pool 1.0.0 && [ -f "$A/source/$OX/1.0.0/$OX-1.0.0-src.tar.gz" ]' "apps: an outside app published with --add, its sources beside it"; tail -1 "$W/out"
sed -i 's/^Version: .*/Version: 9.0.4/' "$W/apps-src/org.rustica.calculator/RPG/control"
apub "$W/apps.key"; check 'grep -q "1 new" "$W/out" && ox_pool 1.0.0 && find "$A/platform/1" -name Apps.gz -exec zcat {} + | grep -q "^Filename: .*/${OX}_"' "apps: the outside app kept by a run without --add or --outside"
mv "$A/source/$OX" "$W/ox-source"
sed -i 's/^Version: .*/Version: 9.0.5/' "$W/apps-src/org.rustica.calculator/RPG/control"
cp "$A/platform/1/Release" "$W/release-before"
apub "$W/apps.key"; check 'grep -q "outside apps published without their sources: $OX 1.0.0" "$W/out" && ox_pool 1.0.0 && cmp -s "$A/platform/1/Release" "$W/release-before" && [ -z "$(find "$A/pool" -name "*calculator_9.0.5_*")" ]' "apps: an outside app without its sources stops the run, nothing changed"
mv "$W/ox-source" "$A/source/$OX"
apub "$W/apps.key" --drop io.example.nothing; check 'grep -q "drop io.example.nothing: no such app" "$W/out" && cmp -s "$A/platform/1/Release" "$W/release-before"' "apps: a --drop naming nothing published is refused"
apub "$W/apps.key" --drop org.rustica.calculator; check 'grep -q "the project.s own app" "$W/out" && cmp -s "$A/platform/1/Release" "$W/release-before"' "apps: --drop of the project's own app is refused"
outside 1.0.1
apub "$W/apps.key" --add "$W/add-1.0.1"; check 'ox_pool 1.0.0 && ox_pool 1.0.1' "apps: the outside app's next version added"
apub "$W/apps.key" --drop "$OX=1.0.0"; check 'grep -q "$OX 1.0.0 dropped" "$W/out" && ! ox_pool 1.0.0 && ox_pool 1.0.1 && [ ! -e "$A/source/$OX/1.0.0" ] && [ -d "$A/source/$OX/1.0.1" ]' "apps: --drop ID=VERSION takes that version out, its sources too"; tail -1 "$W/out"
apub "$W/apps.key" --drop "$OX"; check '! ox_pool 1.0.1 && [ ! -e "$A/source/$OX" ] && ! find "$A/platform/1" -name Apps.gz -exec zcat {} + | grep -q "^Filename: .*/${OX}_"' "apps: --drop ID takes the app out of the index, the pool and the sources"
# An app this tree builds outside the project's namespaces (Guacable): an
# older version without sources is the project's, left out, not a stop
GV=$(sed -n 's/^Version: *//p' "$W/apps-src/com.guacable.app/RPG/control")
sed -i 's/^Version: .*/Version: 9.9.9-1/' "$W/apps-src/com.guacable.app/RPG/control"
apub "$W/apps.key"; rm -rf "$A/source/com.guacable.app/$GV"
sed -i 's/^Version: .*/Version: 9.9.9-2/' "$W/apps-src/com.guacable.app/RPG/control"
apub "$W/apps.key"; check 'grep -q "com.guacable.app $GV has no sources: left out" "$W/out" && ! grep -q "outside apps published without" "$W/out" && [ -z "$(find "$A/pool" -name "com.guacable.app_${GV}_*")" ]' "apps: an app this tree builds (another namespace) without sources is left out, not a stop"; tail -1 "$W/out"
sed -i 's/^Summary: .*/Summary: changed after publishing/' "$W/apps-src/org.rustica.calculator/manifest"
apub "$W/apps.key"; check 'grep -q "never published twice" "$W/out"' "apps: a published version with other contents is refused"
check '[ ! -e "$A/.staging" ] && [ ! -e "$A/platform.old" ]' "apps: nothing left behind"
[ $fail -eq 0 ] && echo "run-publish-test: all checks passed" || echo "run-publish-test: some checks failed"
exit $fail

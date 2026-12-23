#!/bin/bash
# The drivers repository's publishing (FoxLabs AI9, docs/DRIVERS.md
# "Driver packages", docs/TESTS.md), on this computer with a throwaway key:
#   - fetch-drivers.sh: a sample checkout (a driver built by build.sh for
#     three architectures, one for x86_64 alone, the hwdb) into packages
#   - publish-drivers.sh with nothing: empty signed indexes for testing and
#     blackfox (a client's rpg update reads them); again: nothing to do
#   - --add: into testing only; a client installs from it; the same
#     version with other contents refused; a package that is not a driver
#     refused
#   - --promote NAME=VERSION: into blackfox; one not in testing refused
#   - --keep: the oldest version leaves testing and the pool
#   - boot-drivers.sh: the "Boot: yes" package's newest version in a
#     suite, per architecture, unpacked for the image (its programs at
#     /boot/drivers/NAME, VERSION; rpg's version order); another key, a changed package file,
#     a repository with no indexes
# Exit status 0 if all is well.
set -u
cd "$(dirname "$0")/.."
HOSTT=$(rustc -vV | sed -n 's/^host: //p')
(cd userspace/rust/rpg && cargo build -q --target "$HOSTT" --target-dir "$PWD/../../build/rpg-host") || exit 2
export RPG=$PWD/userspace/build/rpg-host/$HOSTT/debug/rpg
W=$(mktemp -d)
trap '[ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
fails=0
check() {
    if eval "$1"; then echo "  ok   $2"; else echo "  FAIL $2"; fails=$((fails + 1)); sed 's/^/    saw: /' "$W/out" | tail -8; fi
}
# The throwaway key
(umask 077; openssl genpkey -algorithm ed25519 -out "$W/test.key")
echo "rpg-ed25519 $(openssl pkey -in "$W/test.key" -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n') test" > "$W/test.pub"
# A sample checkout
S=$W/drivers
sample() {  # sample VERSION
    rm -rf "$S"; mkdir -p "$S/drivers/test-edu/RPG" "$S/drivers/test-edu/files" "$S/drivers/only-x86/RPG" "$S/hwdb"
    printf 'Package: test-edu\nVersion: %s\nArchitecture: any\nKind: driver\nBoot: yes\nSection: drivers\nMaintainer: The Rustux Authors\nDescription: the edu test device\n' "$1" > "$S/drivers/test-edu/RPG/control"
    echo "1234:11e8 /drivers/test-edu/edu override" > "$S/drivers/test-edu/drivers.conf"
    echo "notes $1" > "$S/drivers/test-edu/files/README"
    printf 'printf "#!/bin/shell\\\\necho edu for %%s\\\\n" "$ARCH" > "$DEST/edu"\n' > "$S/drivers/test-edu/build.sh"
    printf 'Package: only-x86\nVersion: 1.0\nArchitecture: x86_64\nKind: driver\nMaintainer: The Rustux Authors\nDescription: x86-64 only\n' > "$S/drivers/only-x86/RPG/control"
    mkdir -p "$S/drivers/only-x86/files"; printf '#!/bin/shell\ntrue\n' > "$S/drivers/only-x86/files/drv"
    echo "1234:0001 /drivers/only-x86/drv" > "$S/drivers/only-x86/drivers.conf"
    printf '1234:11e8\tfull\tQEMU edu\n' > "$S/hwdb/rustica.tsv"; echo 2026.12.22 > "$S/hwdb/VERSION"
}
sample 1.0
scripts/fetch-drivers.sh --arch x86_64 --arch aarch64 --arch riscv64 "$S" "$W/out1" > "$W/out" 2>&1
check 'grep -q "5 packages" "$W/out" && ls "$W/out1" | grep -q "test-edu_1.0_riscv64.rpg" && ls "$W/out1" | grep -q "only-x86_1.0_x86_64.rpg" && ! ls "$W/out1" | grep -q "only-x86_1.0_aarch64"' 'fetch-drivers: each architecture of an "any" one, one of an x86_64 one, the hwdb'
"$RPG" info "$W/out1/test-edu_1.0_aarch64.rpg" > "$W/out" 2>&1
check 'grep -q "Architecture: aarch64" "$W/out" && grep -q "/drivers/test-edu/edu" "$W/out"' 'its program built by build.sh'
R=$W/html/download/drivers
P=(--key "$W/test.key" --pub "$W/test.pub")
scripts/publish-drivers.sh "${P[@]}" "$R" > "$W/out" 2>&1
check '[ -f "$R/dists/testing/Release.sig" ] && [ -f "$R/dists/blackfox/Release.sig" ] && [ -f "$R/dists/blackfox/main/riscv64/Packages.gz" ]' 'nothing given: empty signed indexes, both suites, every architecture'
scripts/publish-drivers.sh "${P[@]}" "$R" > "$W/out" 2>&1
check 'grep -q "nothing to do" "$W/out"' 'again: nothing to do'
C=$W/client
mkdir -p "$C/etc/rpg/keys"; cp "$W/test.pub" "$C/etc/rpg/keys/archive.pub"
echo "file://$R  blackfox  main" > "$C/etc/rpg/sources.list"
"$RPG" --root "$C" update > "$W/out" 2>&1
check '[ $? = 0 ] || grep -q "0 packages" "$W/out"' 'a client reads the empty stable suite'
scripts/publish-drivers.sh "${P[@]}" --add "$W/out1" "$R" > "$W/out" 2>&1
check 'grep -q "testing 5" "$W/out" && grep -q "blackfox 0" "$W/out"' '--add: five package files into testing, none into blackfox'
echo "file://$R  testing  main" > "$C/etc/rpg/sources.list"
"$RPG" --root "$C" update > "$W/out" 2>&1 && "$RPG" --root "$C" list --kind driver --available > "$W/out" 2>&1
check 'grep -q "Package: test-edu" "$W/out" && grep -q "Package: hwdb" "$W/out"' 'a client on testing lists them (rpg list --kind driver --available)'
"$RPG" --root "$C" install -y test-edu > "$W/out" 2>&1
check 'grep -q "test-edu 1.0: installed" "$W/out" && grep -q "edu for $(uname -m)" "$C/drivers/test-edu/edu"' 'and installs one (its architecture'"'"'s)'
# the same version with other contents
cp -r "$W/out1" "$W/bad"; sample 1.0; echo changed >> "$S/drivers/test-edu/files/README"
scripts/fetch-drivers.sh "$S" "$W/bad" > /dev/null 2>&1
scripts/publish-drivers.sh "${P[@]}" --add "$W/bad" "$R" > "$W/out" 2>&1
check 'grep -q "never published twice" "$W/out"' 'the same version with other contents: refused'
mkdir -p "$W/sys/RPG" "$W/sys/opt/x" "$W/notdrv"; echo x > "$W/sys/opt/x/x"
printf 'Package: some-tool\nVersion: 1\nArchitecture: all\nKind: system\nMaintainer: t\nDescription: t\n' > "$W/sys/RPG/control"
(cd "$W/notdrv" && "$RPG" build "$W/sys" > /dev/null)
scripts/publish-drivers.sh "${P[@]}" --add "$W/notdrv" "$R" > "$W/out" 2>&1
check 'grep -q "not driver: nothing published" "$W/out"' 'a package that is not a driver: refused'
scripts/publish-drivers.sh "${P[@]}" --promote test-edu=9.9 "$R" > "$W/out" 2>&1
check 'grep -q "not in the testing suite" "$W/out"' '--promote of a version not in testing: refused'
scripts/publish-drivers.sh "${P[@]}" --promote test-edu=1.0 "$R" > "$W/out" 2>&1
check 'grep -q "blackfox 3" "$W/out"' '--promote test-edu=1.0: its three architectures into blackfox'
# newer versions: --keep 2 drops 1.0 from testing (blackfox still lists it)
for v in 1.1 1.2; do
    sample $v; rm -rf "$W/o$v"
    scripts/fetch-drivers.sh --arch x86_64 "$S" "$W/o$v" > /dev/null 2>&1; rm -f "$W/o$v"/hwdb_* "$W/o$v"/only-x86_*
    scripts/publish-drivers.sh "${P[@]}" --keep 2 --add "$W/o$v" "$R" > "$W/out" 2>&1
done
zcat "$R/dists/testing/main/x86_64/Packages.gz" > "$W/idx"
check '! grep -q "test-edu_1.0_x86_64" "$W/idx" && grep -q "test-edu_1.2_x86_64" "$W/idx" && grep -q "test-edu_1.1_x86_64" "$W/idx"' '--keep 2: testing lists 1.1 and 1.2 of test-edu'
check '[ -n "$(find "$R/pool" -name "test-edu_1.0_x86_64.rpg")" ]' 'the pool keeps 1.0 (blackfox lists it)'
"$RPG" --root "$C" update > /dev/null 2>&1; "$RPG" --root "$C" upgrade -y > "$W/out" 2>&1
check 'grep -q "test-edu: 1.0 -> 1.2" "$W/out" && [ -f "$C/var/lib/rpg/drivers/test-edu/previous.rpg" ]' 'the client upgrades to 1.2, 1.0 kept for a rollback'
"$RPG" --root "$C" rollback test-edu > "$W/out" 2>&1
check 'grep -q "back from 1.2 to 1.0" "$W/out"' 'rpg rollback: 1.0'
# boot-drivers.sh: what the image carries
B=$W/boot
scripts/boot-drivers.sh --pub "$W/test.pub" --arch x86_64 "$R" "$B" > "$W/out" 2>&1
check 'grep -q "1 boot drivers" "$W/out" && [ "$(cat "$B/test-edu/VERSION")" = 1.2 ] && grep -q "notes 1.2" "$B/test-edu/README" && grep -q "edu for x86_64" "$B/test-edu/edu" && [ ! -e "$B/only-x86" ]' 'boot-drivers: the Boot: yes package, its newest version in testing (1.2), not the others'
check 'grep -qx "1234:11e8 /boot/drivers/test-edu/edu override" "$B/test-edu/drivers.conf" && [ "$(cat "$C/drivers/test-edu/VERSION")" = 1.0 ]' 'its drivers.conf names /boot/drivers/test-edu/edu; an installed package has VERSION too'
scripts/boot-drivers.sh --pub "$W/test.pub" --arch riscv64 "$R" "$B" > "$W/out" 2>&1
check '[ "$(cat "$B/test-edu/VERSION")" = 1.0 ] && grep -q "edu for riscv64" "$B/test-edu/edu"' 'riscv64: its newest there (1.0, built for riscv64)'
scripts/boot-drivers.sh --pub "$W/test.pub" --suite blackfox --arch x86_64 "$R" "$B" > "$W/out" 2>&1
check '[ "$(cat "$B/test-edu/VERSION")" = 1.0 ]' '--suite blackfox: the promoted 1.0'
(umask 077; openssl genpkey -algorithm ed25519 -out "$W/other.key")
openssl pkey -in "$W/other.key" -pubout -out "$W/other.pem"
scripts/boot-drivers.sh --pub "$W/other.pem" --arch x86_64 "$R" "$B" > "$W/out" 2>&1
check '[ $? = 1 ] && grep -q "signature does not check" "$W/out" && [ -z "$(ls -A "$B")" ]' 'another key (PEM): refused, nothing left'
cp -r "$R" "$W/r2"; f=$(find "$W/r2/pool" -name "test-edu_1.2_x86_64.rpg"); printf x >> "$f"
scripts/boot-drivers.sh --pub "$W/test.pub" --arch x86_64 "$W/r2" "$B" > "$W/out" 2>&1
check '[ $? = 1 ] && grep -q "not the file the index names" "$W/out" && [ -z "$(ls -A "$B")" ]' 'a changed package file: refused, nothing left'
scripts/boot-drivers.sh --pub "$W/test.pub" --arch x86_64 "$W/none" "$B" > "$W/out" 2>&1
check '[ $? = 0 ] && grep -q "no index yet" "$W/out" && [ -z "$(ls -A "$B")" ]' 'a repository with no indexes yet: no boot drivers'
# rpg's ordering, not sort -V's: 1:0.1 (an epoch) is newer than 2.0
for v in 2.0 1:0.1; do
    sample $v; rm -rf "$W/o$v"
    scripts/fetch-drivers.sh --arch x86_64 "$S" "$W/o$v" > /dev/null 2>&1; rm -f "$W/o$v"/hwdb_* "$W/o$v"/only-x86_*
    scripts/publish-drivers.sh "${P[@]}" --keep 2 --add "$W/o$v" "$R" > "$W/out" 2>&1
done
scripts/boot-drivers.sh --pub "$W/test.pub" --arch x86_64 "$R" "$B" > "$W/out" 2>&1
check '[ "$(cat "$B/test-edu/VERSION")" = 1:0.1 ] && grep -q "notes 1:0.1" "$B/test-edu/README"' 'the newest by rpg'"'"'s ordering: 1:0.1 over 2.0 (sort -V would take 2.0)'
[ $fails = 0 ] && echo "run-drivers-publish-test: all checks passed" || echo "run-drivers-publish-test: $fails checks failed"
[ $fails = 0 ]

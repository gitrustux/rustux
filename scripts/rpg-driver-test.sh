#!/bin/bash
# Driver packages on this computer (FoxLabs AI9, docs/DRIVERS.md "Driver
# packages", docs/TESTS.md): rpg --root in a scratch folder, no QEMU.
#   - rpg build refuses a driver package with a file outside
#     /drivers/NAME, a program others may change, a drivers.conf naming a
#     program it lacks, a script
#   - 1.0 installed, then 1.1: 1.0's file kept (previous.rpg)
#   - rpg rollback: 1.0 again, held (rpg upgrade leaves it); rpg install
#     by name of 1.1 ends that hold (and only that one: rpg hold's stays)
#   - rpg rollback with nothing kept, and of a package that is not a
#     driver: refused
#   - the hwdb package: /var/lib/hwdb/rustica.tsv only
#   - rpg index of a pool with a bad driver package refuses it
# Exit status 0 if all is well.
set -u
cd "$(dirname "$0")/.."
HOSTT=$(rustc -vV | sed -n 's/^host: //p')
(cd userspace/rust/rpg && cargo build -q --target "$HOSTT" --target-dir "$PWD/../../build/rpg-host") || exit 2
RPG=$PWD/userspace/build/rpg-host/$HOSTT/debug/rpg
W=$(mktemp -d)
trap '[ -n "${KEEP:-}" ] && echo "kept $W" || rm -rf "$W"' EXIT
fails=0
check() {
    if eval "$1"; then echo "  ok   $2"; else echo "  FAIL $2"; fails=$((fails + 1)); sed 's/^/    saw: /' "$W/out" | tail -8; fi
}
A=$(uname -m)
mk() {  # mk DIR NAME VERSION [PROG-MODE]
    local d=$1 n=$2 v=$3 m=${4:-755}
    rm -rf "$d"; mkdir -p "$d/RPG" "$d/drivers/$n"
    printf 'Package: %s\nVersion: %s\nArchitecture: %s\nKind: driver\nSection: drivers\nMaintainer: Rustux test\nDescription: a test driver\n' "$n" "$v" "$A" > "$d/RPG/control"
    printf '#!/bin/shell\necho %s %s\n' "$n" "$v" > "$d/drivers/$n/drv"
    chmod "$m" "$d/drivers/$n/drv"
    echo "1234:11e8 /drivers/$n/drv override" > "$d/drivers/$n/drivers.conf"
    chmod 644 "$d/drivers/$n/drivers.conf"
}
R=$W/root
mkdir -p "$R"
# 1. what rpg build refuses
mk "$W/b" test-drv 1.0 777
"$RPG" build "$W/b" -o "$W/x.rpg" > "$W/out" 2>&1
check 'grep -q "others may change it" "$W/out"' 'build refuses a program others may change'
mk "$W/b" test-drv 1.0; mkdir -p "$W/b/etc"; echo x > "$W/b/etc/x"
"$RPG" build "$W/b" -o "$W/x.rpg" > "$W/out" 2>&1
check 'grep -q "outside /drivers/test-drv" "$W/out"' 'build refuses a file outside /drivers/NAME'
mk "$W/b" test-drv 1.0; echo "1234:5678 /drivers/test-drv/other" >> "$W/b/drivers/test-drv/drivers.conf"
"$RPG" build "$W/b" -o "$W/x.rpg" > "$W/out" 2>&1
check 'grep -q "other is not in the package" "$W/out"' 'build refuses a drivers.conf naming a program it lacks'
mk "$W/b" test-drv 1.0; printf '#!/bin/shell\ntrue\n' > "$W/b/RPG/postinst"; chmod 755 "$W/b/RPG/postinst"
"$RPG" build "$W/b" -o "$W/x.rpg" > "$W/out" 2>&1
check 'grep -q "no scripts" "$W/out"' 'build refuses a script'
# 2. 1.0, then 1.1
mk "$W/v1" test-drv 1.0; "$RPG" build "$W/v1" -o "$W/v1.rpg" > "$W/out" 2>&1
mk "$W/v2" test-drv 1.1; "$RPG" build "$W/v2" -o "$W/v2.rpg" >> "$W/out" 2>&1
check '[ -f "$W/v1.rpg" ] && [ -f "$W/v2.rpg" ]' 'two versions built'
"$RPG" --root "$R" rollback test-drv > "$W/out" 2>&1
check 'grep -q "not installed" "$W/out"' 'rollback of a package that is not installed: refused'
"$RPG" --root "$R" install "$W/v1.rpg" > "$W/out" 2>&1
"$RPG" --root "$R" rollback test-drv > "$W/out" 2>&1
check 'grep -q "no earlier version kept" "$W/out"' 'rollback with nothing kept: refused'
"$RPG" --root "$R" install "$W/v2.rpg" > "$W/out" 2>&1
check 'grep -q "1.0 -> 1.1" "$W/out" && grep -q "echo test-drv 1.1" "$R/drivers/test-drv/drv"' '1.1 replaces 1.0'
check '[ -f "$R/var/lib/rpg/drivers/test-drv/previous.rpg" ] && [ -f "$R/var/lib/rpg/drivers/test-drv/current.rpg" ]' "1.0's file kept for a rollback"
"$RPG" --root "$R" install "$W/v2.rpg" > "$W/out" 2>&1
check 'cmp -s "$R/var/lib/rpg/drivers/test-drv/previous.rpg" "$W/v1.rpg"' 'installing 1.1 again keeps 1.0 as the one before'
# 3. rollback
"$RPG" --root "$R" rollback test-drv > "$W/out" 2>&1
check 'grep -q "back from 1.1 to 1.0" "$W/out" && grep -q "echo test-drv 1.0" "$R/drivers/test-drv/drv"' 'rpg rollback: 1.0 again'
"$RPG" --root "$R" policy test-drv > "$W/out" 2>&1
check 'grep -q "Held" "$W/out"' 'and held'
"$RPG" --root "$R" rollback test-drv > "$W/out" 2>&1
check 'grep -q "back from 1.0 to 1.1" "$W/out"' 'rollback again: 1.1 (the two swap)'
"$RPG" --root "$R" rollback test-drv > "$W/out" 2>&1
"$RPG" --root "$R" install "$W/v2.rpg" > "$W/out" 2>&1
check 'grep -q "no longer held (it was held by rpg rollback)" "$W/out"' 'installing 1.1 ends the rollback hold'
"$RPG" --root "$R" policy test-drv > "$W/out" 2>&1
check '! grep -q "Held" "$W/out"' 'not held now'
"$RPG" --root "$R" hold test-drv > /dev/null 2>&1
"$RPG" --root "$R" install "$W/v1.rpg" > "$W/out" 2>&1
"$RPG" --root "$R" policy test-drv > "$W/out" 2>&1
check 'grep -q "Held" "$W/out"' 'a hold of rpg hold stays across an install'
# 4. not a driver
mkdir -p "$W/s/RPG" "$W/s/opt/s"; echo x > "$W/s/opt/s/x"
printf 'Package: some-tool\nVersion: 1\nArchitecture: %s\nKind: system\nMaintainer: Rustux test\nDescription: t\n' "$A" > "$W/s/RPG/control"
"$RPG" build "$W/s" -o "$W/s.rpg" > /dev/null 2>&1 && "$RPG" --root "$R" install "$W/s.rpg" > /dev/null 2>&1
"$RPG" --root "$R" rollback some-tool > "$W/out" 2>&1
check 'grep -q "rollback is for driver packages" "$W/out"' 'rollback of a package that is not a driver: refused'
"$RPG" --root "$R" remove test-drv > "$W/out" 2>&1
check '[ ! -e "$R/var/lib/rpg/drivers/test-drv" ]' 'removed: its kept versions go too'
# 5. hwdb
mkdir -p "$W/h/RPG" "$W/h/var/lib/hwdb"
printf 'Package: hwdb\nVersion: 2026.12.22\nArchitecture: all\nKind: driver\nMaintainer: Rustux test\nDescription: the hardware database\n' > "$W/h/RPG/control"
printf '# id\tsupport\tname\n1234:11e8\tfull\tedu\n' > "$W/h/var/lib/hwdb/rustica.tsv"; chmod 644 "$W/h/var/lib/hwdb/rustica.tsv"
"$RPG" build "$W/h" -o "$W/h.rpg" > "$W/out" 2>&1 && "$RPG" --root "$R" install "$W/h.rpg" >> "$W/out" 2>&1
check '[ -f "$R/var/lib/hwdb/rustica.tsv" ]' 'the hwdb package installs /var/lib/hwdb/rustica.tsv'
mkdir -p "$W/h/drivers/hwdb"; echo x > "$W/h/drivers/hwdb/x"
"$RPG" build "$W/h" -o "$W/h2.rpg" > "$W/out" 2>&1
check 'grep -q "outside /var/lib/hwdb/rustica.tsv" "$W/out"' 'and nothing else'
# 6. rpg index refuses a bad driver package
mkdir -p "$W/repo/pool/main/t/test-drv"
cp "$W/v1.rpg" "$W/repo/pool/main/t/test-drv/"
python3 - "$W/v2.rpg" "$W/repo/pool/main/t/test-drv/bad.rpg" <<'PY'
import gzip, sys
# a package whose drivers.conf names a program it lacks: rebuilt by hand is
# work; a copy with its control file's Package changed is refused as well
d = gzip.decompress(open(sys.argv[1], 'rb').read())
open(sys.argv[2], 'wb').write(gzip.compress(d.replace(b'/drivers/test-drv/drv override', b'/drivers/test-drv/xyz override')))
PY
"$RPG" index "$W/repo" --suite testing > "$W/out" 2>&1; rc=$?
check '[ $rc != 0 ] && grep -qi "damaged\|not in the package" "$W/out"' 'rpg index refuses a damaged or bad driver package'
[ $fails = 0 ] && echo "rpg-driver-test: all checks passed" || echo "rpg-driver-test: $fails checks failed"
[ $fails = 0 ]

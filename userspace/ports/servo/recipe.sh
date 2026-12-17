# Servo's crates with Rustux's changes (2026-12-07, W4; docs/BROWSER.md):
# the crates listed in CRATES fetched (cargo's cache, else crates.io),
# checked by SHA-256, unpacked into build/servo-crates/NAME-VERSION and
# changed by patch.py. Programs on Servo (rust/servotest, the browser)
# point [patch.crates-io] at them. Not kept in the repository.
CRATES="
servo-fonts 0.8.0
servo-paint 0.8.0
servo-layout 0.8.0
stylo 0.23.0
swgl 0.70.0
servo-script 0.8.0
servo-net 0.8.0
"
D="$U/build/servo-crates"
mkdir -p "$U/build/downloads" "$D.new"
rm -rf "$D.new"/*
echo "$CRATES" | while read -r name ver; do
    [ -n "$name" ] || continue
    C="$U/build/downloads/$name-$ver.crate"
    [ -f "$C" ] || cp ~/.cargo/registry/cache/*/"$name-$ver.crate" "$C" 2>/dev/null ||
        curl -sSfL "https://static.crates.io/crates/$name/$name-$ver.crate" -o "$C"
    want=$(grep -E "^$name-$ver " ./SHA256SUMS | cut -d' ' -f2)
    have=$(sha256sum "$C" | cut -d' ' -f1)
    [ -n "$want" ] && [ "$want" = "$have" ] || { echo "servo: $name-$ver: SHA-256 $have, expected ${want:-(none in SHA256SUMS)}" >&2; exit 1; }
    tar xzf "$C" -C "$D.new"
done || exit 1
python3 ./patch.py "$D.new" || exit 1
rm -rf "$D"
mv "$D.new" "$D"
echo "built: build/servo-crates ($(ls "$D" | wc -l) crates changed)"

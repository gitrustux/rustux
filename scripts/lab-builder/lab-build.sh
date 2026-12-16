#!/bin/bash
# lab-build.sh: build one FoxLabs project and test it in QEMU (AI6, LB11
# 2026-12-16; docs/LAB.md "AI6"). The builder service runs it inside a
# throwaway container (no network, the SDK read only); the tests run it
# directly.
#
#   lab-build.sh PROJECT.tar.gz SDKDIR OUTDIR [TARGET_VERSION]
#
# PROJECT.tar.gz: the project's project.toml, src/, tests/ (FoxLabs packs
# it). OUTDIR gets:
#   result.json   {"built", "check", "test", "sdk", "target", "seconds"}
#   build.log     the compiler's messages
#   candidate     the program (when it built and passed rx-checkbin)
#   test.log      the emulated test's console (when there was one)
# Exit status 0 when it built, passed the check and the test (or had no
# emulated device).
#
# C projects: every src/*.c compiled with the SDK's rx-cc and the system's
# flags. Rust projects: src/ is a crate whose only dependency is
# rustica-driver; no build script, no other crates (the builder runs no
# code of the project's at build time).
# The emulated test: project.toml's qemu (or its base) names a device QEMU
# has: edu, e1000e, virtio-net, hda, nvme; the system boots in QEMU (TCG,
# no KVM needed) with it, fetches the candidate and the profile from here
# (10.0.2.2) and runs labtest --emulated.
set -u
IN=$(readlink -f "$1") SDK=$(cd "$2" && pwd) OUT=$(mkdir -p "$3" && cd "$3" && pwd)
TARGET=${4:-$(cat "$SDK/VERSION")}
T0=$(date +%s)
W=${LAB_WORK:-$(mktemp -d)}
# (a folder of its own is removed at the end; the container's /work goes with it)
[ -z "${LAB_WORK:-}" ] && trap 'rm -rf "$W"' EXIT
mkdir -p "$W/p" "$OUT"
LOG="$OUT/build.log"
: > "$LOG"
result() { # built check test
    python3 - "$OUT/result.json" "$1" "$2" "$3" "$(cat "$SDK/VERSION")" "$TARGET" "$(( $(date +%s) - T0 ))" <<'PY'
import json, sys
f, built, check, test, sdk, target, secs = sys.argv[1:]
def load(x):
    try:
        return json.loads(x)
    except Exception:
        return x
json.dump({"built": built == "yes", "check": load(check), "test": load(test), "sdk": sdk, "target": target, "seconds": int(secs)}, open(f, "w"), indent=1)
PY
}
fail() { echo "lab-build: $*" >> "$LOG"; result no '{"problems": ["not built"]}' '{"skipped": "not built"}'; exit 1; }

# the project, unpacked with no owner, no absolute path, no ..
tar -tzf "$IN" > "$W/list" 2>>"$LOG" || fail "the project could not be read"
grep -qE '(^/|(^|/)\.\.(/|$))' "$W/list" && fail "the project holds a path out of itself"
tar -xzf "$IN" -C "$W/p" --no-same-owner --no-same-permissions 2>>"$LOG" || fail "the project could not be unpacked"
P=$W/p
[ -f "$P/project.toml" ] || fail "no project.toml"
eval "$(python3 - "$P/project.toml" <<'PY'
import sys, tomllib, shlex
t = tomllib.load(open(sys.argv[1], "rb"))
for k in ("name", "base", "template", "language", "qemu"):
    v = str(t.get(k, ""))
    print("P_%s=%s" % (k.upper(), shlex.quote(v)))
PY
)" || fail "project.toml could not be read"
NAME=${P_BASE:-$P_NAME}
echo "lab-build: $P_NAME ($P_LANGUAGE, ${P_BASE:+from $P_BASE}${P_TEMPLATE:+template $P_TEMPLATE}), SDK $(cat "$SDK/VERSION"), for $TARGET" >> "$LOG"

# ---- build
CAND="$OUT/candidate"
if [ "$P_LANGUAGE" = Rust ]; then
    [ -f "$P/src/Cargo.toml" ] || fail "a Rust project needs src/Cargo.toml"
    python3 - "$P/src" >> "$LOG" 2>&1 <<'PY' || fail "src/Cargo.toml asks for more than the builder allows (above)"
import os, sys, tomllib
d = sys.argv[1]
t = tomllib.load(open(os.path.join(d, "Cargo.toml"), "rb"))
bad = []
if os.path.exists(os.path.join(d, "build.rs")) or "build" in t.get("package", {}):
    bad.append("a build script (build.rs): none allowed")
for k in ("build-dependencies", "dev-dependencies", "target", "patch", "replace", "workspace"):
    if k in t:
        bad.append("[%s]: not allowed" % k)
deps = t.get("dependencies", {})
for k in deps:
    if k != "rustica-driver":
        bad.append("the dependency %s: only rustica-driver" % k)
if "lib" in t and t["lib"].get("proc-macro"):
    bad.append("a proc-macro crate")
for b in bad:
    print("lab-build: " + b)
sys.exit(1 if bad else 0)
PY
    # rustica-driver where the template's path points (../rustica-driver)
    rm -rf "$P/rustica-driver"
    cp -r "$SDK/rust/rustica-driver" "$P/rustica-driver"
    sed -i 's|^rustica-driver *=.*|rustica-driver = { path = "../rustica-driver" }|' "$P/src/Cargo.toml"
    export RUSTC_BOOTSTRAP=1 CARGO_NET_OFFLINE=true
    export RUSTFLAGS="-C panic=abort -C relocation-model=static -C target-feature=+crt-static -C linker=$SDK/bin/rxld -C linker-flavor=ld -C link-self-contained=no"
    TD=${LAB_TARGET_DIR:-$W/target}
    # std built once for the target, kept in the image (LAB_STD_CACHE)
    [ -n "${LAB_STD_CACHE:-}" ] && [ -d "$LAB_STD_CACHE" ] && [ ! -d "$TD" ] && cp -r "$LAB_STD_CACHE" "$TD"
    (cd "$P/src" && timeout ${LAB_BUILD_TIME:-900} cargo build --release --target x86_64-unknown-linux-musl -Zbuild-std=std,panic_abort \
        --target-dir "$TD" --message-format short) >> "$LOG" 2>&1 || fail "it did not build (the compiler's messages above)"
    PKG=$(python3 -c "import tomllib,sys; print(tomllib.load(open(sys.argv[1],'rb'))['package']['name'])" "$P/src/Cargo.toml")
    cp "$TD/x86_64-unknown-linux-musl/release/$PKG" "$CAND" || fail "no program $PKG after the build"
else
    ls "$P"/src/*.c >/dev/null 2>&1 || fail "no src/*.c to build"
    # shellcheck disable=SC2046
    (cd "$P" && timeout ${LAB_BUILD_TIME:-900} "$SDK/bin/rx-cc" $(cat "$SDK/cflags") -o "$CAND" src/*.c) >> "$LOG" 2>&1 || fail "it did not build (the compiler's messages above)"
fi
echo "lab-build: built $(stat -c %s "$CAND") bytes" >> "$LOG"

# ---- the binary check
CHECK=$("$SDK/bin/rx-checkbin" --json --target "$TARGET" "$CAND")
if ! "$SDK/bin/rx-checkbin" --target "$TARGET" "$CAND" >> "$LOG" 2>&1; then
    rm -f "$CAND"
    result yes "$CHECK" '{"skipped": "the binary check failed"}'
    exit 1
fi

# ---- the emulated test
DEV=${P_QEMU:-$P_BASE}
case "$DEV" in
    edu) QARGS="-device edu,dma_mask=0xffffffff"; IDS=1234:11e8 ;;
    e1000e) QARGS="-device e1000e,netdev=t0 -netdev user,id=t0"; IDS=8086:10d3 ;;
    virtio-net) QARGS="-device virtio-net-pci,netdev=t0,disable-legacy=on -netdev user,id=t0"; IDS=1af4:1041 ;;
    hda) QARGS="-device ich9-intel-hda -device hda-duplex"; IDS=8086:293e ;;
    nvme) truncate -s 64M "$W/nvme.img"; QARGS="-drive file=$W/nvme.img,if=none,id=nv,format=raw -device nvme,drive=nv,serial=lab"; IDS=1b36:0010 ;;
    *) QARGS="" ;;
esac
if [ -z "$QARGS" ] || [ ! -f "$SDK/qemu/rustux.efi" ]; then
    why="QEMU has no ${DEV:-such} device"
    [ -f "$SDK/qemu/rustux.efi" ] || why="this SDK has no system image for emulated tests"
    result yes "$CHECK" "{\"skipped\": \"$why: built and checked only (the hardware test is AI7's)\"}"
    exit 0
fi
PROFILE=$P/tests/profile.toml
[ -f "$PROFILE" ] || printf 'class = "basic"\ntime_limit = "5m"\n[[step]]\nid = "ready"\nname = "The driver says it is ready"\nkind = "status"\npattern = "^ready"\nwithin = "20s"\n' > "$PROFILE"
mkdir -p "$W/serve"
cp "$CAND" "$W/serve/candidate"
cp "$PROFILE" "$W/serve/profile.toml"
python3 "$(dirname "$0")/qemu-run.py" "$SDK/qemu/rustux.efi" "$W" "$IDS" "$QARGS" "$OUT/test.log" "$OUT/test.json" >> "$LOG" 2>&1
TEST=$(cat "$OUT/test.json" 2>/dev/null || echo '{"error": "the emulated test did not finish (test.log)"}')
result yes "$CHECK" "$TEST"
python3 -c "import json,sys; t=json.load(open(sys.argv[1])); sys.exit(0 if t.get('failed', 1) == 0 and t.get('restored') else 1)" "$OUT/test.json" 2>/dev/null

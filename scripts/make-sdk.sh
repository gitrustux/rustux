#!/bin/bash
# make-sdk.sh: the Rustica SDK of this build (AI6, LB11 2026-12-16;
# docs/LAB.md "AI6"): what the builder needs to compile a driver for this
# very system, without the rest of the source tree.
#
#   scripts/make-sdk.sh --version V [--efi KERNEL.efi] OUTDIR
#
# Makes OUTDIR/rustica-sdk-V/ and OUTDIR/rustica-sdk-V.tar.gz (the same
# without qemu/):
#   VERSION                 V (a candidate built with it runs on V and later)
#   include/                the C library's headers (<rustux/driver.h>...)
#   lib/libc.a crt0.o rustux.ld sdk-note.o
#   bin/rx-cc               gcc for Rustica programs (static, the SDK's stamp)
#   bin/rxld                the linker Rust programs use (the same)
#   bin/rx-checkbin         the binary check
#   cflags                  the flags the system's own C programs use
#   rust/rustica-driver/    the Rust driver crate
#   qemu/rustux.efi         with --efi: the system itself, for emulated tests
# Run from the rustux checkout after userspace/build.sh (the C library).
set -e
cd "$(dirname "$0")/.."
V="" EFI="" OUT=""
while [ $# -gt 0 ]; do
    case "$1" in
    --version) V=$2; shift 2 ;;
    --efi) EFI=$2; shift 2 ;;
    -*) echo "make-sdk: unknown option $1" >&2; exit 2 ;;
    *) OUT=$1; shift ;;
    esac
done
[ -n "$V" ] && [ -n "$OUT" ] || { echo "usage: make-sdk.sh --version V [--efi KERNEL.efi] OUTDIR" >&2; exit 2; }
U=userspace
for f in $U/build/libc.a $U/build/libc/crt0.o $U/libc/rustux.ld; do
    [ -f "$f" ] || { echo "make-sdk: $f is missing (userspace/build.sh first)" >&2; exit 1; }
done
S="$OUT/rustica-sdk-$V"
rm -rf "$S"
mkdir -p "$S/bin" "$S/lib" "$S/rust" "$S/include"
echo "$V" > "$S/VERSION"
cp -r $U/libc/include/. "$S/include/"
cp $U/build/libc.a $U/build/libc/crt0.o $U/libc/rustux.ld "$S/lib/"
# the stamp every program built with the SDK carries (rx-checkbin reads it)
printf '__attribute__((section(".rodata.rustica_sdk"), used)) const char rustica_sdk_stamp[] = "RUSTICA-SDK-STAMP %s";\n' "$V" > "$S/lib/sdk-note.c"
${CC:-gcc} -c -O2 -ffreestanding -fno-pie -o "$S/lib/sdk-note.o" "$S/lib/sdk-note.c"
rm "$S/lib/sdk-note.c"
echo "-std=gnu11 -O2 -Wall -Wextra -ffreestanding -fno-stack-protector -fno-pie -fno-pic -fno-asynchronous-unwind-tables" > "$S/cflags"
cat > "$S/bin/rx-cc" <<'CC'
#!/bin/bash
# rx-cc (the Rustica SDK): gcc for Rustica programs: the SDK's C library,
# static, with the SDK's stamp. -lm -lpthread -ldl -lrt are in the C library.
set -e
S=$(cd "$(dirname "$0")/.." && pwd)
CC=${RX_HOST_CC:-gcc}
INC="-ffreestanding -fbuiltin -fno-stack-protector -fno-pie -fno-pic -fno-asynchronous-unwind-tables
     -nostdinc -isystem $($CC -print-file-name=include) -isystem $S/include -D__rustux__"
link=1
args=()
for a in "$@"; do
    case "$a" in -c|-S|-E|-M|-MM) link=0 ;; esac
    case "$a" in -lm|-lpthread|-ldl|-lrt|-lc|-pthread|-rdynamic|-fPIC|-fpic|-shared) continue ;; esac
    args+=("$a")
done
# shellcheck disable=SC2086
[ $link = 0 ] && exec $CC $INC "${args[@]}"
# shellcheck disable=SC2086
exec $CC $INC -static -nostdlib -no-pie -Wl,--build-id=none -Wl,-z,noseparate-code -Wl,-u,rustica_sdk_stamp -T "$S/lib/rustux.ld" \
    "$S/lib/crt0.o" "${args[@]}" "$S/lib/sdk-note.o" "$S/lib/libc.a" "$($CC -print-libgcc-file-name)"
CC
cat > "$S/bin/rxld" <<'LD'
#!/bin/bash
# rxld (the Rustica SDK): the linker for Rust programs (target
# x86_64-unknown-linux-musl): musl's start files and libraries replaced by
# the SDK's C library, with the SDK's stamp (docs/RUST.md).
S=$(cd "$(dirname "$0")/.." && pwd)
args=()
for a in "$@"; do
    case "$(basename -- "$a")" in
        crt1.o|crti.o|crtbegin.o|crtend.o|crtn.o|rcrt1.o|Scrt1.o|crtbeginS.o|crtendS.o) ;;
        -lc|-lunwind|-lgcc_s|-lutil|-lrt|-lpthread|-lm|-ldl) ;;
        -pie|-static-pie|--no-dynamic-linker|--eh-frame-hdr) ;;
        *) args+=("$a") ;;
    esac
done
# (-u: the stamp kept through rustc's --gc-sections)
exec ${LD:-ld} -static -nostdlib -z noseparate-code --build-id=none -T "$S/lib/rustux.ld" -u rustica_sdk_stamp \
    "$S/lib/crt0.o" "${args[@]}" "$S/lib/sdk-note.o" \
    --start-group "$S/lib/libc.a" "$(${CC:-gcc} -print-file-name=libgcc_eh.a)" "$(${CC:-gcc} -print-libgcc-file-name)" --end-group
LD
cp scripts/rx-checkbin "$S/bin/"
chmod +x "$S/bin/"*
mkdir -p "$S/rust/rustica-driver"
cp -r $U/rust/rustica-driver/Cargo.toml $U/rust/rustica-driver/src "$S/rust/rustica-driver/"
rm -f "$S/rust/rustica-driver/src/bin/edu-rs.rs"
sed -i '/^\[\[bin\]\]/,/^$/d' "$S/rust/rustica-driver/Cargo.toml"
tar -C "$OUT" -czf "$OUT/rustica-sdk-$V.tar.gz" "rustica-sdk-$V"
if [ -n "$EFI" ]; then
    mkdir -p "$S/qemu"
    ln "$EFI" "$S/qemu/rustux.efi" 2>/dev/null || cp "$EFI" "$S/qemu/rustux.efi"
fi
echo "make-sdk: $S ($(du -sh "$S" | cut -f1)), $OUT/rustica-sdk-$V.tar.gz"

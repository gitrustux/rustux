#!/bin/bash
# The system's packages (package step E3, docs/PACKAGES.md): the system
# is image-based, so its packages carry the kernel file (with its boot
# image: /bin, /usr, every program, read-only) and say which edition:
#
#   rustica-system-VERSION   /boot/efi/EFI/Rustica/rustux-VERSION.efi
#                            (Section: images; versions sit side by side)
#   rustica-system           depends on rustica-system-VERSION and rboot
#   rboot                    /boot/efi/EFI/Rustica/rboot.efi
#   rustica-server           the edition: the text login by default
#   rustica-desktop          the edition: the graphical login by default
#
# The image and edition packages run `rpg boot update` after installing
# and removing, which writes rboot's entries.
#
#   scripts/make-system-packages.sh OUTDIR [VERSION]
#
# VERSION defaults to 0.1.N, N the commits so far. Uses rpg built for
# this computer ($RPG, else built here with cargo), the kernel from
# target/TARGET/release/rustux.efi ($KERNEL) and rboot from
# rboot/target/TARGET/release/rboot.efi ($RBOOT_EFI). RUSTUX_ARCH=arm64
# (PORTING.md A8) makes the aarch64 packages (TARGET aarch64-unknown-uefi,
# Architecture: aarch64), RUSTUX_ARCH=riscv64 (R8) the riscv64 ones
# (TARGET riscv64gc-unknown-uefi-elf: the kernel and rboot made UEFI
# applications by scripts/elf2efi.py, rustux.efi and rboot.efi beside
# the ELF files); the default is amd64 (x86_64-unknown-uefi).
set -eu
# A package's modes are what its files have here: the same for every
# builder (root's 022, a development account's 002: 2026-12-18)
umask 022
cd "$(dirname "$0")/.."
OUT=${1:?usage: scripts/make-system-packages.sh OUTDIR [VERSION]}
V=${2:-0.1.$(git rev-list --count HEAD 2>/dev/null || echo 0)}
case "${RUSTUX_ARCH:-amd64}" in
amd64) EFI_TARGET=x86_64-unknown-uefi PKG_ARCH=x86_64 ;;
arm64) EFI_TARGET=aarch64-unknown-uefi PKG_ARCH=aarch64 ;;
riscv64) EFI_TARGET=riscv64gc-unknown-uefi-elf PKG_ARCH=riscv64 ;;
*) echo "make-system-packages: RUSTUX_ARCH is amd64, arm64 or riscv64" >&2; exit 2 ;;
esac
KERNEL=${KERNEL:-target/$EFI_TARGET/release/rustux.efi}
# A kernel without its image (the split_image feature, docs/BOOT.md "The
# boot partition") goes with the image beside it, system.img ($SYSTEM_IMG);
# one that carries its image (far over 32 MiB) goes alone, as before
SYSTEM_IMG=${SYSTEM_IMG:-$(dirname "$KERNEL")/system.img}
RBOOT_EFI=${RBOOT_EFI:-rboot/target/$EFI_TARGET/release/rboot.efi}
[ -f "$KERNEL" ] || { echo "no kernel at $KERNEL (build it first)"; exit 2; }
[ -f "$RBOOT_EFI" ] || { echo "no rboot at $RBOOT_EFI (build it first)"; exit 2; }
if [ -z "${RPG:-}" ]; then
    HOSTT=$(rustc -vV | sed -n 's/^host: //p')
    (cd userspace/rust/rpg && cargo build -q --release --target "$HOSTT" --target-dir "$PWD/../../build/rpg-host")
    RPG=$PWD/userspace/build/rpg-host/$HOSTT/release/rpg
fi
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
BOOT_UPDATE='rpg --root "${RPG_ROOT:-/}" boot update'

pkg() { # dir: RPG/control written, files in place
    "$RPG" build "$1" -o "$OUT/$2" > /dev/null
    echo "  $2"
}

echo "System packages $V in $OUT:"
d=$T/image
mkdir -p "$d/RPG" "$d/boot/efi/EFI/Rustica"
cp "$KERNEL" "$d/boot/efi/EFI/Rustica/rustux-$V.efi"
chmod 644 "$d/boot/efi/EFI/Rustica/rustux-$V.efi"
if [ "$(stat -c %s "$KERNEL")" -lt $((32 * 1024 * 1024)) ]; then
    [ -f "$SYSTEM_IMG" ] || { echo "make-system-packages: $KERNEL carries no system image and there is none at $SYSTEM_IMG"; exit 2; }
    # (the same paths for both layouts: rpg moves the image's two files to
    # the boot partition when there is one; the kernel finds its image by
    # its own name)
    cp "$SYSTEM_IMG" "$d/boot/efi/EFI/Rustica/system-$V.img"
    chmod 644 "$d/boot/efi/EFI/Rustica/system-$V.img"
fi
cat > "$d/RPG/control" <<EOF
Package: rustica-system-$V
Version: $V
Architecture: $PKG_ARCH
Section: images
Maintainer: The Rustux Authors
Description: the Rustica system image $V
 The kernel and its system image: every program, /bin and /usr,
 read-only. Images sit side by side; the newest boots, the previous one
 is in rboot's menu.
EOF
printf '%s\n' "$BOOT_UPDATE" > "$d/RPG/postinst"
printf '%s\n' "$BOOT_UPDATE" > "$d/RPG/postrm"
pkg "$d" "rustica-system-${V}_${V}_$PKG_ARCH.rpg"

d=$T/rboot
mkdir -p "$d/RPG" "$d/boot/efi/EFI/Rustica"
cp "$RBOOT_EFI" "$d/boot/efi/EFI/Rustica/rboot.efi"
chmod 644 "$d/boot/efi/EFI/Rustica/rboot.efi"
cat > "$d/RPG/control" <<EOF
Package: rboot
Version: $V
Architecture: $PKG_ARCH
Section: boot
Maintainer: The Rustux Authors
Description: Rustica's boot manager
 The program the firmware starts (\\EFI\\Rustica\\rboot.efi): it shows the
 systems on the disks and starts the chosen one (docs/BOOT.md).
EOF
pkg "$d" "rboot_${V}_$PKG_ARCH.rpg"

d=$T/meta
mkdir -p "$d/RPG"
cat > "$d/RPG/control" <<EOF
Package: rustica-system
Version: $V
Architecture: $PKG_ARCH
Section: images
Depends: rustica-system-$V (= $V), rboot (>= $V)
Maintainer: The Rustux Authors
Description: the newest Rustica system image
 Depends on the newest image package: rpg upgrade brings each new image.
EOF
pkg "$d" "rustica-system_${V}_$PKG_ARCH.rpg"

for ed in server desktop; do
    other=desktop
    [ $ed = desktop ] && other=server
    d=$T/$ed
    mkdir -p "$d/RPG" "$d/var/lib/rustica"
    echo $ed > "$d/var/lib/rustica/edition"
    if [ $ed = server ]; then what="the text login by default"; else what="the graphical login (the desktop) by default"; fi
    cat > "$d/RPG/control" <<EOF
Package: rustica-$ed
Version: $V
Architecture: all
Section: editions
Depends: rustica-system
Conflicts: rustica-$other
Replaces: rustica-$other
Maintainer: The Rustux Authors
Description: Rustica's ${ed} edition
 The same system image, $what.
EOF
    printf '%s\n' "$BOOT_UPDATE" > "$d/RPG/postinst"
    pkg "$d" "rustica-${ed}_${V}_all.rpg"
done

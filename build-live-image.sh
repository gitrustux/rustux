#!/usr/bin/env bash
#
# Rustica OS - Live USB Image Build Script
#
# Creates a bootable UEFI disk image of Rustica OS (on the Rustux kernel).
# This is a UEFI application that boots directly without GRUB.
#
# Usage:
#   ./build-live-image.sh [version]
#
# Environment Variables:
#   RUSTUX_VERSION   Version string (default: 0.1.0)
#   OUTPUT_DIR       Output directory (default: /var/www/rustux.com/html/rustica)
#   PKG_VERSION      The system packages' version (default: 0.1.N, N the
#                    commits so far; scripts/make-system-packages.sh)
#   PACKAGES=0       No packages on the medium (the installer then copies
#                    the kernel as before step E3)
#   RUSTUX_ARCH      amd64 (default) or arm64 (the aarch64 kernel, rboot and
#                    system packages, BOOTAA64.EFI: PORTING.md A7b, A8)
#   KERNEL           the kernel (default target/TRIPLE/release/rustux.efi).
#                    One built with split_image (releases: B6, docs/BOOT.md
#                    "The boot partition") carries no system image: its
#                    image, SYSTEM_IMG (default system.img beside it), goes
#                    beside it on the medium as \EFI\Rustica\system.img and
#                    into the packages
#

set -e

# Script directory
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# RUSTUX_ARCH=arm64 (PORTING.md A7b, A8): the aarch64 kernel, rboot and
# system packages (make-system-packages.sh reads RUSTUX_ARCH too), and the
# firmware's fallback name for aarch64
case "${RUSTUX_ARCH:-amd64}" in
amd64) EFI_TARGET=x86_64-unknown-uefi BOOT_NAME=BOOTX64.EFI ;;
arm64) EFI_TARGET=aarch64-unknown-uefi BOOT_NAME=BOOTAA64.EFI ;;
*) echo "build-live-image: RUSTUX_ARCH is amd64 or arm64" >&2; exit 1 ;;
esac
KERNEL_EFI="${KERNEL:-${SCRIPT_DIR}/target/${EFI_TARGET}/release/rustux.efi}"
SYSTEM_IMG="${SYSTEM_IMG:-$(dirname "$KERNEL_EFI")/system.img}"
# A kernel under 32 MiB has no image of its own (make-system-packages.sh's test)
SPLIT=0
# The boot manager (step 19); RBOOT=0 boots the kernel directly as before
RBOOT_EFI="${SCRIPT_DIR}/rboot/target/${EFI_TARGET}/release/rboot.efi"
RBOOT="${RBOOT:-1}"
OUTPUT_DIR="${OUTPUT_DIR:-/var/www/rustux.com/html/rustica}"
BUILD_DIR="${SCRIPT_DIR}/.build-live"
VERSION="${RUSTUX_VERSION:-0.1.0}"
ARCH="${RUSTUX_ARCH:-amd64}"

# Image configuration
IMG_SIZE="${IMG_SIZE:-512M}"  # the kernel holds the desktop and the browser with Servo (about 180 MB), and the system packages hold it again
IMG_NAME="rustica-live-${ARCH}-${VERSION}.img"

# Colors
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m'

log_info() { echo -e "${GREEN}[INFO]${NC} $1"; }
log_error() { echo -e "${RED}[ERROR]${NC} $1"; }
log_warn() { echo -e "${YELLOW}[WARN]${NC} $1"; }
log_step() { echo -e "${BLUE}[STEP]${NC} $1"; }

# Clean build directory
clean_build() {
    log_step "Cleaning build directory..."
    rm -rf "$BUILD_DIR"
    mkdir -p "$BUILD_DIR"
    mkdir -p "$OUTPUT_DIR"
}

# Check kernel is built
check_kernel() {
    log_step "Checking kernel build..."

    if [ ! -f "$KERNEL_EFI" ]; then
        log_error "Kernel not found at: $KERNEL_EFI"
        log_info "Build the kernel first:"
        log_info "  cd $SCRIPT_DIR"
        log_info "  cargo build --release --bin rustux --features uefi_kernel --target ${EFI_TARGET}"
        exit 1
    fi

    local size=$(du -h "$KERNEL_EFI" | cut -f1)
    log_info "Kernel found: $KERNEL_EFI ($size)"
    if [ "$(stat -c %s "$KERNEL_EFI")" -lt $((32 * 1024 * 1024)) ]; then
        SPLIT=1
        if [ ! -f "$SYSTEM_IMG" ]; then
            log_error "$KERNEL_EFI carries no system image (split_image) and there is none at $SYSTEM_IMG"
            exit 1
        fi
        # The kernel finds its image by its own name (rustux.efi: system.img),
        # which BOOTX64.EFI is not
        if [ "$RBOOT" != 1 ]; then
            log_error "RBOOT=0 starts the kernel as ${BOOT_NAME}: that needs a kernel with its image built in"
            exit 1
        fi
        log_info "Its system image: $SYSTEM_IMG ($(du -h "$SYSTEM_IMG" | cut -f1))"
    fi
}

# Create disk image
create_disk_image() {
    log_step "Creating disk image (${IMG_SIZE})..."

    local img_path="$BUILD_DIR/$IMG_NAME"

    # Create sparse disk image
    dd if=/dev/zero of="$img_path" bs=1 count=0 seek="$IMG_SIZE" 2>/dev/null

    # Create GPT partition table with single EFI System Partition
    log_info "Creating GPT partition table..."
    parted "$img_path" mklabel gpt 2>/dev/null || true
    parted "$img_path" mkpart primary fat32 1MiB 100% 2>/dev/null || true
    parted "$img_path" set 1 esp on 2>/dev/null || true

    # Setup loop device
    local loop_dev
    loop_dev=$(losetup -f --show "$img_path")
    partprobe "$loop_dev" 2>/dev/null || true
    sleep 1

    # Format partition as FAT32
    log_info "Formatting partition as FAT32..."
    mkfs.vfat -F32 "${loop_dev}p1" 2>/dev/null

    # Mount partition
    local mount_dir="$BUILD_DIR/mount"
    mkdir -p "$mount_dir"
    mount "${loop_dev}p1" "$mount_dir" 2>/dev/null

    # Create EFI directory structure
    log_info "Creating EFI directory structure..."
    mkdir -p "$mount_dir/EFI/BOOT"

    if [ "$RBOOT" = 1 ] && [ -f "$RBOOT_EFI" ]; then
        # rboot first (${BOOT_NAME}), the kernel in \EFI\Rustica, one entry
        # with no options: the kernel then reads \EFI\BOOT\cmdline.txt if
        # there is one, and otherwise runs from memory (live)
        log_info "Installing rboot as ${BOOT_NAME}, the kernel as \\EFI\\Rustica\\rustux.efi..."
        mkdir -p "$mount_dir/EFI/Rustica" "$mount_dir/loader/entries"
        cp "$RBOOT_EFI" "$mount_dir/EFI/BOOT/${BOOT_NAME}"
        cp "$RBOOT_EFI" "$mount_dir/EFI/Rustica/rboot.efi"
        cp "$KERNEL_EFI" "$mount_dir/EFI/Rustica/rustux.efi"
        [ "$SPLIT" = 1 ] && cp "$SYSTEM_IMG" "$mount_dir/EFI/Rustica/system.img"
        # The menu (2026-11-26): 1 the desktop from memory (DESKTOP.md step
        # F6), the default after 10 seconds; 2 the server from memory
        # (\EFI\BOOT\cmdline.txt if there is one), with the recovery entry
        # rboot adds after it; then installing (step 20)
        printf 'default desktop\ntimeout 10\n' > "$mount_dir/loader/loader.conf"
        printf 'title Try Rustica Desktop\nefi /EFI/Rustica/rustux.efi\noptions desktop\nsort-key 1\n' > "$mount_dir/loader/entries/desktop.conf"
        printf 'title Try Rustica Server\nefi /EFI/Rustica/rustux.efi\nsort-key 2\n' > "$mount_dir/loader/entries/rustica.conf"
        printf 'title Install Rustica\nefi /EFI/Rustica/rustux.efi\noptions installer\nsort-key 3\n' > "$mount_dir/loader/entries/install.conf"
        # The system's packages (package step E3): the installer installs
        # them with rpg, so the installed system knows its image
        if [ "${PACKAGES:-1}" = 1 ]; then
            log_info "The system's packages in \\rustica\\packages..."
            mkdir -p "$mount_dir/rustica/packages"
            RUSTUX_ARCH="$ARCH" KERNEL="$KERNEL_EFI" SYSTEM_IMG="$SYSTEM_IMG" RBOOT_EFI="$RBOOT_EFI" \
                "${SCRIPT_DIR}/scripts/make-system-packages.sh" "$mount_dir/rustica/packages" ${PKG_VERSION:+"$PKG_VERSION"}
        fi
    else
        [ "$RBOOT" = 1 ] && log_warn "rboot not built ($RBOOT_EFI): the kernel boots directly"
        # Copy kernel as ${BOOT_NAME}
        log_info "Installing kernel as ${BOOT_NAME}..."
        cp "$KERNEL_EFI" "$mount_dir/EFI/BOOT/${BOOT_NAME}"
    fi

    local kernel_size=$(du -h "$KERNEL_EFI" | cut -f1)
    log_info "Kernel installed: ${BOOT_NAME} ($kernel_size)"

    # Unmount and cleanup
    log_info "Cleaning up..."
    sync
    umount "$mount_dir" 2>/dev/null || true
    losetup -d "$loop_dev" 2>/dev/null || true
    rm -rf "$mount_dir"

    # Copy to output
    cp "$img_path" "$OUTPUT_DIR/$IMG_NAME"
    ln -sf "$IMG_NAME" "$OUTPUT_DIR/rustica-live-${ARCH}.img"

    # Generate checksum
    cd "$OUTPUT_DIR"
    sha256sum "$IMG_NAME" > "${IMG_NAME}.sha256"

    local size=$(du -h "$OUTPUT_DIR/$IMG_NAME" | cut -f1)
    local checksum=$(cut -d' ' -f1 "${IMG_NAME}.sha256")

    log_info "Image created: $OUTPUT_DIR/$IMG_NAME ($size)"
    log_info "Symlink: $OUTPUT_DIR/rustica-live-${ARCH}.img"
    log_info "SHA256: $checksum"
}

# Main
main() {
    echo "╔═══════════════════════════════════════════════════════════╗"
    echo "║                                                           ║"
    echo "║             Rustica OS Live Image Build v${VERSION}            ║"
    echo "║                                                           ║"
    echo "║              Direct UEFI Boot (No GRUB)                   ║"
    echo "║                                                           ║"
    echo "╚═══════════════════════════════════════════════════════════╝"
    echo ""

    clean_build
    check_kernel
    create_disk_image

    echo ""
    echo "╔═══════════════════════════════════════════════════════════╗"
    echo "║                                                           ║"
    echo "║              Build completed successfully!               ║"
    echo "║                                                           ║"
    echo "║              Image is ready for UEFI boot testing         ║"
    echo "║                                                           ║"
    echo "║           Boot flow: UEFI → ${BOOT_NAME} → shell           ║"
    echo "║                                                           ║"
    echo "╚═══════════════════════════════════════════════════════════╝"
    echo ""
}

main "$@"

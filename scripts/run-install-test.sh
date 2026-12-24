#!/bin/bash
# The installer test (step 20, docs/INSTALL.md; package step E3,
# docs/PACKAGES.md). QEMU with OVMF's code and a variable store of its
# own, a live medium as build-live-image.sh makes it (rboot; "Try Rustica
# Server" and "Install Rustica"; the system's packages 0.1.1 in
# \rustica\packages, made with the host's rpg), and:
#
#   A. an empty 2 GiB NVMe disk (the laptop's kind: write-locked until the
#      installer's confirmed choice): the menu's Install entry, the
#      installer answered on the console (erase), restart; the disk alone
#      boots through rboot to a login prompt; the user logs in, writes a
#      file; rpg knows the image (rpg list, verify, boot list); an upgrade
#      to image 0.1.2 from a repository on another disk (signed with a
#      test key); sudo poweroff; the next boot starts 0.1.2, with 0.1.1 in
#      the menu as the previous one, and still has the file; package step
#      E4: 0.1.2 was counted (rboot's +3 entry) and the boot made it good
#      (bootctl bless); an upgrade to 0.1.3 removes 0.1.1 (two images
#      kept); 0.1.3, made to fail (crash=boot on its entry), panics three
#      times (panic=10 restarts it) and rboot falls back to 0.1.2, which
#      rpg boot status reports; e2fsck -f clean;
#   B. the same disk again from the live session: replace the earlier
#      Rustica (rustica-install --mode replace) with the desktop edition:
#      rboot starts the graphical login by default; the new user logs in
#      on the text console, the old one is gone, one firmware entry
#      "Rustica";
#   C. a disk with "Windows" (an EFI partition with a stand-in boot loader,
#      rboot/src/bin/fakeos.rs, as bootmgfw.efi and as the firmware's
#      fallback BOOTX64.EFI, and a data partition) and free space: a dry
#      run writes nothing; installed alongside; rboot's menu has Windows,
#      which starts; Rustica starts by default; the Windows partitions
#      and files are untouched;
#   D. that disk as it was, with the power cut during the installation:
#      the computer still starts Windows (the firmware's order changes
#      last).
#   E. a disk whose EFI partition (40 MiB, "Windows") cannot hold Rustica's
#      kernel: the installer refuses alongside before it writes anything.
#   F. B5 (rustica-migrate-boot, docs/BOOT.md): an installation of the old
#      layout (kernels on the EFI partition: the installer's manual mode on
#      a root without a boot partition) on a disk with free space; the
#      migration cut by a power cut while it copies is undone at the next
#      start; done again (rpg refuses meanwhile); the next start runs from
#      the boot partition, counted, and once blessed the old kernels and
#      entries leave the EFI partition; an upgrade goes to the boot
#      partition.
#   G. that disk as it was after the migration, with the boot partition's
#      entry made to fail (crash=boot): three tries, rboot falls back to
#      rustica-oldlayout, and the start undoes the migration.
#   H. the old layout on a disk without free space: nothing is changed,
#      and it says why (no resizing).
#
#   scripts/run-install-test.sh [KERNEL.efi]
#   ARCH=aarch64 scripts/run-install-test.sh     (PORTING.md A8: QEMU virt
#        with AAVMF, a USB keyboard, the serial console as the log)
#   ARCH=riscv64 scripts/run-install-test.sh     (PORTING.md R8: QEMU virt
#        with a device tree and EDK2's RISC-V firmware, a USB keyboard,
#        the serial console as the log; the kernel, rboot and fakeos made
#        UEFI applications by scripts/elf2efi.py)
#   PARTS="A1 A2 C" ...                          (only those parts; default
#        all: A1 A2 A3 A4 B C D E F G H; G and H need F's installation)
#
# Needs qemu-system-x86_64 (with nvme), OVMF code and variables, mtools,
# dosfstools, e2fsprogs, socat, python3, openssl, cargo (rpg for this
# computer), and rboot built.
set -u
cd "$(dirname "$0")/.."
ARCH=${ARCH:-x86_64}
PARTS=" ${PARTS:-A1 A2 A3 A4 B C D E F G H} "
part() { [[ $PARTS == *" $1 "* ]]; }
CODE="" VARS="" SERIAL_IN=0
case $ARCH in
x86_64)
    TARGET=x86_64-unknown-uefi FALLBACK=BOOTX64.EFI RUSTUX_ARCH=amd64 QEMU=qemu-system-x86_64
    for d in /usr/share/OVMF /usr/share/edk2/ovmf /usr/share/edk2-ovmf/x64 /usr/share/qemu; do
        for s in _4M ""; do
            if [ -z "$CODE" ] && [ -f "$d/OVMF_CODE$s.fd" ] && [ -f "$d/OVMF_VARS$s.fd" ]; then CODE=$d/OVMF_CODE$s.fd; VARS=$d/OVMF_VARS$s.fd; fi
        done
    done
    MACHINE="-machine q35 -m 1G -smp 2"
    CONSOLE=debugcon INPUT=""
    SLOW=1 ;;
aarch64)
    TARGET=aarch64-unknown-uefi FALLBACK=BOOTAA64.EFI RUSTUX_ARCH=arm64 QEMU=qemu-system-aarch64
    [ -f /usr/share/AAVMF/AAVMF_VARS.fd ] && CODE=/usr/share/AAVMF/AAVMF_CODE.no-secboot.fd VARS=/usr/share/AAVMF/AAVMF_VARS.fd
    MACHINE="-machine virt,gic-version=3 -cpu cortex-a72 -m 1G -smp 2"
    # the console is the serial port; keys come from a USB keyboard
    CONSOLE=serial INPUT="-device qemu-xhci,id=xhci -device usb-kbd,bus=xhci.0"
    # every instruction emulated: waits are longer
    SLOW=3 ;;
riscv64)
    TARGET=riscv64gc-unknown-uefi-elf FALLBACK=BOOTRISCV64.EFI RUSTUX_ARCH=riscv64 QEMU=qemu-system-riscv64
    FW=${RISCV64_FIRMWARE:-/usr/share/qemu-efi-riscv64}
    [ -f "$FW/RISCV_VIRT_VARS.fd" ] && CODE=$FW/RISCV_VIRT_CODE.fd VARS=$FW/RISCV_VIRT_VARS.fd
    # (a device tree, as boards; Sv39 harts without Svadu, as
    # run-riscv64-test.sh)
    MACHINE="-machine virt,acpi=off -cpu rv64,sv48=off,svadu=off -m 1G -smp 2"
    CONSOLE=serial INPUT="-device qemu-xhci,id=xhci -device usb-kbd,bus=xhci.0"
    # (typed on the serial port: EDK2's RISC-V firmware has no USB
    # keyboard driver, so rboot reads the serial terminal; the kernel
    # reads it too. Ctrl+Alt+F1 still on the USB keyboard)
    SERIAL_IN=1
    SLOW=3 ;;
*) echo "ARCH is x86_64, aarch64 or riscv64"; exit 2 ;;
esac
export RUSTUX_ARCH
PKG_ARCH=$ARCH
EFI=${1:-target/$TARGET/release/rustux.efi}
RB=rboot/target/$TARGET/release
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
[ -f $RB/rboot.efi ] && [ -f $RB/fakeos.efi ] || { echo "no $RB/rboot.efi or fakeos.efi (build.sh builds them; riscv64: cargo build for the target file, then scripts/elf2efi.py)"; exit 2; }
[ -n "$CODE" ] || { echo "the firmware's code and variables (OVMF, AAVMF) not found"; exit 2; }
export PATH=$PATH:/sbin:/usr/sbin
for t in $QEMU mkfs.fat fsck.fat mcopy mdir mshowfat e2fsck debugfs socat python3 sha256sum openssl cargo; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done

W=$(mktemp -d)
QPID=""
# LOGDIR=DIR keeps each boot's console log there (bootN.log)
BOOTN=0
[ -n "${LOGDIR:-}" ] && mkdir -p "$LOGDIR"
keep_log() { [ -n "${LOGDIR:-}" ] && [ -f "$W/dbg.log" ] && BOOTN=$((BOOTN + 1)) && cp "$W/dbg.log" "$LOGDIR/boot$BOOTN.log"; return 0; }
# KEEP_WORK=1 leaves the disks and media for a look (the path is printed)
cleanup() { [ -n "$QPID" ] && kill $QPID 2>/dev/null; keep_log; if [ -n "${KEEP_WORK:-}" ]; then echo "work folder kept: $W"; else rm -rf "$W"; fi; }
trap cleanup EXIT
fail=0

# ---- the media ----
# LIVE_IMG=FILE: a live image release.sh made (its rboot, kernel,
# system image and packages as released) instead of the medium made here
# from the kernel given; the kernel given then only makes the upgrades'
# packages. Its copy gets the menu this test drives (loader.conf: the
# server entry by default, 2 s), nothing else changes.
HOSTT=$(rustc -vV | sed -n 's/^host: //p')
(cd userspace/rust/rpg && cargo build -q --release --target "$HOSTT" --target-dir "$PWD/../../build/rpg-host") || { echo "rpg did not build for this computer"; exit 2; }
export RPG="$PWD/userspace/build/rpg-host/$HOSTT/release/rpg"
SLIM=0
[ "$(stat -c %s "$EFI")" -lt $((32 * 1024 * 1024)) ] && SLIM=1
if [ -n "${LIVE_IMG:-}" ]; then
    cp --sparse=always "$LIVE_IMG" "$W/live.img" || exit 2
    read -r lf _ < <(python3 - "$W/live.img" <<'PY'
import struct, sys
d = open(sys.argv[1], 'rb'); d.seek(1024 + 32)
print(*struct.unpack('<QQ', d.read(16)))
PY
)
    LP="$W/live.img@@$((lf * 512))"
    printf 'default rustica\ntimeout 2\n' > "$W/loader.conf"
    mcopy -o -i "$LP" "$W/loader.conf" ::/loader/loader.conf || { echo "$LIVE_IMG: no loader.conf on its first partition"; exit 2; }
    # Its image's version: the base; the upgrades are the next two numbers
    V1=$(mdir -b -i "$LP" ::/rustica/packages | sed -n 's|.*/rustica-system-\([^_/]*\)_.*|\1|p' | head -1)
    [ -n "$V1" ] || { echo "$LIVE_IMG: no rustica-system package in \\rustica\\packages"; exit 2; }
    mtype -i "$LP" ::/EFI/Rustica/rustux.efi > /dev/null || exit 2
    # (its kernel split from its image, as releases are, or not: what the
    # base's package holds, whichever kernel this test was given)
    V1_SLIM=0
    mtype -i "$LP" ::/EFI/Rustica/system.img > /dev/null 2>&1 && V1_SLIM=1
    V2=${V1%.*}.$((${V1##*.} + 1)) V3=${V1%.*}.$((${V1##*.} + 2))
    echo "the live medium: $LIVE_IMG (image $V1); the upgrades: $V2, $V3"
else
V1=0.1.1 V2=0.1.2 V3=0.1.3 V1_SLIM=$SLIM
mkdir -p "$W/live/EFI/BOOT" "$W/live/EFI/Rustica" "$W/live/loader/entries"
cp $RB/rboot.efi "$W/live/EFI/BOOT/$FALLBACK"
cp $RB/rboot.efi "$W/live/EFI/Rustica/rboot.efi"
cp "$EFI" "$W/live/EFI/Rustica/rustux.efi"
# A kernel without its image (built with split_image, as releases are): its
# system.img beside it on the medium, and in the packages
if [ $SLIM = 1 ]; then
    cp "$(dirname "$EFI")/system.img" "$W/live/EFI/Rustica/system.img" || { echo "$EFI carries no image and there is no system.img beside it"; exit 2; }
fi
printf 'default rustica\ntimeout 2\n' > "$W/live/loader/loader.conf"
printf 'title Try Rustica Server\nefi /EFI/Rustica/rustux.efi\nsort-key 1\n' > "$W/live/loader/entries/rustica.conf"
printf 'title Install Rustica\nefi /EFI/Rustica/rustux.efi\noptions installer\nsort-key 2\n' > "$W/live/loader/entries/install.conf"
# The system's packages (package step E3), as build-live-image.sh puts them
# (built where make-system-packages.sh and publish-repo.sh build it)
KERNEL="$EFI" RBOOT_EFI=$RB/rboot.efi scripts/make-system-packages.sh "$W/live/rustica/packages" $V1 || { echo "make-system-packages.sh failed"; exit 2; }
# (512M as build-live-image.sh's: the kernel and its image package; mcopy
# stops the test when they do not fit)
truncate -s 512M "$W/live.fat"; mkfs.fat -F 32 -n RUSTICA "$W/live.fat" >/dev/null
mcopy -i "$W/live.fat" -s "$W/live/EFI" "$W/live/loader" "$W/live/rustica" :: || { echo "the live medium is too small (mcopy)"; exit 2; }
python3 scripts/gpt-wrap.py --disk 9 "$W/live.img" esp:"$W/live.fat" && rm -f "$W/live.fat"
fi
V1RE=${V1//./\\.} V2RE=${V2//./\\.} V3RE=${V3//./\\.}
# Repositories with image V2 (repo) and V3 (repo2) on a disk of
# their own, signed with a test key
mkdir -p "$W/repo"
openssl genpkey -algorithm ed25519 -out "$W/test.key" 2>/dev/null
openssl pkey -in "$W/test.key" -pubout -out "$W/repo/test.pub.pem" || { echo "openssl failed"; exit 2; }
for rv in repo:$V2 repo2:$V3; do
    rd=${rv%%:*}; v=${rv#*:}
    rm -rf "$W/new"
    KERNEL="$EFI" RBOOT_EFI=$RB/rboot.efi scripts/make-system-packages.sh "$W/new" $v > /dev/null || { echo "make-system-packages.sh failed"; exit 2; }
    for f in "$W"/new/*.rpg; do
        p="$W/repo/$rd/$("$RPG" pool-path "$f")"; mkdir -p "$(dirname "$p")"; mv "$f" "$p"
    done
    "$RPG" index "$W/repo/$rd" > /dev/null || { echo "rpg index failed"; exit 2; }
    openssl pkeyutl -sign -inkey "$W/test.key" -rawin -in "$W/repo/$rd/dists/redfox/Release" -out "$W/repo/$rd/dists/redfox/Release.sig"
done
cat > "$W/repo/upgrade.sh" <<'UP'
rpg key add /mnt/test.pub.pem rpg-test
rpg source remove 1
rm -f /etc/rpg/sources.list.d/drivers.list
rpg source add file:///mnt/repo redfox main
rpg update
rpg upgrade -y
rpg boot list
UP
# The next image, and it made to fail: its entry gets crash=boot (the
# kernel then panics before init, as a broken image would)
cat > "$W/repo/upgrade2.sh" <<'UP'
rpg source remove 1
rm -f /etc/rpg/sources.list.d/drivers.list
rpg source add file:///mnt/repo2 redfox main
rpg update
rpg upgrade -y
rpg boot status
# (the entries are on the boot partition; on the old layout on the ESP)
E=/boot/rustica/loader/entries; [ -d $E ] || E=/boot/efi/loader/entries
ls $E
echo "options crash=boot" >> $E/rustica+3.conf
UP
truncate -s 256M "$W/repo.fat"; mkfs.fat -F 32 -n RPGREPO "$W/repo.fat" >/dev/null; mcopy -i "$W/repo.fat" -s "$W/repo/repo" "$W/repo/repo2" "$W/repo/test.pub.pem" "$W/repo/upgrade.sh" "$W/repo/upgrade2.sh" ::
truncate -s 2G "$W/nvme.img"
# (the disks for parts C, D and E only when they run: they are large)
if part C || part D || part E; then
# "Windows": its EFI partition (300 MiB: bootmgfw.efi and the fallback), a data partition, 1.6 GiB free
mkdir -p "$W/win/EFI/Microsoft/Boot" "$W/win/EFI/BOOT"
cp $RB/fakeos.efi "$W/win/EFI/Microsoft/Boot/bootmgfw.efi"
cp $RB/fakeos.efi "$W/win/EFI/BOOT/$FALLBACK"
# (300 MiB: Windows' own installer makes 100 MiB on most disks, too
# small since the kernel carries the whole system (over 100 MB); the
# installer refuses those, part E; 260-300 MiB on 4K-sector disks)
truncate -s 300M "$W/win.fat"; mkfs.fat -F 32 -n SYSTEM "$W/win.fat" >/dev/null; mcopy -i "$W/win.fat" -s "$W/win/EFI" ::
head -c 64M /dev/urandom > "$W/windata.bin"
python3 scripts/gpt-wrap.py --disk 5 "$W/dual.img" esp:"$W/win.fat" msdata:"$W/windata.bin" free:1650 && rm -f "$W/win.fat" "$W/windata.bin"
part D && cp --sparse=always "$W/dual.img" "$W/dual-cut.img"
# "Windows" with a 40 MiB EFI partition (too small for Rustica's kernel)
truncate -s 40M "$W/small.fat"; mkfs.fat -F 32 -n SYSTEM "$W/small.fat" >/dev/null 2>&1 || mkfs.fat -n SYSTEM "$W/small.fat" >/dev/null; mcopy -i "$W/small.fat" -s "$W/win/EFI" ::
python3 scripts/gpt-wrap.py --disk 6 "$W/small.img" esp:"$W/small.fat" free:1200
fi

# B5: two disks for the old layout: an EFI partition (512 MiB, as the
# installer made them then) and a root; OLD with 1.3 GiB free after it,
# FULL without free space
if part F || part G || part H; then
    for d in old full; do
        truncate -s 512M "$W/$d-esp.fat"; mkfs.fat -F 32 -n ESP "$W/$d-esp.fat" >/dev/null
        truncate -s 1200M "$W/$d-root.img"
    done
    python3 scripts/gpt-wrap.py --disk 7 "$W/old.img" esp:"$W/old-esp.fat" linux:"$W/old-root.img" free:1300 && rm -f "$W/old-esp.fat" "$W/old-root.img"
    python3 scripts/gpt-wrap.py --disk 8 "$W/full.img" esp:"$W/full-esp.fat" linux:"$W/full-root.img" && rm -f "$W/full-esp.fat" "$W/full-root.img"
fi

# The live medium first, whatever the firmware's boot order says (as choosing
# the stick in the firmware's boot menu). OVMF then also drops the boot
# entries QEMU did not name (a real computer keeps them): the installed
# system's entry is made again by each installation
LIVE="-drive file=$W/live.img,if=none,id=l,format=raw -device virtio-blk-pci,drive=l,bootindex=0"
NVME="-drive file=$W/nvme.img,if=none,id=n,format=raw -device nvme,serial=rustica01,drive=n"
DUAL="-drive file=$W/dual.img,if=none,id=d,format=raw -device virtio-blk-pci,drive=d"
REPO="-drive file=$W/repo.fat,if=none,id=r,format=raw -device virtio-blk-pci,drive=r"
CUT="-drive file=$W/dual-cut.img,if=none,id=d,format=raw -device virtio-blk-pci,drive=d"
# (NVMe, one at a time: always nvme0n1, whatever order the virtio disks get)
OLD="-drive file=$W/old.img,if=none,id=o,format=raw -device nvme,serial=rustica02,drive=o"
FULL="-drive file=$W/full.img,if=none,id=f,format=raw -device nvme,serial=rustica03,drive=f"

log() { sed 's/\x1b\[[0-9;]*[a-zA-Z]//g' "$W/dbg.log" 2>/dev/null; }
start_qemu() {  # VARS-FILE DEVICES...
    local vars=$1; shift
    [ -f "$vars" ] || cp "$VARS" "$vars"
    keep_log
    rm -f "$W/dbg.log" "$W/mon.sock" "$W/ser.sock"
    local con=(-$CONSOLE file:"$W/dbg.log")
    [ $SERIAL_IN -eq 1 ] && con=(-chardev socket,id=c0,path="$W/ser.sock",server=on,wait=off,logfile="$W/dbg.log" -serial chardev:c0)
    $QEMU $MACHINE \
        -drive if=pflash,format=raw,readonly=on,file="$CODE" -drive if=pflash,format=raw,file="$vars" \
        $INPUT $* -nic none -display none "${con[@]}" $([ -n "${ALLOW_REBOOT:-}" ] || echo -no-reboot) -monitor unix:"$W/mon.sock",server,nowait >/dev/null 2>&1 &
    QPID=$!
}
wait_for() {  # TEXT COUNT SECONDS (times SLOW)
    for _ in $(seq $(($3 * 2 * SLOW))); do
        [ "$(log | grep -ac -- "$1")" -ge "$2" ] && return 0
        kill -0 $QPID 2>/dev/null || break
        sleep 0.5
    done
    [ "$(log | grep -ac -- "$1")" -ge "$2" ] && return 0
    echo "FAIL: no \"$1\" (x$2) within $(($3 * SLOW)) s"; fail=1; return 1
}
keymap() {
    python3 - "$1" <<'PY'
import sys
m={' ':'spc','\n':'ret','-':'minus','=':'equal','[':'bracket_left',']':'bracket_right',';':'semicolon',"'":'apostrophe','`':'grave_accent','\\':'backslash',',':'comma','.':'dot','/':'slash'}
sh={'!':'1','@':'2','#':'3','$':'4','%':'5','^':'6','&':'7','*':'8','(':'9',')':'0','_':'minus','+':'equal','{':'bracket_left','}':'bracket_right',':':'semicolon','"':'apostrophe','~':'grave_accent','|':'backslash','<':'comma','>':'dot','?':'slash'}
out=[]
for c in sys.argv[1]:
    if c.isupper(): out.append('shift-'+c.lower())
    elif c.isalnum(): out.append(c)
    elif c in m: out.append(m[c])
    elif c in sh: out.append('shift-'+m.get(sh[c],sh[c]))
print(' '.join(out))
PY
}
# (SERIAL_IN: keys a terminal sends as bytes go to the serial port)
serial() { printf '%s' "$1" | socat - UNIX-CONNECT:"$W/ser.sock" >/dev/null; }
keys() {
    for k in "$@"; do
        if [ $SERIAL_IN -eq 1 ]; then
            case $k in
            up) serial $'\e[A' ;; down) serial $'\e[B' ;; end) serial $'\e[F' ;; home) serial $'\e[H' ;;
            ret) serial $'\r' ;; esc) serial $'\e' ;; spc) serial ' ' ;;
            ?) serial "$k" ;;
            *) echo "sendkey $k" | socat - UNIX-CONNECT:"$W/mon.sock" >/dev/null ;;
            esac
        else
            echo "sendkey $k" | socat - UNIX-CONNECT:"$W/mon.sock" >/dev/null
        fi
        sleep 0.12
    done
}
type_text() { if [ $SERIAL_IN -eq 1 ]; then serial "${1//$'\n'/$'\r'}"; else keys $(keymap "$1"); fi; }
answer() { wait_for "$1" 1 "${3:-30}" && type_text "$2"; }  # PROMPT TEXT [SECONDS]
wait_end() { for _ in $(seq $(($1 * 2 * SLOW))); do kill -0 $QPID 2>/dev/null || { QPID=""; return 0; }; sleep 0.5; done; echo "FAIL: QEMU still running"; kill $QPID; QPID=""; fail=1; }
stop_qemu() { [ -n "$QPID" ] && kill $QPID 2>/dev/null; wait $QPID 2>/dev/null; QPID=""; }
expect() { log | grep -aqF -- "$1" || { echo "FAIL: expected \"$1\""; fail=1; }; }
expect_re() { log | grep -aqE -- "$1" || { echo "FAIL: expected /$1/"; fail=1; }; }
# A partition of a disk image: its first and last block
part_range() { python3 - "$1" "$2" <<'PY'
import struct, sys
d = open(sys.argv[1], 'rb'); d.seek(1024 + (int(sys.argv[2]) - 1) * 128 + 32)
first, last = struct.unpack('<QQ', d.read(16)); print(first, last)
PY
}
fsck_part() {  # IMAGE N LABEL
    read -r first last < <(part_range "$1" "$2")
    # (sparse: the filesystem's free space takes no room here)
    dd if="$1" of="$W/part.img" bs=512 skip=$first count=$((last - first + 1)) conv=sparse status=none
    if e2fsck -fn "$W/part.img" > "$W/fsck.out" 2>&1; then echo "$3: e2fsck clean"; else echo "FAIL: $3: e2fsck"; cat "$W/fsck.out"; fail=1; fi
    rm -f "$W/part.img"
}
fat_part() {  # IMAGE N LABEL: the host's fsck.fat
    read -r first last < <(part_range "$1" "$2")
    dd if="$1" of="$W/part.img" bs=512 skip=$first count=$((last - first + 1)) conv=sparse status=none
    if fsck.fat -n "$W/part.img" > "$W/fsck.out" 2>&1; then echo "$3: fsck.fat clean"; else echo "FAIL: $3: fsck.fat"; cat "$W/fsck.out"; fail=1; fi
    rm -f "$W/part.img"
}
win_sums() {  # the "Windows" partitions' contents: the data partition and the whole EFI partition, byte for byte
    read -r f1 l1 < <(part_range "$1" 1); read -r f2 l2 < <(part_range "$1" 2)
    { dd if="$1" bs=512 skip=$f2 count=$((l2 - f2 + 1)) status=none | sha256sum
      dd if="$1" bs=512 skip=$f1 count=$((l1 - f1 + 1)) status=none | sha256sum
      dd if="$1" of="$W/esp.part" bs=512 skip=$f1 count=$((l1 - f1 + 1)) status=none
      mcopy -n -i "$W/esp.part" ::/EFI/Microsoft/Boot/bootmgfw.efi - | sha256sum
      mcopy -n -i "$W/esp.part" ::/EFI/BOOT/$FALLBACK - | sha256sum; } | cut -d' ' -f1 | tr '\n' ' '
}
LOGIN="login: "

if part A1; then
echo "== A1: install on the empty NVMe disk from the menu's Install entry"
start_qemu "$W/vars-a.fd" $LIVE $NVME
if wait_for "rboot: booting rustica in 2 s" 1 60; then
    # (from the default, rustica, down to install: as many rows as rboot's
    # list has between them; the release medium has its desktop entry too.
    # Not "^rboot:": the RISC-V firmware's "Press ESCAPE" ends no line)
    ents=" $(log | sed -n 's/.*rboot: [0-9]* entries: //p' | head -1 | tr -d '\r') "
    pre=${ents%% install *}; from=${ents%% rustica *}
    if [ $SERIAL_IN -eq 1 ]; then
        # (the entry's digit: one byte, where an arrow key is an escape
        # sequence the firmware's terminal must put back together)
        keys $(( $(wc -w <<< "$pre") + 1 ))
    else
        for _ in $(seq $(( $(wc -w <<< "$pre") - $(wc -w <<< "$from") ))); do keys down; done
        keys ret
    fi
    # (the hardware screen: what of this computer is not fully supported)
    answer "Press Enter to go on" $'\n' 120
    answer "Edition" $'\n' 30
    answer "Keyboard layout" $'\n' 30
    answer "Host name" $'testbox\n'
    answer "Time zone" $'Europe/Berlin\n'
    answer "Full name" $'Alice Test\n'
    answer "User name" $'alice\n'
    answer "Password for alice" $'secret1\n'
    answer "The same again" $'secret1\n'
    answer "Lock root" $'\n'
    answer "The disk to install on" $'\n' 60
    answer "Choice" $'\n'
    answer "Type install" $'install\n'
    answer "Type its name" $'nvme0n1\n'
    answer "Restart now" $'\n' 300
fi
wait_end 60
log | sed -n '/====== The installation/,$p' | grep -av "^\s*$" | head -30
expect_re "[0-9]  nvme0n1 +[0-9.]+[MG]"
expect "The installation medium: not offered"
expect "How to install on nvme0n1"
expect "  - ERASE the disk: a new partition table; everything on it is lost"
expect "  - create nvme0n1p1: EFI system partition, 256M, FAT32"
expect "  - create nvme0n1p2: \"Rustica boot\", 1.0G, FAT32 (kernels and system images)"
expect "Boot: rboot on the EFI partition, the kernel and system image on the boot partition"
expect "nvme0n1: writes allowed"
expect "Edition: server; the system image $V1, installed as packages (rpg)"
expect "Rustica Server is installed on nvme0n1."
expect "This computer"
expect "\"Rustica\" is first in the boot order."
fi

if part A2; then
echo "== A2: the disk alone: rboot, the login prompt; a file; rpg knows the image; an upgrade; sudo poweroff"
start_qemu "$W/vars-a.fd" $NVME $REPO
if answer "testbox $LOGIN" $'alice\n' 120; then
    answer "Password: " $'secret1\n'
    answer "alice@" $'id; cat /etc/timezone; echo kept > notes; mount | grep nvme; bootctl list; rpg list --installed; rpg verify; rpg boot list\n'
    wait_for "alice@" 2 120 && type_text $'echo secret1 | sudo -S sh -c "grep rpg.boot: /var/log/install.log; grep fsck.fat /var/log/system.log; mount \\$(blkid -L RPGREPO) /mnt && sh /mnt/upgrade.sh; test -d /boot/rustica/rustica/staging && echo STAGING-\\$(ls -A /boot/rustica/rustica/staging | wc -l)"; echo UPGRADED-$((40+2))\n'
    wait_for "UPGRADED-42" 1 300 && type_text $'sudo poweroff\n'
    answer "assword" $'secret1\n'
fi
wait_end 60
log | grep -a "rboot: booting rustica (\|uid=\|nvme0n1p\|rustica \|power-off\|fsck.fat\|STAGING-" | head -16
expect "root=UUID="
expect "nvme=rw panic=10)"
expect "uid=1000(alice) gid=1000(alice) groups=1000(alice),27(sudo)"
expect "Europe/Berlin"
expect "/dev/nvme0n1p3 on / type ext4 (rw)"
expect "/dev/nvme0n1p1 on /boot/efi type vfat (rw)"
expect "/dev/nvme0n1p2 on /boot/rustica type vfat (rw)"
expect "Rustica Server  (default)  (selected)"
expect "rpg boot: Rustica Server $V1 (the server edition)"
expect_re "rustica-system-$V1RE +$V1RE +$PKG_ARCH +the Rustica system image $V1RE"
expect_re "rustica-server +$V1RE +all +Rustica's server edition"
expect "rustica-system-$V1: $((1 + V1_SLIM)) files as installed"
expect_re "newest +$V1RE "
expect "file:///mnt/repo redfox: 5 packages"
expect "rustica-system: $V1 -> $V2 (0 files)"
expect "rpg boot: Rustica Server $V2 (the server edition); 1 previous image in the menu; $V2 starts next, 3 tries before the previous one is used again"
expect_re "previous +$V1RE "
expect "init: power-off"
# B6: the boot partition checked at startup (fstab's pass 2); the image's
# files written in its staging folder, which is empty afterwards
expect "nvme0n1p2 (/boot/rustica): fsck.fat: clean"
expect "STAGING-0"
fi

if part A3; then
echo "== A3: again: the new image starts (counted, then good), the previous one in the menu; the file is there; the next image, made to fail"
# B6: the boot partition damaged as a power cut while writing can leave it
# (scripts/fat-damage.py): the startup's check repairs it
read -r bf _ < <(part_range "$W/nvme.img" 2)
BP="$W/nvme.img@@$((bf * 512))"
echo cut > "$W/cut.txt"
mcopy -o -i "$BP" "$W/cut.txt" ::/rustica/cut.txt
python3 scripts/fat-damage.py "$BP" lost 3 differ extend "$(mshowfat -i "$BP" ::/rustica/cut.txt | grep -o '<[0-9]*' | tr -d '<')"
start_qemu "$W/vars-a.fd" $NVME $REPO
if answer "testbox $LOGIN" $'alice\n' 120; then
    answer "Password: " $'secret1\n'
    answer "alice@" $'cat notes; bootctl list; rpg list --installed | grep system; rpg boot status; ls /boot/efi/loader/entries\n'
    wait_for "alice@" 2 120 && type_text $'echo secret1 | sudo -S sh -c "grep -a -e corrected -e fsck.fat /var/log/system.log; mount \\$(blkid -L RPGREPO) /mnt && sh /mnt/upgrade2.sh"; echo UPGRADED-$((40+2))\n'
    wait_for "UPGRADED-42" 1 300 && type_text $'sudo poweroff\n'
    answer "assword" $'secret1\n'
fi
wait_end 60
expect "kept"
expect "rboot: booting rustica (\\EFI\\Rustica\\rustux-$V2.efi root="
expect "rboot: rustica: try 1 of 3 (rustica+2-1.conf)"
expect "Rustica $V1 (previous)"
expect "rustica-$V1-recovery"
expect "rustica-recovery"
expect_re "rustica-system-$V2RE +$V2RE"
expect "Running: $V2 (/EFI/Rustica/rustux-$V2.efi)"
expect_re "newest +$V2RE +good: it started"
expect "rpg: two system images are kept (the newest and the running one): removing rustica-system-$V1"
expect "$V3 starts next, 3 tries before the previous one is used again"
expect_re "newest +$V3RE +new: starts next \(3 tries\)"
expect "rustica+3.conf"
expect "nvme0n1p2 (/boot/rustica): fsck.fat repaired it (above)"
expect "/RUSTICA/CUT.TXT: 4 bytes in a chain of 2 clusters, cut to 1: corrected"
expect "FAT copy 2 differs from the first: corrected"
expect_re "[0-9]+ clusters were in use but belonged to no file \(lost, now free\): corrected"
fi

if part A4; then
echo "== A4: $V3 fails to start three times (panic=10 restarts it); rboot falls back to $V2"
ALLOW_REBOOT=1 start_qemu "$W/vars-a.fd" $NVME
if wait_for "rboot: rustica failed to start: rustica-$V2 instead" 1 600 && answer "testbox $LOGIN" $'alice\n' 120; then
    answer "Password: " $'secret1\n'
    answer "alice@" $'cat notes; rpg boot status; bootctl list; sudo -S poweroff\n'
    sleep 1; type_text $'secret1\n'
fi
wait_end 60
log | grep -a "^rboot: \|PANIC\|Restarting" | head -16
expect "rboot: rustica: try 1 of 3 (rustica+2-1.conf)"
expect "rboot: rustica: try 2 of 3 (rustica+1-2.conf)"
expect "rboot: rustica: try 3 of 3 (rustica+0-3.conf)"
expect "[PANIC] panicked at src/"
expect "crash=boot on the command line"
expect "Restarting in 10 s (panic=10)"
expect "rboot: booting rustica-$V2 (\\EFI\\Rustica\\rustux-$V2.efi"
expect "Running: $V2 (/EFI/Rustica/rustux-$V2.efi)"
expect_re "newest +$V3RE +FAILED to start \(3 tries\): not started by default"
expect_re "previous +$V2RE +good: it started"
expect "Rustica Server (failed to start)"
expect "kept"
fsck_part "$W/nvme.img" 3 "A: nvme0n1p3"
# (B6: after the upgrades and the repair, dosfstools agrees with ours)
fat_part "$W/nvme.img" 2 "A: nvme0n1p2 (the boot partition)"
fi

if part B; then
echo "== B: replace that Rustica from the live session"
start_qemu "$W/vars-a.fd" $LIVE $NVME
if wait_for "rboot: booting rustica in 2 s" 1 60 && wait_for "rustux:/root > " 1 120; then
    # twice: the second time reuses the firmware entry of the first
    type_text $'rustica-install --disk nvme0n1 --mode replace --edition desktop --user carol --password pw2 --hostname again --yes --no-reboot\n'
    wait_for "installed on nvme0n1" 1 240
    type_text $'rustica-install --disk nvme0n1 --mode replace --edition desktop --user carol --password pw2 --hostname again --yes --no-reboot; echo COUNT=$(efibootmgr | grep -c Rustica); poweroff\n'
fi
wait_end 300
log | sed -n '/====== The installation/,/installed on/p' | head -20
expect "  - keep nvme0n1p1 (EFI"
expect "  - FORMAT nvme0n1p2 (1.0G) as the boot partition (FAT32)"
expect "  - FORMAT nvme0n1p3"
expect "Edition: desktop; the system image $V1, installed as packages (rpg)"
expect "Rustica Desktop is installed on nvme0n1."
expect "COUNT=1"
start_qemu "$W/vars-a.fd" $NVME
# The desktop edition: the graphical login by default; the text console
# (Ctrl+Alt+F1) has its own
if wait_for "rboot: booting rustica-desktop (.EFI.Rustica.rustux-$V1.efi" 1 120 && wait_for "again $LOGIN" 1 120; then
    sleep 5; keys ctrl-alt-f1; sleep 1
    type_text $'carol\n' 
    answer "Password: " $'pw2\n'
    answer "carol@" $'ls /home; grep -c alice /etc/passwd; sudo -S poweroff\n'
    sleep 1; type_text $'pw2\n'
fi
wait_end 60
log | sed -n '/carol@/,$p' | head -5
expect "carol"
fsck_part "$W/nvme.img" 3 "B: nvme0n1p3"
fi

part C || part D && BEFORE=$(win_sums "$W/dual.img")
if part C; then
echo "== C: alongside \"Windows\" (a dry run first)"
SUM0=$(sha256sum < "$W/dual.img")
start_qemu "$W/vars-c.fd" $LIVE $DUAL
if wait_for "rboot: booting rustica in 2 s" 1 60 && wait_for "rustux:/root > " 1 120; then
    type_text $'lsblk; rustica-install --dry-run --disk auto --mode alongside --user bob --password pw3 --yes; poweroff\n'
fi
wait_end 120
SUM1=$(sha256sum < "$W/dual.img")
log | sed -n '/====== The installation/,/Dry run/p' | head -20
expect "Dry run: nothing was written."
# Windows' EFI partition is not used (Rustica makes its own) and stays as it is
expect_re "  - vd[a-z]1 \(vfat.*\): untouched"
expect_re "  - create vd[a-z]3: EFI system partition, 100M, FAT32"
expect_re "  - create vd[a-z]4: \"Rustica boot\", 1.0G, FAT32"
expect "Windows Boot Manager"
[ "$SUM0" = "$SUM1" ] || { echo "FAIL: the dry run changed the disk"; fail=1; }
start_qemu "$W/vars-c.fd" $LIVE $DUAL
if wait_for "rboot: booting rustica in 2 s" 1 60 && wait_for "rustux:/root > " 1 120; then
    type_text $'rustica-install --disk auto --mode alongside --user bob --password pw3 --hostname dual --yes --no-reboot; poweroff\n'
fi
# (rpg writes the image, now ~83 MB, to the FAT partition: about 20
# minutes under QEMU on a 2-processor machine; 2026-12-03 it outgrew the 20
# minutes this waited, a test limit and not a hang)
wait_end 2400
expect "Rustica Server is installed on vd"
expect "the hardware clock keeps local time"
AFTER=$(win_sums "$W/dual.img")
[ "$BEFORE" = "$AFTER" ] && echo "Windows' partitions are unchanged, byte for byte" || { echo "FAIL: Windows' data or boot files changed"; fail=1; }
echo "-- the menu: Windows"
start_qemu "$W/vars-c.fd" $DUAL
if wait_for "rboot: booting rustica in 5 s" 1 90; then
    log | grep -a "rboot: [0-9]* entries"
    # (Windows is the entry before the last, the firmware setup)
    if [ $SERIAL_IN -eq 1 ]; then
        keys $(( $(log | sed -n 's/.*rboot: \([0-9]*\) entries: .*/\1/p' | tail -1) - 1 ))
    else
        keys end up ret
    fi
fi
wait_end 60
expect "auto-windows"
expect "FAKEOS \\EFI\\Microsoft\\Boot\\bootmgfw.efi"
echo "-- and Rustica by default"
start_qemu "$W/vars-c.fd" $DUAL
if answer "dual $LOGIN" $'bob\n' 120; then
    answer "Password: " $'pw3\n'
    answer "bob@" $'cat /etc/adjtime | tail -1; sudo -S poweroff\n'
    sleep 1; type_text $'pw3\n'
fi
wait_end 60
expect "LOCAL"
fsck_part "$W/dual.img" 5 "C: the root"
fi

if part D; then
echo "== D: the power cut during the installation"
start_qemu "$W/vars-d.fd" $LIVE $CUT
if wait_for "rboot: booting rustica in 2 s" 1 60 && wait_for "rustux:/root > " 1 120; then
    type_text $'rustica-install --disk auto --mode alongside --user bob --password pw3 --yes --no-reboot\n'
    wait_for "Setting up the root filesystem" 1 120
fi
stop_qemu
echo "-- power cut after: $(log | grep -a "^Setting up\|^Making\|^Installing" | tail -1)"
start_qemu "$W/vars-d.fd" $CUT
wait_for "FAKEOS" 1 90
wait_end 30
expect "FAKEOS \\EFI\\BOOT\\$FALLBACK"
[ "$BEFORE" = "$(win_sums "$W/dual-cut.img")" ] || { echo "FAIL: Windows' data or boot files changed (power cut)"; fail=1; }
fi

if part E; then
echo "== E: an EFI partition too small for Rustica"
SUM0=$(sha256sum < "$W/small.img")
start_qemu "$W/vars-e.fd" $LIVE -drive file=$W/small.img,if=none,id=s,format=raw -device virtio-blk-pci,drive=s
if wait_for "rboot: booting rustica in 2 s" 1 60 && wait_for "rustux:/root > " 1 120; then
    type_text $'rustica-install --disk auto --mode alongside --user bob --password pw3 --yes --no-reboot; poweroff\n'
fi
wait_end 120
log | grep -a "rustica-install:" | head -3
# (Windows' small EFI partition does not matter now: the free space does)
expect "not enough free space"
[ "$SUM0" = "$(sha256sum < "$W/small.img")" ] && echo "nothing was written" || { echo "FAIL: the disk changed"; fail=1; }
fi

if part F || part G || part H; then
echo "== F0: the old layout installed on two disks (the installer's manual mode, a root without a boot partition)"
for disk in OLD:oldbox:f FULL:fullbox:h; do
    IFS=: read -r dv host vf <<< "$disk"
    start_qemu "$W/vars-$vf.fd" $LIVE ${!dv}
    if wait_for "rboot: booting rustica in 2 s" 1 60 && wait_for "rustux:/root > " 1 120; then
        type_text "rustica-install --disk nvme0n1 --mode manual --esp nvme0n1p1 --root nvme0n1p2 --user dave --password pw4 --hostname $host --yes --no-reboot && echo INSTALLED-\$((40+2)); poweroff"$'\n'
    fi
    wait_end 900
    expect "Boot: rboot and the kernel in \\EFI\\Rustica on the EFI partition (the earlier layout: no boot partition here)"
    [ "$(log | grep -ac "^INSTALLED-42")" -ge 1 ] || { echo "FAIL: $host not installed"; fail=1; }
done
fi

if part F; then
echo "== F1: the old layout starts; rustica-migrate-boot offers the move; a power cut while it copies"
start_qemu "$W/vars-f.fd" $OLD $REPO
if answer "oldbox $LOGIN" $'dave\n' 120; then
    answer "Password: " $'pw4\n'
    answer "dave@" $'mount | grep nvme0n1; rpg boot status; rustica-migrate-boot status\n'
    # (rustica-migrate-boot refuses while an rpg runs, as the start's update
    # check may: "rpg is changing the system", 0.3.0's test run; so it waits
    # for rpg's lock to go first)
    wait_for "dave@" 2 60 && type_text $'echo pw4 | sudo -S sh -c "while [ -e /var/lib/rpg/lock ]; do sleep 1; done; env MIGRATE_TEST_PAUSE=copy:1 rustica-migrate-boot --yes"\n'
    wait_for "test pause (copy 1)" 1 300
fi
stop_qemu
log | grep -a "rustica-migrate-boot\|old layout" | head -12
expect "/dev/nvme0n1p1 on /boot/efi type vfat (rw)"
expect "The images are on the EFI partition (the old layout)"
expect "This Rustica uses the old layout: its kernels are on the EFI partition."
expect "(The free space on nvme0n1: sudo rustica-migrate-boot status reads its partition table.)"
expect_re "nvme0n1: a boot partition of 1\.0 GiB \(nvme0n1p3\) can be made"
expect "making the boot partition nvme0n1p3 on nvme0n1"
expect "test pause (copy 1)"

echo "== F2: the start undid it; the migration again (rpg refuses meanwhile)"
start_qemu "$W/vars-f.fd" $OLD $REPO
if answer "oldbox $LOGIN" $'dave\n' 120; then
    answer "Password: " $'pw4\n'
    answer "dave@" $'cat /var/log/migrate-boot.log; echo PARTS-$(lsblk | grep -c "nvme0n1p[0-9]")\n'
    wait_for "dave@" 2 60 && type_text $'echo pw4 | sudo -S sh -c "while [ -e /var/lib/rpg/lock ]; do sleep 1; done; rustica-migrate-boot --yes; rpg remove nosuch; rustica-migrate-boot status"; echo MIGRATED-$((40+2)); sudo poweroff\n'
    wait_for "MIGRATED-42" 1 600 && answer "assword" $'pw4\n'
fi
wait_end 120
log | grep -a "rustica-migrate-boot\|PARTS-\|being moved" | head -16
expect "undoing the migration to the boot partition nvme0n1p3: it was interrupted (a power cut?) before it had switched"
expect "undone: this Rustica keeps the old layout (kernels on the EFI partition)"
expect "PARTS-2"
expect "done: restart to start from the boot partition nvme0n1p3."
expect "the kernels are being moved to the boot partition (switched): restart first, then try again; nothing was changed"
expect "A migration to the boot partition is under way: switched (partition nvme0n1p3)."
# (G starts from here: the migration switched, not yet started)
cp --sparse=always "$W/old.img" "$W/old-g.img"; cp "$W/vars-f.fd" "$W/vars-g.fd"

echo "== F3: the boot partition starts (counted); blessed, the old files leave the EFI partition; an upgrade there"
start_qemu "$W/vars-f.fd" $OLD $REPO
if answer "oldbox $LOGIN" $'dave\n' 120; then
    answer "Password: " $'pw4\n'
    answer "dave@" $'while [ -e /var/lib/rustica/migrate-boot ]; do sleep 1; done; tail -2 /var/log/migrate-boot.log; mount | grep nvme0n1; echo ESPFILES-$(ls /boot/efi/EFI/Rustica | wc -l) ESPENTRIES-$(ls /boot/efi/loader/entries | wc -l); rpg boot status; grep boot/rustica /etc/fstab; rpg verify\n'
    wait_for "dave@" 2 180 && type_text $'echo pw4 | sudo -S sh -c "mount \\$(blkid -L RPGREPO) /mnt && sh /mnt/upgrade.sh; echo STAGING-\\$(ls -A /boot/rustica/rustica/staging | wc -l)"; echo UPGRADED-$((40+2)); sudo poweroff\n'
    wait_for "UPGRADED-42" 1 300 && answer "assword" $'pw4\n'
fi
wait_end 120
log | grep -a "rboot: \|ESPFILES\|done: \|STAGING-" | head -16
expect_re "rboot: boot partition [0-9a-f-]+"
expect "rboot: rustica: try 1 of 3 (rustica+2-1.conf)"
expect "done: this Rustica uses the boot partition nvme0n1p3"
expect "/dev/nvme0n1p3 on /boot/rustica type vfat (rw)"
expect "ESPFILES-1 ESPENTRIES-0"
expect_re "newest +$V1RE +good: it started"
expect_re "UUID=[0-9A-F]{4}-[0-9A-F]{4} /boot/rustica vfat rw,nofail 0 2"
expect "rpg boot: Rustica Server $V2 (the server edition); 1 previous image in the menu; $V2 starts next, 3 tries before the previous one is used again"
expect_re "rustica-system-$V1RE: [0-9]+ files as installed"
expect "STAGING-0"
fsck_part "$W/old.img" 2 "F: the root"
fat_part "$W/old.img" 3 "F: the boot partition"
fat_part "$W/old.img" 1 "F: the EFI partition"
fi

if part G; then
echo "== G: the boot partition's image fails three times: rboot falls back to the old layout, and the start undoes the migration"
read -r gf _ < <(part_range "$W/old-g.img" 3)
GP="$W/old-g.img@@$((gf * 512))"
mtype -i "$GP" "::/loader/entries/rustica+3.conf" > "$W/g.conf" && echo "options crash=boot" >> "$W/g.conf" && mcopy -o -i "$GP" "$W/g.conf" "::/loader/entries/rustica+3.conf" || { echo "FAIL: G: no rustica+3.conf on the boot partition"; fail=1; }
G_OLD="-drive file=$W/old-g.img,if=none,id=o,format=raw -device nvme,serial=rustica02,drive=o"
ALLOW_REBOOT=1 start_qemu "$W/vars-g.fd" $G_OLD
if wait_for "rboot: rustica failed to start: rustica-oldlayout instead" 1 600 && answer "oldbox $LOGIN" $'dave\n' 120; then
    answer "Password: " $'pw4\n'
    answer "dave@" $'tail -2 /var/log/migrate-boot.log; echo PARTS-$(lsblk | grep -c "nvme0n1p[0-9]") FSTAB-$(grep -c boot/rustica /etc/fstab) STATE-$(ls /var/lib/rustica | grep -c migrate); rpg boot status; sudo -S poweroff\n'
    sleep 1; type_text $'pw4\n'
fi
wait_end 120
log | grep -a "^rboot: \|PARTS-\|undo" | head -16
expect "rboot: rustica: try 3 of 3 (rustica+0-3.conf)"
expect "rboot: booting rustica-oldlayout ("
expect "undoing the migration to the boot partition nvme0n1p3: the boot partition's image did not start (rboot started the old layout's)"
expect "undone: this Rustica keeps the old layout (kernels on the EFI partition)"
expect "PARTS-2 FSTAB-0 STATE-0"
expect "The images are on the EFI partition (the old layout)"
fsck_part "$W/old-g.img" 2 "G: the root"
fat_part "$W/old-g.img" 1 "G: the EFI partition"
fi

if part H; then
echo "== H: the old layout without free space: nothing changes"
TABLE0=$( { head -c $((34 * 512)) "$W/full.img"; tail -c $((33 * 512)) "$W/full.img"; } | sha256sum)
start_qemu "$W/vars-h.fd" $FULL
if answer "fullbox $LOGIN" $'dave\n' 120; then
    answer "Password: " $'pw4\n'
    answer "dave@" $'echo pw4 | sudo -S sh -c "while [ -e /var/lib/rpg/lock ]; do sleep 1; done; rustica-migrate-boot --yes"; echo PARTS-$(lsblk | grep -c "nvme0n1p[0-9]"); sudo -S poweroff\n'
    sleep 1; type_text $'pw4\n'
fi
wait_end 120
log | grep -a "rustica-migrate-boot" | head -6
expect "nvme0n1 has no free space outside its partitions; a boot partition needs"
expect "This Rustica keeps the old layout (kernels on the EFI partition), which keeps getting updates. Making room would mean shrinking a partition (the root filesystem); rustica-migrate-boot does not resize partitions."
expect "PARTS-2"
[ "$TABLE0" = "$( { head -c $((34 * 512)) "$W/full.img"; tail -c $((33 * 512)) "$W/full.img"; } | sha256sum)" ] && echo "H: the partition table is as it was" || { echo "FAIL: H: the partition table changed"; fail=1; }
fi

[ $fail = 0 ] && echo "run-install-test: all checks passed"
exit $fail

#!/bin/bash
# A released live image's installation, upgraded to a new build and moved
# to the boot partition (2026-12-18; docs/BOOT.md "Migrating", TESTS.md):
#
#   scripts/run-release-migrate-test.sh OLD.img REPODIR PUBKEY.pem [SUITE]
#
# OLD.img: a released x86-64 live image of the old layout (0.2.54: a copy,
# never the published file); REPODIR: the repository of the new build
# (release.sh --test DIR: DIR/html/download/rustica), signed with the key
# whose public half is PUBKEY.pem; SUITE: testing (default) or redfox.
#
# Four QEMU boots (x86-64, OVMF):
#  1. OLD.img's live session (its menu: Try Rustica Server): its installer,
#     manual mode, onto a disk with an EFI partition (512 MiB), a root
#     (2 GiB) and 1.3 GiB free after them: the old layout;
#  2. that disk: the old rpg takes the key (rpg key add), the repository as
#     its source (a second disk), upgrades (once more if the first left the
#     image out: 0.2.54's FAT driver sometimes fails that write; NOTE:
#     lines say so);
#  3. the new build starts (from the EFI partition); rustica-migrate-boot
#     status, then the migration;
#  4. the boot partition starts (counted), is blessed, the old files leave
#     the EFI partition; rpg verify, rpg boot status.
# Then the host's e2fsck and fsck.fat.
#
# An old image of the new layout (0.2.55 on: its EFI partition holds
# EFI/Rustica/system.img, the split kernel's image; 2026-12-20) installs
# with --mode erase on an empty disk, upgrades the same way, and its third
# boot is the new build from the boot partition (counted, then good),
# rpg verify; every partition clean on the host. No migration.
#
# KEEP_WORK=1, LOGDIR=DIR as in
# run-install-test.sh. 2 GiB of memory (MEM=): 0.2.54's live session runs
# out of 1 GiB while its rpg installs (fixed in B4, after 0.2.54).
set -u
cd "$(dirname "$0")/.."
OLD=${1:?OLD.img} REPO=${2:?REPODIR} PEM=${3:?PUBKEY.pem} SUITE=${4:-testing}
CODE="" VARS=""
for d in /usr/share/OVMF /usr/share/edk2/ovmf /usr/share/edk2-ovmf/x64 /usr/share/qemu; do
    for s in _4M ""; do
        if [ -z "$CODE" ] && [ -f "$d/OVMF_CODE$s.fd" ] && [ -f "$d/OVMF_VARS$s.fd" ]; then CODE=$d/OVMF_CODE$s.fd; VARS=$d/OVMF_VARS$s.fd; fi
    done
done
[ -n "$CODE" ] || { echo "OVMF not found"; exit 2; }
export PATH=$PATH:/sbin:/usr/sbin
for t in qemu-system-x86_64 mkfs.fat fsck.fat mcopy e2fsck socat python3; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
case $(realpath -m "$OLD") in /var/www/*) echo "use a copy of the released image, not the published file"; exit 2 ;; esac
. scripts/rpg-host.sh
NEWV=$(find "$REPO/pool" -name 'rustica-system-*_*_x86_64.rpg' -printf '%f\n' | cut -d_ -f2 | rpg_newest)
[ -n "$NEWV" ] || { echo "$REPO: no x86-64 system image"; exit 2; }

W=$(mktemp -d)
QPID=""
BOOTN=0
[ -n "${LOGDIR:-}" ] && mkdir -p "$LOGDIR"
keep_log() { [ -n "${LOGDIR:-}" ] && [ -f "$W/dbg.log" ] && BOOTN=$((BOOTN + 1)) && cp "$W/dbg.log" "$LOGDIR/boot$BOOTN.log"; return 0; }
cleanup() { [ -n "$QPID" ] && kill $QPID 2>/dev/null; keep_log; if [ -n "${KEEP_WORK:-}" ]; then echo "work folder kept: $W"; else rm -rf "$W"; fi; }
trap cleanup EXIT
fail=0

# ---- the disks ----
cp --sparse=always "$OLD" "$W/live.img"
truncate -s 512M "$W/esp.fat"; mkfs.fat -F 32 -n ESP "$W/esp.fat" >/dev/null
truncate -s 2G "$W/root.img"
python3 scripts/gpt-wrap.py --disk 7 "$W/disk.img" esp:"$W/esp.fat" linux:"$W/root.img" free:1300 && rm -f "$W/esp.fat" "$W/root.img"
mkdir -p "$W/r"
cp -r "$REPO" "$W/r/repo"; cp "$PEM" "$W/r/test.pem"
cat > "$W/r/upgrade.sh" <<UP
rpg key add /mnt/test.pem rpg-test
rpg source remove 1
rm -f /etc/rpg/sources.list.d/drivers.list
rpg source add file:///mnt/repo $SUITE main
rpg update
rpg upgrade -y
# (0.2.54's FAT driver sometimes fails to write the image to the EFI
# partition: rpg then changes nothing and says so; a second rpg upgrade,
# as its message invites, is what a user does. Counted: RETRIED)
rpg list --installed | grep -q "^rustica-system-$NEWV " || { echo "UPGRADE-RETRIED-1"; rpg upgrade -y; }
rpg list --installed | grep -q "^rustica-system-$NEWV " || { echo "UPGRADE-RETRIED-2"; rpg upgrade -y; }
rpg boot list
UP
# (UPGRADE_FROM: the upgrade alone, no second try in it)
cat > "$W/r/upgrade1.sh" <<UP
rpg key add /mnt/test.pem rpg-test
rpg source remove 1
rm -f /etc/rpg/sources.list.d/drivers.list
rpg source add file:///mnt/repo $SUITE main
rpg update
rpg upgrade -y
rpg list --installed | grep -q "^rustica-system-$NEWV " && echo FIRST-OK || echo FIRST-FAILED
UP
cat > "$W/r/upgrade2.sh" <<UP
rpg upgrade -y
rpg list --installed | grep -q "^rustica-system-$NEWV " && echo SECOND-OK || echo SECOND-FAILED
rpg boot status
UP
truncate -s $(( $(du -sm "$W/r" | cut -f1) + 64 ))M "$W/repo.fat"
mkfs.fat -F 32 -n RPGREPO "$W/repo.fat" >/dev/null
mcopy -i "$W/repo.fat" -s "$W/r/repo" "$W/r/test.pem" "$W/r/upgrade.sh" "$W/r/upgrade1.sh" "$W/r/upgrade2.sh" :: || { echo "mcopy failed"; exit 2; }
LIVE="-drive file=$W/live.img,if=none,id=l,format=raw -device virtio-blk-pci,drive=l,bootindex=0"
DISK="-drive file=$W/disk.img,if=none,id=n,format=raw -device nvme,serial=rustica09,drive=n"
REPOD="-drive file=$W/repo.fat,if=none,id=r,format=raw -device virtio-blk-pci,drive=r"

log() { sed 's/\x1b\[[0-9;]*[a-zA-Z]//g' "$W/dbg.log" 2>/dev/null; }
start_qemu() {
    [ -f "$W/vars.fd" ] || cp "$VARS" "$W/vars.fd"
    keep_log
    rm -f "$W/dbg.log" "$W/mon.sock"
    qemu-system-x86_64 -machine q35 -m ${MEM:-2G} -smp 2 \
        -drive if=pflash,format=raw,readonly=on,file="$CODE" -drive if=pflash,format=raw,file="$W/vars.fd" \
        $* -nic none -display none -debugcon file:"$W/dbg.log" -no-reboot -monitor unix:"$W/mon.sock",server,nowait >/dev/null 2>&1 &
    QPID=$!
}
wait_for() {  # TEXT COUNT SECONDS
    for _ in $(seq $(($3 * 2))); do
        [ "$(log | grep -ac -- "$1")" -ge "$2" ] && return 0
        kill -0 $QPID 2>/dev/null || break
        sleep 0.5
    done
    [ "$(log | grep -ac -- "$1")" -ge "$2" ] && return 0
    echo "FAIL: no \"$1\" (x$2) within $3 s"; fail=1; return 1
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
keys() { for k in "$@"; do echo "sendkey $k" | socat - UNIX-CONNECT:"$W/mon.sock" >/dev/null; sleep 0.12; done; }
type_text() { keys $(keymap "$1"); }
answer() { wait_for "$1" 1 "${3:-30}" && type_text "$2"; }
wait_end() { for _ in $(seq $(($1 * 2))); do kill -0 $QPID 2>/dev/null || { QPID=""; return 0; }; sleep 0.5; done; echo "FAIL: QEMU still running"; kill $QPID; QPID=""; fail=1; }
expect() { log | grep -aqF -- "$1" || { echo "FAIL: expected \"$1\""; fail=1; }; }
expect_re() { log | grep -aqE -- "$1" || { echo "FAIL: expected /$1/"; fail=1; }; }
part_range() { python3 - "$1" "$2" <<'PY'
import struct, sys
d = open(sys.argv[1], 'rb'); d.seek(1024 + (int(sys.argv[2]) - 1) * 128 + 32)
print(*struct.unpack('<QQ', d.read(16)))
PY
}
check_part() {  # N LABEL ext4|fat
    read -r first last < <(part_range "$W/disk.img" "$1")
    dd if="$W/disk.img" of="$W/part.img" bs=512 skip=$first count=$((last - first + 1)) conv=sparse status=none
    if [ "$3" = ext4 ]; then e2fsck -fn "$W/part.img" > "$W/fsck.out" 2>&1; else fsck.fat -n "$W/part.img" > "$W/fsck.out" 2>&1; fi && echo "$2: clean" || { echo "FAIL: $2"; cat "$W/fsck.out"; fail=1; }
    rm -f "$W/part.img"
}
LOGIN="login: "
OLDV=$(python3 - "$W/live.img" <<'PY'
import struct, sys
d = open(sys.argv[1], 'rb'); d.seek(1024 + 32); print(struct.unpack('<Q', d.read(8))[0])
PY
)
LIVEOFF=$((OLDV * 512))
OLDV=$(mdir -b -i "$W/live.img@@$LIVEOFF" ::/rustica/packages | sed -n 's|.*/rustica-system-\([^_/]*\)_.*|\1|p' | head -1)
NEWL=0
mdir -b -i "$W/live.img@@$LIVEOFF" ::/EFI/Rustica/system.img >/dev/null 2>&1 && NEWL=1
echo "the old image: $OLDV ($OLD$([ $NEWL = 1 ] && echo ', the boot partition layout')); the new: $NEWV ($REPO, suite $SUITE)"

# ---- UPGRADE_FROM=DIR: only the upgrade, from a disk SAVE_BEFORE_UPGRADE
# saved (2026-12-18: 0.2.54's rpg sometimes fails to write the new image):
# one attempt; the EFI partition looked at from the host (its files with
# their SHA-256, the free space, fsck.fat); after a failure a second
# attempt in a new boot, looked at again. One line: RESULT ...
esp_state() {  # NAME: $W/esp-NAME.{files,free,fsck}
    local first last
    read -r first last < <(part_range "$W/disk.img" 1)
    dd if="$W/disk.img" of="$W/esp.part" bs=512 skip=$first count=$((last - first + 1)) conv=sparse status=none
    local d="$W/esp-$1.d"; rm -rf "$d"; mkdir -p "$d"
    mcopy -s -n -i "$W/esp.part" ::/ "$d/" 2>/dev/null
    (cd "$d" && find . -type f | sort | xargs -r sha256sum) > "$W/esp-$1.files"
    mdir -i "$W/esp.part" :: | sed -n 's/^ *\([0-9 ]*\) bytes free.*/\1/p' | tr -d ' ' > "$W/esp-$1.free"
    fsck.fat -n "$W/esp.part" > "$W/esp-$1.fsck" 2>&1 && echo clean >> "$W/esp-$1.fsck" || echo errors >> "$W/esp-$1.fsck"
    rm -rf "$d" "$W/esp.part"
}
esp_report() {  # NAME BASE
    echo "  ESP after $1: $(cat "$W/esp-$1.free") bytes free (before: $(cat "$W/esp-$2.free")); fsck.fat: $(tail -1 "$W/esp-$1.fsck")"
    diff <(awk '{print $2, $1}' "$W/esp-$2.files") <(awk '{print $2, $1}' "$W/esp-$1.files") | sed -n 's/^[<>] /  &/p'
}
if [ -n "${UPGRADE_FROM:-}" ]; then
    cp --sparse=always "$UPGRADE_FROM/disk.img" "$W/disk.img"; cp "$UPGRADE_FROM/vars.fd" "$W/vars.fd"
    esp_state before
    start_qemu $DISK $REPOD
    if answer "oldbox $LOGIN" $'dave\n' 240; then
        answer "Password: " $'pw4\n'
        answer "dave@" $'echo pw4 | sudo -S sh -c "mount \\$(blkid -L RPGREPO) /mnt && sh /mnt/upgrade1.sh"; echo UPGRADED-$((40+2)); sudo poweroff\n'
        wait_for "UPGRADED-42" 1 2400 && answer "assword" $'pw4\n'
    fi
    wait_end 120
    att1=$(log | grep -ao "^FIRST-[A-Z]*" | head -1); att1=${att1#FIRST-}
    why=$(log | grep -a "nothing was changed" | head -1 | tr -d '\r')
    esp_state first
    att2=-
    if [ "$att1" = FAILED ]; then
        start_qemu $DISK $REPOD
        if answer "oldbox $LOGIN" $'dave\n' 240; then
            answer "Password: " $'pw4\n'
            answer "dave@" $'echo pw4 | sudo -S sh -c "mount \\$(blkid -L RPGREPO) /mnt && sh /mnt/upgrade2.sh"; echo UPGRADED-$((40+2)); sudo poweroff\n'
            wait_for "UPGRADED-42" 1 2400 && answer "assword" $'pw4\n'
        fi
        wait_end 120
        att2=$(log | grep -ao "^SECOND-[A-Z]*" | head -1); att2=${att2#SECOND-}
        esp_state second
    fi
    echo "RESULT first=${att1:-NONE} second=${att2:-NONE}${why:+ ($why)}"
    esp_report first before
    [ "$att1" = FAILED ] && esp_report second before
    exit 0
fi

# Every partition of the disk, checked by its type (the new layout's)
check_all() {
    python3 - "$W/disk.img" <<'PY' > "$W/parts"
import struct, sys, uuid
d = open(sys.argv[1], 'rb')
for i in range(128):
    d.seek(1024 + i * 128); e = d.read(128)
    t = str(uuid.UUID(bytes_le=e[:16]))
    if t == '00000000-0000-0000-0000-000000000000': continue
    kind = {'c12a7328-f81f-11d2-ba4b-00a0c93ec93b': 'fat the-EFI-partition', 'bc13c2ff-59e6-4262-a352-b275fd6f7172': 'fat the-boot-partition',
            '0fc63daf-8483-4772-8e79-3d69d8477de4': 'ext4 the-root'}.get(t, 'other ' + t)
    print(i + 1, kind)
PY
    while read -r n fs name; do
        [ "$fs" = other ] && { echo "partition $n: type $name, not checked"; continue; }
        check_part "$n" "${name//-/ } (p$n)" "$fs"
    done < "$W/parts"
}

if [ $NEWL = 1 ]; then
    truncate -s 4G "$W/disk.img"
    echo "== 1: $OLDV's live session installs Rustica on an empty disk (erase mode: the boot partition layout)"
    start_qemu $LIVE $DISK
    if wait_for "rboot: booting desktop in" 1 90; then
        keys down ret
        if wait_for "rustux:/root > " 1 240; then
            type_text "rustica-install --disk nvme0n1 --mode erase --user dave --password pw4 --hostname oldbox --yes --no-reboot && echo INSTALLED-\$((40+2)); poweroff"$'\n'
        fi
    fi
    wait_end 2400
    log | grep -a "^Boot:\|installed on\|rustica-install:" | head -5
    [ "$(log | grep -ac "^INSTALLED-42")" -ge 1 ] || { echo "FAIL: not installed"; fail=1; }

    echo "== 2: $OLDV installed: its rpg takes the test key and the repository, upgrades to $NEWV"
    start_qemu $DISK $REPOD
    if answer "oldbox $LOGIN" $'dave\n' 240; then
        answer "Password: " $'pw4\n'
        answer "dave@" $'cat /etc/os-release | grep VERSION_ID; rpg boot status\n'
        wait_for "dave@" 2 60 && type_text $'echo pw4 | sudo -S sh -c "mount \\$(blkid -L RPGREPO) /mnt && sh /mnt/upgrade.sh"; echo UPGRADED-$((40+2)); sudo poweroff\n'
        wait_for "UPGRADED-42" 1 2400 && answer "assword" $'pw4\n'
    fi
    wait_end 120
    log | grep -a "VERSION_ID\|rpg\|rustica-system" | grep -v '^dave@' | head -20
    expect "VERSION_ID=$OLDV"
    expect "rustica-system: $OLDV -> $NEWV"
    log | grep -a "^UPGRADE-RETRIED\|; nothing was changed" | sed 's/^/FAIL: /'
    log | grep -aq "^UPGRADE-RETRIED" && fail=1

    echo "== 3: $NEWV starts from the boot partition (counted), is blessed; rpg verify"
    start_qemu $DISK
    if answer "oldbox $LOGIN" $'dave\n' 240; then
        answer "Password: " $'pw4\n'
        answer "dave@" $'cat /etc/os-release | grep VERSION_ID; for i in $(seq 90); do rpg boot status | grep -q "good: it started" && break; sleep 2; done; rpg boot status; mount | grep nvme0n1; rpg verify; echo pw4 | sudo -S poweroff\n'
        wait_for "power-off" 1 400
    fi
    wait_end 120
    log | grep -a "^rboot: \|VERSION_ID\|good\|files as installed" | head -20
    expect "VERSION_ID=$NEWV"
    expect_re "rboot: boot partition [0-9a-f-]+"
    expect_re "rboot: rustica: try 1 of 3"
    expect_re "newest +$NEWV +good: it started"
    expect_re "on /boot/rustica type vfat \(rw\)"
    expect_re "rustica-system-$NEWV: [0-9]+ files as installed"
    check_all
    [ $fail = 0 ] && echo "run-release-migrate-test: all checks passed"
    exit $fail
fi

echo "== 1: $OLDV's live session installs the old layout (manual mode)"
start_qemu $LIVE $DISK
# (its menu: desktop by default; one row down, Try Rustica Server)
if wait_for "rboot: booting desktop in" 1 90; then
    keys down ret
    if wait_for "rustux:/root > " 1 240; then
        type_text "rustica-install --disk nvme0n1 --mode manual --esp nvme0n1p1 --root nvme0n1p2 --user dave --password pw4 --hostname oldbox --yes --no-reboot && echo INSTALLED-\$((40+2)); poweroff"$'\n'
    fi
fi
wait_end 2400
log | grep -a "^Boot:\|installed on\|rustica-install:" | head -5
expect "Rustica Server is installed on nvme0n1."
[ "$(log | grep -ac "^INSTALLED-42")" -ge 1 ] || { echo "FAIL: not installed"; fail=1; }
# SAVE_BEFORE_UPGRADE=DIR: the installed disk (and the firmware's
# variables), just before the upgrade, for UPGRADE_FROM; then stop
if [ -n "${SAVE_BEFORE_UPGRADE:-}" ]; then
    [ $fail = 0 ] || exit 1
    mkdir -p "$SAVE_BEFORE_UPGRADE"
    cp --sparse=always "$W/disk.img" "$SAVE_BEFORE_UPGRADE/disk.img"; cp "$W/vars.fd" "$SAVE_BEFORE_UPGRADE/vars.fd"
    echo "saved: $SAVE_BEFORE_UPGRADE (the installed $OLDV, before its upgrade)"
    exit 0
fi

echo "== 2: $OLDV installed: its rpg takes the test key and the repository, upgrades to $NEWV"
start_qemu $DISK $REPOD
if answer "oldbox $LOGIN" $'dave\n' 240; then
    answer "Password: " $'pw4\n'
    answer "dave@" $'cat /etc/os-release | grep VERSION_ID; rpg boot status; ls /boot/efi/EFI/Rustica\n'
    wait_for "dave@" 2 60 && type_text $'echo pw4 | sudo -S sh -c "mount \\$(blkid -L RPGREPO) /mnt && sh /mnt/upgrade.sh"; echo UPGRADED-$((40+2)); sudo poweroff\n'
    wait_for "UPGRADED-42" 1 2400 && answer "assword" $'pw4\n'
fi
wait_end 120
log | grep -a "VERSION_ID\|rpg\|rustica-system" | grep -v '^dave@' | head -20
expect "VERSION_ID=$OLDV"
expect "rustica-system: $OLDV -> $NEWV"
log | grep -a "^UPGRADE-RETRIED\|; nothing was changed" | sed 's/^/NOTE: /'

echo "== 3: $NEWV starts (the old layout); rustica-migrate-boot status, then the migration"
start_qemu $DISK
if answer "oldbox $LOGIN" $'dave\n' 240; then
    answer "Password: " $'pw4\n'
    answer "dave@" $'cat /etc/os-release | grep VERSION_ID; rpg boot status; rustica-migrate-boot status\n'
    wait_for "dave@" 2 60 && type_text $'echo pw4 | sudo -S sh -c "rustica-migrate-boot status; while [ -e /var/lib/rpg/lock ]; do sleep 1; done; rustica-migrate-boot --yes"; echo MIGRATED-$((40+2)); sudo poweroff\n'
    wait_for "MIGRATED-42" 1 900 && answer "assword" $'pw4\n'
fi
wait_end 120
log | grep -a "rboot: booting\|VERSION_ID\|rustica-migrate-boot\|old layout" | head -20
expect "rustux-$NEWV.efi"
expect "VERSION_ID=$NEWV"
expect "The images are on the EFI partition (the old layout)"
expect "This Rustica uses the old layout: its kernels are on the EFI partition."
expect_re "nvme0n1: a boot partition of [0-9.]+ GiB \(nvme0n1p3\) can be made"
expect "done: restart to start from the boot partition nvme0n1p3."

echo "== 4: the boot partition starts (counted), is blessed; the old files leave the EFI partition"
start_qemu $DISK
if answer "oldbox $LOGIN" $'dave\n' 240; then
    answer "Password: " $'pw4\n'
    answer "dave@" $'while [ -e /var/lib/rustica/migrate-boot ]; do sleep 1; done; cat /var/log/migrate-boot.log; mount | grep nvme0n1; echo ESPFILES-$(ls /boot/efi/EFI/Rustica | wc -l) ESPENTRIES-$(ls /boot/efi/loader/entries | wc -l); ls /boot/rustica/EFI/Rustica /boot/rustica/loader/entries; rpg boot status; rpg verify; echo pw4 | sudo -S poweroff\n'
    wait_for "power-off" 1 300
fi
wait_end 120
log | grep -a "^rboot: \|ESPFILES\|done: \|files as installed" | head -20
expect_re "rboot: boot partition [0-9a-f-]+"
expect "rboot: rustica: try 1 of 3 (rustica+2-1.conf)"
expect "done: this Rustica uses the boot partition nvme0n1p3"
expect "/dev/nvme0n1p3 on /boot/rustica type vfat (rw)"
expect "ESPFILES-1 ESPENTRIES-0"
expect_re "newest +$NEWV +good: it started"
expect_re "rustica-system-$NEWV: [0-9]+ files as installed"
check_part 2 "the root" ext4
check_part 1 "the EFI partition" fat
check_part 3 "the boot partition" fat

[ $fail = 0 ] && echo "run-release-migrate-test: all checks passed"
exit $fail

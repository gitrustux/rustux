#!/bin/bash
# The FAT test against the host's tools (step 14, docs/TESTS.md): boots
# Rustux in QEMU with two FAT disks, has it run
# /usr/share/fat/host-check.sh (a large copy onto a FAT32 made by the
# host's mkfs.fat; mkfs.fat on an empty disk and files on it), then checks
# both disks with the host's fsck.fat and reads every file back with
# mtools. B6 (2026-12-18): two more disks damaged on the host as a power
# cut can (scripts/fat-damage.py): C with what fsck.fat -a repairs (lost
# clusters, FAT copies that differ, chains longer and shorter than their
# files' sizes), checked, repaired and checked again in Rustux, then clean
# for the host's fsck.fat with the files' data kept; D with a cluster used
# twice: fsck.fat -a repairs nothing (D stays byte for byte as it was), and
# mounted from /etc/fstab with pass 2 (as the boot partition is at
# startup) it is mounted read-only. Exit status 0 if all is well.
#
#   scripts/run-fat-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF, mtools, dosfstools (mkfs.fat,
# fsck.fat), socat, python3.
set -u
cd "$(dirname "$0")/.."
ROOT=$PWD
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
[ -f "$EFI" ] || { echo "no kernel at $EFI (build it first)"; exit 2; }
OVMF=""
for p in /usr/share/ovmf/OVMF.fd /usr/share/qemu/OVMF.fd /usr/share/edk2-ovmf/x64/OVMF_CODE.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$p" ] && OVMF=$p && break
done
[ -n "$OVMF" ] || { echo "OVMF firmware not found"; exit 2; }
for t in qemu-system-x86_64 mcopy mformat mkfs.fat fsck.fat socat python3; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
# mtools needs a UTF-8 locale for names outside ASCII
export LC_ALL=C.UTF-8
W=$(mktemp -d)
trap 'kill $Q 2>/dev/null; rm -rf "$W"' EXIT
dd if=/dev/zero of="$W/boot.img" bs=1M count=256 status=none
mformat -i "$W/boot.img" -F ::
mmd -i "$W/boot.img" ::/EFI ::/EFI/BOOT
mcopy -i "$W/boot.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
# Disk A: FAT32 from the host, with files; disk B: zeros
dd if=/dev/zero of="$W/a.img" bs=1M count=256 status=none
mkfs.fat -F 32 -n LINUXA "$W/a.img" > /dev/null
echo "hello from the host" > "$W/hello.txt"
mmd -i "$W/a.img" ::/from-linux
mcopy -i "$W/a.img" "$W/hello.txt" ::/from-linux/hello.txt
mcopy -i "$W/a.img" "$W/hello.txt" ::/from-linux/delete-me.txt
dd if=/dev/zero of="$W/b.img" bs=1M count=256 status=none
mkfs.fat -n BLANKB "$W/b.img" > /dev/null   # only to find it by label
# C and D: damaged (B6)
head -c 100 /dev/urandom > "$W/small"; head -c 20000 /dev/urandom > "$W/large"
for d in c d; do
    truncate -s 64M "$W/$d.img"; mkfs.fat -F 32 -n "DAMAGED${d^^}" "$W/$d.img" > /dev/null 2>&1
    mmd -i "$W/$d.img" ::/rustica
    mcopy -i "$W/$d.img" "$W/small" ::/rustica/cut.txt; mcopy -i "$W/$d.img" "$W/large" ::/rustica/short.bin
    mcopy -i "$W/$d.img" "$W/large" ::/a.bin; mcopy -i "$W/$d.img" "$W/large" ::/b.bin
done
first() { mshowfat -i "$W/$1.img" "::$2" | grep -o '<[0-9]*' | tr -d '<'; }
last() { mshowfat -i "$W/$1.img" "::$2" | grep -o '[0-9]*>' | tr -d '>'; }
python3 scripts/fat-damage.py "$W/c.img" lost 3 differ extend "$(first c /rustica/cut.txt)" cut "$(first c /rustica/short.bin)"
python3 scripts/fat-damage.py "$W/d.img" crosslink "$(last d /a.bin)" "$(first d /b.bin)"
D_SUM=$(sha256sum < "$W/d.img")
qemu-system-x86_64 -machine q35 -m 1G -smp 2 -bios "$OVMF" -drive file="$W/boot.img",format=raw \
    -drive file="$W/a.img",if=none,id=a,format=raw -device virtio-blk-pci,drive=a \
    -drive file="$W/b.img",if=none,id=b,format=raw -device virtio-blk-pci,drive=b \
    -drive file="$W/c.img",if=none,id=c,format=raw -device virtio-blk-pci,drive=c \
    -drive file="$W/d.img",if=none,id=dd,format=raw -device virtio-blk-pci,drive=dd \
    -display none -debugcon file:"$W/console.log" -no-reboot -monitor unix:"$W/mon",server,nowait \
    >/dev/null 2>&1 &
Q=$!
for _ in $(seq 120); do
    grep -aq "rustux.*:.*/root.* > " "$W/console.log" 2>/dev/null && break
    sleep 1
done
keys() {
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
for k in $(keys $'sh /usr/share/fat/host-check.sh\n'); do
    echo "sendkey $k" | socat - UNIX-CONNECT:"$W/mon" > /dev/null
    sleep 0.1
done
for _ in $(seq 600); do
    grep -aq "FATTEST done\|rustux.*> $" "$W/console.log" 2>/dev/null && grep -aq "FATTEST done" "$W/console.log" && break
    sleep 1
done
sleep 2
# B6: C repaired, D left (and mounted read-only from fstab, pass 2)
for k in $(keys $'sh -c \'C=$(blkid -L DAMAGEDC); D=$(blkid -L DAMAGEDD); fsck.fat $C; echo CHECK=$?; fsck.fat -a $C; echo REPAIR=$?; fsck.fat $C; echo AGAIN=$?; fsck.fat -a $D; echo CROSS=$?; echo LABEL=DAMAGEDD /mnt vfat rw 0 2 >> /etc/fstab; mount /mnt; mount | grep /mnt; echo FSCKTEST-DONE-$((40+2))\'\n'); do
    echo "sendkey $k" | socat - UNIX-CONNECT:"$W/mon" > /dev/null
    sleep 0.1
done
for _ in $(seq 120); do grep -aq "FSCKTEST-DONE-42" "$W/console.log" && break; sleep 1; done
sleep 2
kill $Q 2>/dev/null; wait $Q 2>/dev/null
sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\r$//' "$W/console.log" | sed -n '/FATTEST start/,/FATTEST done/p'
fail=0
grep -aq "FATTEST done" "$W/console.log" || { echo "FAIL: the script in Rustux did not finish"; fail=1; }
for d in a b; do
    if fsck.fat -n "$W/$d.img" > "$W/fsck-$d.txt" 2>&1; then
        echo "host fsck.fat disk $d: $(tail -1 "$W/fsck-$d.txt")"
    else
        echo "FAIL: host fsck.fat disk $d:"; cat "$W/fsck-$d.txt"; fail=1
    fi
done
seq 1 2000000 > "$W/seq.txt"
same() { # image, path on it, local file
    rm -f "$W/got"
    mcopy -n -i "$W/$1.img" "::$2" "$W/got" 2>/dev/null && cmp -s "$W/got" "$3" || { echo "FAIL: $1:$2 differs"; fail=1; }
}
same a "/Large Copy/numbers 1.txt" "$W/seq.txt"
same a "/from-linux/Zahlen – drei.txt" "$W/seq.txt"
same a /from-linux/hello.txt "$W/hello.txt"
mtype -i "$W/a.img" ::/from-linux/rustux.txt | grep -q "written by Rustux" || { echo "FAIL: a:/from-linux/rustux.txt"; fail=1; }
mdir -i "$W/a.img" "::/Large Copy/numbers 2.txt" > /dev/null 2>&1 && { echo "FAIL: a: a deleted file is there"; fail=1; }
mdir -i "$W/a.img" ::/from-linux/delete-me.txt > /dev/null 2>&1 && { echo "FAIL: a: a deleted file is there"; fail=1; }
same b /numbers.txt "$W/seq.txt"
mtype -i "$W/b.img" "::/EFI/Rustux Files/deeper/README.txt" | grep -q "made on Rustux" || { echo "FAIL: b: README.txt"; fail=1; }
for name in coreutils tools shell fsd fatfs mount mkfs.fat fsck.fat devmgr lsblk; do
    same a "/Programs from Rustux/$name" "userspace/bin/$name"
    same b "/bin/$name" "userspace/bin/$name"
done
for i in 1 3; do same b "/fill/$i" "$W/seq.txt"; done
mlabel -i "$W/b.img" -s :: 2>/dev/null | grep -q RUSTUXB || { echo "FAIL: b: the label"; fail=1; }
# B6: fsck.fat's repairs (C) and refusal (D)
CON=$(sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\r$//' "$W/console.log")
sed -n '/^CHECK=\|^vd[a-z]: FAT32/,/FSCKTEST-DONE-42/p' <<< "$CON"
for e in "CHECK=4" "fsck.fat -a repairs it" "REPAIR=1" "clusters were in use but belonged to no file (lost, now free): corrected" \
    "FAT copy 2 differs from the first: corrected" "/RUSTICA/CUT.TXT: 100 bytes in a chain of 2 clusters, cut to 1: corrected" \
    "AGAIN=0" "cluster" "so nothing was repaired" "CROSS=4" "has errors fsck.fat cannot repair (above): mounted read-only" "/mnt type vfat (ro)" "FSCKTEST-DONE-42"; do
    grep -aqF -- "$e" <<< "$CON" || { echo "FAIL: expected \"$e\""; fail=1; }
done
grep -aqE "/RUSTICA/SHORT.BIN: 20000 bytes in 1 clusters: the size is now [0-9]+: corrected" <<< "$CON" || { echo "FAIL: short.bin's size"; fail=1; }
if fsck.fat -n "$W/c.img" > "$W/fsck-c.txt" 2>&1; then echo "host fsck.fat disk c (repaired): $(tail -1 "$W/fsck-c.txt")"; else echo "FAIL: host fsck.fat disk c:"; cat "$W/fsck-c.txt"; fail=1; fi
same c /rustica/cut.txt "$W/small"
same c /a.bin "$W/large"
rm -f "$W/got"; mcopy -n -i "$W/c.img" ::/rustica/short.bin "$W/got" 2>/dev/null
cmp -s "$W/got" <(head -c "$(stat -c %s "$W/got" 2>/dev/null || echo 1)" "$W/large") && [ -s "$W/got" ] || { echo "FAIL: c:/rustica/short.bin is not the start of what it was"; fail=1; }
[ "$(sha256sum < "$W/d.img")" = "$D_SUM" ] && echo "disk d: unchanged" || { echo "FAIL: disk d was written"; fail=1; }
[ $fail = 0 ] && echo "run-fat-test: all checks passed"
exit $fail

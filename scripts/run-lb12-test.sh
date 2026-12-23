#!/bin/bash
# LB12's test (AI7, 2026-12-16, docs/LAB.md "AI7", docs/TESTS.md): a
# candidate driver tried on the computer's own hardware, across restarts.
# QEMU with OVMF's code and a variable store of its own (the firmware keeps
# LabTest, LabRunning and LabResult between boots, as a computer does), an
# e1000e card, and two disks:
#   ESP:  rboot, the kernel, an entry "rustica" with root= (as an installed
#         system's; the root is not there, so it runs from memory), so
#         rboot adds "rustica-lab" (root=live lab)
#   data: FAT, LABDATA: mounted on /root/Lab, the project e1k (made here:
#         the network profile cut to three steps, one asking a person;
#         build-1 = the e1000e driver, build-2 = labvar (no driver: it
#         ends at once), build-3 = a candidate changed after signing),
#         signed on the host with a test lab key (its public half goes to
#         /var/lib/lab in each normal boot)
# QEMU's AMD IOMMU is there (AI7b): the Lab session turns it on and the
# candidate's DMA is confined to what it pins. IOMMU=intel: QEMU's
# intel-iommu (VT-d) in its place (2026-12-23).
# Boots:
#   1. normal: the tampered candidate refused; build-1 prepared: on the
#      ESP, LabTest set, the next boot rustica-lab (bootctl's one-shot);
#   2. the Lab session: rboot starts rustica-lab; every disk write-locked;
#      labtest on the card: ready, an address, the question answered y at
#      the console; the system's driver back; LabResult; restart;
#   3. normal: the boot's import finds no project (the data disk is not
#      mounted) and keeps it; mounted, labtry import: results/try-1 with
#      3 passed; build-2 prepared;
#   4. the Lab session: the candidate ends at once: the watchdog stops the test,
#      the rest skipped, the system's driver back;
#   5. normal: try-2 imported (stopped); build-1 prepared again;
#   6. the Lab session, the computer "hangs" at the question (QEMU killed);
#   7. normal: try-3: did not finish, at step light.
#
#   [IOMMU=intel] scripts/run-lb12-test.sh [KERNEL.efi]
#
# Needs qemu-system-x86_64, OVMF code and variables, mtools, dosfstools,
# socat, openssl, python3, and rboot built.
set -u
cd "$(dirname "$0")/.."
EFI=${1:-target/x86_64-unknown-uefi/release/rustux.efi}
RB=rboot/target/x86_64-unknown-uefi/release
[ -f "$EFI" ] || { echo "no $EFI (build it first)"; exit 2; }
[ -f $RB/rboot.efi ] || { echo "no $RB/rboot.efi"; exit 2; }
CODE="" VARS=""
for d in /usr/share/OVMF /usr/share/edk2/ovmf /usr/share/edk2-ovmf/x64 /usr/share/qemu; do
    for s in _4M ""; do
        if [ -z "$CODE" ] && [ -f "$d/OVMF_CODE$s.fd" ] && [ -f "$d/OVMF_VARS$s.fd" ]; then CODE=$d/OVMF_CODE$s.fd; VARS=$d/OVMF_VARS$s.fd; fi
    done
done
[ -n "$CODE" ] || { echo "OVMF_CODE.fd and OVMF_VARS.fd not found"; exit 2; }
export PATH=$PATH:/sbin:/usr/sbin
for t in qemu-system-x86_64 mkfs.fat mcopy socat openssl python3; do
    command -v $t >/dev/null || { echo "$t is needed"; exit 2; }
done
W=$(mktemp -d)
QPID=""
BOOTN=0
keep_log() { [ -n "${LOGDIR:-}" ] && [ -f "$W/dbg.log" ] && BOOTN=$((BOOTN + 1)) && cp "$W/dbg.log" "$LOGDIR/boot$BOOTN.log"; return 0; }
cleanup() { [ -n "$QPID" ] && kill $QPID 2>/dev/null; keep_log; rm -rf "$W"; }
trap cleanup EXIT
fail=0
IOMMU=${IOMMU:-amd}
case $IOMMU in
    amd) QDEV="-device amd-iommu" ;;
    intel) QDEV="-device intel-iommu,intremap=off" ;;
    *) echo "IOMMU=amd or intel"; exit 2 ;;
esac

# ---- the disks ----
mkdir -p "$W/esp/EFI/BOOT" "$W/esp/EFI/Rustica" "$W/esp/loader/entries"
cp $RB/rboot.efi "$W/esp/EFI/BOOT/BOOTX64.EFI"
cp "$EFI" "$W/esp/EFI/Rustica/rustux.efi"
printf 'default rustica\ntimeout 1\n' > "$W/esp/loader/loader.conf"
printf 'title Rustica\nefi /EFI/Rustica/rustux.efi\noptions root=LABEL=NOROOT nvme=rw\nsort-key 1\n' > "$W/esp/loader/entries/rustica.conf"
truncate -s 256M "$W/esp.fat"; mkfs.fat -F 32 -n ESP "$W/esp.fat" >/dev/null; mcopy -i "$W/esp.fat" -s "$W/esp/EFI" "$W/esp/loader" ::
python3 scripts/gpt-wrap.py --disk 1 "$W/esp.img" esp:"$W/esp.fat"
cp "$VARS" "$W/vars.fd"

# the project, and the test lab key
P="$W/data/projects/e1k"
mkdir -p "$P/tests" "$P/results/build-1" "$P/results/build-2" "$P/results/build-3" "$W/data/key"
cat > "$P/tests/profile.toml" <<'EOF'
class = "network"
description = "LB12's test: ready, an address, a person"
time_limit = "5m"

[[step]]
id = "ready"
name = "The driver says it is ready"
kind = "status"
pattern = "^ready"
within = "20s"

[[step]]
id = "dhcp"
name = "An address from DHCP"
kind = "command"
run = "ip addr"
expect = "inet [0-9]"
within = "30s"

[[step]]
id = "light"
name = "The card's light"
kind = "ask"
before = "ip link"
question = "Is the light on the card's socket on?"
EOF
cp userspace/bin/e1000e "$P/results/build-1/candidate"
cp userspace/bin/labvar "$P/results/build-2/candidate"   # no driver at all: it ends at once
cp userspace/bin/e1000e "$P/results/build-3/candidate"
openssl genpkey -algorithm ed25519 -out "$W/lab.key" 2>/dev/null
openssl pkey -in "$W/lab.key" -pubout -outform DER 2>/dev/null | tail -c 32 | base64 -w0 > "$W/data/key/lab-key.pub"
for b in 1 2 3; do
    c="$P/results/build-$b/candidate"
    python3 -c 'import hashlib,sys; sys.stdout.buffer.write(hashlib.sha256(open(sys.argv[1],"rb").read()).digest())' "$c" > "$W/sum.bin"
    openssl pkeyutl -sign -inkey "$W/lab.key" -rawin -in "$W/sum.bin" -out "$W/sig.bin" || { echo "openssl could not sign"; exit 2; }
    python3 - "$W/sum.bin" "$W/sig.bin" "$W/data/key/lab-key.pub" > "$P/results/build-$b/candidate.sig" <<'PY'
import base64, json, sys
s, g, k = (open(f, 'rb').read() for f in sys.argv[1:4])
print(json.dumps({"sha256": s.hex(), "ed25519": base64.b64encode(g).decode(), "key": k.decode().strip(), "for": "candidate on this computer only"}, indent=2))
PY
done
printf 'X' >> "$P/results/build-3/candidate"   # changed after it was signed
truncate -s 128M "$W/data.fat"; mkfs.fat -F 32 -n LABDATA "$W/data.fat" >/dev/null; mcopy -i "$W/data.fat" -s "$W/data/projects" "$W/data/key" ::

log() { sed 's/\x1b\[[0-9;]*[a-zA-Z]//g' "$W/dbg.log" 2>/dev/null; }
start_qemu() {
    keep_log
    rm -f "$W/dbg.log" "$W/mon.sock"
    qemu-system-x86_64 -machine q35 -m 1G -smp 2 $QDEV \
        -drive if=pflash,format=raw,readonly=on,file="$CODE" -drive if=pflash,format=raw,file="$W/vars.fd" \
        -drive file="$W/esp.img",if=none,id=e,format=raw -device virtio-blk-pci,drive=e \
        -drive file="$W/data.fat",if=none,id=d,format=raw -device virtio-blk-pci,drive=d \
        -netdev user,id=n0 -device e1000e,netdev=n0,addr=0x5 \
        -display none -debugcon file:"$W/dbg.log" -no-reboot -monitor unix:"$W/mon.sock",server,nowait >/dev/null 2>&1 &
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
keys() { for k in "$@"; do echo "sendkey $k" | socat - UNIX-CONNECT:"$W/mon.sock" >/dev/null; sleep 0.1; done; }
type_text() { keys $(keymap "$1"); }
wait_end() { for _ in $(seq $(($1 * 2))); do kill -0 $QPID 2>/dev/null || { QPID=""; return 0; }; sleep 0.5; done; echo "FAIL: QEMU still running"; kill $QPID; QPID=""; fail=1; }
expect() { log | grep -aqF -- "$1" || { echo "FAIL: expected \"$1\""; fail=1; }; }
expect_re() { log | grep -aqE -- "$1" || { echo "FAIL: expected /$1/"; fail=1; }; }
refuse() { log | grep -aqF -- "$1" && { echo "FAIL: did not expect \"$1\""; fail=1; }; return 0; }
PROMPT="rustux:/root > "
# each normal boot: the data disk on /root/Lab, the lab key's public half
SETUP='mkdir -p /root/Lab /var/lib/lab; mount $(blkid -L LABDATA) /root/Lab; cp /root/Lab/key/lab-key.pub /var/lib/lab/'
PREP='labtry prepare --user root --project /root/Lab/projects/e1k --device 00:05.0 --no-reboot --run'

echo "== boot 1: normal; a tampered candidate refused; build-1 prepared"
start_qemu
if wait_for "$PROMPT" 1 180; then
    type_text "$SETUP; $PREP build-3; $PREP build-1; labvar get LabTest; echo; bootctl | grep -i one; echo B1""-DONE"$'\n'
    wait_for "B1-DONE" 1 60 && type_text $'umount /root/Lab; reboot\n'
fi
wait_end 60
log | grep -a "^rboot: entries\|labtry:\|One" | head
expect "rustica-lab"
expect "labtry: the candidate is not the one that was signed (its SHA-256 differs)"
expect_re "labtry: prepared try-1 of e1k \(00:05.0, network: 3 steps \(1 asking a person\), at most 5m\); the next boot: rustica-lab"
expect '"device":"00:05.0"'

echo "== boot 2: the Lab session: the test, a question answered at the console"
start_qemu
if wait_for "answer y (yes) or n (no)" 1 240; then
    type_text $'y\n'
    wait_for "Restarting into your system" 1 60 && type_text $'\n'
fi
wait_end 60
log | grep -a "rboot: booting\|write-locked\|^labtest:\|^The test\|^Device" | head -20
expect "rboot: booting rustica-lab ("
expect_re "root=live lab\)"
refuse "nvme=rw lab"
expect_re "blockdev: .* write-locked \(the Lab session\)"
expect "init: the lab target"
expect "Device:    00:05.0 (its driver here: e1000e)"
expect "DMA:       confined by the IOMMU (only the memory the candidate pins)"
expect "devmgr: DMA confined by the IOMMU: only the memory the driver pins"
expect "iommu: 00:05.0: no longer confined"
expect "labtest: ok   ready: The driver says it is ready"
expect "labtest: ok   dhcp: An address from DHCP"
expect "labtest: ok   light: The card's light"
expect "The test: 3 passed, 0 failed, 0 skipped; the system's driver is back: yes. The result goes to the project at the next start."

echo "== boot 3: normal; the result kept until its project is there, then imported; build-2 prepared"
start_qemu
if wait_for "$PROMPT" 1 180; then
    type_text "labvar get LabResult >/dev/null && echo RESULT""-KEPT; logs | grep -a labtry | tail -2; $SETUP; labtry import; cat /root/Lab/projects/e1k/results/try-1/result.json | grep -c passed; labvar get LabResult; echo RC=\$?; $PREP build-2; echo B3""-DONE"$'\n'
    wait_for "B3-DONE" 1 60 && type_text $'umount /root/Lab; reboot\n'
fi
wait_end 60
log | grep -a "labtry:\|RESULT-KEPT\|RC=" | head
expect "project is not here: kept for later"
expect "RESULT-KEPT"
expect_re "labtry: the hardware test [0-9-]+ is in /root/Lab/projects/e1k/results/try-1: 3 passed, 0 failed, 0 skipped; the system's driver back: true"
expect "RC=1"
expect "labtry: prepared try-2 of e1k"

echo "== boot 4: the Lab session: a candidate that ends; the watchdog stops the test"
start_qemu
wait_for "Restarting into your system" 1 240 && type_text $'\n'
wait_end 60
log | grep -a "^labtest:\|^The test" | head -12
expect "labtest: STOPPED:"
expect_re "labtest: skip light: The card's light \(stopped: "
expect_re "The test: 0 passed, [1-9] failed, [0-9]+ skipped \(stopped: .*\); the system's driver is back: yes"

echo "== boot 5: normal; try-2 imported; build-1 prepared again"
start_qemu
if wait_for "$PROMPT" 1 180; then
    type_text "$SETUP; labtry import; $PREP build-1; echo B5""-DONE"$'\n'
    wait_for "B5-DONE" 1 60 && type_text $'umount /root/Lab; reboot\n'
fi
wait_end 60
log | grep -a "labtry:" | head
expect_re "results/try-2: 0 passed, [1-9] failed, [0-9]+ skipped"
expect "labtry: prepared try-3 of e1k"

echo "== boot 6: the Lab session: the computer hangs at the question"
start_qemu
wait_for "answer y (yes) or n (no)" 1 240
sleep 1; kill $QPID; wait $QPID 2>/dev/null; QPID=""

echo "== boot 7: normal; try-3: did not finish, and where"
start_qemu
if wait_for "$PROMPT" 1 180; then
    type_text "$SETUP; labtry import; grep -c light /root/Lab/projects/e1k/results/try-3/result.json; ls /root/Lab/projects/e1k/results; echo B7""-DONE"$'\n'
    wait_for "B7-DONE" 1 60 && type_text $'umount /root/Lab; poweroff\n'
fi
wait_end 60
log | grep -a "labtry:" | head
expect "labtry: the last hardware test did not finish (it stopped at light); kept in /root/Lab/projects/e1k/results/try-3"
expect "try-1"

[ $fail = 0 ] && echo "run-lb12-test: all checks passed ($IOMMU)"
exit $fail

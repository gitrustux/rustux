#!/bin/bash
# setup.sh: FoxLabs' builder on the project's server (AI6, LB11 2026-12-16;
# docs/LAB.md "AI6"). Run as root (apply.sh does); safe to run again.
#
#   setup.sh                 install or update the builder
#   setup.sh --self-test DIR build two sample projects through the service
#                            (DIR: the rustux checkout; release.sh runs it)
#
# - the system user labbuild (no shell, home /var/lib/labbuild), with its
#   own rootless Docker: a container that broke out would be labbuild, not
#   root; /root/keys and /var/www are never mounted into builds
# - the image rustica-builder (Dockerfile: QEMU, OVMF, gcc, Rust 1.91 with
#   std for the target prebuilt), built by root's Docker and loaded into
#   labbuild's; its containers run with AppArmor unconfined (Ubuntu's
#   profile stops rootless containers), no network, no capabilities
# - labbuildd (systemd: labbuildd.service) on 127.0.0.1:8740 only
# - the scripts in /var/lib/labbuild/bin (root's, read only for labbuild);
#   the SDKs in /var/lib/labbuild/sdk (release.sh: make-sdk.sh)
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
U=labbuild
H=/var/lib/labbuild
say() { printf '\033[1m== %s\033[0m\n' "$*"; }
bad() { printf '\033[1;31m!! %s\033[0m\n' "$*"; }

# The newest SDK in DIR: its folders rustica-sdk-V/ (as labbuildd reads
# them; the rustica-sdk-V.tar.gz beside each is the download, not an SDK),
# V 0.N.N or a development build's 0.N alone (2026-12-23: another form is
# refused, never sorted by a guess; 0.2.62's first self-test took the
# tarballs' names for versions). `setup.sh --newest-sdk DIR` prints it
# (run-version-order-test.sh)
newest_sdk() {
    local vs badv v
    vs=$(ls -d "$1"/rustica-sdk-*/ 2>/dev/null | sed -n 's|.*/rustica-sdk-\(.*\)/$|\1|p')
    badv=$(printf '%s\n' $vs | grep -vxE '0\.(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*))?' || true)
    [ -z "$badv" ] || { bad "SDK versions not of the form 0.N.N (as 0.2.62) or 0.N in $1: $(echo $badv): refused (nothing sorted)"; return 1; }
    v=$(printf '%s\n' $vs | grep -v '^$' | sed 's/^0\.[0-9]*$/&.-1/' | sort -t. -k2,2n -k3,3n | sed 's/\.-1$//' | tail -1)
    [ -n "$v" ] || { bad "no SDK in $1 (release.sh makes one)"; return 1; }
    echo "$v"
}
if [ "${1:-}" = --newest-sdk ]; then newest_sdk "${2:?--newest-sdk DIR}"; exit; fi
[ "$(id -u)" = 0 ] || { bad "setup.sh runs as root"; exit 1; }
if [ "${1:-}" = --self-test ]; then
    R=${2:-$PWD}
    say "The builder's self-test"
    systemctl is-active --quiet labbuildd || { bad "labbuildd is not running (systemctl status labbuildd)"; exit 1; }
    V=$(newest_sdk "$H/sdk") || exit 1
    T=$(mktemp -d)
    TOK=$(sudo -u $U python3 "$H/bin/labbuildd.py" token new self-test | tail -1)
    # a Rust driver for QEMU's edu device (edu-rs on rustica-driver), and the
    # e1000e driver with one line changed
    mkdir -p "$T/edu/src/src" "$T/edu/tests" "$T/e1000e/src" "$T/e1000e/tests"
    sed 's/DRIVER/edu-lab/' "$R/files/usr/share/lab/templates/pci-rust/Cargo.toml" > "$T/edu/src/Cargo.toml"
    cp "$R/userspace/rust/rustica-driver/src/bin/edu-rs.rs" "$T/edu/src/src/main.rs"
    printf 'class = "basic"\ntime_limit = "5m"\n[[step]]\nid = "ready"\nname = "ready"\nkind = "status"\npattern = "^ready"\nwithin = "30s"\n[[step]]\nid = "checks"\nname = "edutest passes"\nkind = "command"\nrun = "edutest"\nexpect = "7 passed, 0 failed"\n' > "$T/edu/tests/profile.toml"
    printf 'name = "edu-lab"\ntemplate = "pci-rust"\nlanguage = "Rust"\nclass = "basic"\nqemu = "edu"\n' > "$T/edu/project.toml"
    sed '0,/status: ready/s//status: ready (lab build)/' "$R/userspace/c-progs/e1000e.c" > "$T/e1000e/src/e1000e.c"
    cp "$R/files/usr/share/lab/profiles/network.toml" "$T/e1000e/tests/profile.toml"
    printf 'name = "e1000e-lab"\nbase = "e1000e"\nlanguage = "C"\nclass = "network"\n' > "$T/e1000e/project.toml"
    OK=1
    for p in edu e1000e; do
        tar -C "$T/$p" -czf "$T/$p.tar.gz" .
        ID=$(curl -sS -m 30 -H "X-Lab-Token: $TOK" -H "X-Lab-Target: $V" --data-binary @"$T/$p.tar.gz" http://127.0.0.1:8740/v1/builds | python3 -c 'import json,sys; print(json.load(sys.stdin).get("id",""))')
        [ -n "$ID" ] || { bad "$p: the builder did not take it"; OK=0; continue; }
        for _ in $(seq 1 240); do
            S=$(curl -sS -m 30 -H "X-Lab-Token: $TOK" "http://127.0.0.1:8740/v1/builds/$ID")
            echo "$S" | grep -q '"state": "done"' && break
            sleep 10
        done
        echo "$S" > "$T/$p.json"
        if python3 - "$T/$p.json" "$p" <<'PY'
import json, sys
s = json.load(open(sys.argv[1]))
r = s.get("result", {})
t = r.get("test", {})
ok = r.get("built") and not r.get("check", {}).get("problems") and t.get("failed") == 0 and t.get("restored")
print("  %s: built %s, check %s, emulated test: %s passed, %s failed, %s skipped, %ss" % (sys.argv[2], r.get("built"), "good" if not r.get("check", {}).get("problems") else r["check"]["problems"],
      t.get("passed"), t.get("failed"), t.get("skipped"), r.get("seconds")))
if not ok:
    print(s.get("log", "")[-3000:])
    print(t)
sys.exit(0 if ok else 1)
PY
        then :; else bad "$p: the build or its emulated test failed (above)"; OK=0; fi
    done
    sudo -u $U python3 "$H/bin/labbuildd.py" token revoke self-test >/dev/null
    rm -rf "$T"
    [ $OK = 1 ] && echo "  the builder works: two drivers built, checked and tested in QEMU" || exit 1
    exit 0
fi

say "FoxLabs' builder: the user $U"
id $U >/dev/null 2>&1 || useradd --system --home-dir $H --create-home --shell /usr/sbin/nologin $U || { bad "useradd failed"; exit 1; }
# rootless Docker maps the container's users to these ranges
grep -q "^$U:" /etc/subuid || usermod --add-subuids 300000-365535 $U
grep -q "^$U:" /etc/subgid || usermod --add-subgids 300000-365535 $U
mkdir -p $H/sdk $H/jobs $H/bin
chown $U:$U $H $H/jobs
chmod 755 $H $H/sdk
chmod 700 $H/jobs
cp -r "$HERE"/. $H/bin/
chown -R root:root $H/bin
chmod -R a+rX,go-w $H/bin
touch $H/tokens && chown $U:$U $H/tokens && chmod 600 $H/tokens

say "Rootless Docker for $U"
# (docker-ce-rootless-extras comes from Docker's own repository: with
# Ubuntu's docker.io it is added for that package alone, docker.io stays)
if ! apt-cache show docker-ce-rootless-extras >/dev/null 2>&1; then
    echo "  adding Docker's apt repository (for docker-ce-rootless-extras)"
    . /etc/os-release
    install -m 0755 -d /etc/apt/keyrings
    curl -fsSL "https://download.docker.com/linux/$ID/gpg" | gpg --dearmor --yes -o /etc/apt/keyrings/docker.gpg && chmod a+r /etc/apt/keyrings/docker.gpg
    echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.gpg] https://download.docker.com/linux/$ID $VERSION_CODENAME stable" > /etc/apt/sources.list.d/docker.list
    apt-get update -qq >/dev/null 2>&1
fi
need=""
for p in uidmap dbus-user-session slirp4netns docker-ce-rootless-extras; do
    dpkg -s $p >/dev/null 2>&1 || need="$need $p"
done
if [ -n "$need" ]; then
    echo "  installing:$need"
    DEBIAN_FRONTEND=noninteractive apt-get install -y $need >/dev/null || { bad "apt-get install$need failed"; exit 1; }
fi
# its containers' limits (--cpus, --memory, --pids-limit) need the cgroup
# controllers handed to user services (systemd gives memory and pids only)
mkdir -p /etc/systemd/system/user@.service.d
if [ ! -f /etc/systemd/system/user@.service.d/delegate.conf ]; then
    printf '[Service]\nDelegate=cpu cpuset io memory pids\n' > /etc/systemd/system/user@.service.d/delegate.conf
    systemctl daemon-reload
    systemctl restart user@$(id -u $U).service 2>/dev/null || true
fi
loginctl enable-linger $U
UID_=$(id -u $U)
for _ in $(seq 1 20); do [ -S /run/user/$UID_/bus ] && break; sleep 0.5; done
RUN="sudo -u $U XDG_RUNTIME_DIR=/run/user/$UID_ DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$UID_/bus HOME=$H"
SOCK=unix:///run/user/$UID_/docker.sock
# builds run with --network none: no bridge, no iptables (a VPS guest has no
# rights to them); the image's own build uses the daemon's network (--network host)
mkdir -p $H/.config/docker
echo '{"iptables": false, "ip6tables": false, "bridge": "none"}' > $H/.config/docker/daemon.json
chown -R $U:$U $H/.config
if ! $RUN DOCKER_HOST=$SOCK docker info >/dev/null 2>&1; then
    $RUN dockerd-rootless-setuptool.sh install --skip-iptables 2>&1 | tail -5 | sed 's/^/  /'
    $RUN systemctl --user enable --now docker >/dev/null 2>&1
fi
$RUN DOCKER_HOST=$SOCK docker info 2>/dev/null | grep -q -i rootless || { bad "rootless Docker is not running for $U (sudo -u $U ... systemctl --user status docker)"; exit 1; }
echo "  rootless Docker runs for $U ($SOCK)"

say "The image rustica-builder (the first time: several minutes)"
# (built by root's Docker, which has a network for it, and handed to
# labbuild's: rootless Docker on a VPS cannot make the build's network)
$RUN systemctl --user restart docker >/dev/null 2>&1; sleep 2
docker build --network host -q -t rustica-builder $H/bin 2>&1 | tail -3 | sed 's/^/  /'
docker save rustica-builder | $RUN DOCKER_HOST=$SOCK docker load -q 2>&1 | tail -2 | sed 's/^/  /'
$RUN DOCKER_HOST=$SOCK docker image inspect rustica-builder >/dev/null 2>&1 || { bad "the image did not build"; exit 1; }

say "The service labbuildd (127.0.0.1:8740)"
cat > /etc/systemd/system/labbuildd.service <<UNIT
[Unit]
Description=FoxLabs' builder (docs/LAB.md "AI6")
After=network.target

[Service]
User=$U
Environment=DOCKER_HOST=$SOCK
Environment=XDG_RUNTIME_DIR=/run/user/$UID_
ExecStart=/usr/bin/python3 $H/bin/labbuildd.py serve
Restart=on-failure
NoNewPrivileges=yes
ProtectSystem=strict
ReadWritePaths=$H /run/user/$UID_
# (not ProtectHome: it hides /run/user, where labbuild's Docker socket is)
ProtectHome=no

[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl enable labbuildd >/dev/null 2>&1
systemctl restart labbuildd
sleep 2
systemctl is-active --quiet labbuildd && echo "  labbuildd runs" || { bad "labbuildd did not start (journalctl -u labbuildd)"; exit 1; }
echo "  a token for FoxLabs: sudo -u $U python3 $H/bin/labbuildd.py token new pc"

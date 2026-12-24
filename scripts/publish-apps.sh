#!/bin/bash
# Publish the apps as the signed apps repository (FoxDen step FD3,
# docs/FOXDEN.md): what https://rustux.com/download/apps serves.
#
#   scripts/publish-apps.sh --key KEYFILE [--pub PUBFILE] [--keep N] [--add DIR]
#                           [--outside FOXDEN_APPS] [--drop ID[=VERSION]]... APPSDIR
#
# 1. The key: an Ed25519 private key (OpenSSL's PEM) whose public half
#    must be the apps key the image trusts (files/etc/rpg/keys/apps/
#    rustux-apps-2026.pub, or --pub, for tests): never the archive key.
#    It must not be inside the web root (the folder two above APPSDIR) or
#    under /var/www.
# 2. The apps (scripts/build-apps.sh: every folder of userspace/apps/) are
#    made in a staging folder. An app whose version the signed index lists
#    already must be the same file (published packages never change);
#    when every app is published already there is nothing to do. --add
#    DIR: the .rpg files in DIR too (FoxDen step FD7a: the outside
#    developers' apps, scripts/fetch-outside-apps.sh checked them), never
#    one in the project's own namespaces (org.rustica, ...). --outside
#    FOXDEN_APPS: a checkout of the foxden-apps repository's main, its
#    apps' releases fetched and checked (scripts/fetch-outside-apps.sh)
#    and added so; run it again after its publish workflow released more.
#    An outside app published before stays without either (2026-12-24, the
#    owner): only --drop ID (every version) or --drop ID=VERSION takes one
#    out, its sources with it; a --drop that names nothing published stops
#    the run, and so does one of the project's own apps.
# 2b. Each app's sources (0.3.0, the owner: published, and required), in
#    APPSDIR/source/ID/VERSION/ (README.txt, SHA256SUMS): the project's
#    apps name the tree they were built from (source/rustux-COMMIT-src.tar.gz,
#    this repository at HEAD, git archive, made once a commit) and the
#    third-party archive (source/thirdparty/, from where make-sources.sh
#    finds it: Servo, SpiderMonkey and the copyleft crates the apps use);
#    an outside app (--outside, --add) carries the ID_VERSION-src.tar.gz
#    beside it (fetch-outside-apps.sh makes it: its folder as its
#    developer signed it), else it is refused. A version
#    published before: with its sources, kept; without, one of the
#    project's own (its namespace, or an app this tree builds) is left out
#    of the index (said so), and an outside one
#    stops the run (nothing published) until --outside brings its sources
#    or --drop names it. Sources leave with their versions, and an archive
#    when no README names it. Uncommitted changes are refused unless
#    RX_SOURCES_DIRTY=1; RX_SOURCES_TEST=1 (the tests, never under
#    /var/www) goes without the third-party archive.
# 3. A new index of each app's newest N versions (default 2) is made in
#    the staging folder (rpg index --apps: platform/1/, media/), Release
#    signed with the key, then checked as a client would: rpg update, with
#    only the public key, from that folder.
# 4. Only then the new packages go into the pool, the new platform/ and
#    media/ replace the old ones, and older versions' files go. A failed
#    run leaves the repository as it was.
#
# Needs openssl 3, cargo (rpg for this computer, unless $RPG) and the apps'
# programs in userspace/apps/bin (userspace/build-rust.sh).
set -euo pipefail
cd "$(dirname "$0")/.."
KEY="" PUB=files/etc/rpg/keys/apps/rustux-apps-2026.pub KEEP=2 REPO="" LEVEL=1 ADD="" OUTSIDE=""
DROP=()
while [ $# -gt 0 ]; do
    case $1 in
        --key) KEY=$2; shift 2 ;;
        --pub) PUB=$2; shift 2 ;;
        --keep) KEEP=$2; shift 2 ;;
        --add) ADD=$2; shift 2 ;;
        --outside) OUTSIDE=$2; shift 2 ;;
        --drop) DROP+=("$2"); shift 2 ;;
        -*) echo "publish-apps: $1?"; exit 2 ;;
        *) REPO=$1; shift ;;
    esac
done
[ -n "$KEY" ] && [ -n "$REPO" ] || { echo "usage: scripts/publish-apps.sh --key KEYFILE [--pub PUBFILE] [--keep N] [--add DIR] [--outside FOXDEN_APPS] [--drop ID[=VERSION]]... APPSDIR"; exit 2; }
own_ns() { case $1 in org.rustica.*|org.rustux.*|com.rustux.*) return 0 ;; esac; return 1; }
for d in ${DROP[@]+"${DROP[@]}"}; do
    [ -n "${d%%=*}" ] && [ "$d" != "${d%%=*}=" ] || { echo "publish-apps: --drop $d? (ID or ID=VERSION)"; exit 2; }
    own_ns "${d%%=*}" && { echo "publish-apps: --drop $d: the project's own app (--drop is for the outside developers' apps)"; exit 2; }
done
[ "$KEEP" -ge 1 ] 2>/dev/null || { echo "publish-apps: --keep needs 1 or more"; exit 2; }
die() { echo "publish-apps: $*"; exit 1; }
command -v openssl >/dev/null || die "openssl is needed"

# --- 1. the key
[ -r "$KEY" ] || die "$KEY: cannot read the key"
mkdir -p "$REPO"
REPO=$(cd "$REPO" && pwd)
KEYREAL=$(realpath "$KEY")
WEBROOT=$(dirname "$(dirname "$REPO")")
case $KEYREAL in
    /var/www/*|"$WEBROOT"/*) die "$KEYREAL is inside the web root: keep the apps key out of it (and out of git)" ;;
esac
if [ -n "$(find "$KEYREAL" -perm /077 2>/dev/null)" ]; then
    echo "publish-apps: warning: $KEYREAL can be read by others than its owner (chmod 600 it)"
fi
want=$(awk '$1 == "rpg-ed25519" { print $2 }' "$PUB")
have=$(openssl pkey -in "$KEY" -pubout -outform DER 2>/dev/null | tail -c 32 | od -An -tx1 | tr -d ' \n')
[ -n "$have" ] || die "$KEY: not an Ed25519 private key openssl can read"
[ "$have" = "$want" ] || die "$KEY is not the apps key the image trusts ($PUB): refused, nothing changed"

# --- rpg for this computer, and versions in its order (rpg_sort, rpg_newest)
. scripts/rpg-host.sh
export RPG

# --- 2. the apps, into the staging folder only
T=$(mktemp -d)
STAGE="$REPO/.staging"
trap 'rm -rf "$T" "$STAGE"' EXIT
indexed() { find "$REPO/platform/$LEVEL" -name Apps.gz -exec zcat {} + 2>/dev/null | sed -n 's/^Filename: //p'; }
rm -rf "$STAGE"
mkdir -p "$STAGE/pool"
scripts/build-apps.sh "$T/new" > /dev/null
OWN=$(cd "$T/new" && ls *.rpg)
# (the apps this tree builds, whatever their namespace: com.guacable.app)
OWN_IDS=$(for f in $OWN; do echo "${f%%_*}"; done)
if [ -n "$OUTSIDE" ]; then
    [ -z "$ADD" ] || die "--add or --outside, not both"
    ADD=$T/outside
    scripts/fetch-outside-apps.sh "$OUTSIDE" "$ADD" || die "the outside apps did not check (above): nothing published"
fi
if [ -n "$ADD" ]; then
    for f in "$ADD"/*.rpg; do
        [ -f "$f" ] || continue
        own_ns "$(basename "$f")" && die "$f: the project's own namespace, from --add"
        [ -e "$T/new/$(basename "$f")" ] && die "$f: an app of the project's own has that name"
        cp "$f" "$T/new/"
    done
fi
NEW=()
for f in "$T"/new/*.rpg; do
    rel=$("$RPG" pool-path "$f")
    if indexed | grep -qxF "$rel"; then
        cmp -s "$f" "$REPO/$rel" || die "$rel is published with other contents: a version is never published twice (raise its Version)"
        continue
    fi
    mkdir -p "$STAGE/$(dirname "$rel")"
    install -m 644 "$f" "$STAGE/$rel"
    NEW+=("$rel")
done
# --- 2b. the sources of every app made here (new, or published already
# without them)
ctl() { tar -xzOf "$1" control | sed -n "s/^$2: *//p" | head -n 1; }
# has_source ROOT ID V: its README and SHA256SUMS, and each archive the
# README names (../../NAME) published or made in this run
has_source() {
    local n
    [ -f "$1/$2/$3/README.txt" ] && (cd "$1/$2/$3" && sha256sum --quiet -c SHA256SUMS 2>/dev/null) || return 1
    for n in $(grep -o '\.\./\.\./[^ ]*' "$1/$2/$3/README.txt" | sed 's|^\.\./\.\./||'); do
        [ -f "$REPO/source/$n" ] || [ -f "$STAGE/source/$n" ] || return 1
    done
}
COMMIT=$(git rev-parse HEAD)
[ -n "$(git status --porcelain --untracked-files=no)" ] && [ "${RX_SOURCES_DIRTY:-}" != 1 ] && die "uncommitted changes: commit them first (the apps' sources are HEAD)"
TREE=rustux-${COMMIT:0:12}-src.tar.gz
TPLINE=""
SRCMADE=0
mkdir -p "$STAGE/source"
for f in "$T"/new/*.rpg; do
    id=$(ctl "$f" Package) v=$(ctl "$f" Version)
    [ -n "$id" ] && [ -n "$v" ] || die "$(basename "$f"): no Package or Version"
    has_source "$REPO/source" "$id" "$v" && continue
    d=$STAGE/source/$id/$v
    mkdir -p "$d"
    if grep -qxF "$(basename "$f")" <<< "$OWN"; then
        if [ ! -f "$STAGE/source/$TREE" ] && [ ! -f "$REPO/source/$TREE" ]; then
            git archive --format=tar --prefix="rustux-${COMMIT:0:12}/" HEAD -- . ':(exclude)userspace/bin' ':(exclude)userspace/apps/bin' ':(exclude)userspace/server/bin' \
                | gzip -n -9 > "$STAGE/source/$TREE"
        fi
        tsum=$(sha256sum "$STAGE/source/$TREE" 2>/dev/null || sha256sum "$REPO/source/$TREE")
        tsum=${tsum%% *}
        if [ -z "$TPLINE" ]; then
            if [ "${RX_SOURCES_TEST:-}" = 1 ]; then
                case $REPO/ in /var/www/*) die "RX_SOURCES_TEST=1 is for the tests: not under /var/www" ;; esac
                TPLINE="-"
            else
                TPLINE=$(scripts/make-sources.sh --into "$STAGE/source/thirdparty" | tail -n 1) || die "the third-party sources are missing (above): nothing published"
                # (published already: the staging copy is not needed)
                tpn=${TPLINE%% *}
                [ -f "$REPO/source/thirdparty/$tpn" ] && rm -f "$STAGE/source/thirdparty/$tpn"
            fi
        fi
        {
            echo "The sources of $id $v (rustux commit $COMMIT):"
            echo "  ../../$TREE"
            echo "      SHA-256 $tsum"
            echo "      the tree it was built from: its package userspace/apps/$id, its"
            echo "      program from userspace/rust (MIT; BUILDING.md says how)"
            if [ "$TPLINE" = - ]; then
                echo "  (a test: no third-party archive)"
            else
                echo "  ../../thirdparty/${TPLINE%% *}"
                echo "      SHA-256 ${TPLINE##* }"
                echo "      the sources the build fetches (Servo, SpiderMonkey, the copyleft"
                echo "      crates), shared with the system's builds"
            fi
            echo "Its licences: /apps/$id/licenses once installed."
        } > "$d/README.txt"
    else
        src="$ADD/${id}_${v}-src.tar.gz"
        [ -f "$src" ] || die "$id $v: no sources beside it ($src): nothing published"
        cp "$src" "$d/$id-$v-src.tar.gz"
        printf 'The sources of %s %s: %s-%s-src.tar.gz, as its developer gave them.
' "$id" "$v" "$id" "$v" > "$d/README.txt"
    fi
    (cd "$d" && sha256sum -- * > "$T/sums" && mv -f "$T/sums" SHA256SUMS)
    SRCMADE=$((SRCMADE + 1))
done
if [ ${#NEW[@]} -eq 0 ] && [ "$SRCMADE" -eq 0 ] && [ ${#DROP[@]} -eq 0 ] && [ -f "$REPO/platform/$LEVEL/Release.sig" ]; then
    echo "publish-apps: every app is published already, with its sources (published packages never change): nothing to do"
    exit 0
fi

# --- 3. each app's newest KEEP versions, indexed and signed in the
# staging folder (ID_VERSION_ARCH.rpg: IDs have no "_"), by rpg's order of
# the versions in their control files (2026-12-23: sort -V of the file
# names' before, which leave the epoch out)
dropped() { # ID V: named by a --drop
    local d
    for d in ${DROP[@]+"${DROP[@]}"}; do
        [ "$d" = "$1" ] || [ "$d" = "$1=$2" ] && return 0
    done
    return 1
}
keep() { # the pool files to keep, relative to the pool (L/ID/FILE)
    find "$REPO/pool" "$STAGE/pool" -name '*.rpg' -printf '%P\n' 2>/dev/null | sort -u > "$T/all"
    local id rel f v d nosrc="" hit=""
    while IFS= read -r rel; do
        f=$STAGE/pool/$rel; [ -f "$f" ] || f=$REPO/pool/$rel
        id=$(basename "$(dirname "$rel")")
        v=$(tar -xzOf "$f" control | sed -n 's/^Version: *//p' | head -n 1)
        [ -n "$v" ] || die "$rel: no Version in its control file" >&2
        if dropped "$id" "$v"; then
            [ -e "$STAGE/pool/$rel" ] && die "--drop: $id $v is given in this run too (--add, --outside)" >&2
            echo "publish-apps: $id $v dropped, as --drop asked" >&2
            hit="$hit $id $id=$v"
            continue
        fi
        # (0.3.0: a version without its sources is not kept; an outside
        # one, 2026-12-24, is not left out without a word: it stops the run)
        if ! has_source "$STAGE/source" "$id" "$v" && ! has_source "$REPO/source" "$id" "$v"; then
            if own_ns "$id" || grep -qxF "$id" <<< "$OWN_IDS"; then
                echo "publish-apps: $id $v has no sources: left out" >&2
            else
                nosrc="$nosrc, $id $v"
            fi
            continue
        fi
        printf '%s\t%s\t%s\n' "$id" "$v" "$rel"
    done < "$T/all" > "$T/vers"
    for d in ${DROP[@]+"${DROP[@]}"}; do
        tr " " "
" <<< "$hit" | grep -qxF -- "$d" || die "--drop $d: no such app or version in the repository (nothing published)" >&2
    done
    [ -z "$nosrc" ] || die "outside apps published without their sources: ${nosrc#, }. --outside FOXDEN_APPS brings the current versions' sources; --drop ID=VERSION takes one out. Nothing published" >&2
    local newest
    for id in $(cut -f1 "$T/vers" | sort -u); do
        # (a version rpg refuses stops it: never "keep nothing")
        newest=$(awk -F'\t' -v i="$id" '$1 == i { print $2 }' "$T/vers" | rpg_newest "$KEEP") || die "$id: its versions (above)" >&2
        [ -n "$newest" ] || die "$id: no version to keep" >&2
        for v in $newest; do
            awk -F'\t' -v i="$id" -v v="$v" '$1 == i && $2 == v { print $3 }' "$T/vers"
        done
    done
}
KEPT=$(keep)
while IFS= read -r rel; do
    [ -n "$rel" ] || continue
    [ -e "$STAGE/pool/$rel" ] && continue
    mkdir -p "$STAGE/pool/$(dirname "$rel")"
    ln "$REPO/pool/$rel" "$STAGE/pool/$rel" 2>/dev/null || cp -p "$REPO/pool/$rel" "$STAGE/pool/$rel"
done <<< "$KEPT"
n=$(find "$STAGE/pool" -name '*.rpg' | wc -l)
"$RPG" index --apps "$STAGE" --platform "$LEVEL" > /dev/null
openssl pkeyutl -sign -inkey "$KEY" -rawin -in "$STAGE/platform/$LEVEL/Release" -out "$STAGE/platform/$LEVEL/Release.sig"
chmod -R a+rX "$STAGE/platform" "$STAGE/pool" "$STAGE/media" "$STAGE/source"
# As a client: only the public key, rpg update from the staging folder
C=$T/client
mkdir -p "$C/etc/rpg/keys/apps"
cp "$PUB" "$C/etc/rpg/keys/apps/apps.pub"
echo "apps file://$STAGE  platform $LEVEL" > "$C/etc/rpg/sources.list"
out=$("$RPG" --root "$C" update 2>&1) || die "the new index does not pass rpg update (nothing published): $out"
grep -q "file://$STAGE platform $LEVEL: $n apps" <<< "$out" || die "rpg update read something else than the $n apps (nothing published): $out"

# --- 4. the new packages into the pool, the new index and media in place,
# then older versions go
for rel in "${NEW[@]}"; do
    mkdir -p "$REPO/$(dirname "$rel")"
    install -m 644 "$STAGE/$rel" "$REPO/$rel"
done
for d in platform media; do
    rm -rf "$REPO/$d.old"
    [ -d "$REPO/$d" ] && mv "$REPO/$d" "$REPO/$d.old"
    mv "$STAGE/$d" "$REPO/$d"
    rm -rf "$REPO/$d.old"
done
# (the sources: archives first, then each version's README, so a README
# never names an archive not there yet)
mkdir -p "$REPO/source/thirdparty"
for f in "$STAGE"/source/*.tar.gz "$STAGE"/source/thirdparty/*.tar.gz; do
    [ -f "$f" ] || continue
    r=${f#"$STAGE/source/"}
    [ -f "$REPO/source/$r" ] || { install -m 644 "$f" "$REPO/source/$r.part" && mv -f "$REPO/source/$r.part" "$REPO/source/$r"; }
done
for d in "$STAGE"/source/*/*/; do
    [ -f "$d/README.txt" ] || continue
    r=${d#"$STAGE/source/"}
    r=${r%/}
    mkdir -p "$REPO/source/$(dirname "$r")"
    rm -rf "${REPO:?}/source/$r"
    mv "$d" "$REPO/source/$r"
done
chmod -R a+rX "$REPO/source"
gone=0
while IFS= read -r f; do
    rel=${f#"$REPO/pool/"}
    grep -qxF "$rel" <<< "$KEPT" && continue
    rm -f "$f"
    gone=$((gone + 1))
done < <(find "$REPO/pool" -name '*.rpg')
find "$REPO/pool" -mindepth 1 -type d -empty -delete
# Sources whose version left the pool go, then archives no README names
kept_vers=$(while IFS= read -r rel; do [ -n "$rel" ] && f=$REPO/pool/$rel && echo "$(basename "$(dirname "$rel")")/$(ctl "$f" Version)"; done <<< "$KEPT")
for d in "$REPO"/source/*/*/; do
    r=${d#"$REPO/source/"}
    r=${r%/}
    case $r in thirdparty/*) continue ;; esac
    grep -qxF "$r" <<< "$kept_vers" || rm -rf "${REPO:?}/source/$r"
done
find "$REPO/source" -mindepth 1 -maxdepth 1 -type d -empty -delete
for f in "$REPO"/source/*.tar.gz "$REPO"/source/thirdparty/*.tar.gz; do
    [ -f "$f" ] || continue
    grep -qsF "/${f##*/}" "$REPO"/source/*/*/README.txt || rm -f "$f"
done
msg="publish-apps: published in $REPO: $n packages (${#NEW[@]} new): $(find "$REPO/pool" -name '*.rpg' -printf '%f\n' | sed 's/_\(x86_64\|aarch64\|riscv64\|all\)\.rpg$//; s/_/ /' | sort | paste -sd, - | sed 's/,/, /g')"
[ "$gone" -gt 0 ] && msg="$msg; $gone files of older or dropped versions removed"
echo "$msg"

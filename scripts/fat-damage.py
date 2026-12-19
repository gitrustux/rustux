#!/usr/bin/env python3
# Damage a FAT32 filesystem the way a power cut in the middle of writing
# can (B6, 2026-12-18), for the tests of fsck.fat -a and the boot
# partition's check at startup (scripts/run-install-test.sh,
# scripts/run-fat-test.sh; docs/TESTS.md):
#
#   fat-damage.py IMAGE[@@OFFSET] ACTION...
#
#   lost N            N free clusters chained together, owned by no file
#   differ            one free cluster marked in use in the first FAT only
#   extend CLUSTER    the chain ending at CLUSTER gets a free cluster more
#                     (a chain longer than its file's size)
#   cut CLUSTER       the chain ends at CLUSTER, the rest freed (a size
#                     longer than its chain)
#   crosslink A B     cluster A (a chain's last) points to B, another
#                     file's: a cluster used twice (not repairable)
#
# CLUSTER numbers come from mtools: mshowfat -i IMAGE@@OFFSET ::/FILE.
# OFFSET is the partition's first byte in IMAGE (default 0).
import struct
import sys

spec, acts = sys.argv[1], sys.argv[2:]
path, _, off = spec.partition("@@")
off = int(off or 0)
f = open(path, "r+b")
f.seek(off)
bs = f.read(512)
ssz, spc, reserved, nfats = struct.unpack_from("<HBHB", bs, 11)
fatsz = struct.unpack_from("<I", bs, 36)[0]
total = struct.unpack_from("<I", bs, 32)[0]
assert struct.unpack_from("<H", bs, 22)[0] == 0, "FAT32 only"
nclusters = (total - reserved - nfats * fatsz) // spc
f.seek(off + reserved * ssz)
fats = [bytearray(f.read(fatsz * ssz)) for _ in range(nfats)]
EOC = 0x0FFFFFFF


def get(c, k=0):
    return struct.unpack_from("<I", fats[k], c * 4)[0] & 0x0FFFFFFF


def put(c, v, only=None):
    for k in range(nfats) if only is None else [only]:
        old = struct.unpack_from("<I", fats[k], c * 4)[0]
        struct.pack_into("<I", fats[k], c * 4, (old & 0xF0000000) | v)


def free_clusters(n):
    # from the end: away from what the filesystem allocates next
    out = []
    for c in range(nclusters + 1, 1, -1):
        if get(c) == 0 and all(get(c, k) == 0 for k in range(nfats)):
            out.append(c)
            if len(out) == n:
                return out
    sys.exit("fat-damage: not enough free clusters")


i = 0
while i < len(acts):
    a = acts[i]
    if a == "lost":
        cs = free_clusters(int(acts[i + 1]))
        for x, y in zip(cs, cs[1:] + [None]):
            put(x, y if y else EOC)
        i += 2
    elif a == "differ":
        (c,) = free_clusters(1)
        put(c, EOC, only=0)
        i += 1
    elif a == "extend":
        c = int(acts[i + 1])
        assert get(c) >= 0x0FFFFFF8, "extend: %d does not end a chain" % c
        (n,) = free_clusters(1)
        put(c, n)
        put(n, EOC)
        i += 2
    elif a == "cut":
        c = int(acts[i + 1])
        n = get(c)
        put(c, EOC)
        while 2 <= n < 0x0FFFFFF8:
            nx = get(n)
            put(n, 0)
            n = nx
        i += 2
    elif a == "crosslink":
        put(int(acts[i + 1]), int(acts[i + 2]))
        i += 3
    else:
        sys.exit("fat-damage: %s? (lost N, differ, extend C, cut C, crosslink A B)" % a)
f.seek(off + reserved * ssz)
for t in fats:
    f.write(t)
f.close()

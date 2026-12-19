// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// fsck.fat: check a FAT filesystem (step 14).
//
//   fsck.fat [-a] [-v] DEV
//
// Checks the boot sector, that the FAT copies agree, every directory and
// cluster chain (clusters in range, no loops, no cluster used twice, file
// sizes matching their chains, "." and ".." entries), long-name entries,
// clusters in use that no file owns (lost), and FSInfo's free count. It
// changes nothing, except with -a (B6, 2026-12-18: the boot partition is
// checked this way at startup, docs/BOOT.md): then it repairs what a power
// cut in the middle of writing leaves, where the repair loses nothing that
// was there: lost clusters are freed; a chain longer than its file's size
// is cut to the size; a size longer than its chain becomes the chain's
// length (as dosfstools does); FAT copies that differ get the first FAT;
// a wrong FSInfo free count is corrected. Anything else (clusters out of
// range or used twice, broken chains, bad directories) is left, reported,
// and then nothing is repaired at all: a chain that runs into another
// file's clusters looks "longer than its size", and cutting it would free
// the other file's. So -a checks everything first and repairs in a
// second pass only a filesystem whose every error is one of the above.
// Run it on a filesystem that is not mounted.
// Exit status: 0 no errors, 1 errors corrected, 4 errors left.

#include <errno.h>
#include <stdarg.h>
#include <rustux/device.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static rx_handle_t ch;
static uint32_t dev_bs, ssz, spb, spc, csz, nfats, fatsz, reserved, root_secs, root_start, data_start, nclusters;
static uint32_t root_cluster, fsinfo;
static int type, verbose, errors, warnings, fix, fixed, fat_dirty;
// repairable: errors -a repairs (counted, not in errors); apply: the
// second pass, which repairs them
static int repairable, apply;
static uint8_t *fat;          // the first FAT
static uint8_t *owner;        // per cluster: 0 free/unseen, 1 seen
static uint8_t *other;        // another FAT copy, to compare
static const char *dev;

static uint32_t le16(const uint8_t *p) { return (uint32_t)p[0] | (uint32_t)p[1] << 8; }
static uint32_t le32(const uint8_t *p) { return le16(p) | le16(p + 2) << 16; }

static void err(const char *path, const char *fmt, ...) __attribute__((format(printf, 2, 3)));
static void err(const char *path, const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    printf("%s: ", path && *path ? path : "/");
    vprintf(fmt, ap);
    printf("\n");
    va_end(ap);
    errors++;
}

static int rd(uint64_t sector, uint32_t count, void *buf) {
    int r = rx_block_read(ch, dev_bs, sector * spb, count * spb, buf);
    if (r < 0) printf("%s: read error at sector %llu: %s\n", dev, (unsigned long long)sector, strerror(-r));
    return r;
}

static int wr(uint64_t sector, uint32_t count, const void *buf) {
    int r = rx_block_write(ch, dev_bs, sector * spb, count * spb, buf);
    if (r < 0) printf("%s: write error at sector %llu: %s\n", dev, (unsigned long long)sector, strerror(-r));
    return r;
}

// An error -a repairs: said when checking only (-n) or when repaired
// (the second pass), counted in the first pass of -a
static void fixable(const char *path, const char *fmt, ...) __attribute__((format(printf, 2, 3)));
static void fixable(const char *path, const char *fmt, ...) {
    if (apply) fixed = 1;
    else repairable++;
    if (fix && !apply) return;
    va_list ap;
    va_start(ap, fmt);
    printf("%s: ", path && *path ? path : "/");
    vprintf(fmt, ap);
    printf(apply ? ": corrected\n" : " (fsck.fat -a repairs it)\n");
    va_end(ap);
}

static uint32_t fat_get(const uint8_t *f, uint32_t c) {
    if (type == 32) return le32(f + c * 4) & 0x0FFFFFFF;
    if (type == 16) return le16(f + c * 2);
    uint32_t v = le16(f + c + c / 2);
    return c & 1 ? v >> 4 : v & 0xFFF;
}

// (the first FAT, in memory: written to every copy at the end)
static void fat_set(uint32_t c, uint32_t v) {
    if (type == 32) {
        uint8_t *p = fat + c * 4;
        v = (v & 0x0FFFFFFF) | (le32(p) & 0xF0000000);
        p[0] = (uint8_t)v; p[1] = (uint8_t)(v >> 8); p[2] = (uint8_t)(v >> 16); p[3] = (uint8_t)(v >> 24);
    } else if (type == 16) {
        fat[c * 2] = (uint8_t)v; fat[c * 2 + 1] = (uint8_t)(v >> 8);
    } else {
        uint8_t *p = fat + c + c / 2;
        uint32_t old = le16(p);
        uint32_t n = c & 1 ? (old & 0x000F) | (v & 0xFFF) << 4 : (old & 0xF000) | (v & 0xFFF);
        p[0] = (uint8_t)n; p[1] = (uint8_t)(n >> 8);
    }
    fat_dirty = 1;
}
static uint32_t eoc(void) { return type == 32 ? 0x0FFFFFFF : type == 16 ? 0xFFFF : 0xFFF; }

static int is_eoc(uint32_t v) { return v >= (type == 32 ? 0x0FFFFFF8u : type == 16 ? 0xFFF8u : 0xFF8u); }
static int is_bad(uint32_t v) { return v == (type == 32 ? 0x0FFFFFF7u : type == 16 ? 0xFFF7u : 0xFF7u); }
static int valid(uint32_t c) { return c >= 2 && c < nclusters + 2; }

// Follow a chain, marking its clusters; the number of clusters (0 if
// the chain is broken: reported)
static uint32_t chain(const char *path, uint32_t c, uint32_t **list) {
    uint32_t n = 0, cap = 0;
    if (list) *list = 0;
    while (1) {
        if (!valid(c)) {
            err(path, "cluster %u is out of range", c);
            return 0;
        }
        if (owner[c]) {
            err(path, "cluster %u is used twice (or the chain loops)", c);
            return 0;
        }
        owner[c] = 1;
        if (list) {
            if (n == cap) {
                cap = cap ? cap * 2 : 16;
                *list = realloc(*list, cap * sizeof **list);
            }
            (*list)[n] = c;
        }
        n++;
        uint32_t next = fat_get(fat, c);
        if (is_eoc(next)) return n;
        if (next == 0) {
            err(path, "the chain ends in a free cluster (after %u)", c);
            return 0;
        }
        if (is_bad(next)) {
            err(path, "the chain runs into a bad cluster (after %u)", c);
            return 0;
        }
        c = next;
    }
}

static uint8_t sfn_sum(const uint8_t *n) {
    uint8_t s = 0;
    for (int i = 0; i < 11; i++) s = (uint8_t)(((s & 1) << 7) + (s >> 1) + n[i]);
    return s;
}

static int files, dirs;

static void check_dir(const char *path, uint32_t first, uint32_t parent, int depth);

// The entries of a directory, as one buffer
static uint8_t *dir_data(const char *path, uint32_t first, uint32_t *bytes, uint32_t **clusters) {
    *bytes = 0;
    *clusters = 0;
    if (first == 0) {
        uint8_t *b = malloc((size_t)root_secs * ssz);
        if (!b || rd(root_start, root_secs, b) < 0) { free(b); return 0; }
        *bytes = root_secs * ssz;
        return b;
    }
    uint32_t *list, n = chain(path, first, &list);
    if (!n) { free(list); return 0; }
    uint8_t *b = malloc((size_t)n * csz);
    for (uint32_t i = 0; b && i < n; i++) {
        if (rd(data_start + (uint64_t)(list[i] - 2) * spc, spc, b + (size_t)i * csz) < 0) { free(b); b = 0; }
    }
    if (b) *bytes = n * csz;
    if (b) *clusters = list;
    else free(list);
    return b;
}

static void check_dir(const char *path, uint32_t first, uint32_t parent, int depth) {
    if (depth > 64) {
        err(path, "directories nested too deep (a loop?)");
        return;
    }
    uint32_t bytes, *cl;
    uint8_t *b = dir_data(path, first, &bytes, &cl);
    if (!b) return;
    // An entry changed in b back to the disk (its sector)
    #define PUT_ENTRY(off) do { \
        uint32_t so = (off) / ssz * ssz; \
        uint64_t sec = first == 0 ? root_start + (off) / ssz \
            : data_start + (uint64_t)(cl[(off) / csz] - 2) * spc + ((off) % csz) / ssz; \
        if (wr(sec, 1, b + so) < 0) errors++; \
    } while (0)
    dirs++;
    int lfn_left = 0, lfn_sum = 0;
    for (uint32_t off = 0; off < bytes; off += 32) {
        uint8_t *e = b + off;
        if (e[0] == 0) break;
        if (e[0] == 0xE5) { lfn_left = 0; continue; }
        if ((e[11] & 0x3F) == 0x0F) {
            int ord = e[0] & 0x1F;
            if (e[0] & 0x40) {
                if (lfn_left) { printf("%s: an unfinished long name\n", path); warnings++; }
                lfn_left = ord;
                lfn_sum = e[13];
            } else if (ord != lfn_left - 1 || e[13] != lfn_sum) {
                printf("%s: long-name entries out of order\n", path);
                warnings++;
                lfn_left = 0;
                continue;
            }
            lfn_left = ord;
            continue;
        }
        if (lfn_left) {
            if (lfn_left != 1 || lfn_sum != sfn_sum(e)) { printf("%s: a long name that belongs to no file\n", path); warnings++; }
            lfn_left = 0;
        }
        if (e[11] & 0x08) continue;   // the volume label
        char name[16];
        int k = 0;
        for (int i = 0; i < 8 && e[i] != ' '; i++) name[k++] = (char)(i == 0 && e[0] == 5 ? 0xE5 : e[i]);
        if (e[8] != ' ') {
            name[k++] = '.';
            for (int i = 8; i < 11 && e[i] != ' '; i++) name[k++] = (char)e[i];
        }
        name[k] = 0;
        uint32_t c = le16(e + 26) | (type == 32 ? le16(e + 20) << 16 : 0), size = le32(e + 28);
        char sub[1024];
        snprintf(sub, sizeof sub, "%s/%s", strcmp(path, "/") ? path : "", name);
        if (!strcmp(name, ".") || !strcmp(name, "..")) {
            if (first == 0 || (first == root_cluster && type == 32)) {
                err(path, "a \"%s\" entry in the root directory", name);
                continue;
            }
            uint32_t want = !strcmp(name, ".") ? first : (parent == root_cluster && type == 32 ? 0 : parent);
            if (c != want && !(name[1] && c == parent)) err(path, "\"%s\" points at cluster %u, not %u", name, c, want);
            continue;
        }
        for (int i = 0; i < 11; i++) {
            if (e[i] < 0x20 && !(i == 0 && e[i] == 5)) { err(sub, "a control character in the short name"); break; }
        }
        if (e[11] & 0x10) {
            if (!c) { err(sub, "a directory without clusters"); continue; }
            if (verbose) printf("  %s/\n", sub);
            check_dir(sub, c, first == 0 ? (type == 32 ? root_cluster : 0) : first, depth + 1);
        } else {
            files++;
            if (verbose) printf("  %s (%u bytes)\n", sub, size);
            if (!c) {
                if (size) err(sub, "%u bytes but no clusters", size);
                continue;
            }
            uint32_t *list = 0, n = chain(sub, c, &list);
            if (!n) { free(list); continue; }
            uint32_t need = (uint32_t)(((uint64_t)size + csz - 1) / csz);
            if (n != need && !apply) {
                fixable(sub, "%u bytes need %u clusters, the chain has %u", size, need, n);
            } else if (n > need) {
                // Clusters taken for data never recorded in the size (a cut
                // while the file grew): freed
                for (uint32_t i = need; i < n; i++) { fat_set(list[i], 0); owner[list[i]] = 0; }
                if (need) {
                    fat_set(list[need - 1], eoc());
                } else {
                    e[26] = e[27] = e[20] = e[21] = 0;
                    PUT_ENTRY(off);
                }
                fixable(sub, "%u bytes in a chain of %u clusters, cut to %u", size, n, need);
            } else if (n < need) {
                uint32_t to = n * csz;
                e[28] = (uint8_t)to; e[29] = (uint8_t)(to >> 8); e[30] = (uint8_t)(to >> 16); e[31] = (uint8_t)(to >> 24);
                PUT_ENTRY(off);
                fixable(sub, "%u bytes in %u clusters: the size is now %u", size, n, to);
            }
            free(list);
        }
    }
    #undef PUT_ENTRY
    free(cl);
    free(b);
}

// One pass over the filesystem (the FAT read again: the second pass of -a
// starts from what is on the disk). -1: a read failed.
static int scan(uint32_t *free_out) {
    files = dirs = warnings = repairable = 0;
    fat_dirty = 0;
    memset(owner, 0, nclusters + 2);
    if (rd(reserved, fatsz, fat) < 0) return -1;
    for (uint32_t k = 1; k < nfats; k++) {
        if (rd(reserved + (uint64_t)k * fatsz, fatsz, other) < 0) return -1;
        if (memcmp(fat, other, (size_t)fatsz * ssz)) {
            fixable(0, "FAT copy %u differs from the first", k + 1);
            fat_dirty = apply;   // (every copy written from the first below)
        }
    }
    if (type == 32) {
        if (!valid(root_cluster)) err(0, "the root directory's cluster %u is out of range", root_cluster);
        else check_dir("/", root_cluster, 0, 0);
    } else {
        check_dir("/", 0, 0, 0);
    }
    // Clusters in use that no file owns
    uint32_t lost = 0, free_n = 0;
    for (uint32_t k = 2; k < nclusters + 2; k++) {
        uint32_t v = fat_get(fat, k);
        if (v == 0) free_n++;
        else if (!owner[k] && !is_bad(v)) lost++;
    }
    if (lost) {
        if (apply) {
            for (uint32_t k = 2; k < nclusters + 2; k++) {
                uint32_t v = fat_get(fat, k);
                if (v && !owner[k] && !is_bad(v)) { fat_set(k, 0); free_n++; }
            }
        }
        fixable(0, "%u clusters %s in use but belong%s to no file (lost%s)", lost, apply ? "were" : "are", apply ? "ed" : "", apply ? ", now free" : "");
    }
    // The FAT, to every copy
    if (apply && fat_dirty) {
        for (uint32_t k = 0; k < nfats; k++) {
            if (wr(reserved + (uint64_t)k * fatsz, fatsz, fat) < 0) { errors++; break; }
        }
        rx_block_simple(ch, RX_BLOCK_OP_FLUSH);
    }
    if (type == 32 && fsinfo && fsinfo < reserved) {
        uint8_t *s = malloc(ssz);
        if (rd(fsinfo, 1, s) == 0 && le32(s) == 0x41615252 && le32(s + 484) == 0x61417272) {
            uint32_t fc = le32(s + 488);
            if (fc != 0xFFFFFFFF && fc != free_n) {
                if (apply) {
                    s[488] = (uint8_t)free_n; s[489] = (uint8_t)(free_n >> 8);
                    s[490] = (uint8_t)(free_n >> 16); s[491] = (uint8_t)(free_n >> 24);
                    if (rx_block_write(ch, dev_bs, (uint64_t)fsinfo * spb, spb, s) == 0) rx_block_simple(ch, RX_BLOCK_OP_FLUSH);
                    else errors++;
                }
                fixable(0, "FSInfo says %u clusters are free; %u are", fc, free_n);
            }
        }
        free(s);
    }
    *free_out = free_n;
    return 0;
}

int main(int argc, char **argv) {
    int c;
    while ((c = getopt(argc, argv, "anvy")) != -1) {
        if (c == 'a' || c == 'y') fix = 1;
        else if (c == 'v') verbose = 1;
        else if (c != 'n') {
            fprintf(stderr, "usage: fsck.fat [-a] [-v] DEV\n");
            return 16;
        }
    }
    if (optind != argc - 1) {
        fprintf(stderr, "usage: fsck.fat [-a] [-v] DEV\n");
        return 16;
    }
    dev = argv[optind];
    if (!strncmp(dev, "/dev/", 5)) dev += 5;
    rx_block_info_t info;
    int r = rx_block_open(dev, &ch);
    if (r == 0) r = rx_block_info(ch, &info);
    if (r < 0) {
        fprintf(stderr, "fsck.fat: %s: %s\n", dev, r == -ENOENT ? "no such block device" : strerror(-r));
        return 8;
    }
    dev_bs = info.block_size;
    uint8_t *b = malloc(4096 > dev_bs ? 4096 : dev_bs);
    if (rx_block_read(ch, dev_bs, 0, (512 + dev_bs - 1) / dev_bs, b) < 0) {
        fprintf(stderr, "fsck.fat: %s: cannot read the boot sector\n", dev);
        return 8;
    }
    ssz = le16(b + 11);
    spc = b[13];
    reserved = le16(b + 14);
    nfats = b[16];
    uint32_t root_entries = le16(b + 17), total = le16(b + 19) ? le16(b + 19) : le32(b + 32);
    fatsz = le16(b + 22) ? le16(b + 22) : le32(b + 36);
    if (b[510] != 0x55 || b[511] != 0xAA || (ssz != 512 && ssz != 1024 && ssz != 2048 && ssz != 4096) || ssz % dev_bs ||
        !spc || (spc & (spc - 1)) || !reserved || !nfats || !fatsz || !total) {
        printf("%s: not a FAT filesystem (the boot sector is not one)\n", dev);
        return 8;
    }
    spb = ssz / dev_bs;
    csz = ssz * spc;
    root_secs = (root_entries * 32 + ssz - 1) / ssz;
    root_start = reserved + nfats * fatsz;
    data_start = root_start + root_secs;
    nclusters = (total - data_start) / spc;
    type = nclusters < 4085 ? 12 : nclusters < 65525 ? 16 : 32;
    if ((uint64_t)total * ssz > info.block_count * dev_bs) err(0, "the filesystem (%u sectors) is larger than %s", total, dev);
    if (type == 32) {
        root_cluster = le32(b + 44);
        fsinfo = le16(b + 48);
    }
    printf("%s: FAT%d, %u clusters of %u bytes, %u FATs of %u sectors\n", dev, type, nclusters, csz, nfats, fatsz);
    fat = malloc((size_t)fatsz * ssz);
    other = malloc((size_t)fatsz * ssz);
    owner = calloc(nclusters + 2, 1);
    if (!fat || !other || !owner) {
        fprintf(stderr, "fsck.fat: out of memory\n");
        return 8;
    }
    int pre = errors;
    uint32_t free_n;
    if (scan(&free_n) < 0) return 8;
    if (fix && errors == pre && repairable) {
        apply = 1;
        if (scan(&free_n) < 0) return 8;
    }
    printf("%s: %d files, %d directories, %u/%u clusters in use%s\n", dev, files, dirs, nclusters - free_n, nclusters,
           errors || (repairable && !apply) ? "" : warnings ? " (warnings only)" : ", no errors");
    if (errors || (repairable && !apply)) {
        if (errors) printf("%s: %d error%s%s\n", dev, errors, errors == 1 ? "" : "s", fix && repairable ? " (so nothing was repaired)" : "");
        if (repairable && !apply && !fix) printf("%s: %d error%s that fsck.fat -a repairs\n", dev, repairable, repairable == 1 ? "" : "s");
        return 4;
    }
    return fixed ? 1 : 0;
}

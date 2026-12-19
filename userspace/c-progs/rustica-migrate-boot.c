// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// rustica-migrate-boot: move an installation of the old layout (kernels and
// their entries on the EFI partition) to the boot partition layout
// (docs/BOOT.md "The boot partition"; B5, 2026-12-18), in place, when its
// disk has free space for the boot partition. Nothing is resized: without
// the room, the installation keeps the old layout, which keeps getting
// updates, and this says why.
//
//   rustica-migrate-boot [--yes]    look; if it can be done, ask, then do it
//   rustica-migrate-boot status     the layout, a migration under way, the room
//   rustica-migrate-boot --at-startup   (the migrate-boot unit) finish or
//                                   undo what a restart interrupted
//   rustica-migrate-boot --blessed  (bootctl bless) the new layout started:
//                                   the old files go
//
// The steps, each recorded in /var/lib/rustica/migrate-boot (on the root,
// whose journal keeps it) before it is done:
//
//   begin     a new partition in the free space (XBOOTLDR, "Rustica boot")
//   made      it is formatted (FAT32); the images are copied there, each
//             through \rustica\staging, read back and compared, then renamed
//             into \EFI\Rustica
//   copied    every copy is on the disk
//   switch    the switch: the entries on the boot partition (the newest
//             image's counted, three tries), on the EFI partition an entry
//             "rustica-oldlayout" for the image running now (the fallback),
//             loader.conf's rustica-boot, /etc/fstab's line (pass 2)
//   switched  restart: rboot starts the boot partition's entries (they win
//             over the EFI partition's of the same id). When that boot is
//             blessed (bootctl bless, the boot-complete unit), the old
//             kernels and entries on the EFI partition go: phase finish, then
//             done. When rboot falls back to rustica-oldlayout instead (the
//             new image failed its three tries) or it is chosen in the menu,
//             the startup undoes the migration: phase rollback.
//
// A power cut before the switch is complete is undone at the next startup
// (the partition removed, nothing else was changed yet); one during the
// finish or a rollback is finished then. rpg changes nothing while a
// migration is under way (it reads the state file), and this refuses to
// start while rpg works (its lock).
//
// MIGRATE_TEST_PAUSE=copy:N or switch:N (scripts/run-install-test.sh) stops
// after that step, synced, for the test to cut the power there.

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <rustux/device.h>
#include <rustux/gpt.h>
#include <spawn.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#include "efivar.h"

extern char **environ;

#define MIB (1024ull * 1024ull)
#define GIB (1024ull * MIB)
#define MIN_BOOT (512 * MIB)
#define STATE "/var/lib/rustica/migrate-boot"
#define LOG "/var/log/migrate-boot.log"
#define ESP "/boot/efi"
#define BOOT "/boot/rustica"
#define MNT "/run/migrate-boot"
#define OLD_ID "rustica-oldlayout"
#define RPG_LOCK "/var/lib/rpg/lock"

// BC13C2FF-59E6-4262-A352-B275FD6F7172: the Boot Loader Specification's XBOOTLDR
static const uint8_t XBOOTLDR_TYPE[16] = { 0xFF, 0xC2, 0x13, 0xBC, 0xE6, 0x59, 0x62, 0x42, 0xA3, 0x52, 0xB2, 0x75, 0xFD, 0x6F, 0x71, 0x72 };

static struct {
    char phase[16];
    char disk[32], dev[48], guid[40], serial[12];
    int num;
    uint64_t first, last;
    char why[200];
} st;

// ---- messages ----

static void say(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
static void say(const char *fmt, ...) {
    char line[600];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(line, sizeof line, fmt, ap);
    va_end(ap);
    printf("rustica-migrate-boot: %s\n", line);
    fflush(stdout);
    FILE *f = fopen(LOG, "a");
    if (f) {
        time_t t = time(0);
        struct tm tm;
        gmtime_r(&t, &tm);
        fprintf(f, "%04d-%02d-%02dT%02d:%02d:%02dZ %s\n", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec, line);
        fclose(f);
    }
}

static __attribute__((noreturn)) void die(const char *fmt, ...) {
    char line[600];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(line, sizeof line, fmt, ap);
    va_end(ap);
    say("%s", line);
    exit(1);
}

static void human(uint64_t n, char *buf, size_t cap) {
    if (n >= GIB) snprintf(buf, cap, "%.1f GiB", (double)n / GIB);
    else snprintf(buf, cap, "%llu MiB", (unsigned long long)(n / MIB));
}

// ---- programs, files ----

static int run(char *const argv[]) {
    pid_t pid;
    if (posix_spawn(&pid, argv[0], 0, 0, argv, environ) != 0) return 127;
    int s = 0;
    if (waitpid(pid, &s, 0) < 0) return 126;
    return WIFEXITED(s) ? WEXITSTATUS(s) : 128;
}
#define RUN(...) run((char *const[]){ __VA_ARGS__, 0 })

static int exists(const char *p) {
    struct stat s;
    return stat(p, &s) == 0;
}

// The whole file (NUL-terminated); NULL if it cannot be read
static char *slurp(const char *path, size_t *len) {
    FILE *f = fopen(path, "rb");
    if (!f) return 0;
    size_t cap = 4096, n = 0;
    char *b = malloc(cap);
    size_t k;
    while (b && (k = fread(b + n, 1, cap - n - 1, f)) > 0) {
        n += k;
        if (cap - n - 1 == 0) {
            char *nb = realloc(b, cap * 2);
            if (!nb) { free(b); b = 0; break; }
            b = nb;
            cap *= 2;
        }
    }
    fclose(f);
    if (b) b[n] = 0;
    if (len) *len = n;
    return b;
}

// A new file in place of PATH: written beside it, synced, renamed
static int write_atomic(const char *path, const char *text) {
    char tmp[400];
    snprintf(tmp, sizeof tmp, "%s.new", path);
    int fd = open(tmp, O_WRONLY | O_CREAT | O_TRUNC, 0644);
    if (fd < 0) return -errno;
    size_t n = strlen(text);
    int r = write(fd, text, n) == (ssize_t)n ? 0 : -EIO;
    if (r == 0 && fsync(fd) < 0) r = -errno;
    close(fd);
    if (r == 0 && rename(tmp, path) < 0) r = -errno;
    if (r < 0) unlink(tmp);
    return r;
}

// ---- the state ----

static int state_load(void) {
    char *t = slurp(STATE, 0);
    if (!t) return 0;
    memset(&st, 0, sizeof st);
    for (char *l = strtok(t, "\n"); l; l = strtok(0, "\n")) {
        char *v = strchr(l, ' ');
        if (!v) continue;
        *v++ = 0;
        if (!strcmp(l, "phase")) snprintf(st.phase, sizeof st.phase, "%s", v);
        else if (!strcmp(l, "disk")) snprintf(st.disk, sizeof st.disk, "%s", v);
        else if (!strcmp(l, "dev")) snprintf(st.dev, sizeof st.dev, "%s", v);
        else if (!strcmp(l, "guid")) snprintf(st.guid, sizeof st.guid, "%s", v);
        else if (!strcmp(l, "serial")) snprintf(st.serial, sizeof st.serial, "%s", v);
        else if (!strcmp(l, "num")) st.num = atoi(v);
        else if (!strcmp(l, "first")) st.first = strtoull(v, 0, 10);
        else if (!strcmp(l, "last")) st.last = strtoull(v, 0, 10);
        else if (!strcmp(l, "why")) snprintf(st.why, sizeof st.why, "%s", v);
    }
    free(t);
    return st.phase[0] != 0;
}

static void phase(const char *p) {
    snprintf(st.phase, sizeof st.phase, "%s", p);
    char t[1024];
    snprintf(t, sizeof t, "# rustica-migrate-boot's state (man rustica-migrate-boot): do not edit\nphase %s\ndisk %s\ndev %s\nguid %s\nserial %s\nnum %d\nfirst %llu\nlast %llu\nwhy %s\n",
             st.phase, st.disk, st.dev, st.guid, st.serial, st.num, (unsigned long long)st.first, (unsigned long long)st.last, st.why);
    mkdir("/var/lib/rustica", 0755);
    int r = write_atomic(STATE, t);
    sync();
    if (r < 0) die("%s: %s", STATE, strerror(-r));
}

static void test_pause(const char *step, int n) {
    const char *v = getenv("MIGRATE_TEST_PAUSE");
    char want[32];
    snprintf(want, sizeof want, "%s:%d", step, n);
    if (v && !strcmp(v, want)) {
        sync();
        say("test pause (%s %d)", step, n);
        for (;;) sleep(3600);
    }
}

// ---- disks ----

// What is mounted at DIR (/etc/mtab): its device name without /dev/
static int mounted_dev(const char *dir, char *out, size_t cap) {
    FILE *f = fopen("/etc/mtab", "r");
    if (!f) return 0;
    char line[600], src[300], at[300];
    int found = 0;
    while (!found && fgets(line, sizeof line, f)) {
        if (sscanf(line, "%299s %299s", src, at) == 2 && !strcmp(at, dir)) {
            snprintf(out, cap, "%s", strncmp(src, "/dev/", 5) ? src : src + 5);
            found = 1;
        }
    }
    fclose(f);
    return found;
}

static int block_info(const char *name, rx_block_info_t *out) {
    rx_block_info_t *all;
    int n = rx_block_list(&all), found = 0;
    for (int i = 0; i < n && !found; i++)
        if (!strcmp(all[i].name, name)) { *out = all[i]; found = 1; }
    if (n >= 0) free(all);
    return found;
}

static rx_handle_t disk_ch;
static uint32_t disk_bs;
static int drd(void *c, uint64_t lba, uint32_t count, void *buf) { (void)c; return rx_block_read(disk_ch, disk_bs, lba, count, buf); }
static int dwr(void *c, uint64_t lba, uint32_t count, const void *buf) { (void)c; return rx_block_write(disk_ch, disk_bs, lba, count, buf); }

// The disk's GPT (opened: disk_ch, until disk_close); NULL if there is none
static int open_err;  // gpt_open: why the disk could not be opened (a negative errno), 0 if it was
static rx_gpt_t *gpt_open(const char *disk, rx_block_info_t *info) {
    open_err = -ENODEV;
    if (!block_info(disk, info)) return 0;
    if ((open_err = rx_block_open(disk, &disk_ch)) < 0) return 0;
    open_err = 0;
    disk_bs = info->block_size;
    rx_gpt_t *g = malloc(sizeof *g);
    if (!g || rx_gpt_read(g, info->block_size, info->block_count, drd, 0) != 0) {
        free(g);
        rx_handle_close(disk_ch);
        return 0;
    }
    return g;
}

// The table written and flushed (0 or a negative errno); *rescan: the
// driver's answer to reading it again (its partitions then appear or go)
static int gpt_commit(rx_gpt_t *g, const rx_block_info_t *info, int *rescan) {
    int r = rx_gpt_write(g, info->block_size, info->block_count, dwr, 0);
    if (r == 0) r = rx_block_simple(disk_ch, RX_BLOCK_OP_FLUSH);
    *rescan = r == 0 ? rx_block_simple(disk_ch, RX_BLOCK_OP_RESCAN) : r;
    return r;
}

static void gpt_close(rx_gpt_t *g) {
    free(g);
    rx_handle_close(disk_ch);
}

// The largest free region, 1 MiB aligned (blocks); 0 if none
static uint64_t free_region(const rx_gpt_t *g, uint32_t bs, uint64_t *first, uint64_t *last) {
    uint64_t per_mib = MIB / bs, best = 0;
    uint64_t used[RX_GPT_MAX_PARTS][2];
    int n = 0;
    for (uint32_t i = 0; i < g->entries && i < RX_GPT_MAX_PARTS; i++) {
        if (rx_guid_is_zero(g->parts[i].type)) continue;
        used[n][0] = g->parts[i].first;
        used[n][1] = g->parts[i].last;
        n++;
    }
    for (int i = 1; i < n; i++)
        for (int j = i; j > 0 && used[j - 1][0] > used[j][0]; j--) {
            uint64_t a = used[j][0], b = used[j][1];
            used[j][0] = used[j - 1][0]; used[j][1] = used[j - 1][1];
            used[j - 1][0] = a; used[j - 1][1] = b;
        }
    uint64_t cur = g->first_usable;
    *first = *last = 0;
    for (int i = 0; i <= n; i++) {
        uint64_t end = i < n ? used[i][0] : g->last_usable + 1;
        uint64_t a = (cur + per_mib - 1) / per_mib * per_mib, b = end / per_mib * per_mib;
        if (b > a && b - a > best) {
            best = b - a;
            *first = a;
            *last = b - 1;
        }
        if (i < n && used[i][1] + 1 > cur) cur = used[i][1] + 1;
    }
    return best * bs;
}

static void part_name(const char *disk, int num, char *out, size_t cap) {
    size_t l = strlen(disk);
    snprintf(out, cap, "%s%s%d", disk, l && disk[l - 1] >= '0' && disk[l - 1] <= '9' ? "p" : "", num);
}

// ---- what is there ----

// The images on the EFI partition: kernels (rustux*.efi) and system images
// (system*.img), and their bytes
static int esp_images(char names[][64], int max, uint64_t *bytes, uint64_t *largest) {
    DIR *d = opendir(ESP "/EFI/Rustica");
    int n = 0;
    *bytes = *largest = 0;
    if (!d) return 0;
    struct dirent *e;
    while ((e = readdir(d)) && n < max) {
        const char *nm = e->d_name;
        size_t l = strlen(nm);
        int kernel = !strncasecmp(nm, "rustux", 6) && l > 4 && !strcasecmp(nm + l - 4, ".efi");
        int image = !strncasecmp(nm, "system", 6) && l > 4 && !strcasecmp(nm + l - 4, ".img");
        if (!kernel && !image) continue;
        char p[300];
        struct stat s;
        snprintf(p, sizeof p, ESP "/EFI/Rustica/%s", nm);
        if (stat(p, &s) < 0 || !S_ISREG(s.st_mode)) continue;
        snprintf(names[n++], 64, "%s", nm);
        *bytes += (uint64_t)s.st_size;
        if ((uint64_t)s.st_size > *largest) *largest = (uint64_t)s.st_size;
    }
    closedir(d);
    return n;
}

// rboot on the EFI partition knows the boot partition (B2): its loader.conf
// key is in it
static int rboot_knows_boot_partition(void) {
    size_t n;
    char *b = slurp(ESP "/EFI/Rustica/rboot.efi", &n);
    if (!b) return 0;
    int yes = 0;
    for (size_t i = 0; i + 12 <= n && !yes; i++) yes = !memcmp(b + i, "rustica-boot", 12);
    free(b);
    return yes;
}

// An rpg that is working now (its lock written in the last 30 seconds)
static int rpg_busy(void) {
    struct stat s;
    return stat(RPG_LOCK, &s) == 0 && time(0) - s.st_mtime < 30;
}

// The id of the entry this boot started from (rboot's LoaderEntrySelected)
static void selected(char *out, size_t cap) {
    out[0] = 0;
    if (ev_get_str(EFI_LOADER_GUID, "LoaderEntrySelected", out, cap) < 0) out[0] = 0;
}

static int from_old_layout(void) {
    char id[128];
    selected(id, sizeof id);
    return !strncmp(id, OLD_ID, strlen(OLD_ID));
}

// An entry file in DIR for ID (ID.conf or ID+LEFT[-DONE].conf): its name
static int find_entry(const char *dir, const char *id, char *out, size_t cap) {
    DIR *d = opendir(dir);
    if (!d) return 0;
    struct dirent *e;
    size_t il = strlen(id);
    int found = 0;
    while (!found && (e = readdir(d))) {
        if (strncmp(e->d_name, id, il)) continue;
        const char *rest = e->d_name + il;
        if (!strcmp(rest, ".conf") || (rest[0] == '+' && strstr(rest, ".conf"))) {
            snprintf(out, cap, "%s", e->d_name);
            found = 1;
        }
    }
    closedir(d);
    return found;
}

// ---- status ----

enum { LAYOUT_NEW, LAYOUT_OLD, LAYOUT_NONE };

static int layout(void) {
    if (exists(BOOT "/loader")) return LAYOUT_NEW;
    char d[64];
    if (!mounted_dev(ESP, d, sizeof d)) return LAYOUT_NONE;
    uint64_t b, l;
    char names[64][64];
    return esp_images(names, 64, &b, &l) ? LAYOUT_OLD : LAYOUT_NONE;
}

// Whether the old layout can be migrated: 1 yes (the plan in st), 0 not
// (why: said)
static int plan(int speak) {
    char esp_dev[64];
    if (!mounted_dev(ESP, esp_dev, sizeof esp_dev)) {
        if (speak) say("the EFI partition is not mounted at " ESP);
        return 0;
    }
    rx_block_info_t pinfo, dinfo;
    if (!block_info(esp_dev, &pinfo) || !(pinfo.flags & RX_BLOCK_FLAG_PARTITION)) {
        if (speak) say("%s: not a partition", esp_dev);
        return 0;
    }
    char names[64][64];
    uint64_t bytes, largest;
    int n = esp_images(names, 64, &bytes, &largest);
    rx_gpt_t *g = gpt_open(pinfo.parent, &dinfo);
    if (!g && open_err) {
        if (speak) {
            if (getuid() != 0) printf("(The free space on %s: sudo rustica-migrate-boot status reads its partition table.)\n", pinfo.parent);
            else say("%s: %s", pinfo.parent, strerror(-open_err));
        }
        return 0;
    }
    if (!g) {
        if (speak) say("%s has no GPT partition table: this Rustica keeps the old layout (kernels on the EFI partition), which keeps getting updates", pinfo.parent);
        return 0;
    }
    for (uint32_t i = 0; i < g->entries && i < RX_GPT_MAX_PARTS; i++) {
        if (!memcmp(g->parts[i].type, XBOOTLDR_TYPE, 16)) {
            if (speak) say("%s has a boot partition already (partition %u) that is not in use: look at it with lsblk; nothing was changed", pinfo.parent, i + 1);
            gpt_close(g);
            return 0;
        }
    }
    uint64_t first, last, room = free_region(g, dinfo.block_size, &first, &last);
    // Room for the images there now and one more (an upgrade writes the
    // new one before the oldest goes), and some to spare; 2 GiB on a disk
    // of 16 GiB or more, 1 GiB otherwise (the installer's sizes)
    uint64_t need = bytes + 2 * largest + 32 * MIB;
    if (need < MIN_BOOT) need = MIN_BOOT;
    uint64_t want = dinfo.block_count * dinfo.block_size >= 16 * GIB ? 2 * GIB : 1 * GIB;
    if (want < need) want = (need + MIB - 1) / MIB * MIB;
    int slot = -1;
    for (uint32_t i = 0; i < g->entries && i < RX_GPT_MAX_PARTS && slot < 0; i++)
        if (rx_guid_is_zero(g->parts[i].type)) slot = (int)i;
    gpt_close(g);
    char h1[16], h2[16];
    human(room, h1, sizeof h1);
    human(need, h2, sizeof h2);
    if (room < need || slot < 0) {
        if (speak) {
            if (slot < 0) say("%s's partition table has no free entry for a boot partition.", pinfo.parent);
            else if (room) say("%s has %s of free space outside its partitions; a boot partition needs %s (the %d image file%s on the EFI partition and room for an upgrade).",
                               pinfo.parent, h1, h2, n, n == 1 ? "" : "s");
            else say("%s has no free space outside its partitions; a boot partition needs %s (the %d image file%s on the EFI partition and room for an upgrade).",
                     pinfo.parent, h2, n, n == 1 ? "" : "s");
            say("This Rustica keeps the old layout (kernels on the EFI partition), which keeps getting updates. Making room would mean shrinking a partition (the root filesystem); rustica-migrate-boot does not resize partitions.");
        }
        return 0;
    }
    uint64_t size = room < want ? room : want;
    memset(&st, 0, sizeof st);
    snprintf(st.disk, sizeof st.disk, "%s", pinfo.parent);
    st.num = slot + 1;
    part_name(st.disk, st.num, st.dev, sizeof st.dev);
    st.first = first;
    st.last = first + size / dinfo.block_size - 1;
    if (speak) {
        char hs[16];
        human(size, hs, sizeof hs);
        say("%s: a boot partition of %s (%s) can be made in its %s of free space; the %d image file%s on the EFI partition (%s) are copied there.",
            st.disk, hs, st.dev, h1, n, n == 1 ? "" : "s", (human(bytes, h2, sizeof h2), h2));
    }
    return 1;
}

static int cmd_status(void) {
    int lay = layout();
    if (state_load()) {
        printf("A migration to the boot partition is under way: %s (partition %s).\n", st.phase, st.dev);
        if (!strcmp(st.phase, "switched")) printf("Restart: the boot partition's entries start. When that start is complete, the old files on the EFI partition go.\n");
        else if (!strcmp(st.phase, "rollback")) printf("It is being undone (%s); the next start finishes that.\n", st.why);
        else printf("It was interrupted; the next start undoes or finishes it.\n");
        return 0;
    }
    if (lay == LAYOUT_NEW) {
        printf("This Rustica uses the boot partition (" BOOT "): nothing to migrate.\n");
        return 0;
    }
    if (lay == LAYOUT_NONE) {
        printf("No Rustica kernels on the EFI partition (" ESP "/EFI/Rustica): nothing to migrate.\n");
        return 0;
    }
    printf("This Rustica uses the old layout: its kernels are on the EFI partition.\n");
    if (plan(1)) printf("sudo rustica-migrate-boot moves them to a boot partition of their own.\n");
    return 0;
}

// ---- copying ----

static void mkdirs(const char *base, const char *const *rel) {
    char p[400];
    for (int i = 0; rel[i]; i++) {
        snprintf(p, sizeof p, "%s/%s", base, rel[i]);
        mkdir(p, 0755);
    }
}

// FROM to TO through DIR's staging folder: written, synced, read back and
// compared, then renamed
static void copy_verified(const char *from, const char *to, const char *staging) {
    char tmp[400];
    const char *base = strrchr(to, '/');
    snprintf(tmp, sizeof tmp, "%s/%s.tmp", staging, base ? base + 1 : to);
    int in = open(from, O_RDONLY);
    if (in < 0) die("%s: %s", from, strerror(errno));
    int out = open(tmp, O_WRONLY | O_CREAT | O_TRUNC, 0644);
    if (out < 0) die("%s: %s", tmp, strerror(errno));
    enum { CH = 1 << 20 };
    char *a = malloc(CH), *b = malloc(CH);
    if (!a || !b) die("out of memory");
    ssize_t k;
    while ((k = read(in, a, CH)) > 0)
        if (write(out, a, (size_t)k) != k) die("%s: %s (write)", tmp, strerror(errno));
    if (k < 0) die("%s: %s (read)", from, strerror(errno));
    if (fsync(out) < 0) die("%s: %s (sync)", tmp, strerror(errno));
    close(out);
    // Read back: the copy must be the original, byte for byte
    lseek(in, 0, SEEK_SET);
    int back = open(tmp, O_RDONLY);
    if (back < 0) die("%s: %s (read back)", tmp, strerror(errno));
    for (;;) {
        ssize_t x = read(in, a, CH), y = read(back, b, CH);
        if (x != y || (x > 0 && memcmp(a, b, (size_t)x))) die("%s reads back differently from %s (the disk?): nothing was switched; the next start undoes the migration", tmp, from);
        if (x <= 0) break;
    }
    close(back);
    close(in);
    free(a);
    free(b);
    if (rename(tmp, to) < 0) die("%s: %s", to, strerror(errno));
}

// The entries for the boot partition: the EFI partition's Rustica entries
// (rpg's and the installer's), the newest image's counted (three tries),
// so a boot partition whose image does not start falls back to
// rustica-oldlayout
static void write_entries(const char *bp) {
    DIR *d = opendir(ESP "/loader/entries");
    if (!d) die(ESP "/loader/entries: %s", strerror(errno));
    struct dirent *e;
    // The default's image (loader.conf's default entry)
    char def[128] = "rustica", *lc = slurp(ESP "/loader/loader.conf", 0), newest[300] = "";
    if (lc) {
        for (char *l = strtok(lc, "\n"); l; l = strtok(0, "\n"))
            if (!strncmp(l, "default", 7)) sscanf(l + 7, " %127s", def);
        free(lc);
    }
    for (char *s = def; *s; s++) if (*s == '*') *s = 0;
    char dn[200], p[400];
    if (find_entry(ESP "/loader/entries", def, dn, sizeof dn)) {
        snprintf(p, sizeof p, ESP "/loader/entries/%s", dn);
        char *t = slurp(p, 0);
        char *ef = t ? strstr(t, "\nefi") : 0;
        if (ef) sscanf(ef + 4, " %299s", newest);
        free(t);
    }
    int n = 0;
    while ((e = readdir(d))) {
        const char *nm = e->d_name;
        size_t l = strlen(nm);
        if (strncmp(nm, "rustica", 7) || l < 6 || strcmp(nm + l - 5, ".conf") || !strncmp(nm, OLD_ID, strlen(OLD_ID))) continue;
        snprintf(p, sizeof p, ESP "/loader/entries/%s", nm);
        char *t = slurp(p, 0);
        if (!t) die("%s: %s", p, strerror(errno));
        char efi[300] = "";
        char *ef = strstr(t, "\nefi");
        if (ef) sscanf(ef + 4, " %299s", efi);
        // ID[+LEFT[-DONE]].conf: a counted one keeps its count; the
        // newest image's uncounted ones get three tries
        char out[300];
        if (!strchr(nm, '+') && newest[0] && !strcasecmp(efi, newest)) snprintf(out, sizeof out, "%s/loader/entries/%.*s+3.conf", bp, (int)(l - 5), nm);
        else snprintf(out, sizeof out, "%s/loader/entries/%s", bp, nm);
        int r = write_atomic(out, t);
        free(t);
        if (r < 0) die("%s: %s", out, strerror(-r));
        n++;
    }
    closedir(d);
    if (!n) die("no Rustica entries in " ESP "/loader/entries: nothing to start from the boot partition");
}

// rustica-oldlayout on the EFI partition: the image running now (it
// started, so it is good), as the entry that started it says
static void write_old_entry(void) {
    char id[128], dn[200], p[400];
    selected(id, sizeof id);
    // rboot's extras (ID-recovery, ID-live, ID-lab) are the entry ID's
    char *x;
    if ((x = strstr(id, "-recovery")) || (x = strstr(id, "-live")) || (x = strstr(id, "-lab"))) *x = 0;
    char *t = 0;
    if (id[0] && find_entry(ESP "/loader/entries", id, dn, sizeof dn)) {
        snprintf(p, sizeof p, ESP "/loader/entries/%s", dn);
        t = slurp(p, 0);
    }
    if (!t && find_entry(ESP "/loader/entries", "rustica", dn, sizeof dn)) {
        snprintf(p, sizeof p, ESP "/loader/entries/%s", dn);
        t = slurp(p, 0);
    }
    if (!t) die("no Rustica entry on the EFI partition to keep as the fallback");
    char efi[300] = "", opts[600] = "";
    char *ef = strstr(t, "\nefi"), *op = strstr(t, "\noptions");
    if (ef) sscanf(ef + 4, " %299s", efi);
    if (op) {
        op += 8;
        while (*op == ' ' || *op == '\t') op++;
        size_t k = strcspn(op, "\n");
        snprintf(opts, sizeof opts, "%.*s", (int)k, op);
    }
    free(t);
    if (!efi[0]) die("%s: no efi line", p);
    char text[1200];
    snprintf(text, sizeof text,
             "# rustica-migrate-boot: the old layout's image, started if the boot partition's does not start; removed once it has\n"
             "title   Rustica (old layout, before the boot partition)\nefi     %s\noptions %s\nsort-key 10\n",
             efi, opts);
    int r = write_atomic(ESP "/loader/entries/" OLD_ID ".conf", text);
    if (r < 0) die(ESP "/loader/entries/" OLD_ID ".conf: %s", strerror(-r));
}

// loader.conf without (or with) rustica-boot
static int set_loader_conf(const char *guid) {
    char *t = slurp(ESP "/loader/loader.conf", 0);
    char out[4096] = "";
    size_t k = 0;
    if (t) {
        for (char *l = strtok(t, "\n"); l; l = strtok(0, "\n"))
            if (strncmp(l, "rustica-boot", 12)) k += (size_t)snprintf(out + k, sizeof out - k, "%s\n", l);
        free(t);
    }
    if (guid) snprintf(out + k, sizeof out - k, "rustica-boot PARTUUID=%s\n", guid);
    return write_atomic(ESP "/loader/loader.conf", out);
}

// /etc/fstab without (or with) the boot partition's line
static int set_fstab(const char *serial) {
    char *t = slurp("/etc/fstab", 0);
    char out[8192] = "";
    size_t k = 0;
    if (t) {
        for (char *l = strtok(t, "\n"); l; l = strtok(0, "\n")) {
            char a[300] = "", b[300] = "";
            sscanf(l, "%299s %299s", a, b);
            if (!strcmp(b, BOOT) || strstr(l, "# The boot partition")) continue;
            k += (size_t)snprintf(out + k, sizeof out - k, "%s\n", l);
        }
        free(t);
    }
    if (serial)
        snprintf(out + k, sizeof out - k, "# The boot partition: kernels, system images, rboot's entries (checked at startup; rustica-migrate-boot)\nUUID=%.4s-%.4s " BOOT " vfat rw,nofail 0 2\n", serial, serial + 4);
    return write_atomic("/etc/fstab", out);
}

// ---- migrate ----

static int ask_yes(void) {
    printf("Move the kernels to a boot partition of their own? Nothing is switched until every copy is checked; the old files stay on the EFI partition until the new layout has started. [y/N] ");
    fflush(stdout);
    char a[16] = "";
    if (!fgets(a, sizeof a, stdin)) return 0;
    return a[0] == 'y' || a[0] == 'Y';
}

static int migrate(int yes) {
    if (getuid() != 0) die("moving the kernels needs root (sudo rustica-migrate-boot)");
    if (state_load()) die("a migration is under way already (%s): rustica-migrate-boot status; a restart finishes or undoes it", st.phase);
    char *cl = slurp("/run/cmdline", 0);
    int live = cl && strstr(cl, "root=live");
    free(cl);
    if (live) die("this is a live session (root=live): run it on the installed Rustica");
    int lay = layout();
    if (lay == LAYOUT_NEW) { printf("This Rustica uses the boot partition already: nothing to do.\n"); return 0; }
    if (lay == LAYOUT_NONE) { printf("No Rustica kernels on the EFI partition (" ESP "/EFI/Rustica): nothing to migrate.\n"); return 0; }
    if (!rboot_knows_boot_partition()) die("rboot on the EFI partition is older than the boot partition: sudo rpg upgrade first (it brings the new rboot)");
    if (rpg_busy()) die("rpg is changing the system: try again when it has finished");
    if (!plan(1)) return 0;
    if (!yes && !ask_yes()) { printf("Nothing was changed.\n"); return 0; }
    // The state first: rpg refuses from now on; then rpg's lock once more
    uint8_t g[16];
    rx_guid_random(g);
    rx_guid_format(g, st.guid);
    for (char *c = st.guid; *c; c++) if (*c >= 'A' && *c <= 'Z') *c += 32;
    rx_guid_random(g);
    snprintf(st.serial, sizeof st.serial, "%02X%02X%02X%02X", g[0], g[1], g[2], g[3]);
    phase("begin");
    if (rpg_busy()) {
        unlink(STATE);
        die("rpg is changing the system: try again when it has finished");
    }
    say("making the boot partition %s on %s", st.dev, st.disk);
    rx_block_info_t info;
    rx_gpt_t *gt = gpt_open(st.disk, &info);
    if (!gt) die("%s: cannot read its partition table", st.disk);
    rx_gpt_part_t *p = &gt->parts[st.num - 1];
    memset(p, 0, sizeof *p);
    memcpy(p->type, XBOOTLDR_TYPE, 16);
    rx_guid_parse(st.guid, p->guid);
    p->first = st.first;
    p->last = st.last;
    snprintf(p->name, sizeof p->name, "Rustica boot");
    int rs, r = gpt_commit(gt, &info, &rs);
    gpt_close(gt);
    if (r < 0) die("cannot write %s's partition table: %s (the next start undoes the migration)", st.disk, strerror(-r));
    if (rs < 0) die("%s's driver cannot read its new partition table: %s (the next start undoes the migration)", st.disk, strerror(-rs));
    for (int i = 0; i < 100 && !block_info(st.dev, &info); i++) usleep(100000);
    if (RUN("/bin/mkfs.fat", "-F", "32", "-n", "RUSTICABOOT", "-i", st.serial, st.dev)) die("mkfs.fat %s failed (the next start undoes the migration)", st.dev);
    phase("made");
    mkdir(MNT, 0755);
    if (RUN("/bin/mount", "-t", "vfat", "-o", "rw!", st.dev, MNT)) die("cannot mount %s (the next start undoes the migration)", st.dev);
    static const char *const dirs[] = { "EFI", "EFI/Rustica", "loader", "loader/entries", "rustica", "rustica/staging", 0 };
    mkdirs(MNT, dirs);
    char names[64][64];
    uint64_t bytes, largest;
    int n = esp_images(names, 64, &bytes, &largest);
    for (int i = 0; i < n; i++) {
        char from[300], to[300];
        snprintf(from, sizeof from, ESP "/EFI/Rustica/%s", names[i]);
        snprintf(to, sizeof to, MNT "/EFI/Rustica/%s", names[i]);
        say("copying %s", names[i]);
        copy_verified(from, to, MNT "/rustica/staging");
        test_pause("copy", i + 1);
    }
    sync();
    phase("copied");
    say("switching: the entries on the boot partition, the fallback on the EFI partition, loader.conf, /etc/fstab");
    phase("switch");
    write_old_entry();
    test_pause("switch", 1);
    write_entries(MNT);
    test_pause("switch", 2);
    if ((r = set_loader_conf(st.guid)) < 0) die(ESP "/loader/loader.conf: %s", strerror(-r));
    if ((r = set_fstab(st.serial)) < 0) die("/etc/fstab: %s", strerror(-r));
    sync();
    RUN("/bin/umount", MNT);
    phase("switched");
    say("done: restart to start from the boot partition %s. The old kernels stay on the EFI partition until then; if the boot partition's image does not start (three tries), rboot starts the old one (\"Rustica (old layout ...)\") and the migration is undone.", st.dev);
    return 0;
}

// ---- after a restart ----

// Undo: the fstab line, rustica-boot, the fallback entry, the partition
static void rollback(const char *why) {
    if (strcmp(st.phase, "rollback")) {
        snprintf(st.why, sizeof st.why, "%s", why);
        phase("rollback");
    }
    say("undoing the migration to the boot partition %s: %s", st.dev[0] ? st.dev : "(not made)", st.why);
    char d[64];
    if (mounted_dev(BOOT, d, sizeof d)) RUN("/bin/umount", BOOT);
    if (mounted_dev(MNT, d, sizeof d)) RUN("/bin/umount", MNT);
    int r;
    if ((r = set_fstab(0)) < 0) say("/etc/fstab: %s", strerror(-r));
    if ((r = set_loader_conf(0)) < 0) say(ESP "/loader/loader.conf: %s", strerror(-r));
    unlink(ESP "/loader/entries/" OLD_ID ".conf");
    // The partition, if it is there (by its GUID: never another)
    rx_block_info_t info;
    rx_gpt_t *g = st.disk[0] ? gpt_open(st.disk, &info) : 0;
    if (g) {
        uint8_t want[16];
        int gone = 1;
        if (rx_guid_parse(st.guid, want) == 0) {
            for (uint32_t i = 0; i < g->entries && i < RX_GPT_MAX_PARTS; i++) {
                if (!rx_guid_is_zero(g->parts[i].type) && !memcmp(g->parts[i].guid, want, 16)) {
                    memset(&g->parts[i], 0, sizeof g->parts[i]);
                    int rs;
                    gone = gpt_commit(g, &info, &rs) == 0;
                    // (the table is what counts; lsblk may show the
                    // partition until the restart)
                    if (gone && rs < 0) say("%s's driver did not read its table again (%s): the partition goes from lsblk at the next start", st.disk, strerror(-rs));
                    break;
                }
            }
        }
        gpt_close(g);
        if (!gone) die("cannot write %s's partition table: the next start tries again", st.disk);
    }
    sync();
    unlink(STATE);
    sync();
    say("undone: this Rustica keeps the old layout (kernels on the EFI partition)");
}

// The old files on the EFI partition, once the new layout has started
static void finish(void) {
    if (strcmp(st.phase, "finish")) phase("finish");
    say("the boot partition %s started: removing the old kernels and entries from the EFI partition", st.dev);
    char names[64][64], p[400];
    uint64_t bytes, largest;
    int n = esp_images(names, 64, &bytes, &largest);
    for (int i = 0; i < n; i++) {
        snprintf(p, sizeof p, ESP "/EFI/Rustica/%s", names[i]);
        unlink(p);
    }
    DIR *d = opendir(ESP "/loader/entries");
    struct dirent *e;
    while (d && (e = readdir(d))) {
        if (strncmp(e->d_name, "rustica", 7)) continue;
        snprintf(p, sizeof p, ESP "/loader/entries/%s", e->d_name);
        unlink(p);
    }
    if (d) closedir(d);
    sync();
    unlink(STATE);
    sync();
    say("done: this Rustica uses the boot partition %s", st.dev);
}

static int at_startup(void) {
    if (!state_load()) return 0;
    if (!strcmp(st.phase, "rollback")) rollback(st.why);
    else if (!strcmp(st.phase, "finish")) finish();
    else if (strcmp(st.phase, "switched")) rollback("it was interrupted (a power cut?) before it had switched");
    else if (from_old_layout()) rollback("the boot partition's image did not start (rboot started the old layout's)");
    else say("the boot partition %s started; the old files on the EFI partition go once this start is complete", st.dev);
    return 0;
}

// bootctl bless: this start is complete. From the new layout: finish.
static int blessed(void) {
    if (!state_load()) return 0;
    if (!strcmp(st.phase, "finish")) { finish(); return 0; }
    if (strcmp(st.phase, "switched") || from_old_layout()) return 0;
    char id[128], dn[200];
    selected(id, sizeof id);
    char *x;
    if ((x = strstr(id, "-recovery")) || (x = strstr(id, "-live")) || (x = strstr(id, "-lab"))) *x = 0;
    if (!id[0] || !find_entry(BOOT "/loader/entries", id, dn, sizeof dn)) return 0;
    finish();
    return 0;
}

static int usage(int code) {
    fprintf(code ? stderr : stdout,
            "usage: rustica-migrate-boot [--yes]   move the kernels from the EFI partition to a boot partition\n"
            "       rustica-migrate-boot status    the layout, a migration under way, the room for one\n"
            "(man rustica-migrate-boot; --at-startup and --blessed are for the system)\n");
    return code;
}

int main(int argc, char **argv) {
    int yes = 0;
    const char *cmd = "migrate";
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--yes") || !strcmp(argv[i], "-y")) yes = 1;
        else if (!strcmp(argv[i], "status") || !strcmp(argv[i], "--dry-run")) cmd = "status";
        else if (!strcmp(argv[i], "--at-startup")) cmd = "startup";
        else if (!strcmp(argv[i], "--blessed")) cmd = "blessed";
        else if (!strcmp(argv[i], "-h") || !strcmp(argv[i], "--help")) return usage(0);
        else return usage(2);
    }
    if (!strcmp(cmd, "status")) return cmd_status();
    if (!strcmp(cmd, "startup")) return at_startup();
    if (!strcmp(cmd, "blessed")) return blessed();
    return migrate(yes);
}

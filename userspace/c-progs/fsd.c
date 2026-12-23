// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// fsd: the filesystem service. Serves one directory tree over channels
// (protocol in <rustux/fs.h>, docs/FS.md):
//
//   /          tmpfs (in memory, writable)
//   /tmp       tmpfs
//   /root      tmpfs (root's home)
//   /etc       tmpfs, filled from the boot image's etc/ at start (so the
//              settings can be changed until the next boot)
//   /boot      bootfs: the boot image, read-only
//   /bin       bootfs's bin directory (mounted again)
//   /usr       bootfs's usr directory (mounted again)
//   /dev       devices: null (reads nothing, takes every write), zero, and
//              urandom and random (random bytes from getrandom: the same)
//              (reads zeros)
//   /svc       services (tmpfs): opening one hands the connection to the
//              program serving it (RX_FS_OP_SERVE; devmgr, drivers)
//   /mnt, /boot/efi, /boot/rustica  empty directories to mount filesystems on
//   /run       tmpfs: runtime state (mtab; /etc/mtab is a link to it)
//
// Root filesystem on a disk (step 15): a filesystem mounted on "/" takes
// everything at the top that is not one of fsd's own directories (boot,
// bin, usr, dev, svc, tmp, mnt, run): /etc, /root, /home, /var, ... are
// then on the disk, and fsd's in-memory /etc and /root go away. Missing
// files of /etc are copied from the boot image when it is mounted.
//
// Symbolic links (step 15): tmpfs has them; a walk that meets one starts
// again from the root with the link's target in its place (the servers of
// mounted filesystems do the same through RX_FS_REDIRECT replies).
//
// Mounts (step 14): another filesystem's server (fatfs) can be attached
// at a directory (RX_FS_OP_MOUNT). Path requests that go below it are
// forwarded to its root connection, synchronously with a time limit;
// files opened there talk to that server directly. /etc/mtab lists the
// mounts.
//
// Views (FoxDen step FD2): RX_FS_OP_VIEW makes a root that sees only the
// paths listed, each read-write, read-only or open-only (services,
// devices); an app's sandbox. Every connection opened through a view keeps
// it (a link fsd follows is looked at again); a read-only directory is
// served by fsd itself (a proxy, with the real one in rdir), never handed
// out, so nothing below it can be changed; the directories above the
// paths are proxies too, listing only the way down. See view_*().
//
// init starts fsd with the boot image VMO (PA_VMO_BOOTFS) and the server
// end of the first root connection (PA_USER0). Every open file or
// directory is a connection; connections opened from another one (OPEN) or
// cloned (CLONE) are added to the set fsd waits on. Single-threaded: one
// request at a time.

#include <errno.h>
#include <fcntl.h>
#include <rustux/fs.h>
#include <rustux/process.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/random.h>
#include <unistd.h>

#include "perm.h"

#define MAX_CONNS 1000
// A walk reached a mounted filesystem: g_remote and g_rest say where
#define EREMOTE_FS 10000
// A walk met a symbolic link: start again with g_redirect
#define EREDIRECT 10001
#define FORWARD_MS 30000
#define FSD_PATH_MAX 4096

struct node {
    uint32_t type;          // RX_FS_TYPE_FILE, _DIR, _CHR, _SERVICE or _SYMLINK (data: the target)
    rx_handle_t svc;        // services: channel to the server
    int dev;                // devices: DEV_NULL or DEV_ZERO
    uint32_t mode;
    uint32_t uid, gid;      // owner (step 17)
    int read_only;          // bootfs
    uint32_t fsid;          // which filesystem: 1 tmpfs, 2 bootfs, 3 devices (st_dev)
    char *name;
    struct node *parent;
    struct node *first, *next; // children (directories), siblings
    struct node *mount;     // a directory mounted here (followed on lookup)
    rx_handle_t remote;     // another filesystem mounted here: its root connection
    char *mnt_source, *mnt_type;
    uint32_t mnt_flags;
    struct node *mnt_next;  // mounts in mount order (for /etc/mtab)
    uint64_t ino;
    int64_t mtime;
    int linked;             // still in a directory
    int keep;               // never freed: the root, the boot image's top (in no directory)
    int open;               // open file descriptions referring to it
    // File contents: tmpfs files own `data`; bootfs files point into the image
    char *data;
    const char *rodata;
    uint64_t size, cap;
};

// An open file description: shared by connections cloned from each other
struct ofd {
    struct node *node;
    uint64_t offset;
    int flags;              // O_* from open
    int refs;
    int can_read;           // a directory opened by someone who may list it
    uint32_t dir_pos;       // READDIR position (entries returned so far)
    rx_handle_t rdir;       // "/" with a root filesystem: its root directory, for READDIR
                            // (a view's read-only directory: the real one)
    int rphase;             // READDIR of "/": 1 once fsd's own entries are done
    struct view *view;      // opened through a view (FoxDen step FD2): its paths only
    char *vpath;            // the path it was opened at, from the root ("": the root)
    int vro;                // below a read-only path of the view
    int vproxy;             // served by fsd for the view: a directory above its paths
                            // (rdir 0) or a read-only one (rdir: the real one)
};

#define VIEW_MAX 48
struct ventry {
    char *path;             // from the root, no leading '/'
    size_t len;
    int mode;               // RX_FS_VIEW_RO, _RW, _OPEN
};
struct view {
    int refs;
    int n;
    struct ventry e[VIEW_MAX];
};

struct conn {
    rx_handle_t ch;
    struct ofd *ofd;
};

static struct conn conns[MAX_CONNS];
// Who sent the request being served (step 17): its permissions
static rx_sender_t who;
static int nconns;
static uint64_t next_ino = 1;
// The boot image: its VMO and where we mapped it (GET_VMO)
static rx_handle_t image_vmo;
static const unsigned char *image_base;

static struct node *root;
static struct node *mounts;          // first remote mount
static char *mtab_base;              // /etc/mtab as it came from the boot image
// Where the last walk left the tree (EREMOTE_FS)
static struct node *g_remote;
static const char *g_rest;
static size_t g_rest_len;
static uint32_t next_txid = 1;
static int set_size(struct node *n, uint64_t size);
// Where a walk was sent instead (EREDIRECT): a path from the root, and
// which of the request's paths it replaces
static char g_redirect[FSD_PATH_MAX];
static int g_which;
// A handle that came back with a forwarded reply (a redirected OPEN)
static rx_handle_t g_fwd_handle;
// The payload of the last RX_FS_REDIRECT reply
static char g_rpay[FSD_PATH_MAX + 2];
static size_t g_rpay_len;
static void path_of(struct node *n, char *buf, size_t cap);

// fsd's own directories at the top, kept when a root filesystem is mounted
static int system_name(const char *s, size_t n) {
    static const char *names[] = { "boot", "bin", "usr", "dev", "svc", "tmp", "mnt", "run" };
    for (size_t i = 0; i < sizeof names / sizeof *names; i++)
        if (strlen(names[i]) == n && !memcmp(names[i], s, n)) return 1;
    return 0;
}

// `in` (n bytes) with "." and ".." resolved and slashes collapsed, into
// g_redirect without the leading '/'
static int set_redirect(const char *in, size_t n) {
    char *out = g_redirect;
    size_t len = 0, i = 0;
    while (i < n) {
        while (i < n && in[i] == '/') i++;
        size_t j = i;
        while (j < n && in[j] != '/') j++;
        size_t k = j - i;
        if (k == 0) break;
        if (k == 1 && in[i] == '.') {
        } else if (k == 2 && in[i] == '.' && in[i + 1] == '.') {
            while (len > 0 && out[len - 1] != '/') len--;
            if (len > 0) len--;
        } else {
            if (len + 1 + k >= FSD_PATH_MAX) return -ENAMETOOLONG;
            if (len) out[len++] = '/';
            memcpy(out + len, in + i, k);
            len += k;
        }
        i = j;
    }
    out[len] = 0;
    return -EREDIRECT;
}

// Redirect through a link in directory `dir`: its target, then `rest`
static int redirect_link(struct node *dir, const struct node *link, const char *rest, size_t rest_len) {
    char buf[FSD_PATH_MAX * 2 + 2];
    size_t used = 0;
    if (link->size && link->data[0] != '/') {
        path_of(dir, buf, FSD_PATH_MAX);
        used = strlen(buf);
        buf[used++] = '/';
    }
    if (used + link->size + 1 + rest_len >= sizeof buf) return -ENAMETOOLONG;
    memcpy(buf + used, link->data, link->size);
    used += link->size;
    if (rest_len) {
        buf[used++] = '/';
        memcpy(buf + used, rest, rest_len);
        used += rest_len;
    }
    g_which = 0;
    return set_redirect(buf, used);
}

static int64_t now(void) { return rx_clock_get_utc(); } // ns since 1970

static struct node *new_node(uint32_t type, const char *name, struct node *parent, uint32_t mode) {
    struct node *n = calloc(1, sizeof *n);
    if (!n) return 0;
    n->type = type;
    n->mode = mode;
    n->name = strdup(name);
    n->ino = next_ino++;
    n->mtime = now();
    n->fsid = 1;
    n->uid = who.euid;
    n->gid = parent && (parent->mode & 02000) ? parent->gid : who.egid;
    if (parent) {
        n->parent = parent;
        n->read_only = parent->read_only;
        n->fsid = parent->fsid;
        // Keep entries in creation order: append
        struct node **p = &parent->first;
        while (*p) p = &(*p)->next;
        *p = n;
        n->linked = 1;
        parent->mtime = n->mtime;
    }
    return n;
}

static void detach(struct node *n) {
    struct node **p = &n->parent->first;
    while (*p && *p != n) p = &(*p)->next;
    if (*p) *p = n->next;
    n->next = 0;
    n->parent->mtime = now();
    n->linked = 0;
}

static void maybe_free(struct node *n) {
    if (n->linked || n->open || n->keep) return;
    // Its entries go with it: each freed now, or at its own last close
    // (2026-12-21: they were left pointing at it, freed; fsd's own /var
    // when the root filesystem was mounted over it)
    while (n->first) {
        struct node *c = n->first;
        n->first = c->next;
        c->next = 0;
        c->parent = 0;
        c->linked = 0;
        maybe_free(c);
    }
    if (n->svc) rx_handle_close(n->svc);
    free(n->data);
    free(n->name);
    free(n);
}

static int may(const struct node *n, int want) {
    return perm_may(&who, n->mode, n->uid, n->gid, n->type == RX_FS_TYPE_DIR, want);
}

// Files of /etc only root may read (or write)
static uint32_t etc_mode(const char *name) {
    if (!strcmp(name, "shadow") || !strcmp(name, "gshadow")) return 0600;
    if (!strcmp(name, "sudoers")) return 0440;
    return 0644;
}

static struct node *follow(struct node *n) {
    while (n && n->mount) n = n->mount;
    return n;
}

static struct node *child(struct node *dir, const char *name, size_t len) {
    for (struct node *c = dir->first; c; c = c->next) {
        if (strlen(c->name) == len && !memcmp(c->name, name, len)) return follow(c);
    }
    return 0;
}

// Walk `path` (len bytes, '/'-separated, relative) from `dir`. If `parent`
// is not NULL, stop before the last component: *parent gets its directory
// and *last/*last_len the name. Returns 0 or a negative errno:
// EREMOTE_FS (another filesystem: g_remote, g_rest), EREDIRECT (a link:
// g_redirect). Links are followed on the way, and at the end if `follow`.
static int walk_f(struct node *dir, const char *path, size_t len, struct node **out,
                  struct node **parent, const char **last, size_t *last_len, int follow_last) {
    struct node *n = follow(dir);
    size_t i = 0;
    while (i < len && path[i] == '/') i++;
    if (i == len) {
        if (parent) return -EEXIST; // no last component: it is the directory itself
        *out = n;
        return 0;
    }
    for (;;) {
        size_t j = i;
        while (j < len && path[j] != '/') j++;
        size_t k = j;
        while (k < len && path[k] == '/') k++;
        int final = k == len;
        if (j - i > 255) return -ENAMETOOLONG;
        if ((j - i == 1 && path[i] == '.') || (j - i == 2 && path[i] == '.' && path[i + 1] == '.')) return -EINVAL;
        if (n->type != RX_FS_TYPE_DIR) return -ENOTDIR;
        if (!may(n, MAY_EXEC)) return -EACCES;
        struct node *c = child(n, path + i, j - i);
        if (n == root && root->remote && !c) {
            // Not one of ours: on the root filesystem
            g_remote = root;
            g_rest = path + i;
            g_rest_len = len - i;
            return -EREMOTE_FS;
        }
        if (final && parent) {
            *parent = n;
            *last = path + i;
            *last_len = j - i;
            return 0;
        }
        if (!c) return -ENOENT;
        if (c->type == RX_FS_TYPE_SYMLINK && (!final || follow_last)) return redirect_link(n, c, path + k, len - k);
        if (c->remote) {
            // Below here is another filesystem: the rest of the path is its
            g_remote = c;
            g_rest = path + k;
            g_rest_len = len - k;
            return -EREMOTE_FS;
        }
        if (final) {
            *out = c;
            return 0;
        }
        n = c;
        i = k;
    }
}

static int walk(struct node *dir, const char *path, size_t len, struct node **out,
                struct node **parent, const char **last, size_t *last_len) {
    return walk_f(dir, path, len, out, parent, last, last_len, 1);
}

static void attr_of(struct node *n, rx_fs_attr_t *a) {
    memset(a, 0, sizeof *a);
    a->type = n->type;
    a->mode = n->mode;
    a->size = n->size;
    a->ino = n->ino;
    a->nlink = n->type == RX_FS_TYPE_DIR ? 2 : 1;
    a->mtime_ns = n->mtime;
    a->read_only = (uint32_t)n->read_only;
    a->fsid = n->fsid;
    a->uid = n->uid;
    a->gid = n->gid;
}

// ---- connections ----

static int add_conn(rx_handle_t ch, struct ofd *o) {
    if (nconns == MAX_CONNS) {
        // Said once a minute at most (the kernel log: L2, 2026-12-21)
        static uint64_t said;
        uint64_t now = rx_clock_get_monotonic();
        if (!said || now - said > 60000000000ull) {
            said = now;
            fprintf(stderr, "fsd: warning: all %d connections in use; opens fail (Too many open files)\n", MAX_CONNS);
        }
        rx_handle_close(ch);
        return -EMFILE;
    }
    conns[nconns].ch = ch;
    conns[nconns++].ofd = o;
    o->refs++;
    return 0;
}

static struct ofd *new_ofd(struct node *n, int flags) {
    struct ofd *o = calloc(1, sizeof *o);
    if (!o) return 0;
    o->node = n;
    o->flags = flags;
    o->can_read = 1;
    n->open++;
    return o;
}

static void view_put(struct view *v) {
    if (v && --v->refs == 0) {
        for (int k = 0; k < v->n; k++) free(v->e[k].path);
        free(v);
    }
}

// An open file no connection has any more
static void ofd_free(struct ofd *o) {
    if (o->rdir) rx_handle_close(o->rdir);
    view_put(o->view);
    free(o->vpath);
    o->node->open--;
    maybe_free(o->node);
    free(o);
}

static void drop_conn(int i) {
    struct ofd *o = conns[i].ofd;
    rx_handle_close(conns[i].ch);
    conns[i] = conns[--nconns];
    if (--o->refs == 0) ofd_free(o);
}

// add_conn for an open file of its own (refs 0): freed if the table is
// full (2026-12-21: it was kept, with its view and handle, for ever)
static int add_conn_new(rx_handle_t ch, struct ofd *o) {
    int r = add_conn(ch, o);
    if (r < 0) ofd_free(o);
    return r;
}

// ---- mounted filesystems ----

// Send a path request to the filesystem mounted at `m` and wait for its
// reply (FORWARD_MS at most): `pre` (op fields before the path), the path,
// and handle `h` (consumed). The reply's fields go to `out`. Returns the
// reply's status, or EIO (the server is gone) / ETIMEDOUT.
static int forward_ch(rx_handle_t ch, uint32_t op, const void *pre, size_t prelen, const char *path, size_t plen,
                      rx_handle_t h, char *out, size_t cap, size_t *olen) {
    static char msg[sizeof(rx_fs_hdr_t) + RX_FS_MAX_IO + 8192 + 512], rbuf[sizeof(rx_fs_reply_t) + RX_FS_MAX_IO + 512];
    if (olen) *olen = 0;
    if (g_fwd_handle) rx_handle_close(g_fwd_handle);
    g_fwd_handle = 0;
    if (sizeof(rx_fs_hdr_t) + sizeof who + prelen + plen > sizeof msg) {
        if (h) rx_handle_close(h);
        return -ENAMETOOLONG;
    }
    // On behalf of who asked us (step 17)
    rx_fs_hdr_t hd = { next_txid++, op | RX_FS_OP_AS };
    memcpy(msg, &hd, sizeof hd);
    memcpy(msg + sizeof hd, &who, sizeof who);
    size_t at = sizeof hd + sizeof who;
    if (prelen) memcpy(msg + at, pre, prelen);
    if (plen) memcpy(msg + at + prelen, path, plen);
    if (rx_channel_write(ch, 0, msg, (uint32_t)(at + prelen + plen), h ? &h : 0, h ? 1 : 0) != RX_OK) {
        if (h) rx_handle_close(h);
        return -EIO;
    }
    uint64_t deadline = rx_clock_get_monotonic() + FORWARD_MS * 1000000ull;
    for (;;) {
        uint32_t pend = 0, nb = 0, nh = 0;
        rx_handle_t hh = 0;
        rx_status_t s = rx_channel_read(ch, 0, rbuf, &hh, sizeof rbuf, 1, &nb, &nh);
        if (s == RX_ERR_SHOULD_WAIT) {
            s = rx_object_wait_one(ch, RX_CHANNEL_READABLE | RX_PEER_CLOSED, deadline, &pend);
            if (s == RX_ERR_TIMED_OUT) return -ETIMEDOUT;
            if (!(pend & RX_CHANNEL_READABLE) && (pend & RX_PEER_CLOSED)) return -EIO;
            continue;
        }
        if (s != RX_OK) return -EIO;
        rx_fs_reply_t rp;
        if (nb < sizeof rp || (memcpy(&rp, rbuf, sizeof rp), rp.txid != hd.txid)) {
            // A late reply to a request that timed out
            if (nh) rx_handle_close(hh);
            continue;
        }
        if (nh) g_fwd_handle = hh;
        size_t n = nb - sizeof rp;
        if (rp.status == RX_FS_REDIRECT) {
            g_rpay_len = n < sizeof g_rpay ? n : sizeof g_rpay;
            memcpy(g_rpay, rbuf + sizeof rp, g_rpay_len);
            return RX_FS_REDIRECT;
        }
        if (n > cap) n = cap;
        if (out && n) memcpy(out, rbuf + sizeof rp, n);
        if (olen) *olen = n;
        return rp.status;
    }
}

static int remote_redirect(struct node *m, const char *out, size_t n);

// As forward_ch, to the filesystem mounted at m; a redirect becomes
// EREDIRECT (g_redirect)
static int forward(struct node *m, uint32_t op, const void *pre, size_t prelen, const char *path, size_t plen,
                   rx_handle_t h, char *out, size_t cap, size_t *olen) {
    int r = forward_ch(m->remote, op, pre, prelen, path, plen, h, out, cap, olen);
    return r == RX_FS_REDIRECT ? remote_redirect(m, g_rpay, g_rpay_len) : r;
}

// A mounted filesystem's server answered RX_FS_REDIRECT (in out, n bytes:
// u8 which, path): where to start again
static int remote_redirect(struct node *m, const char *out, size_t n) {
    char buf[FSD_PATH_MAX * 2];
    if (n < 2) return -EIO;
    size_t used = 0;
    if (out[1] != '/') {
        path_of(m, buf, FSD_PATH_MAX);
        used = strlen(buf);
        buf[used++] = '/';
    }
    if (used + n - 1 >= sizeof buf) return -ENAMETOOLONG;
    memcpy(buf + used, out + 1, n - 1);
    used += n - 1;
    int r = set_redirect(buf, used);
    g_which = out[0];
    return r;
}

// "/boot/efi" for a node
static void path_of(struct node *n, char *buf, size_t cap) {
    const char *parts[64];
    int k = 0;
    for (struct node *p = n; p && p != root && k < 64; p = p->parent) parts[k++] = p->name;
    size_t used = 0;
    buf[0] = 0;
    while (k-- > 0 && used + 2 < cap) used += (size_t)snprintf(buf + used, cap - used, "/%s", parts[k]);
    if (!used) snprintf(buf, cap, "/");
}

static struct node *etc_dir, *run_mtab;

// /run/mtab (/etc/mtab links to it): the root, what the boot image's
// etc/mtab lists, then a line per mount
static void update_mtab(void) {
    struct node *f = run_mtab;
    if (!f) return;
    size_t base = mtab_base ? strlen(mtab_base) : 0, cap = base + 1;
    for (struct node *m = mounts; m; m = m->mnt_next) cap += 600;
    char *s = malloc(cap);
    if (!s) return;
    size_t used = 0;
    // The root filesystem's line replaces the in-memory root's
    for (struct node *m = mounts; m; m = m->mnt_next) {
        if (m != root) continue;
        used += (size_t)snprintf(s + used, cap - used, "%s / %s %s 0 0\n", m->mnt_source, m->mnt_type,
                                 (m->mnt_flags & RX_FS_MOUNT_RDONLY) ? "ro" : "rw");
    }
    for (const char *l = mtab_base; l && *l;) {
        const char *e = strchr(l, '\n');
        size_t n = e ? (size_t)(e - l + 1) : strlen(l);
        const char *sp = memchr(l, ' ', n);
        int is_root = sp && sp + 2 < l + n && sp[1] == '/' && sp[2] == ' ';
        if (!(is_root && root->remote)) {
            memcpy(s + used, l, n);
            used += n;
        }
        l += n;
    }
    for (struct node *m = mounts; m; m = m->mnt_next) {
        if (m == root) continue;
        char p[512];
        path_of(m, p, sizeof p);
        used += (size_t)snprintf(s + used, cap - used, "%s %s %s %s 0 0\n", m->mnt_source, p, m->mnt_type,
                                 (m->mnt_flags & RX_FS_MOUNT_RDONLY) ? "ro" : "rw");
    }
    set_size(f, 0);
    if (set_size(f, used) == 0) memcpy(f->data, s, used);
    free(s);
}

static struct node *boot_etc;     // the boot image's etc/

// A writable copy of a directory of the boot image's etc/ (step 18: svc/)
static void copy_etc_dir(const struct node *src, struct node *parent) {
    struct node *d = new_node(RX_FS_TYPE_DIR, src->name, parent, 0755);
    if (!d) return;
    for (struct node *f = src->first; f; f = f->next) {
        if (f->type == RX_FS_TYPE_DIR) {
            copy_etc_dir(f, d);
        } else if (f->type == RX_FS_TYPE_FILE) {
            struct node *c = new_node(RX_FS_TYPE_FILE, f->name, d, etc_mode(f->name));
            if (c && set_size(c, f->size) == 0) memcpy(c->data, f->rodata, f->size);
        }
    }
}

// ---- the root filesystem (step 15) ----

static void seed_mkdir(const char *p, uint32_t mode) {
    forward(root, RX_FS_OP_MKDIR, &mode, 4, p, strlen(p), 0, 0, 0, 0);   // EEXIST is fine
}

// A file of the boot image's /etc that the disk does not have yet
static void seed_file(const char *p, const char *data, size_t n, uint32_t mode) {
    rx_fs_attr_t a;
    if (forward(root, RX_FS_OP_LSTAT_AT, 0, 0, p, strlen(p), 0, (char *)&a, sizeof a, 0) != -ENOENT) return;
    rx_handle_t c, s;
    if (rx_channel_create(0, &c, &s) != RX_OK) return;
    uint32_t f[2] = { O_WRONLY | O_CREAT | O_EXCL, mode }, t;
    if (forward(root, RX_FS_OP_OPEN, f, sizeof f, p, strlen(p), s, (char *)&t, sizeof t, 0) == 0) {
        for (size_t off = 0; off < n;) {
            size_t k = n - off < RX_FS_MAX_IO ? n - off : RX_FS_MAX_IO;
            uint64_t w = 0;
            if (forward_ch(c, RX_FS_OP_WRITE, data + off, k, 0, 0, 0, (char *)&w, sizeof w, 0) < 0 || !w) break;
            off += (size_t)w;
        }
    }
    rx_handle_close(c);
}

// A file of /etc that belongs to the system image, not to the machine's
// settings (os-release: the version and codename): the image's copy is put
// on the disk whenever the disk's differs, so a system updated in place
// says what it runs (2026-12-02: the codename BlackFox)
static int image_owned(const char *name) {
    return !strcmp(name, "os-release");
}

static void refresh_file(const char *p, const char *data, size_t n, uint32_t mode) {
    rx_handle_t c, s;
    uint32_t t;
    int same = 0;
    if (rx_channel_create(0, &c, &s) == RX_OK) {
        uint32_t f[2] = { O_RDONLY, 0 };
        if (forward(root, RX_FS_OP_OPEN, f, sizeof f, p, strlen(p), s, (char *)&t, sizeof t, 0) == 0) {
            static char cur[RX_FS_MAX_IO];
            size_t got = 0;
            uint32_t want = n < RX_FS_MAX_IO ? (uint32_t)n + 1 : RX_FS_MAX_IO;
            if (n < RX_FS_MAX_IO && forward_ch(c, RX_FS_OP_READ, &want, 4, 0, 0, 0, cur, sizeof cur, &got) == 0)
                same = got == n && !memcmp(cur, data, n);
        }
        rx_handle_close(c);
    }
    if (same) return;
    uint32_t fl = 0;
    forward(root, RX_FS_OP_UNLINK, &fl, 4, p, strlen(p), 0, 0, 0, 0);
    seed_file(p, data, n, mode);
}

// The boot image's etc/ directory `d` (and what is in it) at `p` on the disk
static void seed_tree(const struct node *d, const char *p) {
    seed_mkdir(p, 0755);
    for (struct node *f = d->first; f; f = f->next) {
        char q[300];
        snprintf(q, sizeof q, "%s/%s", p, f->name);
        if (f->type == RX_FS_TYPE_DIR) seed_tree(f, q);
        else if (f->type == RX_FS_TYPE_FILE) seed_file(q, f->rodata, f->size, etc_mode(f->name));
    }
}

// What a root filesystem needs from us: the top directories, /etc/mtab as
// a link, and on a fresh one (step 17) the settings of the boot image's /etc
static void seed_root(void) {
    seed_mkdir("etc", 0755);
    seed_mkdir("root", 0700);
    seed_mkdir("home", 0755);
    seed_mkdir("var", 0755);
    seed_mkdir("var/log", 0755);
    // The boot image's settings go onto a fresh disk only (no /etc/passwd
    // yet): from then on its /etc is its own, files removed stay removed
    // (step 17: /etc/autologin, accounts)
    rx_fs_attr_t pa;
    int fresh = forward(root, RX_FS_OP_LSTAT_AT, 0, 0, "etc/passwd", 10, 0, (char *)&pa, sizeof pa, 0) == -ENOENT;
    // A directory of settings the disk has none of (step 18: /etc/svc on a
    // disk made before it) arrives whole, on old disks too
    for (struct node *f = boot_etc ? boot_etc->first : 0; f; f = f->next) {
        char p[300];
        snprintf(p, sizeof p, "etc/%s", f->name);
        if (f->type == RX_FS_TYPE_DIR) {
            if (fresh || forward(root, RX_FS_OP_LSTAT_AT, 0, 0, p, strlen(p), 0, (char *)&pa, sizeof pa, 0) == -ENOENT)
                seed_tree(f, p);
            continue;
        }
        if (f->type == RX_FS_TYPE_FILE && image_owned(f->name)) {
            refresh_file(p, f->rodata, f->size, etc_mode(f->name));
            continue;
        }
        if (!fresh || f->type != RX_FS_TYPE_FILE || !strcmp(f->name, "mtab")) continue;
        seed_file(p, f->rodata, f->size, etc_mode(f->name));
    }
    char t[64];
    size_t n = 0;
    int r = forward(root, RX_FS_OP_READLINK, 0, 0, "etc/mtab", 8, 0, t, sizeof t, &n);
    if (r != 0 || n != 9 || memcmp(t, "/run/mtab", 9)) {
        uint32_t fl = 0, tl = 9;
        char pre[13];
        forward(root, RX_FS_OP_UNLINK, &fl, 4, "etc/mtab", 8, 0, 0, 0, 0);
        memcpy(pre, &tl, 4);
        memcpy(pre + 4, "/run/mtab", 9);
        forward(root, RX_FS_OP_SYMLINK, pre, sizeof pre, "etc/mtab", 8, 0, 0, 0, 0);
    }
}

static int do_mount(struct ofd *dir, const char *body, size_t blen, rx_handle_t h) {
    rx_fs_mount_t mt;
    if (blen < sizeof mt || !h) return -EINVAL;
    memcpy(&mt, body, sizeof mt);
    if (sizeof mt + mt.source_len + mt.type_len > blen || mt.source_len > 255 || mt.type_len > 31) return -EINVAL;
    const char *src = body + sizeof mt, *type = src + mt.source_len, *path = type + mt.type_len;
    size_t plen = blen - sizeof mt - mt.source_len - mt.type_len;
    struct node *n;
    int r = walk(dir->node, path, plen, &n, 0, 0, 0);
    if (r == -EREMOTE_FS) return g_rest_len ? -EXDEV : -EBUSY;   // inside, or on, another mount
    if (r < 0) return r;
    if (n->type != RX_FS_TYPE_DIR) return -ENOTDIR;
    if (n == root) {
        // The root filesystem: it takes the top, except fsd's own directories
        if (root->remote) return -EBUSY;
        root->remote = h;
        root->mnt_source = strndup(src, mt.source_len);
        root->mnt_type = strndup(type, mt.type_len);
        root->mnt_flags = mt.flags;
        root->mnt_next = mounts;
        mounts = root;
        for (struct node *c = root->first, *next; c; c = next) {
            next = c->next;
            if (system_name(c->name, strlen(c->name))) continue;
            if (c == etc_dir) etc_dir = 0;
            detach(c);
            maybe_free(c);
        }
        if (!(mt.flags & RX_FS_MOUNT_RDONLY)) seed_root();
        update_mtab();
        return 0;
    }
    if (n->mount) return -EBUSY;
    n->remote = h;
    n->mnt_source = strndup(src, mt.source_len);
    n->mnt_type = strndup(type, mt.type_len);
    n->mnt_flags = mt.flags;
    n->open++;  // kept while mounted, even if unlinked
    struct node **p = &mounts;
    while (*p) p = &(*p)->mnt_next;
    *p = n;
    n->mnt_next = 0;
    update_mtab();
    return 0;
}

static int do_unmount(struct ofd *dir, const char *body, size_t blen) {
    uint32_t flags;
    if (blen < 4) return -EINVAL;
    memcpy(&flags, body, 4);
    struct node *n;
    int r = walk(dir->node, body + 4, blen - 4, &n, 0, 0, 0);
    if (r == 0 && n == root && root->remote) return -EBUSY;   // the root filesystem stays
    if (r != -EREMOTE_FS) return r < 0 ? r : -EINVAL;   // not a mount point
    if (g_rest_len) return -EINVAL;
    struct node *m = g_remote;
    r = forward(m, RX_FS_OP_SHUTDOWN, &flags, 4, 0, 0, 0, 0, 0, 0);
    // A server that is gone (EIO) can be unmounted all the same
    if (r < 0 && r != -EIO && !((flags & RX_FS_UNMOUNT_FORCE) && r == -ETIMEDOUT)) return r;
    rx_handle_close(m->remote);
    m->remote = 0;
    free(m->mnt_source);
    free(m->mnt_type);
    m->mnt_source = m->mnt_type = 0;
    struct node **p = &mounts;
    while (*p && *p != m) p = &(*p)->mnt_next;
    if (*p) *p = m->mnt_next;
    m->open--;
    update_mtab();
    maybe_free(m);
    return 0;
}

static void statfs_of(struct node *n, rx_fs_statfs_t *s) {
    memset(s, 0, sizeof *s);
    s->block_size = 4096;
    s->name_max = 255;
    if (n->fsid == 2) {
        uint64_t size = 0;
        if (image_vmo) rx_vmo_get_size(image_vmo, &size);
        s->blocks = size / 4096;
        s->flags = RX_FS_MOUNT_RDONLY;
        strcpy(s->type, "bootfs");
        return;
    }
    rx_system_stats_t sys;
    memset(&sys, 0, sizeof sys);
    rx_system_get_stats(&sys);
    s->blocks = sys.total_bytes / 4096;
    s->blocks_free = sys.free_bytes / 4096;
    s->files = MAX_CONNS;
    s->files_free = (uint64_t)(MAX_CONNS - nconns);
    strcpy(s->type, n->fsid == 3 ? "devfs" : "tmpfs");
}

// ---- requests ----

static char req[sizeof(rx_fs_hdr_t) + RX_FS_MAX_IO + 8192];
static char rep[sizeof(rx_fs_reply_t) + RX_FS_MAX_IO + 64];

static int set_size(struct node *n, uint64_t size) {
    if (size > n->cap) {
        uint64_t cap = n->cap ? n->cap : 256;
        while (cap < size) cap *= 2;
        char *d = realloc(n->data, cap);
        if (!d) return -ENOSPC;
        n->data = d;
        n->cap = cap;
    }
    if (size > n->size) memset(n->data + n->size, 0, size - n->size);
    n->size = size;
    n->mtime = now();
    return 0;
}

// Hand an opener's connection to a service's server (the handle is gone
// either way)
static int connect_service(struct node *n, uint32_t flags, rx_handle_t server) {
    rx_svc_connect_t m = { RX_SVC_CONNECT, flags };
    if (rx_channel_write(n->svc, 0, &m, sizeof m, &server, 1) != RX_OK) return -ECONNREFUSED;
    return 0;
}

// The server end of a redirected OPEN, sent back by a mounted filesystem
static rx_handle_t g_open_handle;

static int do_open(struct ofd *dir, const char *path, size_t plen, uint32_t flags, uint32_t mode,
                   rx_handle_t server, uint32_t *type, int *consumed) {
    struct node *n = 0, *parent;
    const char *last;
    size_t last_len;
    int follow = !(flags & O_NOFOLLOW) && !((flags & O_CREAT) && (flags & O_EXCL)), created = 0;
    int r = walk_f(dir->node, path, plen, &n, 0, 0, 0, follow);
    if (r == -EREMOTE_FS) {
        // On a mounted filesystem: it opens the file and gets the connection
        uint32_t f[2] = { flags, mode }, t = 0;
        size_t got = 0;
        *consumed = 1;
        r = forward(g_remote, RX_FS_OP_OPEN, f, sizeof f, g_rest, g_rest_len, server, (char *)&t, sizeof t, &got);
        if (r == -EREDIRECT) {
            // It sent the connection back: we try again with it
            g_open_handle = g_fwd_handle;
            g_fwd_handle = 0;
            if (!g_open_handle) return -EIO;
        }
        *type = t;
        return r;
    }
    if (r == 0 && n->type == RX_FS_TYPE_SYMLINK) return (flags & O_CREAT) && (flags & O_EXCL) ? -EEXIST : -ELOOP;
    if (r == 0 && n->type == RX_FS_TYPE_SERVICE) {
        if ((flags & O_CREAT) && (flags & O_EXCL)) return -EEXIST;
        if (flags & O_DIRECTORY) return -ENOTDIR;
        if (!may(n, MAY_READ | MAY_WRITE)) return -EACCES;
        *consumed = 1;
        *type = RX_FS_TYPE_SERVICE;
        return connect_service(n, flags, server);
    }
    if (r == -ENOENT && (flags & O_CREAT)) {
        r = walk(dir->node, path, plen, 0, &parent, &last, &last_len);
        if (r < 0) return r;
        if (parent->read_only) return -EROFS;
        if (!may(parent, MAY_WRITE | MAY_EXEC)) return -EACCES;
        char name[256];
        memcpy(name, last, last_len);
        name[last_len] = 0;
        n = new_node(RX_FS_TYPE_FILE, name, parent, mode & 07777);
        if (!n) return -ENOSPC;
        created = 1;
    } else if (r < 0) {
        return r;
    } else if ((flags & O_CREAT) && (flags & O_EXCL)) {
        return -EEXIST;
    }
    int writing = (flags & O_ACCMODE) != O_RDONLY;
    if (n->type == RX_FS_TYPE_DIR && writing) return -EISDIR;
    if ((flags & O_DIRECTORY) && n->type != RX_FS_TYPE_DIR) return -ENOTDIR;
    if ((writing || (flags & O_TRUNC)) && n->read_only) return -EROFS;
    int can_read = may(n, MAY_READ);
    if (n->type == RX_FS_TYPE_DIR) {
        if (!can_read && !may(n, MAY_EXEC)) return -EACCES;
    } else if (!created && !may(n, perm_open_want(flags))) {
        return -EACCES;   // (a file this open made is its creator's to write)
    }
    if ((flags & O_TRUNC) && writing && n->type == RX_FS_TYPE_FILE) set_size(n, 0);
    struct ofd *o = new_ofd(n, (int)flags);
    if (!o) return -ENOMEM;
    o->can_read = can_read;
    r = add_conn(server, o);
    if (r < 0) {
        // (add_conn closed it: the caller must not close it again)
        *consumed = 1;
        n->open--;
        free(o);
        return r;
    }
    *type = n->type;
    return 0;
}

#define DEV_NULL 1
#define DEV_ZERO 2
#define DEV_RANDOM 3 // urandom and random (2026-12-03, W3: libc++'s random_device)

static int do_read(struct ofd *o, uint32_t count, char *out, size_t *len) {
    struct node *n = o->node;
    if (n->type == RX_FS_TYPE_DIR) return -EISDIR;
    if ((o->flags & O_ACCMODE) == O_WRONLY) return -EBADF;
    if (count > RX_FS_MAX_IO) count = RX_FS_MAX_IO;
    if (n->type == RX_FS_TYPE_CHR) {
        if (n->dev == DEV_RANDOM) {
            ssize_t g = getrandom(out, count, 0);
            *len = g > 0 ? (size_t)g : 0;
            return g < 0 ? -EIO : 0;
        }
        *len = n->dev == DEV_ZERO ? count : 0;
        memset(out, 0, *len);
        return 0;
    }
    uint64_t k = o->offset >= n->size ? 0 : n->size - o->offset;
    if (k > count) k = count;
    memcpy(out, (n->rodata ? n->rodata : n->data) + o->offset, k);
    o->offset += k;
    *len = k;
    return 0;
}

static int do_write(struct ofd *o, const char *data, size_t k, uint64_t *wrote) {
    struct node *n = o->node;
    if (n->type == RX_FS_TYPE_DIR) return -EISDIR;
    if ((o->flags & O_ACCMODE) == O_RDONLY) return -EBADF;
    if (n->type == RX_FS_TYPE_CHR) { // both devices take everything
        *wrote = k;
        return 0;
    }
    if (n->read_only) return -EROFS;
    if (o->flags & O_APPEND) o->offset = n->size;
    if (o->offset + k > n->size) {
        int r = set_size(n, o->offset + k);
        if (r < 0) return r;
    }
    memcpy(n->data + o->offset, data, k);
    o->offset += k;
    n->mtime = now();
    *wrote = k;
    return 0;
}

static int do_readdir(struct ofd *o, uint32_t max, char *out, size_t *len) {
    struct node *d = o->node;
    if (d->type != RX_FS_TYPE_DIR) return -ENOTDIR;
    if (max > RX_FS_MAX_IO) max = RX_FS_MAX_IO;
    struct node *c = d->first;
    for (uint32_t i = 0; c && i < o->dir_pos; i++) c = c->next;
    size_t used = 0;
    for (; c && !o->rphase; c = c->next) {
        struct node *t = follow(c);
        size_t nl = strlen(c->name);
        if (used + 10 + nl > max) break;
        memcpy(out + used, &t->ino, 8);
        out[used + 8] = (char)t->type;
        out[used + 9] = (char)nl;
        memcpy(out + used + 10, c->name, nl);
        used += 10 + nl;
        o->dir_pos++;
    }
    if (d == root && root->remote && !c) {
        // Then the root filesystem's entries, without the names fsd keeps
        o->rphase = 1;
        if (!o->rdir) {
            rx_handle_t s;
            uint32_t f[2] = { O_RDONLY | O_DIRECTORY, 0 }, t;
            if (rx_channel_create(0, &o->rdir, &s) != RX_OK) { o->rdir = 0; goto done; }
            if (forward(root, RX_FS_OP_OPEN, f, sizeof f, "", 0, s, (char *)&t, sizeof t, 0) < 0) {
                rx_handle_close(o->rdir);
                o->rdir = 0;
                goto done;
            }
        }
        static char tmp[RX_FS_MAX_IO];
        while (used + 10 + 255 <= max) {
            size_t n = 0;
            uint32_t want = (uint32_t)(max - used);
            if (forward_ch(o->rdir, RX_FS_OP_READDIR, &want, 4, 0, 0, 0, tmp, sizeof tmp, &n) < 0 || n == 0) break;
            for (size_t p = 0; p + 10 <= n;) {
                size_t nl = (unsigned char)tmp[p + 9];
                if (p + 10 + nl > n) break;
                int ours = system_name(tmp + p + 10, nl) || (nl == 1 && tmp[p + 10] == '.') ||
                           (nl == 2 && tmp[p + 10] == '.' && tmp[p + 11] == '.');
                if (!ours) {
                    memcpy(out + used, tmp + p, 10 + nl);
                    used += 10 + nl;
                }
                p += 10 + nl;
            }
        }
    }
done:
    *len = used;
    return 0;
}

static int is_ancestor(struct node *a, struct node *b) {
    for (; b; b = b->parent) if (b == a) return 1;
    return 0;
}

static int do_rename(struct ofd *dir, const char *a, size_t alen, const char *b, size_t blen) {
    struct node *src, *src_dir, *dst_dir, *existing = 0;
    const char *sn, *dn;
    size_t snl, dnl;
    int r = walk(dir->node, a, alen, 0, &src_dir, &sn, &snl);
    if (r == -EREDIRECT) return r;
    struct node *ma = r == -EREMOTE_FS ? g_remote : 0;
    const char *ra = g_rest;
    size_t ral = g_rest_len;
    int rb = walk(dir->node, b, blen, 0, &dst_dir, &dn, &dnl);
    if (rb == -EREDIRECT) {
        g_which = 1;
        return rb;
    }
    struct node *mb = rb == -EREMOTE_FS ? g_remote : 0;
    if (ma || mb) {
        // Within one mounted filesystem it renames; across filesystems no
        if (ma != mb) return (ma && rb < 0 && rb != -EREMOTE_FS) ? rb : -EXDEV;
        uint32_t l = (uint32_t)ral;
        char pre[4 + 4096];
        if (ral > 4096) return -ENAMETOOLONG;
        memcpy(pre, &l, 4);
        memcpy(pre + 4, ra, ral);
        return forward(ma, RX_FS_OP_RENAME, pre, 4 + ral, g_rest, g_rest_len, 0, 0, 0, 0);
    }
    if (r < 0) return r;
    src = child(src_dir, sn, snl);
    if (!src) return -ENOENT;
    r = rb;
    if (r < 0) return r;
    if (src_dir->read_only || dst_dir->read_only) return -EROFS;
    if (!may(src_dir, MAY_WRITE | MAY_EXEC) || !may(dst_dir, MAY_WRITE | MAY_EXEC)) return -EACCES;
    // The entry itself, not what is mounted on it
    for (struct node *c = src_dir->first; c; c = c->next) {
        if (strlen(c->name) == snl && !memcmp(c->name, sn, snl)) { src = c; break; }
    }
    if (!perm_sticky_ok(&who, src_dir->mode, src_dir->uid, src->uid)) return -EPERM;
    // A directory that moves gets a new ".."
    if (src->type == RX_FS_TYPE_DIR && src_dir != dst_dir && !may(src, MAY_WRITE)) return -EACCES;
    if (src->mount || src->remote) return -EBUSY;
    if (src->type == RX_FS_TYPE_DIR && is_ancestor(src, dst_dir)) return -EINVAL;
    for (struct node *c = dst_dir->first; c; c = c->next) {
        if (strlen(c->name) == dnl && !memcmp(c->name, dn, dnl)) { existing = c; break; }
    }
    if (existing == src) return 0;
    if (existing) {
        if (existing->mount || existing->remote) return -EBUSY;
        if (!perm_sticky_ok(&who, dst_dir->mode, dst_dir->uid, existing->uid)) return -EPERM;
        if (existing->type == RX_FS_TYPE_DIR && src->type != RX_FS_TYPE_DIR) return -EISDIR;
        if (existing->type != RX_FS_TYPE_DIR && src->type == RX_FS_TYPE_DIR) return -ENOTDIR;
        if (existing->type == RX_FS_TYPE_DIR && existing->first) return -ENOTEMPTY;
        detach(existing);
        maybe_free(existing);
    }
    char *name = malloc(dnl + 1);
    if (!name) return -ENOMEM;
    memcpy(name, dn, dnl);
    name[dnl] = 0;
    detach(src);
    free(src->name);
    src->name = name;
    src->parent = dst_dir;
    struct node **p = &dst_dir->first;
    while (*p) p = &(*p)->next;
    *p = src;
    src->linked = 1;
    dst_dir->mtime = now();
    return 0;
}

static int do_unlink(struct ofd *dir, const char *path, size_t plen, uint32_t flags) {
    struct node *parent, *n = 0;
    const char *last;
    size_t last_len;
    int r = walk(dir->node, path, plen, 0, &parent, &last, &last_len);
    if (r == -EREMOTE_FS) return forward(g_remote, RX_FS_OP_UNLINK, &flags, 4, g_rest, g_rest_len, 0, 0, 0, 0);
    if (r < 0) return r;
    for (struct node *c = parent->first; c; c = c->next) {
        if (strlen(c->name) == last_len && !memcmp(c->name, last, last_len)) { n = c; break; }
    }
    if (!n) return -ENOENT;
    if (parent->read_only) return -EROFS;
    if (!may(parent, MAY_WRITE | MAY_EXEC)) return -EACCES;
    if (!perm_sticky_ok(&who, parent->mode, parent->uid, n->uid)) return -EPERM;
    if (n->mount || n->remote) return -EBUSY;
    if (flags & RX_FS_UNLINK_DIR) {
        if (n->type != RX_FS_TYPE_DIR) return -ENOTDIR;
        if (n->first) return -ENOTEMPTY;
    } else if (n->type == RX_FS_TYPE_DIR) {
        return -EISDIR;
    }
    detach(n);
    maybe_free(n);
    return 0;
}

// A second name for a file: on mounted filesystems that have them (ext2);
// tmpfs has no hard links (EPERM)
static int do_link(struct ofd *dir, const char *a, size_t alen, const char *b, size_t blen) {
    struct node *n, *dst_dir;
    const char *dn;
    size_t dnl;
    int r = walk_f(dir->node, a, alen, &n, 0, 0, 0, 0);
    if (r == -EREDIRECT) return r;
    struct node *ma = r == -EREMOTE_FS ? g_remote : 0;
    const char *ra = g_rest;
    size_t ral = g_rest_len;
    int rb = walk(dir->node, b, blen, 0, &dst_dir, &dn, &dnl);
    if (rb == -EREDIRECT) {
        g_which = 1;
        return rb;
    }
    struct node *mb = rb == -EREMOTE_FS ? g_remote : 0;
    if (ma || mb) {
        if (ma != mb) return (ma && rb < 0 && rb != -EREMOTE_FS) ? rb : -EXDEV;
        uint32_t l = (uint32_t)ral;
        char pre[4 + 4096];
        if (ral > 4096) return -ENAMETOOLONG;
        memcpy(pre, &l, 4);
        memcpy(pre + 4, ra, ral);
        return forward(ma, RX_FS_OP_LINK, pre, 4 + ral, g_rest, g_rest_len, 0, 0, 0, 0);
    }
    if (r < 0) return r;
    if (rb < 0) return rb;
    if (child(dst_dir, dn, dnl)) return -EEXIST;
    return -EPERM;
}

static int do_symlink(struct ofd *dir, const char *body, size_t blen) {
    uint32_t tl;
    if (blen < 4) return -EINVAL;
    memcpy(&tl, body, 4);
    if (tl == 0 || tl > blen - 4 || tl >= FSD_PATH_MAX) return -EINVAL;
    const char *target = body + 4, *path = body + 4 + tl;
    size_t plen = blen - 4 - tl;
    struct node *parent;
    const char *last;
    size_t last_len;
    int r = walk(dir->node, path, plen, 0, &parent, &last, &last_len);
    if (r == -EREMOTE_FS) return forward(g_remote, RX_FS_OP_SYMLINK, body, 4 + tl, g_rest, g_rest_len, 0, 0, 0, 0);
    if (r < 0) return r;
    for (struct node *c = parent->first; c; c = c->next)
        if (strlen(c->name) == last_len && !memcmp(c->name, last, last_len)) return -EEXIST;
    if (parent->read_only) return -EROFS;
    if (!may(parent, MAY_WRITE | MAY_EXEC)) return -EACCES;
    char name[256];
    memcpy(name, last, last_len);
    name[last_len] = 0;
    struct node *n = new_node(RX_FS_TYPE_SYMLINK, name, parent, 0777);
    if (!n || set_size(n, tl) < 0) return -ENOSPC;
    memcpy(n->data, target, tl);
    return 0;
}

// A request's body with the path that `g_which` names replaced by
// g_redirect (which is from the root)
static int rebuild(uint32_t op, const char *body, size_t blen, char *nb, size_t cap, size_t *nlen) {
    size_t pre = 0, glen = strlen(g_redirect);
    uint32_t u = 0;
    if (blen >= 4) memcpy(&u, body, 4);
    switch (op) {
    case RX_FS_OP_OPEN: pre = 8; break;
    case RX_FS_OP_MKDIR: case RX_FS_OP_UNLINK: case RX_FS_OP_UNMOUNT: pre = 4; break;
    case RX_FS_OP_SYMLINK: pre = 4 + (size_t)u; break;
    case RX_FS_OP_MOUNT: {
        rx_fs_mount_t mt;
        if (blen < sizeof mt) return -EINVAL;
        memcpy(&mt, body, sizeof mt);
        pre = sizeof mt + mt.source_len + mt.type_len;
        break;
    }
    case RX_FS_OP_RENAME: case RX_FS_OP_LINK: {
        if (blen < 4 || u > blen - 4) return -EINVAL;
        const char *a = body + 4, *b = body + 4 + u;
        size_t al = u, bl = blen - 4 - u;
        if (g_which == 0) { a = g_redirect; al = glen; }
        else { b = g_redirect; bl = glen; }
        if (4 + al + bl > cap) return -ENAMETOOLONG;
        uint32_t l = (uint32_t)al;
        memcpy(nb, &l, 4);
        memmove(nb + 4, a, al);
        memmove(nb + 4 + al, b, bl);
        *nlen = 4 + al + bl;
        return 0;
    }
    default: break;
    }
    if (pre > blen || pre + glen > cap) return -EINVAL;
    memmove(nb, body, pre);
    memcpy(nb + pre, g_redirect, glen);
    *nlen = pre + glen;
    return 0;
}

// Make (or replace) a service node at `path`, served over channel `ch`
static int do_serve(struct ofd *dir, const char *path, size_t plen, rx_handle_t ch) {
    struct node *parent, *n = 0;
    const char *last;
    size_t last_len;
    if (dir->node->type != RX_FS_TYPE_DIR) return -ENOTDIR;
    int r = walk(dir->node, path, plen, 0, &parent, &last, &last_len);
    if (r == -EREMOTE_FS) return -ENOTSUP;
    if (r < 0) return r;
    if (parent->read_only) return -EROFS;
    if (!may(parent, MAY_WRITE | MAY_EXEC)) return -EACCES;
    if (last_len == 0 || last_len > 255) return -EINVAL;
    for (struct node *c = parent->first; c; c = c->next) {
        if (strlen(c->name) == last_len && !memcmp(c->name, last, last_len)) { n = c; break; }
    }
    if (n && n->type != RX_FS_TYPE_SERVICE) return -EEXIST;
    if (!n) {
        char name[256];
        memcpy(name, last, last_len);
        name[last_len] = 0;
        n = new_node(RX_FS_TYPE_SERVICE, name, parent, 0666);
        if (!n) return -ENOSPC;
    }
    if (n->svc) rx_handle_close(n->svc);
    n->svc = ch;
    n->mtime = now();
    return 0;
}

// ---- views (FoxDen step FD2) ----

static struct ofd root_ofd;    // the root, for requests a link sent there

// A path as views compare them: '/'s collapsed, none at either end
static int vnorm(const char *in, size_t n, char *out, size_t cap, size_t *olen) {
    size_t o = 0, i = 0;
    while (i < n) {
        while (i < n && in[i] == '/') i++;
        size_t j = i;
        while (j < n && in[j] != '/') j++;
        if (j == i) break;
        if ((j - i == 1 && in[i] == '.') || (j - i == 2 && in[i] == '.' && in[i + 1] == '.')) return -EINVAL;
        if (o + (o ? 1 : 0) + (j - i) + 1 > cap) return -ENAMETOOLONG;
        if (o) out[o++] = '/';
        memcpy(out + o, in + i, j - i);
        o += j - i;
        i = j;
    }
    out[o] = 0;
    *olen = o;
    return 0;
}

// Where `p` is in view v: 2 at or below one of its paths (*e: the longest
// that matches), 1 a directory above one, 0 not in it
static int view_find(const struct view *v, const char *p, size_t n, const struct ventry **e) {
    const struct ventry *best = 0;
    int above = 0;
    for (int k = 0; k < v->n; k++) {
        const struct ventry *x = &v->e[k];
        if (n >= x->len && !memcmp(p, x->path, x->len) && (n == x->len || p[x->len] == '/')) {
            if (!best || x->len > best->len) best = x;
        } else if (x->len > n && !memcmp(p, x->path, n) && (n == 0 || x->path[n] == '/')) {
            above = 1;
        }
    }
    if (best) {
        *e = best;
        return 2;
    }
    return above;
}

// base + "/" + rel, normalised
static int vjoin(const char *base, const char *rel, size_t rlen, char *out, size_t cap, size_t *olen) {
    static char tmp[FSD_PATH_MAX * 2 + 2];
    size_t bl = strlen(base);
    if (bl + 1 + rlen + 1 > sizeof tmp) return -ENAMETOOLONG;
    memcpy(tmp, base, bl);
    tmp[bl] = '/';
    memcpy(tmp + bl + 1, rel, rlen);
    return vnorm(tmp, bl + 1 + rlen, out, cap, olen);
}

// A connection of view v at `path`
static struct ofd *view_ofd(struct view *v, struct node *n, const char *path, int ro, int proxy, rx_handle_t rdir) {
    struct ofd *o = new_ofd(n, O_RDONLY | O_DIRECTORY);
    if (!o) return 0;
    o->view = v;
    v->refs++;
    o->vpath = strdup(path);
    o->vro = ro;
    o->vproxy = proxy;
    o->rdir = rdir;
    return o;
}

static void view_mark(struct ofd *o, struct view *v, const char *path, int ro) {
    if (o->view) return;   // a clone of one marked already
    o->view = v;
    v->refs++;
    o->vpath = strdup(path);
    o->vro = ro;
}

// What a directory above the view's paths looks like
static void view_attr(const char *path, rx_fs_attr_t *a) {
    memset(a, 0, sizeof *a);
    a->type = RX_FS_TYPE_DIR;
    a->mode = 0555;
    uint64_t h = 1469598103934665603ull;
    for (const char *c = path; *c; c++) h = (h ^ (unsigned char)*c) * 1099511628211ull;
    a->ino = h | (1ull << 62);
    a->nlink = 2;
    a->read_only = 1;
    a->fsid = 1;
}

// The type of what is at `path` (from the root), or -1 if nothing
static int view_type(const char *path, size_t n) {
    struct node *x;
    int r = walk_f(root, path, n, &x, 0, 0, 0, 1);
    if (r == 0) return (int)x->type;
    if (r == -EREMOTE_FS) {
        rx_fs_attr_t a;
        size_t got = 0;
        if (forward(g_remote, RX_FS_OP_STAT_AT, 0, 0, g_rest, g_rest_len, 0, (char *)&a, sizeof a, &got) == 0 && got >= 4) return (int)a.type;
        return -1;
    }
    return r == -EREDIRECT ? (int)RX_FS_TYPE_SYMLINK : -1;
}

// READDIR of a directory above the view's paths: the names one below it
// on the way to them, each once
static int view_readdir(struct ofd *o, uint32_t max, char *out, size_t *len) {
    struct view *v = o->view;
    const char *p = o->vpath;
    size_t pn = strlen(p), used = 0;
    const char *names[VIEW_MAX];
    size_t nlens[VIEW_MAX];
    int full[VIEW_MAX], k = 0;
    for (int e = 0; e < v->n; e++) {
        const struct ventry *x = &v->e[e];
        if (!(x->len > pn && !memcmp(x->path, p, pn) && (pn == 0 || x->path[pn] == '/'))) continue;
        const char *c = x->path + (pn ? pn + 1 : 0);
        size_t cl = 0;
        while (c + cl < x->path + x->len && c[cl] != '/') cl++;
        int seen = 0;
        for (int j = 0; j < k; j++) seen |= nlens[j] == cl && !memcmp(names[j], c, cl);
        if (seen || cl == 0) continue;
        names[k] = c;
        nlens[k] = cl;
        full[k] = (size_t)(c - x->path) + cl == x->len;
        k++;
    }
    if (max > RX_FS_MAX_IO) max = RX_FS_MAX_IO;
    for (int j = (int)o->dir_pos; j < k; j++) {
        if (used + 10 + nlens[j] > max) break;
        char full_path[FSD_PATH_MAX];
        size_t at = 0;
        if (pn) {
            memcpy(full_path, p, pn);
            full_path[pn] = '/';
            at = pn + 1;
        }
        memcpy(full_path + at, names[j], nlens[j]);
        int t = full[j] ? view_type(full_path, at + nlens[j]) : (int)RX_FS_TYPE_DIR;
        o->dir_pos++;
        if (t < 0) continue;   // a path of the view that is not there
        uint64_t ino = 0;
        rx_fs_attr_t a;
        full_path[at + nlens[j]] = 0;
        view_attr(full_path, &a);
        ino = a.ino;
        memcpy(out + used, &ino, 8);
        out[used + 8] = (char)t;
        out[used + 9] = (char)nlens[j];
        memcpy(out + used + 10, names[j], nlens[j]);
        used += 10 + nlens[j];
    }
    *len = used;
    return 0;
}

// RX_FS_OP_VIEW on connection o: a new view (narrower than o's, if o is
// one's), its root connection served at h
static int view_make(struct ofd *o, const char *body, size_t blen, rx_handle_t h) {
    if (!o->view && o->node != root) return -EPERM;
    if (o->view && !o->vproxy) return -EPERM;
    uint32_t count;
    if (blen < 4) return -EINVAL;
    memcpy(&count, body, 4);
    if (count == 0 || count > VIEW_MAX) return -EINVAL;
    struct view *v = calloc(1, sizeof *v);
    if (!v) return -ENOMEM;
    size_t at = 4;
    int r = 0;
    for (uint32_t k = 0; k < count && r == 0; k++) {
        rx_fs_view_entry_t ve;
        char pn[FSD_PATH_MAX];
        size_t pl = 0;
        if (at + sizeof ve > blen) { r = -EINVAL; break; }
        memcpy(&ve, body + at, sizeof ve);
        at += sizeof ve;
        if (at + ve.len > blen || (ve.mode != RX_FS_VIEW_RO && ve.mode != RX_FS_VIEW_RW && ve.mode != RX_FS_VIEW_OPEN)) { r = -EINVAL; break; }
        if ((r = vnorm(body + at, ve.len, pn, sizeof pn, &pl)) < 0) break;
        at += ve.len;
        if (pl == 0) { r = -EINVAL; break; }   // the whole tree is not a view
        if (o->view) {
            // Narrower only: within a path of ours, as open as it or less
            const struct ventry *pe;
            if (view_find(o->view, pn, pl, &pe) != 2 || !(pe->mode == ve.mode || pe->mode == RX_FS_VIEW_RW)) { r = -EPERM; break; }
        }
        v->e[v->n].path = strdup(pn);
        v->e[v->n].len = pl;
        v->e[v->n].mode = ve.mode;
        v->n++;
    }
    if (r < 0) {
        v->refs = 1;
        view_put(v);
        return r;
    }
    struct ofd *x = view_ofd(v, root, "", 0, 1, 0);
    if (!x) {
        v->refs = 1;
        view_put(v);
        return -ENOMEM;
    }
    r = add_conn(h, x);
    if (r < 0) {
        x->refs = 1;   // freed as a connection would be
        view_put(x->view);
        free(x->vpath);
        root->open--;
        free(x);
    }
    return r;
}

static int is_path_op(uint32_t op) {
    switch (op) {
    case RX_FS_OP_OPEN: case RX_FS_OP_STAT_AT: case RX_FS_OP_LSTAT_AT: case RX_FS_OP_MKDIR: case RX_FS_OP_UNLINK:
    case RX_FS_OP_RENAME: case RX_FS_OP_LINK: case RX_FS_OP_SYMLINK: case RX_FS_OP_READLINK: case RX_FS_OP_SERVE:
    case RX_FS_OP_MOUNT: case RX_FS_OP_UNMOUNT:
        return 1;
    default:
        return 0;
    }
}

// Where a path op's path starts in its body (RENAME and LINK: -1)
static long path_at(uint32_t op, const char *body, size_t blen) {
    uint32_t u = 0;
    if (blen >= 4) memcpy(&u, body, 4);
    switch (op) {
    case RX_FS_OP_OPEN: return blen >= 8 ? 8 : -2;
    case RX_FS_OP_MKDIR: case RX_FS_OP_UNLINK: case RX_FS_OP_UNMOUNT: return blen >= 4 ? 4 : -2;
    case RX_FS_OP_SYMLINK: return blen >= 4 && u <= blen - 4 ? (long)(4 + u) : -2;
    case RX_FS_OP_RENAME: case RX_FS_OP_LINK: return -1;
    case RX_FS_OP_MOUNT: return -2;   // refused in views anyway
    default: return 0;
    }
}

// A path op on a view's connection, its path(s) made from the root
static int view_reroot(uint32_t op, const char *body, size_t blen, const char *base, char *nb, size_t cap, size_t *nlen) {
    long at = path_at(op, body, blen);
    if (at == -2) return -EINVAL;
    if (at == -1) {
        uint32_t u;
        if (blen < 4) return -EINVAL;
        memcpy(&u, body, 4);
        if (u > blen - 4) return -EINVAL;
        size_t al = 0, bl = 0;
        char a[FSD_PATH_MAX], b[FSD_PATH_MAX];
        int r;
        if ((r = vjoin(base, body + 4, u, a, sizeof a, &al)) < 0) return r;
        if ((r = vjoin(base, body + 4 + u, blen - 4 - u, b, sizeof b, &bl)) < 0) return r;
        if (4 + al + bl > cap) return -ENAMETOOLONG;
        uint32_t l = (uint32_t)al;
        memcpy(nb, &l, 4);
        memcpy(nb + 4, a, al);
        memcpy(nb + 4 + al, b, bl);
        *nlen = 4 + al + bl;
        return 0;
    }
    size_t pl = 0;
    if ((size_t)at > cap) return -ENAMETOOLONG;
    memcpy(nb, body, (size_t)at);
    int r = vjoin(base, body + at, blen - (size_t)at, nb + at, cap - (size_t)at, &pl);
    if (r < 0) return r;
    *nlen = (size_t)at + pl;
    return 0;
}

// OPEN below a read-only path: fsd opens it itself; a file the client
// gets as a clone, a directory as a proxy fsd serves (rdir: the real one)
static int view_open_ro(struct view *v, const char *p, size_t pl, uint32_t flags, uint32_t mode, rx_handle_t h, uint32_t *type) {
    rx_handle_t c, s;
    if (rx_channel_create(0, &c, &s) != RX_OK) return -ENOMEM;
    int before = nconns, consumed = 0;
    int r = do_open(&root_ofd, p, pl, flags, mode, s, type, &consumed);
    if (r == -EREDIRECT) {
        if (consumed && g_open_handle) rx_handle_close(g_open_handle);
        g_open_handle = 0;
        if (!consumed) rx_handle_close(s);
        rx_handle_close(c);
        return r;
    }
    if (r < 0) {
        if (!consumed && nconns == before) rx_handle_close(s);
        rx_handle_close(c);
        return r;
    }
    if (nconns > before) {
        // One of ours: the connection becomes the client's, marked
        struct ofd *x = conns[nconns - 1].ofd;
        view_mark(x, v, p, 1);
        conns[nconns - 1].ch = h;
        rx_handle_close(s);
        rx_handle_close(c);
        return 0;
    }
    if (*type == RX_FS_TYPE_SERVICE) {   // services are open-only paths, not read-only ones
        rx_handle_close(c);
        rx_handle_close(h);
        return -EACCES;
    }
    if (*type == RX_FS_TYPE_DIR) {
        struct ofd *x = view_ofd(v, root, p, 1, 1, c);
        if (!x) {
            rx_handle_close(c);
            rx_handle_close(h);
            return -ENOMEM;
        }
        return add_conn_new(h, x);
    }
    r = forward_ch(c, RX_FS_OP_CLONE, 0, 0, 0, 0, h, 0, 0, 0);
    rx_handle_close(c);
    return r;
}

// A path op checked against view v (its paths from the root). Returns 1
// if done here (*st, the reply in out), 0 to carry on as usual
static int view_path_op(struct view *v, uint32_t op, const char *body, size_t blen, rx_handle_t *h, char *out, size_t *olen, int *st) {
    char p[FSD_PATH_MAX];
    size_t pl = 0;
    const struct ventry *e = 0;
    if (op == RX_FS_OP_SERVE || op == RX_FS_OP_MOUNT || op == RX_FS_OP_UNMOUNT) {
        *st = -EPERM;
        return 1;
    }
    if (op == RX_FS_OP_RENAME || op == RX_FS_OP_LINK) {
        uint32_t u;
        char q[FSD_PATH_MAX];
        size_t ql = 0;
        const struct ventry *e2 = 0;
        if (blen < 4 || (memcpy(&u, body, 4), u > blen - 4)) { *st = -EINVAL; return 1; }
        if ((*st = vnorm(body + 4, u, p, sizeof p, &pl)) < 0 || (*st = vnorm(body + 4 + u, blen - 4 - u, q, sizeof q, &ql)) < 0) return 1;
        int a = view_find(v, p, pl, &e), b = view_find(v, q, ql, &e2);
        if (a == 2 && b == 2 && e->mode == RX_FS_VIEW_RW && e2->mode == RX_FS_VIEW_RW) return 0;
        *st = a == 0 ? -ENOENT : (a == 2 && e->mode == RX_FS_VIEW_RO) || (b == 2 && e2->mode == RX_FS_VIEW_RO) ? -EROFS : -EACCES;
        return 1;
    }
    long at = path_at(op, body, blen);
    if (at < 0) { *st = -EINVAL; return 1; }
    if ((*st = vnorm(body + at, blen - (size_t)at, p, sizeof p, &pl)) < 0) return 1;
    int where = view_find(v, p, pl, &e);
    uint32_t flags = 0, mode = 0;
    if (op == RX_FS_OP_OPEN) {
        memcpy(&flags, body, 4);
        memcpy(&mode, body + 4, 4);
    }
    int writing = (flags & O_ACCMODE) != O_RDONLY || (flags & (O_CREAT | O_TRUNC));
    if (where == 0) {
        *st = -ENOENT;
        return 1;
    }
    if (where == 1) {
        // A directory above the view's paths: fsd's own, empty but for them
        switch (op) {
        case RX_FS_OP_OPEN: {
            if (writing) { *st = (flags & O_ACCMODE) != O_RDONLY ? -EISDIR : -EACCES; return 1; }
            struct ofd *x = view_ofd(v, root, p, 1, 1, 0);
            if (!x) { *st = -ENOMEM; return 1; }
            *st = add_conn_new(*h, x);
            *h = 0;
            if (*st == 0) {
                uint32_t t = RX_FS_TYPE_DIR;
                memcpy(out, &t, 4);
                *olen = 4;
            }
            return 1;
        }
        case RX_FS_OP_STAT_AT: case RX_FS_OP_LSTAT_AT:
            view_attr(p, (rx_fs_attr_t *)out);
            *olen = sizeof(rx_fs_attr_t);
            *st = 0;
            return 1;
        case RX_FS_OP_READLINK: *st = -EINVAL; return 1;
        case RX_FS_OP_MKDIR: *st = -EEXIST; return 1;
        default: *st = -EACCES; return 1;
        }
    }
    switch (e->mode) {
    case RX_FS_VIEW_OPEN:
        // A service or a device: itself only, opened or looked at
        if (pl != e->len) { *st = -ENOENT; return 1; }
        if (op == RX_FS_OP_OPEN || op == RX_FS_OP_STAT_AT || op == RX_FS_OP_LSTAT_AT) return 0;
        *st = -EACCES;
        return 1;
    case RX_FS_VIEW_RW:
        return 0;
    default: // RX_FS_VIEW_RO
        switch (op) {
        case RX_FS_OP_STAT_AT: case RX_FS_OP_LSTAT_AT: case RX_FS_OP_READLINK:
            return 0;
        case RX_FS_OP_OPEN: {
            if (writing) { *st = -EROFS; return 1; }
            uint32_t t = 0;
            *st = view_open_ro(v, p, pl, flags, mode, *h, &t);
            if (*st != -EREDIRECT) *h = 0;   // given away (else the redirect needs it)
            if (*st == 0) {
                memcpy(out, &t, 4);
                *olen = 4;
            }
            return 1;
        }
        default:
            *st = -EROFS;
            return 1;
        }
    }
}

// A request on a view's connection that is not a path op: 1 if done here
static int view_conn_op(struct ofd *o, uint32_t op, const char *body, size_t blen, rx_handle_t *h, uint32_t nh, char *out, size_t *olen, int *st) {
    switch (op) {
    case RX_FS_OP_VIEW:
        *st = nh ? view_make(o, body, blen, *h) : -EINVAL;
        if (nh) *h = 0;
        return 1;
    case RX_FS_OP_GET_VMO:
        *st = -ENOTSUP;   // the boot image whole: never through a view
        return 1;
    case RX_FS_OP_SHUTDOWN_ALL:
        *st = -EPERM;
        return 1;
    case RX_FS_OP_SETATTR:
        if (o->vro || o->vproxy) {
            *st = -EROFS;
            return 1;
        }
        return 0;
    default:
        break;
    }
    if (!o->vproxy) return 0;
    uint32_t u32;
    switch (op) {
    case RX_FS_OP_STAT:
        if (o->rdir) *st = forward_ch(o->rdir, RX_FS_OP_STAT, 0, 0, 0, 0, 0, out, sizeof(rx_fs_attr_t), olen);
        else {
            view_attr(o->vpath, (rx_fs_attr_t *)out);
            *olen = sizeof(rx_fs_attr_t);
            *st = 0;
        }
        return 1;
    case RX_FS_OP_READDIR:
        if (blen < 4) { *st = -EINVAL; return 1; }
        memcpy(&u32, body, 4);
        if (u32 > RX_FS_MAX_IO) u32 = RX_FS_MAX_IO;
        if (o->rdir) *st = forward_ch(o->rdir, RX_FS_OP_READDIR, &u32, 4, 0, 0, 0, out, RX_FS_MAX_IO, olen);
        else *st = view_readdir(o, u32, out, olen);
        return 1;
    case RX_FS_OP_REWIND:
        o->dir_pos = 0;
        *st = o->rdir ? forward_ch(o->rdir, RX_FS_OP_REWIND, 0, 0, 0, 0, 0, 0, 0, 0) : 0;
        return 1;
    case RX_FS_OP_CLONE:
        if (!nh) { *st = -EINVAL; return 1; }
        *st = add_conn(*h, o);
        *h = 0;
        return 1;
    case RX_FS_OP_STATFS:
        statfs_of(root, (rx_fs_statfs_t *)out);
        *olen = sizeof(rx_fs_statfs_t);
        *st = 0;
        return 1;
    case RX_FS_OP_SYNC:
        *st = 0;
        return 1;
    case RX_FS_OP_READ: case RX_FS_OP_WRITE: case RX_FS_OP_TRUNCATE: case RX_FS_OP_SEEK:
        *st = -EISDIR;
        return 1;
    default:
        if (is_path_op(op)) return 0;
        *st = -ENOSYS;
        return 1;
    }
}

// Handle one request on connection `i`; returns 0, or -1 if the connection
// was dropped

static int serve(int i) {
    rx_handle_t h = 0;
    uint32_t nb = 0, nh = 0;
    rx_status_t s = rx_channel_read_creds(conns[i].ch, req, &h, sizeof req, 1, &nb, &nh, &who);
    if (s == RX_ERR_SHOULD_WAIT) return 0;
    if (s != RX_OK) {
        drop_conn(i);
        return -1;
    }
    if (nb < sizeof(rx_fs_hdr_t)) {
        if (nh) rx_handle_close(h);
        return 0;
    }
    int perm = perm_unwrap(req, &nb, &who);
    rx_fs_hdr_t hdr;
    memcpy(&hdr, req, sizeof hdr);
    const char *body = req + sizeof hdr;
    size_t blen = nb - sizeof hdr;
    struct ofd *o = conns[i].ofd;
    char *out = rep + sizeof(rx_fs_reply_t);
    size_t olen = 0;
    int st = 0;
    uint32_t u32;
    rx_handle_t reply_handle = 0; // sent with the reply (GET_VMO)
    static char rbuf[2][FSD_PATH_MAX * 3 + 64];
    int hops = 0;
    // A view's connection (FD2): its requests stay inside the view, also
    // after a link sends one to the root
    struct view *cur_view = o->view;
    int conns_before = nconns;
    if (perm < 0) {
        st = perm;
        goto reply;
    }

again:
    if (cur_view) {
        if (o != &root_ofd) {
            if (view_conn_op(o, hdr.op, body, blen, &h, nh, out, &olen, &st)) goto handled;
            if (is_path_op(hdr.op)) {
                size_t nlen = 0;
                char *nbuf = rbuf[hops & 1];
                if ((st = view_reroot(hdr.op, body, blen, o->vpath, nbuf, sizeof rbuf[0], &nlen)) < 0) goto handled;
                body = nbuf;
                blen = nlen;
                o = &root_ofd;
                hops++;
            }
        }
        if (o == &root_ofd && is_path_op(hdr.op)) {
            if (hdr.op == RX_FS_OP_OPEN && !nh) { st = -EINVAL; goto handled; }
            if (view_path_op(cur_view, hdr.op, body, blen, &h, out, &olen, &st)) goto handled;
        }
    }
    switch (hdr.op) {
    case RX_FS_OP_VIEW:
        if (!nh) { st = -EINVAL; break; }
        st = view_make(o, body, blen, h);
        h = 0;
        break;
    case RX_FS_OP_OPEN: {
        if (blen < 8 || !nh) { st = -EINVAL; break; }
        uint32_t f[2];
        memcpy(f, body, 8);
        if (o->node->type != RX_FS_TYPE_DIR) { st = -ENOTDIR; break; }
        int consumed = 0;
        st = do_open(o, body + 8, blen - 8, f[0], f[1], h, &u32, &consumed);
        if (consumed) h = 0; // handed to a service
        if (st == -EREDIRECT && consumed) {
            h = g_open_handle;   // back from the mounted filesystem
            g_open_handle = 0;
        }
        if (st == 0) {
            h = 0; // the new connection owns it
            memcpy(out, &u32, 4);
            olen = 4;
        }
        break;
    }
    case RX_FS_OP_CLONE:
        if (!nh) { st = -EINVAL; break; }
        st = add_conn(h, o);
        h = 0;
        break;
    case RX_FS_OP_STAT:
        attr_of(o->node, (rx_fs_attr_t *)out);
        olen = sizeof(rx_fs_attr_t);
        break;
    case RX_FS_OP_STAT_AT:
    case RX_FS_OP_LSTAT_AT: {
        struct node *n;
        st = walk_f(o->node, body, blen, &n, 0, 0, 0, hdr.op == RX_FS_OP_STAT_AT);
        if (st == -EREMOTE_FS) {
            st = forward(g_remote, hdr.op, 0, 0, g_rest, g_rest_len, 0, out, sizeof(rx_fs_attr_t), &olen);
        } else if (st == 0) {
            attr_of(n, (rx_fs_attr_t *)out);
            olen = sizeof(rx_fs_attr_t);
        }
        break;
    }
    case RX_FS_OP_READ:
        if (blen < 4) { st = -EINVAL; break; }
        memcpy(&u32, body, 4);
        st = do_read(o, u32, out, &olen);
        break;
    case RX_FS_OP_WRITE: {
        uint64_t wrote = 0;
        st = do_write(o, body, blen > RX_FS_MAX_IO ? RX_FS_MAX_IO : blen, &wrote);
        memcpy(out, &wrote, 8);
        olen = 8;
        break;
    }
    case RX_FS_OP_SEEK: {
        if (blen < 12) { st = -EINVAL; break; }
        int64_t off;
        memcpy(&off, body, 8);
        memcpy(&u32, body + 8, 4);
        int64_t base = u32 == SEEK_SET ? 0 : u32 == SEEK_CUR ? (int64_t)o->offset
                     : u32 == SEEK_END ? (int64_t)o->node->size : -1;
        if (base < 0 || base + off < 0) { st = -EINVAL; break; }
        o->offset = (uint64_t)(base + off);
        memcpy(out, &o->offset, 8);
        olen = 8;
        break;
    }
    case RX_FS_OP_TRUNCATE: {
        uint64_t len;
        if (blen < 8) { st = -EINVAL; break; }
        memcpy(&len, body, 8);
        if (o->node->type == RX_FS_TYPE_DIR) st = -EISDIR;
        else if (o->node->read_only) st = -EROFS;
        else if ((o->flags & O_ACCMODE) == O_RDONLY) st = -EBADF;
        else if (o->node->type == RX_FS_TYPE_CHR) st = 0;
        else st = set_size(o->node, len);
        break;
    }
    case RX_FS_OP_GET_VMO: {
        rx_handle_t dup;
        if (o->node->type != RX_FS_TYPE_FILE || !o->node->rodata || !image_vmo) { st = -ENOTSUP; break; }
        if (rx_handle_duplicate(image_vmo, RX_RIGHT_SAME_RIGHTS, &dup) != RX_OK) { st = -ENOMEM; break; }
        uint64_t v[2] = { (uint64_t)((const unsigned char *)o->node->rodata - image_base), o->node->size };
        memcpy(out, v, sizeof v);
        olen = sizeof v;
        reply_handle = dup;
        st = 0;
        break;
    }
    case RX_FS_OP_SETATTR: {
        rx_fs_setattr_t sa;
        if (blen < sizeof sa) { st = -EINVAL; break; }
        memcpy(&sa, body, sizeof sa);
        if (o->node->read_only) { st = -EROFS; break; }
        struct node *n = o->node;
        uint32_t mode = sa.mode & 07777;
        int times = (sa.mask & (RX_FS_SETATTR_MTIME | RX_FS_SETATTR_ATIME)) != 0;
        int64_t t = now(), dt = sa.mtime_ns - t;
        if ((sa.mask & RX_FS_SETATTR_MODE) && (st = perm_chmod(&who, n->uid, n->gid, &mode)) < 0) break;
        if ((st = perm_chown(&who, n->uid, sa.uid, sa.gid, sa.mask & RX_FS_SETATTR_UID, sa.mask & RX_FS_SETATTR_GID)) < 0) break;
        if (times && (st = perm_utimes(&who, n->mode, n->uid, n->gid, dt > -2000000000ll && dt < 2000000000ll)) < 0) break;
        if (sa.mask & RX_FS_SETATTR_MODE) n->mode = mode;
        if (sa.mask & RX_FS_SETATTR_UID) n->uid = sa.uid;
        if (sa.mask & RX_FS_SETATTR_GID) n->gid = sa.gid;
        // A changed owner loses the setuid/setgid bits (unless root sets them again)
        if ((sa.mask & (RX_FS_SETATTR_UID | RX_FS_SETATTR_GID)) && !(sa.mask & RX_FS_SETATTR_MODE)) n->mode &= ~06000u;
        if (sa.mask & RX_FS_SETATTR_MTIME) n->mtime = sa.mtime_ns;
        st = 0;
        break;
    }
    case RX_FS_OP_READDIR:
        if (blen < 4) { st = -EINVAL; break; }
        if (!o->can_read) { st = -EACCES; break; }
        memcpy(&u32, body, 4);
        st = do_readdir(o, u32, out, &olen);
        break;
    case RX_FS_OP_REWIND:
        o->dir_pos = 0;
        o->rphase = 0;
        if (o->rdir) forward_ch(o->rdir, RX_FS_OP_REWIND, 0, 0, 0, 0, 0, 0, 0, 0);
        break;
    case RX_FS_OP_MKDIR: {
        struct node *parent;
        const char *last;
        size_t last_len;
        if (blen < 4) { st = -EINVAL; break; }
        memcpy(&u32, body, 4);
        st = walk(o->node, body + 4, blen - 4, 0, &parent, &last, &last_len);
        if (st == -EREMOTE_FS) {
            st = forward(g_remote, RX_FS_OP_MKDIR, &u32, 4, g_rest, g_rest_len, 0, 0, 0, 0);
            break;
        }
        if (st < 0) break;
        if (child(parent, last, last_len)) { st = -EEXIST; break; }
        if (parent->read_only) { st = -EROFS; break; }
        if (!may(parent, MAY_WRITE | MAY_EXEC)) { st = -EACCES; break; }
        char name[256];
        memcpy(name, last, last_len);
        name[last_len] = 0;
        // A test of init's watchdog (2026-12-22, scripts/run-fsd-test.sh):
        // root's mkdir /run/fsd-test-pause makes fsd answer nothing for
        // 25 s (root can end fsd anyway); nothing is made
        if (who.euid == 0 && parent->parent == root && !strcmp(parent->name, "run") && !strcmp(name, "fsd-test-pause")) {
            fprintf(stderr, "fsd: test: answering nothing for 25 s (mkdir /run/fsd-test-pause)\n");
            sleep(25);
            break;
        }
        if (!new_node(RX_FS_TYPE_DIR, name, parent, u32 & 07777)) st = -ENOSPC;
        break;
    }
    case RX_FS_OP_UNLINK:
        if (blen < 4) { st = -EINVAL; break; }
        memcpy(&u32, body, 4);
        st = do_unlink(o, body + 4, blen - 4, u32);
        break;
    case RX_FS_OP_RENAME:
        if (blen < 4) { st = -EINVAL; break; }
        memcpy(&u32, body, 4);
        if (u32 > blen - 4) { st = -EINVAL; break; }
        st = do_rename(o, body + 4, u32, body + 4 + u32, blen - 4 - u32);
        break;
    case RX_FS_OP_SYNC:
        // Ours is all in memory; mounted filesystems write theirs out
        for (struct node *m = mounts; m; m = m->mnt_next) forward(m, RX_FS_OP_SYNC, 0, 0, 0, 0, 0, 0, 0, 0);
        break;
    case RX_FS_OP_SERVE:
        if (!nh) { st = -EINVAL; break; }
        st = do_serve(o, body, blen, h);
        if (st == 0) h = 0;
        break;
    case RX_FS_OP_MOUNT:
        if (who.euid != 0) { st = -EPERM; break; }
        if (o->node->type != RX_FS_TYPE_DIR) { st = -ENOTDIR; break; }
        st = do_mount(o, body, blen, nh ? h : 0);
        if (st == 0) h = 0;
        break;
    case RX_FS_OP_UNMOUNT:
        if (who.euid != 0) { st = -EPERM; break; }
        if (o->node->type != RX_FS_TYPE_DIR) { st = -ENOTDIR; break; }
        st = do_unmount(o, body, blen);
        break;
    case RX_FS_OP_STATFS:
        if (o->node == root && root->remote) {
            st = forward(root, RX_FS_OP_STATFS, 0, 0, 0, 0, 0, out, sizeof(rx_fs_statfs_t), &olen);
            break;
        }
        statfs_of(o->node, (rx_fs_statfs_t *)out);
        olen = sizeof(rx_fs_statfs_t);
        break;
    case RX_FS_OP_READLINK: {
        struct node *n;
        st = walk_f(o->node, body, blen, &n, 0, 0, 0, 0);
        if (st == -EREMOTE_FS) {
            st = forward(g_remote, RX_FS_OP_READLINK, 0, 0, g_rest, g_rest_len, 0, out, FSD_PATH_MAX, &olen);
        } else if (st == 0) {
            if (n->type != RX_FS_TYPE_SYMLINK) st = -EINVAL;
            else {
                memcpy(out, n->data, n->size);
                olen = n->size;
            }
        }
        break;
    }
    case RX_FS_OP_SYMLINK:
        st = do_symlink(o, body, blen);
        break;
    case RX_FS_OP_LINK:
        if (blen < 4) { st = -EINVAL; break; }
        memcpy(&u32, body, 4);
        if (u32 > blen - 4) { st = -EINVAL; break; }
        st = do_link(o, body + 4, u32, body + 4 + u32, blen - 4 - u32);
        break;
    case RX_FS_OP_SHUTDOWN_ALL: {
        if (who.euid != 0) { st = -EPERM; break; }
        // Mounted filesystems first, the root filesystem (the first mount) last
        struct node *list[64];
        int k = 0;
        for (struct node *m = mounts; m && k < 64; m = m->mnt_next) list[k++] = m;
        uint32_t force = RX_FS_UNMOUNT_FORCE;
        while (k-- > 0) forward(list[k], RX_FS_OP_SHUTDOWN, &force, 4, 0, 0, 0, 0, 0, 0);
        break;
    }
    default:
        st = -ENOSYS;
        break;
    }
handled:
    if (st == -EREDIRECT) {
        // A symbolic link: the same request again with the path it gives,
        // from the root
        size_t nlen = 0;
        char *nb = rbuf[hops & 1];
        if (++hops > RX_FS_MAX_LINKS) st = -ELOOP;
        else if ((st = rebuild(hdr.op, body, blen, nb, sizeof rbuf[0], &nlen)) == 0) {
            body = nb;
            blen = nlen;
            o = &root_ofd;
            if (hdr.op == RX_FS_OP_OPEN && h) nh = 1;
            goto again;
        }
    }
    // What a view opened the usual way (a read-write or open-only path) is
    // the view's too
    if (cur_view && st == 0 && hdr.op == RX_FS_OP_OPEN) {
        for (int k = conns_before; k < nconns; k++) {
            struct ofd *x = conns[k].ofd;
            if (x->view) continue;
            char p[FSD_PATH_MAX];
            size_t pl = 0;
            long at = path_at(hdr.op, body, blen);
            if (at >= 0 && vnorm(body + at, blen - (size_t)at, p, sizeof p, &pl) == 0) view_mark(x, cur_view, p, 0);
        }
    }
reply:
    if (h) rx_handle_close(h);
    rx_fs_reply_t r = { hdr.txid, st };
    memcpy(rep, &r, sizeof r);
    if (rx_channel_write(conns[i].ch, 0, rep, (uint32_t)(sizeof r + (st < 0 ? 0 : olen)),
                         reply_handle ? &reply_handle : 0, reply_handle ? 1 : 0) != RX_OK && reply_handle)
        rx_handle_close(reply_handle);
    return 0;
}

// ---- boot image ----

static uint32_t rd32(const unsigned char *p) { return p[0] | p[1] << 8 | p[2] << 16 | (uint32_t)p[3] << 24; }

static struct node *bootfs_load(rx_handle_t vmo) {
    uint64_t size = 0, addr = 0;
    if (rx_vmo_get_size(vmo, &size) != RX_OK ||
        rx_vmar_map(rx_vmar_root, RX_VM_PERM_READ, 0, vmo, 0, (size + 4095) & ~4095ull, &addr) != RX_OK) return 0;
    const unsigned char *img = (const unsigned char *)addr;
    image_vmo = vmo;
    image_base = img;
    struct node *top = new_node(RX_FS_TYPE_DIR, "boot", 0, 0555);
    if (!top) return 0;
    top->keep = 1;   // reached through /boot's mount, in no directory
    top->read_only = 1;
    top->fsid = 2;
    if (size < 12 || rd32(img) != 0x52555458) return top;
    uint32_t count = rd32(img + 4), table = rd32(img + 8);
    for (uint32_t i = 0; i < count && table + 16ull * (i + 1) <= size; i++) {
        const unsigned char *e = img + table + 16 * i;
        uint32_t noff = rd32(e), doff = rd32(e + 4), len = rd32(e + 8);
        if (noff >= size || (uint64_t)doff + len > size) continue;
        const char *name = (const char *)img + noff;
        // Make the directories along the path, then the file
        struct node *d = top;
        const char *p = name;
        for (const char *slash; (slash = strchr(p, '/')); p = slash + 1) {
            struct node *c = child(d, p, (size_t)(slash - p));
            if (!c) {
                char part[256];
                size_t k = (size_t)(slash - p) < 255 ? (size_t)(slash - p) : 255;
                memcpy(part, p, k);
                part[k] = 0;
                c = new_node(RX_FS_TYPE_DIR, part, d, 0555);
            }
            d = c;
        }
        // Programs in bin/ are executable, and in drivers/ (the image's
        // copies of boot-critical driver packages, whose programs and data
        // the image does not tell apart: all read-only)
        struct node *f = new_node(RX_FS_TYPE_FILE, p, d, !strncmp(name, "bin/", 4) || !strncmp(name, "drivers/", 8) ? 0555 : 0444);
        f->rodata = (const char *)img + doff;
        f->size = len;
    }
    return top;
}

int main(void) {
    rx_malloc_commit(1); // a system service: memory committed when mapped (step F1)
    rx_handle_t bootfs = rx_take_startup_handle(RX_PA_VMO_BOOTFS);
    rx_handle_t first = rx_take_startup_handle(RX_PA_USER0);
    if (!first) {
        fprintf(stderr, "fsd: no connection to serve\n");
        return 1;
    }
    root = new_node(RX_FS_TYPE_DIR, "", 0, 0755);
    if (!root) return 1;
    root->keep = 1;
    new_node(RX_FS_TYPE_DIR, "tmp", root, 01777);
    new_node(RX_FS_TYPE_DIR, "root", root, 0700);
    new_node(RX_FS_TYPE_DIR, "home", root, 0755);
    struct node *var = new_node(RX_FS_TYPE_DIR, "var", root, 0755);
    if (var) new_node(RX_FS_TYPE_DIR, "log", var, 0755);
    new_node(RX_FS_TYPE_DIR, "svc", root, 0755);
    new_node(RX_FS_TYPE_DIR, "mnt", root, 0755);
    struct node *run = new_node(RX_FS_TYPE_DIR, "run", root, 0755);
    run_mtab = new_node(RX_FS_TYPE_FILE, "mtab", run, 0644);
    root_ofd.node = root;
    struct node *boot_top = bootfs ? bootfs_load(bootfs) : 0;
    if (boot_top) {
        struct node *m = new_node(RX_FS_TYPE_DIR, "boot", root, 0555);
        m->mount = boot_top;
        boot_top->parent = root;
        // Where the EFI system partition is mounted (step 14)
        new_node(RX_FS_TYPE_DIR, "efi", boot_top, 0755);
        // Where Rustica's boot partition is mounted (docs/BOOT.md "The
        // boot partition": kernels, system images, entries)
        new_node(RX_FS_TYPE_DIR, "rustica", boot_top, 0755);
        struct node *bin = child(boot_top, "bin", 3);
        if (bin) {
            struct node *b = new_node(RX_FS_TYPE_DIR, "bin", root, 0555);
            b->mount = bin;
        }
        struct node *usr = child(boot_top, "usr", 3);
        if (usr) {
            struct node *u = new_node(RX_FS_TYPE_DIR, "usr", root, 0555);
            u->mount = usr;
        }
        // /etc: a writable copy of the boot image's etc/
        struct node *etc = new_node(RX_FS_TYPE_DIR, "etc", root, 0755);
        etc_dir = etc;
        struct node *src = child(boot_top, "etc", 3);
        boot_etc = src;
        for (struct node *f = src ? src->first : 0; f; f = f->next) {
            if (f->type == RX_FS_TYPE_DIR) {
                copy_etc_dir(f, etc);
                continue;
            }
            if (f->type != RX_FS_TYPE_FILE) continue;
            if (!strcmp(f->name, "mtab")) {
                // The fixed lines; the file itself is /run/mtab
                if ((mtab_base = malloc(f->size + 1))) {
                    memcpy(mtab_base, f->rodata, f->size);
                    mtab_base[f->size] = 0;
                }
                struct node *l = new_node(RX_FS_TYPE_SYMLINK, "mtab", etc, 0777);
                if (l && set_size(l, 9) == 0) memcpy(l->data, "/run/mtab", 9);
                continue;
            }
            struct node *c = new_node(RX_FS_TYPE_FILE, f->name, etc, etc_mode(f->name));
            if (c && set_size(c, f->size) == 0) memcpy(c->data, f->rodata, f->size);
        }
    }
    update_mtab();
    struct node *dev = new_node(RX_FS_TYPE_DIR, "dev", root, 0755);
    dev->read_only = 1; // no new files here
    dev->fsid = 3;
    struct node *null = new_node(RX_FS_TYPE_CHR, "null", dev, 0666);
    struct node *zero = new_node(RX_FS_TYPE_CHR, "zero", dev, 0666);
    // Writable themselves (the directory stays read-only)
    if (null) { null->dev = DEV_NULL; null->read_only = 0; }
    if (zero) { zero->dev = DEV_ZERO; zero->read_only = 0; }
    // Writes are taken and dropped, as Linux takes them into its pool
    struct node *urandom = new_node(RX_FS_TYPE_CHR, "urandom", dev, 0666);
    struct node *random = new_node(RX_FS_TYPE_CHR, "random", dev, 0666);
    if (urandom) { urandom->dev = DEV_RANDOM; urandom->read_only = 0; }
    if (random) { random->dev = DEV_RANDOM; random->read_only = 0; }
    add_conn(first, new_ofd(root, O_RDONLY | O_DIRECTORY));

    static rx_wait_item_t items[MAX_CONNS];
    for (;;) {
        int n = nconns;
        for (int i = 0; i < n; i++) {
            items[i].handle = conns[i].ch;
            items[i].waitfor = RX_CHANNEL_READABLE | RX_PEER_CLOSED;
            items[i].pending = 0;
        }
        if (n == 0) return 0; // nobody left to serve
        rx_status_t ws = rx_object_wait_many(items, (uint64_t)n, RX_TIME_INFINITE);
        if (ws != RX_OK) {
            // (2026-12-21, L2: said, and not at full speed for ever)
            static int said;
            if (!said++) fprintf(stderr, "fsd: error: waiting on %d connections failed (%d)\n", n, (int)ws);
            usleep(10000);
            continue;
        }
        // Serve from the end so drop_conn (which moves the last entry into
        // the freed slot) doesn't disturb entries not yet visited
        for (int i = n - 1; i >= 0; i--) {
            if (items[i].pending & RX_CHANNEL_READABLE) {
                if (serve(i) < 0) continue;
            } else if (items[i].pending & RX_PEER_CLOSED) {
                drop_conn(i);
            }
        }
    }
}

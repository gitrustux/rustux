// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// packagesd: the installer service, /svc/packages (package step E6;
// FoxDen step FD4 adds apps to it). It runs rpg for the desktop and for
// users who are not root, so that nothing in the session needs sudo
// (rpg itself asks it when not run as root):
//
//   status                the last check (below); anyone
//   check                 rpg update, then rpg upgrade --plan; anyone
//   update                the same, rpg update's lines sent as it runs
//   install NAME|/FILE.rpg...     rpg install -y
//   remove [--purge] NAME...      rpg remove
//   upgrade               rpg upgrade -y
//   service ACTION NAME   rpg service ACTION NAME (FoxDen step FD8): a
//                         server package's services started, stopped or
//                         restarted, its ports opened or closed in the
//                         firewall; an administrator's
//
// For install, remove and upgrade it asks rpg first what would change
// (rpg plan) and decides: apps (web apps and mods too, 0.2.62) from app
// sources that ask for neither files:home nor system may be installed,
// upgraded and removed by anyone;
// anything else (a system package, a package file, such an app, --purge,
// which removes every user's data for an app) needs an administrator: the
// sender is root, or a second line of the request authenticates one:
//
//   PASSWORD              the sender's own, if they are in group sudo
//   as NAME PASSWORD      an administrator's (someone not one asks one)
//
// Without it the reply is "auth WHY" (send the request again with the
// second line), or "denied WHY". While rpg runs, "out LINE" messages, then
// "done CODE". The plan and the change happen under one lock, so nothing
// changes in between.
//
// Apps from outside FoxDen (step FD7c): a package file is an
// administrator's to install, unless /etc/rpg/install.conf says `outside
// anyone` (rpg config, an administrator's change: the `config` request):
// then anyone may install one that asks for neither files:home nor
// system. A user's package file is copied first (into
// /var/cache/rpg/incoming, root's), once it is theirs or anyone may read
// it, and the copy is planned and installed: it cannot change between.
// rpg plan's ORIGIN is foxden for an app source a store key signs, apps
// for another (both as before: anyone).
//
// A request is one channel message of text; so is each reply. One
// operation runs at a time. By itself (/etc/rpg/updates.conf: `check
// auto`, the default, or `never`; `daily` is auto's old name) it checks
// once the network is up after a start (2026-12-03: as soon as there is a
// name server, `delay SECONDS` after starting at the earliest, 20; every
// minute until a check works), then every day; also soon after the
// sources or keys change, and every hour while the last check failed.
// What it finds is installed only when the user says so, unless
// `install auto` (the default is `install ask`): then the system, its
// drivers and the apps are upgraded after the check by themselves (a new
// system image takes effect at the next start). What it found is in /var/lib/rpg/updates, which anyone may
// read (the panel and Settings > Updates do):
//
//   checked SECONDS       when (UTC seconds; 0: never)
//   error TEXT            why the check failed ("" when it did not)
//   step NAME FROM TO SIZE WHY    rpg upgrade --plan's lines
//   kept NAME REASON
//   upgraded SECONDS CODE the last upgrade, and how it ended

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <grp.h>
#include <pthread.h>
#include <pwd.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <syslog.h>
#include <time.h>
#include <unistd.h>

#include <rustux/process.h>
#include <rustux/service.h>
#include <rustux/syscalls.h>

#include "userdb.h"

#define STATUS "/var/lib/rpg/updates"
#define RPG "/bin/rpg"

extern char **environ;

static pthread_mutex_t busy = PTHREAD_MUTEX_INITIALIZER;   // one rpg at a time
static pthread_mutex_t udb_lock = PTHREAD_MUTEX_INITIALIZER;
static long long last_upgrade;
static int last_upgrade_code = -1;

// Run argv (stdout and stderr together), each line to fn; the exit code
static int run(char *const argv[], void (*fn)(const char *line, void *arg), void *arg) {
    int p[2];
    if (pipe(p) < 0) return -1;
    posix_spawn_file_actions_t fa;
    posix_spawn_file_actions_init(&fa);
    posix_spawn_file_actions_adddup2(&fa, p[1], 1);
    posix_spawn_file_actions_adddup2(&fa, p[1], 2);
    pid_t pid;
    int r = posix_spawn(&pid, argv[0], &fa, 0, argv, environ);
    posix_spawn_file_actions_destroy(&fa);
    close(p[1]);
    if (r != 0) {
        close(p[0]);
        return -1;
    }
    char buf[4096];
    size_t have = 0;
    for (;;) {
        ssize_t n = read(p[0], buf + have, sizeof buf - 1 - have);
        if (n <= 0) break;
        have += (size_t)n;
        buf[have] = 0;
        char *s = buf, *nl;
        while ((nl = strchr(s, '\n'))) {
            *nl = 0;
            if (fn) fn(s, arg);
            s = nl + 1;
        }
        have = strlen(s);
        memmove(buf, s, have + 1);
        if (have == sizeof buf - 1) {   // a very long line: as it is
            if (fn) fn(buf, arg);
            have = 0;
        }
    }
    if (have && fn) fn(buf, arg);
    close(p[0]);
    int st = 0;
    if (waitpid(pid, &st, 0) < 0) return -1;
    return WIFEXITED(st) ? WEXITSTATUS(st) : 128;
}

struct text {
    char *s;
    size_t len, cap;
};

static void text_add(struct text *t, const char *line) {
    size_t l = strlen(line);
    if (t->len + l + 2 > t->cap) {
        size_t cap = (t->cap + l + 2) * 2;
        char *n = realloc(t->s, cap);
        if (!n) return;
        t->s = n;
        t->cap = cap;
    }
    memcpy(t->s + t->len, line, l);
    t->len += l;
    t->s[t->len++] = '\n';
    t->s[t->len] = 0;
}

static void collect(const char *line, void *arg) { text_add(arg, line); }

// The status file's text, or a fresh one
static char *read_status(void) {
    FILE *f = fopen(STATUS, "r");
    struct text t = { 0, 0, 0 };
    char line[1024];
    if (f) {
        while (fgets(line, sizeof line, f)) {
            line[strcspn(line, "\n")] = 0;
            text_add(&t, line);
        }
        fclose(f);
    }
    if (!t.s) text_add(&t, "checked 0");
    return t.s;
}

static void write_status(long long checked, const char *error, const char *plan, const char *apps) {
    mkdir("/var/lib/rpg", 0755);
    char tmp[64];
    snprintf(tmp, sizeof tmp, "%s.new", STATUS);
    FILE *f = fopen(tmp, "w");
    if (!f) return;
    fprintf(f, "checked %lld\nerror %s\n%s%s", checked, error ? error : "", plan ? plan : "", apps ? apps : "");
    if (last_upgrade) fprintf(f, "upgraded %lld %d\n", last_upgrade, last_upgrade_code);
    fclose(f);
    chmod(tmp, 0644);
    rename(tmp, STATUS);
}

// A field of the current status ("checked"), or 0
static long long status_number(const char *key) {
    char *s = read_status();
    long long v = 0;
    size_t kl = strlen(key);
    for (char *l = s; l && *l;) {
        char *nl = strchr(l, '\n');
        if (!strncmp(l, key, kl) && l[kl] == ' ') v = atoll(l + kl + 1);
        l = nl ? nl + 1 : 0;
    }
    free(s);
    return v;
}

struct stream {
    rx_handle_t ch;
    const char *what;   // for the log ("upgrade", "install")
};

static void send_text(rx_handle_t ch, const char *s);

// A line of rpg update for check() to keep, and to send if asked
struct check_out {
    struct text *t;
    rx_handle_t ch;
};

static void check_line(const char *line, void *arg) {
    struct check_out *c = arg;
    text_add(c->t, line);
    if (c->ch) {
        char msg[4200];
        snprintf(msg, sizeof msg, "out %s", line);
        send_text(c->ch, msg);
    }
}

// /etc/rpg/updates.conf's value for `key` (into v), or def
static void conf_get(const char *key, char *v, size_t cap, const char *def) {
    snprintf(v, cap, "%s", def);
    FILE *f = fopen("/etc/rpg/updates.conf", "r");
    if (!f) return;
    char line[256];
    while (fgets(line, sizeof line, f)) {
        if (line[0] == '#') continue;
        char *k = strtok(line, " \t\r\n"), *val = strtok(0, " \t\r\n");
        if (k && val && !strcmp(k, key)) snprintf(v, cap, "%s", val);
    }
    fclose(f);
}

// The permissions an installed app asks for (its manifest), ","-joined
// with "," at both ends (",network,files:documents,"; ",," for none)
static void installed_perms(const char *id, char *out, size_t cap) {
    char p[300], line[512];
    snprintf(out, cap, ",");
    snprintf(p, sizeof p, "/apps/%s/manifest", id);
    FILE *f = fopen(p, "r");
    if (!f) return;
    while (fgets(line, sizeof line, f)) {
        if (strncmp(line, "Permissions:", 12)) continue;
        for (char *w = strtok(line + 12, " \t\r\n"); w; w = strtok(0, " \t\r\n")) {
            size_t l = strlen(out);
            snprintf(out + l, cap - l, "%s,", w);
        }
    }
    fclose(f);
    if (!strcmp(out, ",")) snprintf(out, cap, ",,");
}

// The status's lines starting with `key`, the newest `keep` (history)
static void keep_lines(const char *key, int keep, struct text *t) {
    char *s = read_status();
    char *lines[64];
    int n = 0;
    size_t kl = strlen(key);
    for (char *l = s; l && *l;) {
        char *nl = strchr(l, '\n');
        if (nl) *nl = 0;
        if (!strncmp(l, key, kl) && l[kl] == ' ') {
            if (n == 64) {
                memmove(lines, lines + 1, sizeof lines[0] * 63);
                n--;
            }
            lines[n++] = l;
        }
        l = nl ? nl + 1 : 0;
    }
    for (int i = n > keep ? n - keep : 0; i < n; i++) text_add(t, lines[i]);
    free(s);
}

// A line of rpg's for the log only
static void log_line(const char *line, void *arg) {
    syslog(LOG_INFO, "%s: %s", (const char *)arg, line);
}

// Text a struct text holds, its lines added to another (no blank line)
static void text_append(struct text *to, struct text *from) {
    for (char *l = from->s; l && *l;) {
        char *nl = strchr(l, '\n');
        if (nl) *nl = 0;
        if (*l) text_add(to, l);
        l = nl ? nl + 1 : 0;
    }
}

// App updates (FoxDen step FD6): after the check, an app whose new version
// asks for no more than the installed one is upgraded at once (rpg install
// -y ID); one that asks for more waits for the user ("appwaits ID FROM TO
// PERMISSIONS"). /etc/rpg/updates.conf: install auto | ask (the default
// since 2026-12-03: none at once; the old `apps auto` line no longer
// counts). Lines for the status (appwaits, and appupdated SECONDS
// ID FROM TO: the newest 20) added to `out`. Under `busy`.
static void app_updates(struct text *out) {
    char mode[16];
    conf_get("install", mode, sizeof mode, "ask");
    struct text plan = { 0, 0, 0 }, done = { 0, 0, 0 };
    char *pv[] = { RPG, "plan", "upgrade", 0 };
    keep_lines("appupdated", 20, &done);
    if (run(pv, collect, &plan) != 0) {
        free(plan.s);
        text_append(out, &done);
        free(done.s);
        return;
    }
    char *argv[44] = { RPG, "install", "-y" };
    char froms[40][64], tos[40][64];
    int n = 3, k = 0;
    for (char *l = plan.s; l && *l;) {
        char *nl = strchr(l, '\n');
        if (nl) *nl = 0;
        // step upgrade NAME FROM TO app apps PERMISSIONS
        char line[600], *f[8], *save = 0;
        int nf = 0;
        snprintf(line, sizeof line, "%s", l);
        for (char *t = strtok_r(line, " ", &save); t && nf < 8; t = strtok_r(0, " ", &save)) f[nf++] = t;
        l = nl ? nl + 1 : 0;
        if (nf != 8 || strcmp(f[0], "step") || strcmp(f[1], "upgrade") || strcmp(f[5], "app") || (strcmp(f[6], "apps") && strcmp(f[6], "foxden"))) continue;
        char old[300], np[300];
        installed_perms(f[2], old, sizeof old);
        int more = 0;
        if (strcmp(f[7], "-")) {
            snprintf(np, sizeof np, "%s", f[7]);
            for (char *w = strtok_r(np, ",", &save); w; w = strtok_r(0, ",", &save)) {
                char key[80];
                snprintf(key, sizeof key, ",%s,", w);
                if (!strstr(old, key)) more = 1;
            }
        }
        if (more || strcmp(mode, "auto")) {
            if (more) {
                char w[700];
                snprintf(w, sizeof w, "appwaits %s %s %s %s", f[2], f[3], f[4], f[7]);
                text_add(out, w);
                syslog(LOG_INFO, "app update waits for the user: %s %s asks for more (%s)", f[2], f[4], f[7]);
            }
            continue;
        }
        if (n < 43 && k < 40) {
            argv[n++] = strdup(f[2]);
            snprintf(froms[k], sizeof froms[k], "%s", f[3]);
            snprintf(tos[k], sizeof tos[k], "%s", f[4]);
            k++;
        }
    }
    free(plan.s);
    if (k) {
        argv[n] = 0;
        int code = run(argv, log_line, "app update");
        for (int i = 0; i < k; i++) {
            if (code == 0) {
                char d[300];
                snprintf(d, sizeof d, "appupdated %lld %s %s %s", (long long)time(0), argv[3 + i], froms[i], tos[i]);
                text_add(&done, d);
                syslog(LOG_INFO, "app updated: %s %s -> %s", argv[3 + i], froms[i], tos[i]);
            }
            free(argv[3 + i]);
        }
        if (code) syslog(LOG_WARNING, "app updates failed (%d)", code);
    }
    text_append(out, &done);
    free(done.s);
}

// rpg update, then the plan: the new status. 0 if the check worked.
// ch: also send rpg update's lines there ("update")
static int check_to(rx_handle_t ch) {
    pthread_mutex_lock(&busy);
    struct text out = { 0, 0, 0 }, plan = { 0, 0, 0 };
    char *up[] = { RPG, "update", 0 };
    struct check_out co = { &out, ch };
    int r = run(up, check_line, &co);
    char err[300] = "";
    if (r != 0) {
        // the last line that says why
        const char *why = "rpg update failed";
        if (out.s) {
            char *last = 0;
            for (char *l = out.s; *l;) {
                char *nl = strchr(l, '\n');
                if (nl) *nl = 0;
                if (strstr(l, "REFUSED") || strstr(l, "rpg:") || strstr(l, "error")) last = l;
                if (!nl) break;
                l = nl + 1;
            }
            if (last) why = last;
        }
        snprintf(err, sizeof err, "%s", why);
    }
    // Apps first (some are upgraded now), then the plan of what is left;
    // the plan even after a failed source: the lists of the others are there
    struct text apps = { 0, 0, 0 };
    app_updates(&apps);
    char *pl[] = { RPG, "upgrade", "--plan", 0 };
    int rp = run(pl, collect, &plan);
    if (rp != 0 && !err[0]) snprintf(err, sizeof err, "%s", plan.s ? plan.s : "rpg upgrade --plan failed");
    err[strcspn(err, "\n")] = 0;
    write_status((long long)time(0), err, rp == 0 ? plan.s : "", apps.s);
    free(apps.s);
    int n = 0;
    for (char *l = plan.s; rp == 0 && l && *l; l = strchr(l, '\n') ? strchr(l, '\n') + 1 : 0)
        if (!strncmp(l, "step ", 5)) n++;
    if (err[0]) syslog(LOG_WARNING, "checked for updates: %s", err);
    else syslog(LOG_INFO, "checked for updates: %d package%s to upgrade", n, n == 1 ? "" : "s");
    free(out.s);
    free(plan.s);
    pthread_mutex_unlock(&busy);
    return err[0] ? -1 : 0;
}

static int check(void) { return check_to(0); }

// install auto: after a check that found something, rpg upgrade -y (the
// system, its drivers, apps) by itself; then a check for what is left
static void auto_install(void) {
    char mode[16];
    conf_get("install", mode, sizeof mode, "ask");
    if (strcmp(mode, "auto")) return;
    char *s = read_status();
    int n = 0;
    for (char *l = s; l && *l; l = strchr(l, '\n') ? strchr(l, '\n') + 1 : 0)
        if (!strncmp(l, "step ", 5)) n++;
    free(s);
    if (!n) return;
    pthread_mutex_lock(&busy);
    char *argv[] = { RPG, "upgrade", "-y", 0 };
    int code = run(argv, log_line, "automatic upgrade");
    last_upgrade = (long long)time(0);
    last_upgrade_code = code;
    pthread_mutex_unlock(&busy);
    syslog(code ? LOG_WARNING : LOG_INFO, "installed %d update%s by itself (install auto): %d", n, n == 1 ? "" : "s", code);
    check();
}

// The network is up: a name server to ask (netd writes /etc/resolv.conf
// once DHCP or the user's settings give one)
static int network_up(void) {
    FILE *f = fopen("/etc/resolv.conf", "r");
    if (!f) return 0;
    char line[256];
    int up = 0;
    while (!up && fgets(line, sizeof line, f)) up = !strncmp(line, "nameserver", 10);
    fclose(f);
    return up;
}

static void send_text(rx_handle_t ch, const char *s) {
    size_t l = strlen(s);
    if (l > 60000) l = 60000;
    rx_channel_write(ch, 0, s, (uint32_t)l, 0, 0);
}

static void stream_line(const char *line, void *arg) {
    struct stream *st = arg;
    char msg[4200];
    snprintf(msg, sizeof msg, "out %s", line);
    send_text(st->ch, msg);
    syslog(LOG_INFO, "%s: %s", st->what, line);
}

static int in_sudo(const char *name, gid_t base) {
    struct group *g = getgrnam("sudo");
    if (!g) return 0;
    gid_t list[64];
    int n = 64;
    if (getgrouplist(name, base, list, &n) < 0) n = 64;
    for (int i = 0; i < n; i++)
        if (list[i] == g->gr_gid) return 1;
    return 0;
}

// Is an administrator's say given? The sender is root, or `auth` (the
// request's second line, or 0) authenticates one: the sender's own
// password when they are in group sudo, "as NAME PASSWORD" anyone's who
// is. 1 yes; 0 no (why: "" when nothing was given, so ask for it)
static int admin_ok(const rx_sender_t *who, char *auth, char *why, size_t cap) {
    why[0] = 0;
    if (who->euid == 0) return 1;
    if (!auth || !*auth) return 0;
    // getpwuid and getpwnam share one buffer: the sender's name copied
    struct passwd *p = getpwuid(who->uid);
    char me[64] = "";
    if (p) snprintf(me, sizeof me, "%s", p->pw_name);
    char name[64];
    const char *pw;
    if (!strncmp(auth, "as ", 3)) {
        char *n = auth + 3, *sp = strchr(n, ' ');
        if (!sp) {
            snprintf(why, cap, "as NAME PASSWORD");
            return 0;
        }
        snprintf(name, sizeof name, "%.*s", (int)(sp - n), n);
        pw = sp + 1;
    } else {
        if (!me[0]) {
            snprintf(why, cap, "unknown user %u", who->uid);
            return 0;
        }
        snprintf(name, sizeof name, "%s", me);
        pw = auth;
    }
    struct passwd *a = getpwnam(name);
    int sender_admin = me[0] && !strcmp(name, me);
    struct group *g = getgrnam("sudo");
    int admin = a && (sender_admin ? (g && rx_sender_in_group(who, g->gr_gid)) : in_sudo(name, a->pw_gid));
    if (!admin) {
        snprintf(why, cap, "%s is not an administrator (group sudo)", name);
        return 0;
    }
    pthread_mutex_lock(&udb_lock);
    int ok = udb_check(name, pw);
    pthread_mutex_unlock(&udb_lock);
    if (!ok) {
        sleep(2);
        snprintf(why, cap, "wrong password for %s", name);
        return 0;
    }
    snprintf(why, cap, "%s", name);   // who said yes, for the log
    return 1;
}

// "key value" (a line of a conf file): 0, or -1
static int sscanf_kv(const char *line, char *k, size_t kc, char *v, size_t vc) {
    while (*line == ' ' || *line == '\t') line++;
    size_t a = strcspn(line, " \t\r\n");
    if (!a || a >= kc) return -1;
    memcpy(k, line, a);
    k[a] = 0;
    line += a;
    while (*line == ' ' || *line == '\t') line++;
    size_t b = strcspn(line, " \t\r\n#");
    if (b >= vc) return -1;
    memcpy(v, line, b);
    v[b] = 0;
    return 0;
}

// A user's package file, copied into /var/cache/rpg/incoming (root's)
// when it is a plain file that is theirs or that anyone may read; the
// copy's path in out. 0, or -1 (why)
static int copy_users_file(const rx_sender_t *who, const char *path, char *out, size_t cap, char *why, size_t wcap) {
    // Opened first, then looked at: what is checked is what is read
    int in = open(path, O_RDONLY | O_NOFOLLOW);
    struct stat st;
    if (in < 0 || fstat(in, &st) < 0 || !S_ISREG(st.st_mode)) {
        snprintf(why, wcap, "%s: not a file", path);
        if (in >= 0) close(in);
        return -1;
    }
    if (st.st_uid != who->uid && !(st.st_mode & 0004)) {
        snprintf(why, wcap, "%s: not yours, and not readable by everyone", path);
        close(in);
        return -1;
    }
    if (st.st_size > 512L * 1024 * 1024) {
        snprintf(why, wcap, "%s: larger than 512 MiB", path);
        close(in);
        return -1;
    }
    mkdir("/var/cache/rpg", 0755);
    mkdir("/var/cache/rpg/incoming", 0700);
    static unsigned seq;
    const char *base = strrchr(path, '/') + 1;
    snprintf(out, cap, "/var/cache/rpg/incoming/%u-%u-%s", (unsigned)getpid(), __atomic_add_fetch(&seq, 1, __ATOMIC_SEQ_CST), base);
    int o = open(out, O_WRONLY | O_CREAT | O_EXCL, 0600);
    if (o < 0) {
        snprintf(why, wcap, "%s: %s", out, strerror(errno));
        close(in);
        return -1;
    }
    char buf[65536];
    ssize_t r;
    int bad = 0;
    while ((r = read(in, buf, sizeof buf)) > 0) {
        if (write(o, buf, (size_t)r) != r) {
            bad = 1;
            break;
        }
    }
    if (r < 0) bad = 1;
    close(in);
    if (close(o) < 0) bad = 1;
    if (bad) {
        unlink(out);
        snprintf(why, wcap, "%s: could not be copied", path);
        return -1;
    }
    return 0;
}

// The request's arguments as rpg's: names (lower-case letters, digits,
// + - .), absolute paths of package files (install), --purge (remove).
// Count, or -1 (why says what is wrong)
static int parse_args(const char *verb, char *line, char **argv, int max, int *files, char *why, size_t cap) {
    int n = 0;
    *files = 0;
    for (char *w = strtok(line, " "); w; w = strtok(0, " ")) {
        if (n == max) {
            snprintf(why, cap, "too many at once");
            return -1;
        }
        if (!strcmp(verb, "remove") && !strcmp(w, "--purge")) {
            argv[n++] = w;
            continue;
        }
        if (!strcmp(verb, "install") && w[0] == '/') {
            size_t l = strlen(w);
            if (l < 5 || strcmp(w + l - 4, ".rpg") || strstr(w, "/../")) {
                snprintf(why, cap, "%s: a package file is an absolute path ending in .rpg", w);
                return -1;
            }
            (*files)++;
            argv[n++] = w;
            continue;
        }
        for (char *c = w; *c; c++) {
            if (!((*c >= 'a' && *c <= 'z') || (*c >= '0' && *c <= '9') || *c == '+' || *c == '-' || *c == '.') || w[0] == '-') {
                snprintf(why, cap, "%s: not a package name", w);
                return -1;
            }
        }
        argv[n++] = w;
    }
    if (n == 0 || (n == 1 && !strcmp(argv[0], "--purge"))) {
        snprintf(why, cap, "%s what?", verb);
        return -1;
    }
    return n;
}

// /etc/rpg/install.conf: outside anyone (1) or admin (0, the default)
static int outside_anyone(void) {
    FILE *f = fopen("/etc/rpg/install.conf", "r");
    char line[200];
    int r = 0;
    if (!f) return 0;
    while (fgets(line, sizeof line, f)) {
        char k[40], v[40];
        if (line[0] == '#' || sscanf_kv(line, k, sizeof k, v, sizeof v) < 0) continue;
        if (!strcmp(k, "outside")) r = !strcmp(v, "anyone");
    }
    fclose(f);
    return r;
}

// From rpg plan's lines: why an administrator is needed ("" if not)
static void needs_admin(const char *plan, int purge, char *why, size_t cap) {
    int anyone = outside_anyone();
    why[0] = 0;
    int sys = 0;
    char first_sys[80] = "";
    for (const char *l = plan; l && *l;) {
        const char *nl = strchr(l, '\n');
        char line[512];
        snprintf(line, sizeof line, "%.*s", (int)(nl ? (size_t)(nl - l) : strlen(l)), l);
        l = nl ? nl + 1 : 0;
        // step OP NAME FROM TO KIND ORIGIN PERMISSIONS
        char *f[8], *save = 0;
        int nf = 0;
        for (char *t = strtok_r(line, " ", &save); t && nf < 8; t = strtok_r(0, " ", &save)) f[nf++] = t;
        if (nf != 8 || strcmp(f[0], "step")) continue;
        const char *name = f[2], *kind = f[5], *origin = f[6], *perms = f[7];
        // Apps, web apps and mods (0.2.62: mods, data only; web apps,
        // which have no program, were counted as system packages here)
        if (strcmp(kind, "app") && strcmp(kind, "webapp") && strcmp(kind, "mod")) {
            if (!sys++) snprintf(first_sys, sizeof first_sys, "%s", name);
            continue;
        }
        if (!strcmp(origin, "file") && !anyone && !why[0]) snprintf(why, cap, "%s is a package file (not from FoxDen or an app source)", name);
        if (!strcmp(origin, "system") && !why[0]) snprintf(why, cap, "%s comes from a system source", name);
        char p[260];
        snprintf(p, sizeof p, ",%s,", perms);
        // What an app may do matters when it comes, not when it goes
        int removal = !strcmp(f[1], "remove");
        if (!removal && strstr(p, ",files:home,") && !why[0]) snprintf(why, cap, "%s asks for files:home (the whole home folder)", name);
        if (!removal && strstr(p, ",system,") && !why[0]) snprintf(why, cap, "%s asks for system (no sandbox)", name);
    }
    if (sys && !why[0]) {
        if (sys == 1) snprintf(why, cap, "%s is a system package", first_sys);
        else snprintf(why, cap, "%d system packages (%s, ...)", sys, first_sys);
    }
    if (purge && !why[0]) snprintf(why, cap, "--purge removes every user's data for it");
}

static void send_done(rx_handle_t ch, int code) {
    char msg[32];
    snprintf(msg, sizeof msg, "done %d", code);
    send_text(ch, msg);
}

static void deny(rx_handle_t ch, const char *verb, const char *why) {
    char msg[400];
    snprintf(msg, sizeof msg, "denied %s", why);
    send_text(ch, msg);
    syslog(LOG_WARNING, "%s refused: %s", verb, why);
}

// install, remove, upgrade: rpg plan, the decision, then rpg
static void change(rx_handle_t ch, const rx_sender_t *who, const char *verb, char *args, char *auth) {
    char why[300], who_ok[300];
    char *argv[48];
    int files = 0, n = 0;
    struct passwd *p = getpwuid(who->uid);
    char me[64];
    snprintf(me, sizeof me, "%s", p ? p->pw_name : "?");   // (getpwnam reuses the buffer)
    if (strcmp(verb, "upgrade")) {
        n = parse_args(verb, args ? args : (char *)"", argv, 40, &files, why, sizeof why);
        if (n < 0) {
            deny(ch, verb, why);
            return;
        }
    }
    int purge = 0;
    for (int i = 0; i < n; i++) purge |= !strcmp(argv[i], "--purge");
    int admin = admin_ok(who, auth, who_ok, sizeof who_ok);
    if (auth) memset(auth, 0, strlen(auth));
    if (!admin && who_ok[0]) {
        // A password that was wrong, or someone who is not an administrator
        char msg[400];
        snprintf(msg, sizeof msg, "%s %s", strstr(who_ok, "wrong password") ? "auth" : "denied", who_ok);
        send_text(ch, msg);
        syslog(LOG_WARNING, "%s asked by %s: %s", verb, me, who_ok);
        return;
    }
    // Package files only with an administrator's say, before rpg reads
    // them, unless anyone may install apps from outside FoxDen (then the
    // plan decides, from a copy of the file: step FD7c)
    if (files && !admin && !outside_anyone()) {
        send_text(ch, "auth installing a package file (not from FoxDen)");
        return;
    }
    char copies[40][200];
    int ncopies = 0;
    if (files && !admin) {
        for (int i = 0; i < n; i++) {
            if (argv[i][0] != '/') continue;
            if (copy_users_file(who, argv[i], copies[ncopies], sizeof copies[0], why, sizeof why) < 0) {
                for (int j = 0; j < ncopies; j++) unlink(copies[j]);
                deny(ch, verb, why);
                return;
            }
            argv[i] = copies[ncopies++];
        }
    }
    pthread_mutex_lock(&busy);
    // What would change
    char *pv[52];
    int k = 0;
    pv[k++] = RPG;
    pv[k++] = "plan";
    pv[k++] = (char *)verb;
    for (int i = 0; i < n; i++) pv[k++] = argv[i];
    pv[k] = 0;
    struct text plan = { 0, 0, 0 };
    int r = run(pv, collect, &plan);
    if (r != 0) {
        // Why it cannot be done (no source has it, not installed...)
        for (char *l = plan.s; l && *l;) {
            char *nl = strchr(l, '\n');
            if (nl) *nl = 0;
            char msg[4200];
            snprintf(msg, sizeof msg, "out %s", l);
            send_text(ch, msg);
            l = nl ? nl + 1 : 0;
        }
        free(plan.s);
        pthread_mutex_unlock(&busy);
        for (int j = 0; j < ncopies; j++) unlink(copies[j]);
        send_done(ch, r);
        return;
    }
    needs_admin(plan.s, purge, why, sizeof why);
    free(plan.s);
    if (why[0] && !admin) {
        pthread_mutex_unlock(&busy);
        for (int j = 0; j < ncopies; j++) unlink(copies[j]);
        char msg[400];
        snprintf(msg, sizeof msg, "auth %s", why);
        send_text(ch, msg);
        syslog(LOG_INFO, "%s asked by %s: needs an administrator: %s", verb, me, why);
        return;
    }
    syslog(LOG_INFO, "%s asked by %s%s%s", verb, me, admin && who->euid ? ", allowed by " : "", admin && who->euid ? who_ok : "");
    // Now the change itself
    k = 0;
    pv[k++] = RPG;
    pv[k++] = (char *)verb;
    if (strcmp(verb, "remove")) pv[k++] = "-y";
    for (int i = 0; i < n; i++) pv[k++] = argv[i];
    pv[k] = 0;
    struct stream st = { ch, verb };
    int code = run(pv, stream_line, &st);
    if (!strcmp(verb, "upgrade")) {
        last_upgrade = (long long)time(0);
        last_upgrade_code = code;
    }
    pthread_mutex_unlock(&busy);
    for (int j = 0; j < ncopies; j++) unlink(copies[j]);
    check();   // what is left to upgrade
    send_done(ch, code);
}

// KEY VALUE into /etc/rpg/updates.conf (the line replaced, or added);
// 0 when written
static int set_updates_conf(const char *key, const char *value) {
    struct text t = { 0, 0, 0 };
    FILE *f = fopen("/etc/rpg/updates.conf", "r");
    int found = 0;
    size_t kl = strlen(key);
    if (f) {
        char line[512];
        while (fgets(line, sizeof line, f)) {
            line[strcspn(line, "\n")] = 0;
            if (!strncmp(line, key, kl) && (line[kl] == ' ' || line[kl] == '\t')) {
                if (found) continue;
                snprintf(line, sizeof line, "%s %s", key, value);
                found = 1;
            }
            text_add(&t, line);
        }
        fclose(f);
    }
    if (!found) {
        char line[128];
        snprintf(line, sizeof line, "%s %s", key, value);
        text_add(&t, line);
    }
    FILE *o = fopen("/etc/rpg/updates.conf.new", "w");
    if (!o) {
        free(t.s);
        return -1;
    }
    fputs(t.s ? t.s : "", o);
    fclose(o);
    free(t.s);
    chmod("/etc/rpg/updates.conf.new", 0644);
    return rename("/etc/rpg/updates.conf.new", "/etc/rpg/updates.conf");
}

// The update channel (2026-12-05, docs/RELEASES.md "Channels"): the suite
// of each Rustica source in /etc/rpg/sources.list (not the apps' lines)
// set to the stable suite (builds the project has tried) or testing (every
// new build); 0 when written, 1 when there was no such source. The stable
// suite is blackfox (2026-12-20; redfox before, which the project still
// publishes for systems older than 0.2.56): a line on redfox, blackfox or
// testing counts as a channel's, and stable writes blackfox. The driver
// packages' line (sources.list.d/drivers.list, FoxLabs AI9) moves with it.

// One sources file's channel lines rewritten: how many (-1: not written)
static int channel_file(const char *path, const char *suite) {
    struct text t = { 0, 0, 0 };
    FILE *f = fopen(path, "r");
    if (!f) return 0;
    int changed = 0;
    char line[1024];
    while (fgets(line, sizeof line, f)) {
        line[strcspn(line, "\n")] = 0;
        char url[600], st[64];
        int n = 0;
        if (line[0] != '#' && sscanf(line, "%599s %63s %n", url, st, &n) == 2 && strcmp(url, "apps") &&
            (!strcmp(st, "redfox") || !strcmp(st, "blackfox") || !strcmp(st, "testing"))) {
            char out[1024];
            snprintf(out, sizeof out, "%s  %s  %s", url, suite, line + n);
            text_add(&t, out);
            changed++;
            continue;
        }
        text_add(&t, line);
    }
    fclose(f);
    if (!changed) {
        free(t.s);
        return 0;
    }
    char tmp[300];
    snprintf(tmp, sizeof tmp, "%s.new", path);
    FILE *o = fopen(tmp, "w");
    if (!o) {
        free(t.s);
        return -1;
    }
    fputs(t.s ? t.s : "", o);
    fclose(o);
    free(t.s);
    chmod(tmp, 0644);
    if (rename(tmp, path)) return -1;
    return changed;
}

static int set_channel(const char *channel) {
    const char *suite = !strcmp(channel, "testing") ? "testing" : "blackfox";
    int n = channel_file("/etc/rpg/sources.list", suite);
    if (n < 0) return -1;
    if (n == 0) return 1;
    // The driver packages' repository (FoxLabs AI9): the same channel
    if (channel_file("/etc/rpg/sources.list.d/drivers.list", suite) < 0) return -1;
    return set_updates_conf("channel", channel);
}

// config outside admin|anyone: an administrator's (rpg config); config
// check auto|never and config install ask|auto (2026-12-03, Settings >
// Updates): an administrator's too, written to /etc/rpg/updates.conf
static void config(rx_handle_t ch, const rx_sender_t *who, char *args, char *auth) {
    char who_ok[300];
    int updates = !strcmp(args, "check auto") || !strcmp(args, "check never") || !strcmp(args, "install ask") ||
                  !strcmp(args, "install auto") || !strcmp(args, "channel stable") || !strcmp(args, "channel testing");
    if (!updates && strcmp(args, "outside admin") && strcmp(args, "outside anyone")) {
        deny(ch, "config", "config outside admin|anyone, check auto|never, install ask|auto or channel stable|testing");
        return;
    }
    int admin = admin_ok(who, auth, who_ok, sizeof who_ok);
    if (auth) memset(auth, 0, strlen(auth));
    if (!admin) {
        char msg[400];
        if (who_ok[0] && !strstr(who_ok, "wrong password")) {
            snprintf(msg, sizeof msg, "denied %s", who_ok);
        } else {
            snprintf(msg, sizeof msg, "auth %s", who_ok[0] ? who_ok : updates ? "changing how updates are checked and installed" : "changing who may install apps from outside FoxDen");
        }
        send_text(ch, msg);
        return;
    }
    char *v = strchr(args, ' ') + 1;
    if (updates) {
        char key[16];
        snprintf(key, sizeof key, "%.*s", (int)(v - 1 - args), args);
        int r = !strcmp(key, "channel") ? set_channel(v) : set_updates_conf(key, v);
        syslog(LOG_INFO, "updates: %s %s, by %s", key, v, who->euid == 0 ? "root" : who_ok);
        if (r == 0 && !strcmp(key, "channel")) {
            send_text(ch, !strcmp(v, "testing") ? "out test builds on: updates now come from the testing channel"
                                                 : "out test builds off: updates come from the stable channel");
            check();   // what the channel offers
        } else if (r == 0) {
            send_text(ch, "out /etc/rpg/updates.conf changed");
        } else if (r == 1) {
            send_text(ch, "out no Rustica source in /etc/rpg/sources.list to change");
        }
        send_done(ch, r == 0 ? 0 : 1);
        return;
    }
    char *argv[] = { RPG, "config", "outside", v, 0 };
    struct stream st = { ch, "config" };
    pthread_mutex_lock(&busy);
    int code = run(argv, stream_line, &st);
    pthread_mutex_unlock(&busy);
    syslog(LOG_INFO, "outside %s (installing apps from outside FoxDen), by %s", v, who->euid == 0 ? "root" : who_ok);
    send_done(ch, code);
}

// service ACTION NAME (FoxDen step FD8): an administrator's; rpg (as
// root) checks NAME is an installed server package and does it
static void service(rx_handle_t ch, const rx_sender_t *who, char *args, char *auth) {
    char who_ok[300], action[24] = "", name[100] = "";
    if (sscanf(args, "%23s %99s", action, name) != 2 || strchr(name, '/') ||
        (strcmp(action, "start") && strcmp(action, "stop") && strcmp(action, "restart") && strcmp(action, "open-ports") &&
         strcmp(action, "close-ports"))) {
        deny(ch, "service", "service start|stop|restart|open-ports|close-ports NAME");
        return;
    }
    int admin = admin_ok(who, auth, who_ok, sizeof who_ok);
    if (auth) memset(auth, 0, strlen(auth));
    if (!admin) {
        char msg[400];
        if (who_ok[0] && !strstr(who_ok, "wrong password")) snprintf(msg, sizeof msg, "denied %s", who_ok);
        else snprintf(msg, sizeof msg, "auth %s", who_ok[0] ? who_ok : !strncmp(action, "open", 4) || !strncmp(action, "close", 5)
                                                                          ? "changing the firewall" : "starting and stopping services");
        send_text(ch, msg);
        return;
    }
    char *argv[] = { RPG, "service", action, name, 0 };
    struct stream st = { ch, "service" };
    pthread_mutex_lock(&busy);
    int code = run(argv, stream_line, &st);
    pthread_mutex_unlock(&busy);
    syslog(LOG_INFO, "service %s %s, by %s", action, name, who->euid == 0 ? "root" : who_ok);
    send_done(ch, code);
}

// rollback NAME (FoxLabs AI9): an administrator's; rpg (as root) checks
// NAME is an installed driver package with an earlier version kept
static void rollback(rx_handle_t ch, const rx_sender_t *who, char *args, char *auth) {
    char who_ok[300], name[100] = "";
    if (sscanf(args, "%99s", name) != 1 || strchr(name, '/') || name[0] == '-') {
        deny(ch, "rollback", "rollback NAME");
        return;
    }
    int admin = admin_ok(who, auth, who_ok, sizeof who_ok);
    if (auth) memset(auth, 0, strlen(auth));
    if (!admin) {
        char msg[400];
        if (who_ok[0] && !strstr(who_ok, "wrong password")) snprintf(msg, sizeof msg, "denied %s", who_ok);
        else snprintf(msg, sizeof msg, "auth %s", who_ok[0] ? who_ok : "rolling back a driver");
        send_text(ch, msg);
        return;
    }
    char *argv[] = { RPG, "rollback", name, 0 };
    struct stream st = { ch, "rollback" };
    pthread_mutex_lock(&busy);
    int code = run(argv, stream_line, &st);
    pthread_mutex_unlock(&busy);
    syslog(code ? LOG_WARNING : LOG_INFO, "rollback %s, by %s: %d", name, who->euid == 0 ? "root" : who_ok, code);
    send_done(ch, code);
}

struct client {
    rx_handle_t ch;
};

static void *serve(void *arg) {
    struct client *cl = arg;
    rx_handle_t ch = cl->ch;
    free(cl);
    char msg[4097];
    for (;;) {
        uint32_t nb = 0, nh = 0;
        rx_handle_t hs[1];
        rx_sender_t who;
        rx_status_t s = rx_channel_read_creds(ch, msg, hs, sizeof msg - 1, 1, &nb, &nh, &who);
        if (s == RX_ERR_SHOULD_WAIT) {
            uint32_t pend = 0;
            rx_object_wait_one(ch, RX_CHANNEL_READABLE | RX_PEER_CLOSED, RX_TIME_INFINITE, &pend);
            if (!(pend & RX_CHANNEL_READABLE)) break;
            continue;
        }
        if (s != RX_OK) break;
        for (uint32_t i = 0; i < nh; i++) rx_handle_close(hs[i]);
        msg[nb] = 0;
        char *nl = strchr(msg, '\n');
        char *rest = 0;
        if (nl) {
            *nl = 0;
            rest = nl + 1;
        }
        if (!strcmp(msg, "status")) {
            char *t = read_status();
            send_text(ch, t);
            free(t);
        } else if (!strcmp(msg, "check")) {
            check();
            char *t = read_status();
            send_text(ch, t);
            free(t);
        } else if (!strcmp(msg, "update")) {
            int r = check_to(ch);
            send_done(ch, r == 0 ? 0 : 1);
        } else if (!strcmp(msg, "upgrade")) {
            change(ch, &who, "upgrade", 0, rest);
        } else if (!strncmp(msg, "config ", 7)) {
            config(ch, &who, msg + 7, rest);
        } else if (!strncmp(msg, "service ", 8)) {
            service(ch, &who, msg + 8, rest);
        } else if (!strncmp(msg, "rollback ", 9)) {
            rollback(ch, &who, msg + 9, rest);
        } else if (!strncmp(msg, "install ", 8) || !strncmp(msg, "remove ", 7)) {
            char *sp = strchr(msg, ' ');
            *sp = 0;
            change(ch, &who, msg, sp + 1, rest);
        } else {
            send_text(ch, "error status, check, update, install, remove, upgrade, config, service or rollback");
        }
        memset(msg, 0, sizeof msg);
    }
    rx_handle_close(ch);
    return 0;
}

// The newest change to the sources and keys (seconds)
static long long sources_changed(void) {
    const char *paths[] = { "/etc/rpg/sources.list", "/etc/rpg/sources.list.d", "/etc/rpg/keys" };
    long long t = 0;
    for (size_t i = 0; i < sizeof paths / sizeof paths[0]; i++) {
        struct stat st;
        if (stat(paths[i], &st) == 0 && (long long)st.st_mtime > t) t = (long long)st.st_mtime;
    }
    return t;
}

static int last_failed(void) {
    char *s = read_status();
    int failed = 0;
    for (char *l = s; l && *l;) {
        char *nl = strchr(l, '\n');
        if (!strncmp(l, "error ", 6) && l[6] && l[6] != '\n') failed = 1;
        l = nl ? nl + 1 : 0;
    }
    free(s);
    return failed;
}

// ---- the apps that come with the system (step FD6b) ----

#define PRE_SRC "/usr/share/rpg/apps"
#define PRE_LIST "/var/lib/rpg/preinstalled"
#define PRE_WORK "/var/cache/rpg/preinstall"

static int pre_listed(const char *id) {
    FILE *f = fopen(PRE_LIST, "r");
    char line[256];
    int found = 0;
    if (!f) return 0;
    while (!found && fgets(line, sizeof line, f)) {
        line[strcspn(line, "\r\n")] = 0;
        found = !strcmp(line, id);
    }
    fclose(f);
    return found;
}

static void pre_note(const char *id) {
    FILE *f = fopen(PRE_LIST, "a");
    if (!f) return;
    fprintf(f, "%s\n", id);
    fclose(f);
}

static void mkdir_p(const char *path) {
    char p[512];
    snprintf(p, sizeof p, "%s", path);
    for (char *c = p + 1; *c; c++) {
        if (*c != '/') continue;
        *c = 0;
        mkdir(p, 0755);
        *c = '/';
    }
    mkdir(p, 0755);
}

// The manifest's Exec program (relative to the folder), or 0
static const char *pre_exec(const char *dir, char *out, size_t cap) {
    char p[600], line[600];
    snprintf(p, sizeof p, "%s/manifest", dir);
    FILE *f = fopen(p, "r");
    const char *r = 0;
    if (!f) return 0;
    while (!r && fgets(line, sizeof line, f)) {
        if (strncmp(line, "Exec:", 5)) continue;
        char *v = line + 5;
        while (*v == ' ' || *v == '\t') v++;
        v[strcspn(v, " \t\r\n")] = 0;
        if (*v && *v != '/' && !strstr(v, "..")) {
            snprintf(out, cap, "%s", v);
            r = out;
        }
    }
    fclose(f);
    return r;
}

static void preinstall_one(const char *id) {
    char src[400], work[400], pkg[450], exec[300], prog[700];
    snprintf(src, sizeof src, PRE_SRC "/%s", id);
    snprintf(work, sizeof work, PRE_WORK "/%s", id);
    snprintf(pkg, sizeof pkg, PRE_WORK "/%s.rpg", id);
    char *rm[] = { "/bin/rm", "-rf", work, pkg, 0 };
    run(rm, 0, 0);
    mkdir_p(PRE_WORK);
    // A copy: the boot image's files are read only, its programs too (0444)
    char *cp[] = { "/bin/cp", "-r", src, work, 0 };
    char *build[] = { RPG, "build", work, "-o", pkg, 0 };
    char *inst[] = { RPG, "install", "-y", "--preinstalled", pkg, 0 };
    struct text out = { 0 };
    int code = -1;
    const char *why = "copying it";
    char wa[460];
    struct stat wst;
    snprintf(wa, sizeof wa, "%s/webapp", work);
    int copied = run(cp, 0, 0) == 0;
    if (copied && stat(wa, &wst) == 0) {
        // A web app (docs/WEBAPPS.md): no program; rpg build writes its
        // manifest from its webapp file
        why = "rpg build";
        if (run(build, collect, &out) == 0) {
            why = "rpg install";
            code = run(inst, collect, &out);
        }
    } else if (copied) {
        why = "no Exec in its manifest";
        if (pre_exec(work, exec, sizeof exec)) {
            snprintf(prog, sizeof prog, "%s/%s", work, exec);
            // A large program comes gzipped (EXEC.gz: the boot image's
            // room on the EFI partition)
            struct stat st;
            char gz[720];
            snprintf(gz, sizeof gz, "%s.gz", prog);
            if (stat(prog, &st) != 0 && stat(gz, &st) == 0) {
                why = "unpacking its program";
                chmod(gz, 0644);
                char *gunzip[] = { "/bin/gunzip", "-f", gz, 0 };
                if (run(gunzip, collect, &out) != 0) goto done;
            }
            chmod(prog, 0755);
            why = "rpg build";
            if (run(build, collect, &out) == 0) {
                why = "rpg install";
                code = run(inst, collect, &out);
            }
        }
    }
done:
    if (code == 0) {
        pre_note(id);
        syslog(LOG_INFO, "installed %s, which comes with the system", id);
    } else {
        syslog(LOG_WARNING, "could not install %s, which comes with the system (%s): %s", id, why, out.s ? out.s : "");
    }
    free(out.s);
    run(rm, 0, 0);
}

// While the apps that come with the system are set up (at every start of
// a live session: a big program, such as the browser, takes a few hundred
// MiB for a while), this file says so; the installer waits for it to go
// before running rpg itself, so the two do not need the memory at once
// (2026-12-18). /run starts empty at every start.
#define PRE_MARK "/run/rpg-preinstall"

static void preinstall(void) {
    DIR *d = opendir(PRE_SRC);
    if (!d) return;
    struct dirent *e;
    int marked = 0;
    pthread_mutex_lock(&busy);
    while ((e = readdir(d))) {
        const char *id = e->d_name;
        if (id[0] == '.' || pre_listed(id)) continue;
        char m[400];
        struct stat st;
        snprintf(m, sizeof m, "/apps/%s/manifest", id);
        if (stat(m, &st) == 0) {   // installed already (a package file, a source)
            pre_note(id);
            continue;
        }
        if (!marked) {
            FILE *m = fopen(PRE_MARK, "w");
            if (m) {
                fprintf(m, "%d\n", (int)getpid());
                fclose(m);
            }
            marked = 1;
        }
        preinstall_one(id);
    }
    if (marked) unlink(PRE_MARK);
    pthread_mutex_unlock(&busy);
    closedir(d);
}

// The checks by themselves (after the apps that come with the system):
// once the network is up after a start, then daily
static void *daily(void *arg) {
    (void)arg;
    preinstall();
    char mode[32] = "auto";
    int delay = 20;
    FILE *f = fopen("/etc/rpg/updates.conf", "r");
    if (f) {
        char line[256];
        while (fgets(line, sizeof line, f)) {
            if (line[0] == '#') continue;
            char *k = strtok(line, " \t\r\n"), *v = strtok(0, " \t\r\n");
            if (!k || !v) continue;
            if (!strcmp(k, "check")) snprintf(mode, sizeof mode, "%s", v);
            else if (!strcmp(k, "delay")) delay = atoi(v);
        }
        fclose(f);
    }
    if (strcmp(mode, "auto") && strcmp(mode, "daily")) {
        syslog(LOG_INFO, "no checks by itself (/etc/rpg/updates.conf: check %s)", mode);
        return 0;
    }
    sleep((unsigned)(delay > 0 ? delay : 0));
    // This start's first check: as soon as the network is up, every minute
    // until one works (2026-12-03: a check before the network was up
    // failed and the next came an hour later)
    int this_boot = 0;
    long long tried = 0;
    for (;;) {
        long long last = status_number("checked"), now = (long long)time(0);
        int due = 0;
        if (!this_boot) {
            if (network_up() && now - tried >= 60) due = 1;
        } else if (now - last >= 24 * 3600 || last > now || sources_changed() >= last || (last_failed() && now - last >= 3600)) {
            due = 1;
        }
        if (due) {
            tried = now;
            if (check() == 0) {
                if (!this_boot) syslog(LOG_INFO, "the network is up: checked for updates");
                this_boot = 1;
                auto_install();
            }
        }
        sleep(this_boot ? 60 : 10);
    }
}

int main(void) {
    rx_malloc_commit(1); // a system service: memory committed when mapped (step F1)
    if (geteuid() != 0) {
        fprintf(stderr, "packagesd: must run as root (init starts it)\n");
        return 1;
    }
    openlog("packagesd", 0, LOG_DAEMON);
    rx_handle_t mine, theirs;
    if (rx_channel_create(0, &mine, &theirs) != RX_OK || rx_service_publish("/svc/packages", theirs) < 0) {
        fprintf(stderr, "packagesd: cannot publish /svc/packages\n");
        return 1;
    }
    pthread_t th;
    if (pthread_create(&th, 0, daily, 0) == 0) pthread_detach(th);
    for (;;) {
        rx_svc_connect_t m;
        rx_handle_t h = 0;
        uint32_t nb = 0, nh = 0;
        rx_status_t s = rx_channel_read(mine, 0, &m, &h, sizeof m, 1, &nb, &nh);
        if (s == RX_ERR_SHOULD_WAIT) {
            rx_object_wait_one(mine, RX_CHANNEL_READABLE | RX_PEER_CLOSED, RX_TIME_INFINITE, 0);
            continue;
        }
        if (s != RX_OK) return 1;
        if (!nh) continue;
        struct client *cl = malloc(sizeof *cl);
        if (!cl) {
            rx_handle_close(h);
            continue;
        }
        cl->ch = h;
        if (pthread_create(&th, 0, serve, cl) != 0) {
            rx_handle_close(h);
            free(cl);
            continue;
        }
        pthread_detach(th);
    }
}

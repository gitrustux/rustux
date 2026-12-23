// Copyright 2025 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Init Process (PID 1)
//!
//! The first userspace process (root). It starts the filesystem service
//! (fsd) from the boot image, the device manager, the PS/2 keyboard driver
//! and the root filesystem, then the services (step 18: svcmgr.h, units in
//! /etc/svc): the system log (logd), authd (su, sudo, passwd), the mounts
//! of /etc/fstab and, on the console, `login` (autologin from
//! /etc/autologin or autologin=USER on the kernel command line; `login`
//! there asks anyway). `rescue` on the command line starts the rescue
//! target instead: logd, the mounts and a root shell. Services run as their
//! users, are restarted as their units say, and their output goes to logd.
//! It serves /svc/system: power-off and reboot (the services end, logd
//! last, the disks are written out and marked clean, then the power),
//! setting the clock (root only), reloading the keyboard layout, and the
//! service manager's requests (svc, systemctl). And it is the console
//! service:
//!
//! - Key presses arrive from the input service, /bin/inputd (DESKTOP.md
//!   step F3), which init starts and restarts: it reads the keyboards
//!   (and mice) with the PS/2 driver and the kernel, applies the layout
//!   and repeats held keys, and sends the console the bytes of each press
//!   while the console has the focus.
//! - The line discipline (<rustux/ldisc.h>, in the C library since
//!   DESKTOP.md step F7, shared with pseudo-terminals):
//!   in cooked mode (the default) it edits the typed line (echo,
//!   Backspace, Ctrl+U, Ctrl+W) and sends it to whoever reads the console
//!   when Enter is pressed; Ctrl+D sends end of input. In raw mode (set
//!   with tcsetattr) every key goes out as it is pressed.
//! - Ctrl+C (with ISIG) clears the line and raises the interrupt signal,
//!   which the shell uses to end the program in the foreground.
//! - Shift+PgUp / Shift+PgDn scroll the screen back and forth.
//! - Programs print by writing to the console channel; init prints what
//!   they write on the screen through the kernel's debug log.
//!
//! The protocol is in <rustux/console.h>. The shell can ask for a driver
//! restart ("restart-kbd") or a new layout ("reload-keymap") on its
//! control channel; init passes both on to inputd.

#include <errno.h>
#include <pthread.h>
#include <stdatomic.h>
#include <sys/stat.h>
#include <stdarg.h>
#include <rustux/auth.h>
#include <rustux/console.h>
#include <rustux/input.h>
#include <rustux/ldisc.h>
#include <rustux/process.h>
#include <rustux/service.h>
#include <sys/mount.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static rx_handle_t resource;     // root resource, passed to devmgr and inputd
static rx_handle_t kernel_input; // the kernel's input (USB), a copy of which inputd reads
static rx_handle_t con_server;   // console: our end
static rx_handle_t con_client;   // console: the programs' end (copied to each)
static rx_handle_t input_proc, input_keys; // the input service and the key presses it sends
static rx_handle_t sh_ctl;             // the console's session (login, then the user's shell): its control channel
static rx_handle_t sys_listen;         // /svc/system: connection requests
#define MAX_SYS_CLIENTS 16
static rx_handle_t sys_clients[MAX_SYS_CLIENTS];
static int nsys_clients;
static char autologin[64];             // a user logged in without a password, or ""
static int boot_argc;
static char **boot_argv;
static rx_handle_t fsd_proc;           // filesystem service
static rx_handle_t dm_proc;            // device manager
static int input_failures;

// ---- console ----

static rx_ldisc_t ldisc; // the line discipline (<rustux/ldisc.h>), shared with pseudo-terminals
static int scrolled;     // the screen shows the scrollback

static void echo(rx_ldisc_t *ld, const char *s, size_t n) {
    (void)ld;
    write(1, s, n);
}

// A key press from the input service
static void console_key(const rx_input_console_t *k) {
    // Shift+PgUp / Shift+PgDn: the console's scrollback, not for programs
    if ((k->mods & (RX_INPUT_MOD_LSHIFT | RX_INPUT_MOD_RSHIFT)) && (k->usage == 0x4B || k->usage == 0x4E)) {
        write(1, k->usage == 0x4B ? "\033[1^" : "\033[2^", 4);
        scrolled = 1;
        return;
    }
    if (scrolled) {
        write(1, "\033[0^", 4);
        scrolled = 0;
    }
    char out[sizeof k->text];
    int n = k->len <= sizeof out ? k->len : (int)sizeof out;
    memcpy(out, k->text, (size_t)n);
    // Enter comes as CR: a newline unless the terminal wants CR (ICRNL off)
    if (n > 0) rx_ldisc_key(&ldisc, out, (size_t)n);
}

static void keys_from_input(void) {
    rx_input_console_t k;
    uint32_t n = 0;
    while (rx_channel_read(input_keys, 0, &k, 0, sizeof k, 0, &n, 0) == RX_OK)
        if (n == sizeof k) console_key(&k);
}

// Ask the input service something, without waiting for its answer
static void to_input(uint32_t op) {
    rx_handle_t ch;
    if (rx_service_connect("/svc/input", &ch) < 0) return;
    rx_input_req_t r = { op, 0 };
    rx_channel_write(ch, 0, &r, sizeof r, 0, 0);
    rx_handle_close(ch);
}

// Output and mode changes from programs
static void console_output(void) {
    static char msg[4 + RX_CONSOLE_MAX_DATA];
    uint32_t n = 0;
    while (rx_channel_read(con_server, 0, msg, 0, sizeof msg, 0, &n, 0) == RX_OK) {
        const char *data;
        size_t len;
        if (rx_ldisc_message(&ldisc, msg, n, &data, &len) == 1 && len) {
            write(1, data, len);
            scrolled = 0;
        }
    }
}

// A copy of the programs' end of the console
static rx_handle_t console_copy(void) {
    rx_handle_t h = 0;
    rx_handle_duplicate(con_client, RX_RIGHT_SAME_RIGHTS, &h);
    return h;
}

// The kernel log (2026-12-21, L2): what is written here shows on the
// screen as the console does, and goes into the kernel log too, which logd
// keeps on disk (`logs -k`, `logs -b -1`). For the services files depend on
// (fsd's own messages, a bad free's in it) and for their end: on the PC
// (boot 77) fsd ended and nothing of it was in the log.
static rx_handle_t ring_log;
static rx_handle_t ring_copy(void) {
    rx_handle_t h = 0;
    if (ring_log) rx_handle_duplicate(ring_log, RX_RIGHT_SAME_RIGHTS, &h);
    return h;
}
__attribute__((format(printf, 1, 2))) static void klogf(const char *fmt, ...) {
    char b[256];
    va_list ap;
    va_start(ap, fmt);
    int n = vsnprintf(b, sizeof b, fmt, ap);
    va_end(ap);
    if (n < 0) return;
    if (n >= (int)sizeof b) n = sizeof b - 1;
    if (!ring_log || rx_debuglog_write(ring_log, 0, b, (uint64_t)n) != RX_OK) printf("%s", b);
}

// ---- children ----

static uint32_t rd32(const unsigned char *p) { return p[0] | p[1] << 8 | p[2] << 16 | (uint32_t)p[3] << 24; }

// Start fsd from the boot image and make it our namespace root. Everything
// after this loads programs from /bin through it.
static void start_fsd(rx_handle_t bootfs) {
    uint64_t size = 0, addr = 0;
    if (rx_vmo_get_size(bootfs, &size) != RX_OK ||
        rx_vmar_map(rx_vmar_root, RX_VM_PERM_READ, 0, bootfs, 0, (size + 4095) & ~4095ull, &addr) != RX_OK) {
        printf("init: cannot map the boot image\n");
        return;
    }
    const unsigned char *img = (const unsigned char *)addr;
    const void *elf = 0;
    uint32_t len = 0, count = rd32(img + 4), table = rd32(img + 8);
    for (uint32_t i = 0; i < count; i++) {
        const unsigned char *e = img + table + 16 * i;
        if (!strcmp((const char *)img + rd32(e), "bin/fsd")) {
            elf = img + rd32(e + 4);
            len = rd32(e + 8);
        }
    }
    rx_handle_t client, server;
    rx_channel_create(0, &client, &server);
    // Its output into the kernel log (the screen too), else the console
    rx_handle_t o1 = ring_copy(), o2 = ring_copy();
    rx_spawn_handle_t hs[] = {
        { RX_PA_VMO_BOOTFS, bootfs },
        { RX_PA_USER0, server },
        { o1 ? RX_FD_INFO(1, RX_FD_LOG) : RX_PA_HND(RX_PA_FD, 1), o1 ? o1 : console_copy() },
        { o2 ? RX_FD_INFO(2, RX_FD_LOG) : RX_PA_HND(RX_PA_FD, 2), o2 ? o2 : console_copy() },
    };
    char *argv[] = { "fsd", 0 };
    if (!elf || rx_spawn_image(rx_job_default, "fsd", elf, len, argv, 0, 0, hs, 4, &fsd_proc) != RX_OK) {
        printf("init: cannot start the filesystem service\n");
        rx_handle_close(client);
        return;
    }
    rx_ns_set_root(client);
}

// The device manager (PCI devices and their drivers) gets the root
// resource; it publishes /svc/devmgr
static void start_devmgr(void) {
    rx_handle_t res;
    if (!resource || rx_handle_duplicate(resource, RX_RIGHT_SAME_RIGHTS, &res) != RX_OK) return;
    rx_spawn_handle_t hs[] = {
        { RX_PA_ROOT_RESOURCE, res },
        { RX_PA_HND(RX_PA_FD, 1), console_copy() },
        { RX_PA_HND(RX_PA_FD, 2), console_copy() },
    };
    char *argv[] = { "devmgr", 0 };
    if (rx_spawn("/bin/devmgr", argv, 0, RX_SPAWN_CLONE_NS, hs, 3, &dm_proc) != RX_OK) {
        printf("init: cannot start /bin/devmgr\n");
        dm_proc = 0;
    }
}

// For programs: /run/cmdline (as Linux's /proc/cmdline). Before devmgr
// starts: the disk drivers read it (nvme=rw; `lab` write-locks every disk,
// FoxLabs AI7), and a driver must never see a missing file as "no lab"
static void write_cmdline(int argc, char **argv) {
    char line[600] = "";
    for (int i = 1; i < argc; i++)
        if (strlen(line) + strlen(argv[i]) + 2 < sizeof line) {
            if (line[0]) strcat(line, " ");
            strcat(line, argv[i]);
        }
    FILE *f = fopen("/run/cmdline", "w");
    if (f) {
        fprintf(f, "%s\n", line);
        fclose(f);
    }
}

// The root filesystem (step 15): root=SPEC on the kernel command line
// (UUID=..., LABEL=..., a device name; "live" or none: stay in memory),
// rootfstype=TYPE, ro. mount does it (it waits for the disk) and init waits
// for it, so everything after it finds /etc, /root and /home on the disk.
static void mount_root(int argc, char **argv) {
    const char *spec = 0, *type = 0;
    int ro = 0;
    for (int i = 1; i < argc; i++) {
        if (!strncmp(argv[i], "root=", 5)) spec = argv[i] + 5;
        else if (!strncmp(argv[i], "rootfstype=", 11)) type = argv[i] + 11;
        else if (!strcmp(argv[i], "ro")) ro = 1;
        else if (!strcmp(argv[i], "rw")) ro = 0;
    }
    if (!spec || !*spec || !strcmp(spec, "live")) return;
    char *av[8];
    int n = 0;
    av[n++] = "mount";
    av[n++] = "--root";
    av[n++] = (char *)spec;
    if (type) { av[n++] = "-t"; av[n++] = (char *)type; }
    av[n++] = "-o";
    av[n++] = ro ? "ro" : "rw";
    av[n] = 0;
    rx_handle_t proc;
    rx_spawn_handle_t hs[] = {
        { RX_PA_HND(RX_PA_FD, 1), console_copy() },
        { RX_PA_HND(RX_PA_FD, 2), console_copy() },
    };
    printf("init: mounting the root filesystem (%s)...\n", spec);
    if (rx_spawn("/bin/mount", av, 0, RX_SPAWN_CLONE_NS, hs, 2, &proc) != RX_OK) {
        printf("init: cannot start /bin/mount: running from memory\n");
        return;
    }
    uint32_t pend = 0;
    rx_object_wait_one(proc, RX_PROCESS_TERMINATED, rx_clock_get_monotonic() + 60000000000ull, &pend);
    int64_t code = (pend & RX_PROCESS_TERMINATED) ? rx_wait_process(proc) : -1;
    if (!(pend & RX_PROCESS_TERMINATED)) rx_task_kill(proc);
    rx_handle_close(proc);
    if (code != 0) printf("init: the root filesystem %s is not mounted: running from memory\n", spec);
}

// The input service (step F3): the kernel's input channel (a copy, so a
// restarted service gets it again), a channel for the key presses and the
// root resource for the PS/2 driver
static void start_input(void) {
    rx_handle_t ours, theirs, res, kin = 0;
    if (!resource || input_failures >= 5) return;
    rx_channel_create(0, &ours, &theirs);
    rx_handle_duplicate(resource, RX_RIGHT_SAME_RIGHTS, &res);
    if (kernel_input) rx_handle_duplicate(kernel_input, RX_RIGHT_SAME_RIGHTS, &kin);
    rx_spawn_handle_t hs[] = {
        { RX_PA_ROOT_RESOURCE, res },
        { RX_PA_USER1, theirs },
        { RX_PA_HND(RX_PA_FD, 1), console_copy() },
        { RX_PA_HND(RX_PA_FD, 2), console_copy() },
        { RX_PA_USER0, kin },
    };
    char *argv[] = { "inputd", 0 };
    if (rx_spawn("/bin/inputd", argv, 0, RX_SPAWN_CLONE_NS, hs, kin ? 5 : 4, &input_proc) != RX_OK) {
        printf("init: cannot start /bin/inputd: no keyboard\n");
        rx_handle_close(ours);
        input_proc = 0;
        input_failures = 5;
        return;
    }
    input_keys = ours;
}

// Who logs in without a password (step 17): the kernel command line's
// autologin=USER, or /etc/autologin (the live image: root); "login" on the
// command line asks even then
static void choose_autologin(void) {
    int ask = 0;
    autologin[0] = 0;
    char buf[64] = "";
    FILE *f = fopen("/etc/autologin", "r");
    if (f) {
        if (fgets(buf, sizeof buf, f)) buf[strcspn(buf, " \t\r\n")] = 0;
        fclose(f);
    }
    for (int i = 1; i < boot_argc; i++) {
        if (!strncmp(boot_argv[i], "autologin=", 10)) snprintf(buf, sizeof buf, "%s", boot_argv[i] + 10);
        else if (!strcmp(boot_argv[i], "login")) ask = 1;
    }
    if (!ask) snprintf(autologin, sizeof autologin, "%s", buf);
}

#include "svcmgr.h"

// The filesystem service's watchdog (2026-12-22, plan 0.2.58 L2): a
// thread asks fsd about "/" every 5 s; the main loop says in the kernel
// log when an answer is 15 s late (with fsd's CPU time, so a spinning fsd
// is told from a stuck one), each minute while it stays late, and when it
// answers again. libc sends one request at a time per process, so this
// thread and init's own file calls do not mix their replies.
static _Atomic int64_t fsd_asked;   // when the question waiting was asked; 0: none
static void *fsd_watch(void *arg) {
    (void)arg;
    for (;;) {
        struct stat st;
        atomic_store(&fsd_asked, mono_ns());
        stat("/", &st);
        atomic_store(&fsd_asked, 0);
        sleep(5);
    }
    return 0;
}

static int64_t fsd_cpu_ms(void) {
    rx_info_task_runtime_t rt = { 0 };
    if (!fsd_proc || rx_object_get_info(fsd_proc, RX_INFO_TASK_RUNTIME, &rt, sizeof rt, 0, 0) != RX_OK) return -1;
    return rt.cpu_time / 1000000;
}

static void fsd_watch_check(void) {
    static int64_t late_since, said_at, cpu_then;
    int64_t a = atomic_load(&fsd_asked), now = mono_ns();
    if (late_since && a != late_since) {
        klogf("init: the filesystem service answers again (after %lld s)\n", (long long)((now - late_since) / 1000000000));
        late_since = 0;
    }
    if (!fsd_proc || !a || now - a < 15000000000ll) return;
    int64_t cpu = fsd_cpu_ms();
    if (!late_since) {
        late_since = a;
        said_at = now;
        cpu_then = cpu;
        klogf("init: warning: the filesystem service has not answered for %lld s (its CPU time: %lld ms)\n",
              (long long)((now - a) / 1000000000), (long long)cpu);
    } else if (now - said_at >= 60000000000ll) {
        klogf("init: warning: the filesystem service still has not answered (%lld s; %lld ms of CPU in the last minute: %s)\n",
              (long long)((now - a) / 1000000000), (long long)(cpu - cpu_then), cpu - cpu_then > 1000 ? "busy" : "waiting");
        said_at = now;
        cpu_then = cpu;
    }
}

// ---- /svc/system (step 17) ----

static void publish_system(void) {
    rx_handle_t theirs;
    if (rx_channel_create(0, &sys_listen, &theirs) != RX_OK) return;
    if (rx_service_publish("/svc/system", theirs) < 0) {
        printf("init: cannot publish /svc/system\n");
        rx_handle_close(sys_listen);
        sys_listen = 0;
    }
}

static void sys_accept(void) {
    rx_svc_connect_t m;
    rx_handle_t h = 0;
    uint32_t nb = 0, nh = 0;
    while (rx_channel_read(sys_listen, 0, &m, &h, sizeof m, 1, &nb, &nh) == RX_OK) {
        if (!nh) continue;
        if (nsys_clients == MAX_SYS_CLIENTS) rx_handle_close(h);
        else sys_clients[nsys_clients++] = h;
    }
}

// Power off or restart: the services end (logd last), every disk is
// written out and marked clean, then the power
static void shut_down(uint32_t how) {
    printf("init: %s: stopping the services, writing out the disks\n", how == RX_SYSTEM_POWERCTL_REBOOT ? "reboot" : "power-off");
    ulog(LOG_NOTICE, "%s requested", how == RX_SYSTEM_POWERCTL_REBOOT ? "reboot" : "power-off");
    svc_stop_all();
    sync();
    rx_fs_shutdown_all();
    usleep(200000); // let the console print it
    rx_handle_t power = 0;
    if (resource) rx_resource_create(resource, RX_RSRC_KIND_POWER, &power);
    rx_system_powerctl(power, how);
    printf("init: the power control failed\n");
}

static int set_time(int64_t ns, uint32_t uid);

// A process anywhere in the system job, by koid: a handle with every
// right (init's job handle has them all), or 0
static rx_handle_t find_process(rx_handle_t job, uint64_t koid, int depth) {
    uint64_t koids[256];
    uint64_t n = 0, avail = 0;
    rx_handle_t h = 0;
    if (rx_object_get_info(job, RX_INFO_JOB_PROCESSES, koids, sizeof koids, &n, &avail) == RX_OK)
        for (uint64_t i = 0; i < n && !h; i++)
            if (koids[i] == koid && rx_object_get_child(job, koid, RX_RIGHT_SAME_RIGHTS, &h) != RX_OK) h = 0;
    if (h || depth > 16) return h;
    if (rx_object_get_info(job, RX_INFO_JOB_CHILDREN, koids, sizeof koids, &n, &avail) == RX_OK)
        for (uint64_t i = 0; i < n && !h; i++) {
            rx_handle_t j = 0;
            if (rx_object_get_child(job, koids[i], RX_RIGHT_SAME_RIGHTS, &j) == RX_OK) {
                h = find_process(j, koid, depth + 1);
                rx_handle_close(j);
            }
        }
    return h;
}

// RX_SYSTEM_OP_SIGNAL: the kernel's rule (root, or the process's own
// user), init itself never
static int signal_for(uint64_t koid, uint32_t sig, uint32_t uid) {
    if (sig == 0 || sig >= 64) return -EINVAL;
    rx_info_handle_basic_t me = { 0, 0, 0, 0 };
    rx_object_get_info(rx_proc_self, RX_INFO_HANDLE_BASIC, &me, sizeof me, 0, 0);
    if (koid == me.koid) return -EPERM;
    rx_handle_t p = find_process(rx_job_default, koid, 0);
    if (!p) return -ESRCH;
    rx_creds_t cr;
    int st;
    if (rx_process_get_creds(p, &cr) != RX_OK) st = -ESRCH;
    else if (uid != 0 && uid != cr.euid) st = -EPERM;
    else {
        int64_t r = rx_syscall(0x38, (int64_t)p, sig, 0, 0, 0, 0);
        st = r == RX_OK ? 0 : r == RX_ERR_ACCESS_DENIED ? -EPERM : r == RX_ERR_NOT_SUPPORTED ? -EINVAL : -ESRCH;
    }
    rx_handle_close(p);
    return st;
}

static void sys_request(int k) {
    rx_handle_t ch = sys_clients[k];
    char msg[sizeof(rx_svc_req_t) + 8];
    uint32_t nb = 0;
    rx_sender_t who;
    rx_status_t s = rx_channel_read_creds(ch, msg, 0, sizeof msg, 0, &nb, 0, &who);
    if (s == RX_ERR_SHOULD_WAIT) return;
    if (s != RX_OK) {
        rx_handle_close(ch);
        sys_clients[k] = sys_clients[--nsys_clients];
        return;
    }
    uint32_t op = 0;
    if (nb >= 4) memcpy(&op, msg, 4);
    int32_t st = 0;
    if (op == RX_SYSTEM_OP_SVC) {
        svc_request((const rx_svc_req_t *)msg, nb, &who);
        rx_channel_write(ch, 0, svc_reply, (uint32_t)svc_rlen, 0, 0);
        return;
    }
    if (op == RX_SYSTEM_OP_SIGNAL) {
        uint32_t sig = 0;
        uint64_t koid = 0;
        if (nb >= 16) {
            memcpy(&sig, msg + 4, 4);
            memcpy(&koid, msg + 8, 8);
            st = signal_for(koid, sig, who.euid);
        } else {
            st = -EINVAL;
        }
        rx_channel_write(ch, 0, &st, sizeof st, 0, 0);
        return;
    }
    if (op == RX_SYSTEM_OP_JOB_LOOK) {
        rx_handle_t look = 0;
        st = rx_handle_duplicate(rx_job_default, RX_RIGHTS_LOOK, &look) == RX_OK ? 0 : -EIO;
        rx_channel_write(ch, 0, &st, sizeof st, look ? &look : 0, look ? 1 : 0);
        return;
    }
    // The graphical session's user may shut down and restart too
    // (/run/desktop-session, written by desktop --run as root)
    int session_user = 0;
    if ((op == RX_SYSTEM_OP_POWEROFF || op == RX_SYSTEM_OP_REBOOT) && who.euid != 0) {
        int fd = open("/run/desktop-session", O_RDONLY);
        if (fd >= 0) {
            char b[16] = { 0 };
            if (read(fd, b, sizeof b - 1) > 0 && (uint32_t)atoi(b) == who.euid) session_user = 1;
            close(fd);
        }
    }
    if (op == RX_SYSTEM_OP_RELOAD_KEYMAP) {
        to_input(RX_INPUT_OP_RELOAD_KEYMAP);
    } else if (who.euid != 0 && !session_user) {
        st = -EPERM;
    } else if (op == RX_SYSTEM_OP_POWEROFF || op == RX_SYSTEM_OP_REBOOT) {
        shut_down(op == RX_SYSTEM_OP_REBOOT ? RX_SYSTEM_POWERCTL_REBOOT : RX_SYSTEM_POWERCTL_POWEROFF);
        st = -EIO;
    } else if (op == RX_SYSTEM_OP_TEST_PANIC && who.euid == 0) {
        // (the crash log's test, FoxLabs AI2b R3: the disks first)
        printf("init: a test panic, as root asked\n");
        ulog(LOG_WARNING, "a test panic, as root asked (reboot --test-panic)");
        sync();
        usleep(200000);
        rx_handle_t power = 0;
        if (resource) rx_resource_create(resource, RX_RSRC_KIND_POWER, &power);
        rx_system_powerctl(power, RX_SYSTEM_POWERCTL_TEST_PANIC);
        st = -EIO;
    } else if (op == RX_SYSTEM_OP_SET_TIME && nb >= 12) {
        int64_t ns;
        memcpy(&ns, msg + 4, 8);
        st = set_time(ns, who.euid);
    } else {
        st = -ENOSYS;
    }
    rx_channel_write(ch, 0, &st, sizeof st, 0, 0);
}

// Whether the hardware clock keeps local time (/etc/adjtime says LOCAL,
// as Windows keeps it)
static int rtc_local(void) {
    char buf[128] = "";
    int fd = open("/etc/adjtime", O_RDONLY);
    if (fd < 0) return 0;
    ssize_t n = read(fd, buf, sizeof buf - 1);
    close(fd);
    if (n <= 0) return 0;
    buf[n] = 0;
    return strstr(buf, "LOCAL") != 0;
}

// The clock set (timedatectl set-time, timesyncd, date -s through the C
// library's clock_settime), and the hardware clock with it, in its zone
static int set_time(int64_t ns, uint32_t uid) {
    if (ns < 0) return -EINVAL;
    time_t t = (time_t)(ns / 1000000000);
    int64_t rtc = t;
    int local = rtc_local();
    if (local) {
        struct tm tm;
        localtime_r(&t, &tm);
        rtc = timegm(&tm);
    }
    rx_status_t s = rx_clock_set_utc_rtc(resource, ns, rtc);
    if (s != RX_OK && s != RX_ERR_NOT_SUPPORTED && s != RX_ERR_OUT_OF_RANGE) return -EIO;
    // Every time (timesyncd sets it at most every 6 hours): once a boot
    // hid a `date -s` after timesyncd's, riscv64's clock test saw no line
    if (s == RX_OK) {
        ulog(LOG_INFO, "clock set by uid %u to %lld; the hardware clock too (%s)", uid, (long long)t, local ? "local time" : "UTC");
    } else {
        // (the wall clock is set: only the hardware clock is not)
        ulog(LOG_INFO, "clock set by uid %u to %lld; the hardware clock %s", uid, (long long)t,
             s == RX_ERR_NOT_SUPPORTED ? "is not written on this machine" : "cannot hold that year");
    }
    return 0;
}

// The real-time clock holds local time when /etc/adjtime says LOCAL (as
// Windows keeps it): the kernel read it as UTC, so correct the clock by
// the offset of the zone in /etc/timezone
static void adjust_clock(void) {
    if (!rtc_local()) return;
    time_t wall = (time_t)(rx_clock_get_utc() / 1000000000); // actually local time
    struct tm tm;
    gmtime_r(&wall, &tm);
    tm.tm_isdst = -1;
    time_t utc = mktime(&tm);
    rx_clock_set_utc(resource, (int64_t)utc * 1000000000 + rx_clock_get_utc() % 1000000000);
    printf("init: the hardware clock keeps local time (/etc/adjtime); clock set to %s", ctime(&utc));
}

// A request from the shell
static void command(void) {
    char buf[64];
    uint32_t n = 0;
    while (rx_channel_read(sh_ctl, 0, buf, 0, sizeof buf - 1, 0, &n, 0) == RX_OK) {
        buf[n] = 0;
        if (!strcmp(buf, "reload-keymap")) to_input(RX_INPUT_OP_RELOAD_KEYMAP);
        else if (!strcmp(buf, "restart-kbd")) to_input(RX_INPUT_OP_RESTART_KBD);
    }
}

static void input_ended(void) {
    int64_t code = rx_wait_process(input_proc);
    rx_handle_close(input_proc);
    rx_handle_close(input_keys);
    input_proc = input_keys = 0;
    printf("init: the input service ended (code %lld); starting it again\n", (long long)code);
    if (code != RX_TASK_RETCODE_SYSCALL_KILL) input_failures++;
    start_input();
}

int main(int argc, char **argv) {
    rx_malloc_commit(1); // a system service: memory committed when mapped (step F1)
    rx_handle_t log;
    resource = rx_take_startup_handle(RX_PA_ROOT_RESOURCE);
    kernel_input = rx_take_startup_handle(RX_PA_KERNEL_INPUT);
    if (!resource || rx_debuglog_create(resource, 0, &log) != RX_OK) rx_exit(1);
    rx_handle_t log2;
    rx_handle_duplicate(log, RX_RIGHT_SAME_RIGHTS, &log2);
    rx_fd_bind(1, RX_FD_LOG, log);
    rx_fd_bind(2, RX_FD_LOG, log2);
    setvbuf(stdout, 0, _IONBF, 0);
    if (rx_debuglog_create(resource, RX_LOG_FLAG_RING, &ring_log) != RX_OK) ring_log = 0;
    rx_channel_create(0, &con_server, &con_client);
    rx_ldisc_init(&ldisc, con_server, echo, 0);
    {
        rx_system_stats_t st;
        memset(&st, 0, sizeof st);
        if (rx_system_get_stats(&st) == RX_OK && st.console_cols) rx_tty_set_size(con_server, (unsigned)st.console_cols, (unsigned)st.console_rows);
    }

    printf("Init process (PID 1) starting...\n");
    rx_handle_t bootfs = rx_take_startup_handle(RX_PA_VMO_BOOTFS);
    if (bootfs) start_fsd(bootfs);
    write_cmdline(argc, argv);
    start_devmgr();
    mount_root(argc, argv);
    // (after the root is mounted: an installed system's /etc/adjtime, not
    // the boot image's, which never says LOCAL; before, the clock of a PC
    // that keeps local time for Windows stayed hours off until timesyncd,
    // and the log's early lines with it: 2026-12-10, AP1)
    adjust_clock();
    start_input();
    publish_system();
    boot_argc = argc;
    boot_argv = argv;
    choose_autologin();
    svc_boot(argc, argv);
    pthread_t watch;
    if (pthread_create(&watch, 0, fsd_watch, 0) == 0) pthread_detach(watch);

    for (;;) {
        rx_wait_item_t items[12 + MAX_SYS_CLIENTS + MAX_UNITS];
        int n = 0, i_keys = -1, i_iproc = -1, i_fsd = -1;
        int i_dm = -1;
        int i_out = n; items[n++] = (rx_wait_item_t){ con_server, RX_CHANNEL_READABLE, 0 };
        if (input_keys) { i_keys = n; items[n++] = (rx_wait_item_t){ input_keys, RX_CHANNEL_READABLE, 0 }; }
        int i_sh = -1;
        if (sh_ctl) { i_sh = n; items[n++] = (rx_wait_item_t){ sh_ctl, RX_CHANNEL_READABLE, 0 }; }
        if (input_proc) { i_iproc = n; items[n++] = (rx_wait_item_t){ input_proc, RX_PROCESS_TERMINATED, 0 }; }
        if (fsd_proc) { i_fsd = n; items[n++] = (rx_wait_item_t){ fsd_proc, RX_PROCESS_TERMINATED, 0 }; }
        if (dm_proc) { i_dm = n; items[n++] = (rx_wait_item_t){ dm_proc, RX_PROCESS_TERMINATED, 0 }; }
        int i_sys = -1, i_cl = n;
        if (sys_listen) { i_sys = n; items[n++] = (rx_wait_item_t){ sys_listen, RX_CHANNEL_READABLE, 0 }; }
        i_cl = n;
        for (int k = 0; k < nsys_clients; k++) items[n++] = (rx_wait_item_t){ sys_clients[k], RX_CHANNEL_READABLE | RX_PEER_CLOSED, 0 };
        int i_units = n, unit_of[MAX_UNITS], nu = 0;
        rx_handle_t proc_of[MAX_UNITS];
        for (int k = 0; k < nunits; k++)
            if (units[k].proc) { proc_of[nu] = units[k].proc; unit_of[nu++] = k; items[n++] = (rx_wait_item_t){ units[k].proc, RX_PROCESS_TERMINATED, 0 }; }

        // (at least every 5 s, for the watchdog)
        uint64_t dl = svc_deadline(), wd = (uint64_t)mono_ns() + 5000000000ull;
        rx_status_t ws = rx_object_wait_many(items, n, dl < wd ? dl : wd);
        fsd_watch_check();
        if (ws != RX_OK) {
            svc_tick();
            continue;
        }

        // Output first, so a prompt appears before the echo of what is typed
        if (items[i_out].pending & RX_CHANNEL_READABLE) console_output();
        if (i_keys >= 0 && (items[i_keys].pending & RX_CHANNEL_READABLE)) keys_from_input();
        if (i_sh >= 0 && (items[i_sh].pending & RX_CHANNEL_READABLE)) command();
        if (i_iproc >= 0 && (items[i_iproc].pending & RX_PROCESS_TERMINATED)) input_ended();
        if (i_fsd >= 0 && (items[i_fsd].pending & RX_PROCESS_TERMINATED)) {
            klogf("init: error: the filesystem service ended (code %lld); files are gone until a reboot\n",
                  (long long)rx_wait_process(fsd_proc));
            fsd_proc = 0;
        }
        if (i_dm >= 0 && (items[i_dm].pending & RX_PROCESS_TERMINATED)) {
            static int dm_restarts;
            long long code = (long long)rx_wait_process(dm_proc);
            dm_proc = 0;
            if (++dm_restarts <= 3) {
                klogf("init: error: the device manager ended (code %lld); starting it again\n", code);
                start_devmgr();
            } else {
                klogf("init: error: the device manager ended (code %lld); not starting it again\n", code);
            }
        }
        for (int k = nsys_clients - 1; k >= 0; k--)
            if (i_cl + k < n && (items[i_cl + k].pending & (RX_CHANNEL_READABLE | RX_PEER_CLOSED))) sys_request(k);
        if (i_sys >= 0 && (items[i_sys].pending & RX_CHANNEL_READABLE)) sys_accept();
        // A unit's process has ended (a request may have changed the units: check it is still the same)
        for (int k = 0; k < nu; k++)
            if ((items[i_units + k].pending & RX_PROCESS_TERMINATED) && unit_of[k] < nunits && units[unit_of[k]].proc == proc_of[k])
                unit_ended(&units[unit_of[k]]);
        svc_tick();
    }
}

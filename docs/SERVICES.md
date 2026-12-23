# Services and logging (step 18)

`init` is Rustica's service manager. After the early boot (fsd, the device
manager, the keyboard driver, the root filesystem), everything runs as a
**service**: the system log, authd, the mounts of `/etc/fstab`, the login
on the console. Each one is described by a unit file, started in dependency
order, run as its user, restarted when its unit says, and its output goes
to the system log. `svc` (or `systemctl`) controls them and `logs` (or
`journalctl`) shows the log.

The code: `userspace/c-progs/svcmgr.h` (included by `init.c`), `svc.c`,
`logd.c`, `logs.c`, `logger.c`, `logfile.h`; the protocols are in
`<rustux/auth.h>` (`RX_SYSTEM_OP_SVC`) and `<rustux/log.h>`; libc has
`syslog()`.

## Units

A unit is `/etc/svc/NAME.svc` (Linux keeps the port list in `/etc/services`,
so the directory is `/etc/svc`): `key=value` lines, `#` comments,
`[Section]` lines ignored, so a simple systemd unit needs few changes.

Units can also come with the system image (package step E6), in
`/usr/lib/svc/NAME.svc` (read only, as systemd's `/usr/lib/systemd/system`):
the image is the system on an installed Rustica (`PACKAGES.md`), and
`/etc/svc` is on its disk, so a service new in an image would otherwise
never reach installations made before it. A file of the same name in
`/etc/svc` replaces the image's. Such a unit with `enabled=yes` is enabled
unless `/etc/svc/disabled/NAME` exists (`svc disable` makes it, `svc
enable` removes it); the others are enabled by `/etc/svc/enabled/NAME`.
The first is `packagesd`, the installer service. A unit with
`enabled=server` (2026-12-23, `sshd`) is enabled on the Server edition
only: where `/var/lib/rustica/edition` says `server` (an installed
system; the installer and the edition packages write it), or on the live
image, which has none, on a multi-user boot but not the desktop's; `svc
enable` and `svc disable` leave `/etc/svc/enabled/NAME` or
`/etc/svc/disabled/NAME`, which win over the edition.

| Key | Meaning (default) |
|-----|-------------------|
| `description` | what `svc list` shows |
| `exec` | the program and its arguments; a name without `/` is in `/bin`, else `/opt/bin`; `"..."`, `'...'` and `\` quote as in the shell |
| `user` | the user it runs as (root) |
| `type` | `simple`: runs until stopped; `oneshot`: done when it exits with 0 (simple) |
| `restart` | `no`, `on-failure` (a code other than 0, killed, crashed), `always` (no) |
| `restart_delay` | seconds before a restart, decimals allowed (1) |
| `start_limit` | more starts than this within 30 s fail it; 0 never (5) |
| `restart_prevent` | (2026-12-23, systemd's `RestartPreventExitStatus`) an exit code that is never restarted: the program refused to run, and the unit is failed with "it refused to run" (`sshd`: 78 on aarch64 and riscv64, `NETWORK.md` "SSH"; none) |
| `needs` | units started first; it fails if one of them fails; they are started even if not enabled |
| `after` | units it waits for if they are starting anyway (ordering only) |
| `ready` | a service path (`/svc/log`): the unit counts as up once it can be connected to (10 s at most); without it, as soon as the program runs |
| `target` | `multi-user`, `rescue`, `install`, `graphical`, `lab` (FoxLabs' hardware tests: `lab` on the kernel command line, `LAB.md` "AI7"), or several (multi-user) |
| `env` | `NAME=VALUE`, repeatable; besides PATH, HOME, USER, LOGNAME, SHELL, PWD, SERVICE |
| `dir` | the working directory (`/`) |
| `log` | `console`: stdout and stderr to the screen instead of the log |
| `console` | `yes`: the unit holds the console (fds 0-2 are the console, with the shell's control channel) |
| `system_job` | `yes`: it gets the system job (to look at and end other processes: authd) |
| `stop_signal` | (SV2b) a signal (`TERM`, `QUIT`, `INT`, a number) sent first on `svc stop`, a restart and at power-off, so the program can shut down cleanly; its job is ended if it is still there after `stop_timeout`; none: ended at once (none) |
| `stop_timeout` | seconds `stop_signal` gets (10) |
| `runtime_dir` | (UX1) a name: `/run/NAME` is made at each start and given to the service's `user` (its sockets, its pid file; `/run` is in memory, empty after a reboot) (none) |
| `reload_signal` | (SV2b) what `svc reload UNIT` sends its main process (`HUP` for nginx); none: `svc reload UNIT` restarts it (none) |
| `system_user` | (LB9) a user's name: made when missing, as a system user (uid and gid from 900, its own group, no home, `/bin/false`), for a service that starts as root and then becomes it (labd publishes `/svc/lab` first: only root may publish under `/svc`) (none) |
| `groups` | (LB9) groups the `system_user` is put in at each start, separated by spaces or commas (none) |
| `state_dir` | (LB9) a name: `/var/lib/NAME` is made at each start and given to `system_user` (or the unit's user), mode 0700 (its settings, its keys) (none) |
| `schedule` | (S5, 0.2.62) a scheduled job: started at these times instead of with its target (below) (none) |
| `persistent` | (S5) `yes`: a run missed while the computer was off is made once at boot (no) |
| `random_delay` | (S5) a time (`90s`, `15m`, `1h`): each run starts up to that much later, at random (none) |
| `keep_processes` | `yes`: what it started stays when its program ends (`mounts`: the filesystem servers, which end when the filesystems are shut down); not ended by `svc stop` or at power-off either (step 19) |

systemd's spellings `ExecStart`, `Requires`, `WantedBy`, `RestartSec`,
`Environment`, `WorkingDirectory`, `KillSignal`, `TimeoutStopSec`,
`OnCalendar` (the schedule; systemd's calendar syntax only where it is the
same as ours: `daily`, `weekly`, `hourly`), `Persistent` and
`RandomizedDelaySec` are accepted too. Unknown keys are logged
and ignored.

A unit is **enabled** when `/etc/svc/enabled/NAME` exists (`svc enable`
makes it). At boot the enabled units whose targets include the boot's
target start.

The image's units:

| Unit | What | Targets |
|------|------|---------|
| `logd` | the system log, `ready=/svc/log`, output on the screen | multi-user, rescue |
| `authd` | su, sudo, passwd; `system_job` | multi-user |
| `mounts` | `mount -a` (oneshot, `keep_processes`) | multi-user, rescue |
| `console` | `login` (with `-f USER` for autologin) | multi-user |
| `rescue-shell` | a root shell, no login | rescue |
| `installer` | `rustica-install` on the console (step 20) | install |
| `netd` | the network service, `ready=/svc/net` (`NETWORK.md`) | multi-user |
| `sshd` | the SSH server, after netd (`NETWORK.md`); `enabled=server`: on for the Server edition, off for the Desktop; refuses to run on aarch64 and riscv64 for now | multi-user |
| `emergency` | built in, never in a file: a root shell when nothing else can hold the console | none |
| `packagesd` | the installer service, `/svc/packages`: updates for the desktop and the daily check (package step E6, `man updates`); from `/usr/lib/svc`, `enabled=yes` | multi-user |
| `labd` | FoxLabs' AI service, `/svc/lab` (`LAB.md` "AI3"): as root to publish, then the system user `lab`; from `/usr/lib/svc`, `enabled=yes` | multi-user |
| `labtry` | the Lab session's hardware test on the console (`labtry run`, `LAB.md` "AI7"); from `/usr/lib/svc` | lab |
| `labtry-import` | oneshot: the last hardware test's result into its project (`labtry import`); from `/usr/lib/svc` | multi-user |
| `timesync` | `timesyncd`, the clock set from the internet (SNTP), after netd; from `/usr/lib/svc`, `enabled=yes` (below) | multi-user |
| `migrate-boot` | oneshot, after mounts: `rustica-migrate-boot --at-startup`, which finishes or undoes a migration to the boot partition that a restart interrupted, and nothing when there is none (B5, `BOOT.md` "Migrating"); from `/usr/lib/svc` (and built in), `enabled=yes` | multi-user, rescue |
| `sysinfod` | the system's processes, disks and network links for System Monitor, in `/run/sysinfo` (below); from `/usr/lib/svc`, `enabled=yes` | multi-user |
| `boot-complete` | built in, never in a file (package step E4): `bootctl bless` once a multi-user or graphical boot has started everything (nothing waiting or starting): rboot's boot counter goes, the image is good | started by init |

Without `/etc/svc` init uses the same units built in (`svc list` says
`builtin`). A disk root made before step 18 gets `/etc/svc` from the boot
image at its first boot: fsd copies a directory of the image's `/etc` that
the disk has none of (files of `/etc` itself only on a fresh disk, as in
step 17).

### Scheduled jobs (0.2.62, S5)

A unit with `schedule=` is a job, as cron's lines and systemd's timers
are: when enabled, init does not start it with its target but at each time
the schedule gives, in the system's time zone, as `svc start` would (its
user, its job, its log). The schedule is one of:

| `schedule=` | When |
|-------------|------|
| `hourly` | each hour at minute 0 |
| `daily [HH:MM]` | each day (00:00) |
| `weekly [DAY] [HH:MM]` | DAY is `sun`..`sat` or the full name (mon 00:00) |
| `monthly [D] [HH:MM]` | day D (1); a month without it is skipped |
| `every N[s\|m\|h\|d]` | every N from the last run (at least 10 s) |
| `M H DOM MON DOW` | cron's five fields: `*`, numbers, lists, ranges, `*/N`, day names; DOM and DOW both given means either, as cron |

The next run is reckoned from the time of the last (not from when it was
due), so a clock put forward (NTP's first answer, daylight saving) makes
one run, never every one it passed, and a clock put back makes none twice.
A run that is still going when the next comes makes that one skipped, with
a warning in the log. init wakes at least once a minute while a job is
waiting. `persistent=yes` keeps the time of each run in
`/var/lib/svc/NAME.last`; at boot, if a run fell due since then, it runs
once. `random_delay=` adds up to that much to each run, so many computers
do not all start at once.

`svc list` shows the next run (`svc list --json`: `schedule` and `next`),
`svc status NAME` its schedule and next run, `svc run NAME` runs it now
(as `svc start`, without waiting). Disabling a job stops its runs; `svc
reload` and enabling arm them again. A schedule not understood is logged
(`logs -u init`) and the unit never runs on its own.

System units only in 0.2.62; per-user jobs later. Tests:
`scripts/test-svc-schedule.sh` (the times, on the build machine, in
America/New_York across daylight saving) and `scripts/run-svc-schedule-test.sh`
(QEMU: `every 10s` runs ten seconds apart, a cron minute, `svc run`,
disable). Not tested: `persistent=yes` across a real restart, a clock
changed while a job waits.

### System information (0.2.61, A3)

`sysinfod` (root, with the system job) writes three snapshots every 2 s
into `/run/sysinfo`, each through `.NAME.new` and a rename, so a reader
never sees half of one; `sysinfod --once` writes them once and exits:

- `processes`: `PID USER THREADS MEM CPU_NS NAME` (tab-separated, a
  process a line, from the system job's tree);
- `disks`: `MOUNT DEV TYPE TOTAL FREE` (bytes; `/etc/mtab` and statvfs);
- `net`: the network service's `links` lines.

A sandboxed app sees no other process and has no handle to the system,
so System Monitor reads these instead: appctl adds `/run/sysinfo` (read
only) to the view of the apps that `/usr/lib/sandbox/monitor` (the
image's: `org.rustica.sysmon`) or `/etc/sandbox/monitor` (an
administrator's) lists. It is not a permission an app can ask for. The
CPUs' time comes from `rx_system_get_stats` itself (SYSCALL.md: each
CPU's idle time after the totals). A process's CPU time is the sum of its
threads'.

### The clock from the internet (2026-12-08)

`timesyncd` asks time servers (`pool.ntp.org`, `time.google.com`,
`time.cloudflare.com`; SNTP over UDP port 123) for the time, every 30
seconds until one answers, then every 6 hours, and sets the clock when it
is off by more than half a second. `/etc/timesync.conf` changes that:
`enabled=no`, `servers=` (names or addresses, separated by spaces),
`port=`. `/run/timesync` says what it did (`server=`, `offset=` in
seconds, `time=`); `timedatectl` shows it ("NTP service", "Last synced"),
`timedatectl set-ntp yes|no` turns it on or off, and so does Settings >
Date & Time ("Set the time automatically").

The first time it sets the clock it also looks at what the clock chip
said: off by the time zone's offset (within 90 seconds) means the chip
keeps local time, as Windows keeps it on a computer that also runs
Windows. It then writes `LOCAL` into `/etc/adjtime` (as `timedatectl
set-local-rtc 1`), so the time is right from the next boot on even
before the network is up.

## How they run

- **Order.** A waiting unit starts when every `needs` unit is up (running
  and ready, or a oneshot that has exited with 0) and no `after` unit is
  still on its way up. A `needs` unit that does not exist or fails fails
  it too.
- **Users.** init starts the program with the user's credentials
  (`rx_spawn_as`, as `login` does): its uid, gid and groups from
  `/etc/passwd` and `/etc/group`, and their environment.
- **Jobs.** Each unit runs in a job of its own; when its program ends,
  init ends the job, so nothing it started is left over (unless
  `keep_processes`). Stopping a unit ends the job.
- **Output.** Its stdout and stderr are one end of a socket; logd reads the
  other end (`RX_LOG_OP_STREAM`, which only root may send) and records
  each line under the unit's name, with its pid and uid. A line starting
  `<N>` (0-7) has that priority, as sd-daemon's do.
- **Restarts.** When the program ends, `restart` decides; the restart
  waits `restart_delay`. A unit started `start_limit` times within 30 s is
  failed instead (`svc reset-failed` clears it; `svc start` of a failed
  unit does too). init logs every start, exit and restart.
- **The console.** One unit holds it. If none can (the console unit is
  disabled, failed or missing), init starts `emergency`, a root shell, and
  says so on the screen.
- **States** (`svc list`): `inactive`, `waiting` (for what it comes
  after), `starting` (waiting for `ready`), `running`, `exited` (a
  oneshot that finished), `failed`, `stopping`, `restarting`.

## Targets

`multi-user` is the default: every enabled multi-user unit, ending in the
login. `rescue`, `single` or `S` (or `target=rescue`) on the kernel command
line boots the rescue target instead: logd, the mounts and a root shell on
the console with no login, for repairs (a forgotten password: `svc start
authd`, then `passwd USER`). `svc isolate multi-user` starts the rest from there, `svc isolate
rescue` goes back. `installer` (or `target=install`) boots the install
target (step 20): logd, the mounts and the installer on the console;
`logd.svc` and `mounts.svc` name it among their targets. `desktop` (or
`target=graphical`) boots the graphical target (desktop step F6,
`SESSION.md`): everything multi-user has, and the units that name
`graphical`, which is `desktop.svc` (the compositor, the graphical login
and the session; the console login stays on Ctrl+Alt+F1). `svc isolate
graphical` switches to it, `svc start desktop` (or the `desktop` command)
starts the desktop alone.

## Shutdown

`poweroff` and `reboot` (or `svc poweroff`) ask init: it stops every unit
(a unit with `stop_signal` gets it and up to its `stop_timeout`; the others'
jobs are ended; up to 2 s to go; what is still there then is ended), then logd last so that it records
the rest, then every filesystem writes everything out and is marked clean
(step 17), then the power. The next boot's `logs -b -1` ends with "the
services have stopped; writing out the disks".

## The system log

**logd** serves `/svc/log` and writes `/var/log/system.log`: one message a
line, tab-separated fields `TIME BOOT PRIORITY TAG PID UID MESSAGE` (TIME
in UTC with milliseconds, BOOT the boot's number from
`/var/log/boot.count`, PRIORITY syslog's 0-7). The file is root's, group
`adm` (4), mode 0640. At 1 MiB it is rotated: `system.log.1` (newest) to
`.4`, so the log takes at most 5 MiB.

Messages come from

- **services**: their output (above);
- **programs**: `syslog()` (libc) and `logger` send `RX_LOG_OP_WRITE`
  messages; logd records the sender's pid and uid as the kernel gives them,
  and the tag they chose (only root may use `kernel` and `init`);
- **init**: starts, exits, restarts, failures, shutdown (tag `init`;
  messages from before logd was up are kept and sent then);
- **the kernel**: its log (what `dmesg` shows), read every half second;
  the boot's messages are in the first read, with logd's start time.

authd also logs su, sudo and passwd there (as well as `/var/log/auth.log`).

**logs** reads the files, oldest first: `-u UNIT` (or `-t`), `-k` (the
kernel, this boot), `-b [N]` (this boot, `-1` the one before), `-p PRIO`,
`-g TEXT`, `--since`/`--until` (dates, `today`, `-10min`), `-n N`, `-r`,
`-f` (follow), `-o short|short-iso|json|cat`, `--list-boots`,
`--disk-usage`. Root and group adm may read the log; others are told so.

On the live image the log is on tmpfs, so it lasts one boot; on a disk
root it lasts across boots.

## The protocol

`svc` sends `rx_svc_req_t {op = RX_SYSTEM_OP_SVC, cmd, name}` to
`/svc/system`. The reply is an i32 status and text: for `RX_SVC_LIST` a
`target` line and one line per unit (`RX_SVC_LIST_FIELDS` tab-separated
fields: name, state, enabled, pid, since, starts, last exit, targets, user,
type, restart, exec, description, reason), for `RX_SVC_STATUS` the unit's
line, for the others a message. LIST and STATUS are anyone's; START, STOP,
RESTART, ENABLE, DISABLE, RELOAD, RESET_FAILED and ISOLATE are root's
(`-EPERM`).

## Not done (yet)

- No per-user scheduled jobs (system units only, S5); no socket activation; no readiness
  notification other than `ready=` (a service path).
- Units have no resource limits, no sandboxing beyond their user; a unit's
  user is not checked for being a system account.
- logd keeps no index: `logs` reads every file (at most 5 MiB); the
  kernel's messages have logd's time, not the kernel's.
- If logd restarts, the services started before keep writing to their old
  sockets (lost) until they restart.
- `svc isolate` from the rescue shell ends that shell before `svc` can
  print.
- A filesystem mounted by hand from a session runs its server in the
  session's job: logging out ends it (the mounts of `/etc/fstab` are
  safe: `keep_processes`).

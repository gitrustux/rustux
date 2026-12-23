# Rustux Userspace: C Library, Console and Programs

How programs start, print, read input, use files, run threads and start
other programs (checklist steps 7, 8, 10 and 11). System calls are in
`SYSCALL.md`, the filesystem service and its protocol in `FS.md`, Rust
programs in `RUST.md`, the commands in `/bin` in `COMMANDS.md`.

## Layout

| Path | Contents |
|------|----------|
| `userspace/libc/include/` | Headers: `stdio.h`, `stdlib.h`, `string.h`, `ctype.h`, `errno.h`, `unistd.h`, `fcntl.h`, `dirent.h`, `limits.h`, `assert.h`, `time.h`, `pthread.h`, `sched.h`, `signal.h`, `spawn.h`, `termios.h`, `poll.h`, `getopt.h`, `dlfcn.h`, `sys/` (`types`, `stat`, `time`, `utsname`, `wait`, `mman`, `ioctl`, `uio`, `random`, `syscall`), and `rustux/` (system calls, processargs, console and file protocols, spawning, services, the device and block protocols) |
| `userspace/libc/src/` | The library: startup, file descriptors, files and directories (`fs.c`), the ELF loader (`spawn.c`), threads and TLS (`thread.c`), `posix_spawn`/`waitpid` (`pspawn.c`), the rest of POSIX (`posix.c`), stdio, `printf`, `malloc`, environment, strings, numbers, time |
| `userspace/libc/rustux.ld` | Linker script for programs (static, loaded at 1 MiB with their ELF headers) |
| `userspace/c-progs/` | One program per `.c` file: `init`, `shell`, commands, tests; `keymap.h` (layouts, for `inputd`) and `lineedit.h` (the shell's line editor) |
| `userspace/rust/` | Rust programs, one Cargo package each (`RUST.md`) |
| `userspace/bin/` | The built programs (committed); `build.rs` puts each in the boot image, served as `/bin/<name>` |
| `userspace/build.sh` | Builds the library and every C program into `bin/` |
| `userspace/build-rust.sh` | Builds the Rust programs into `bin/` |

Build after changing C code: `userspace/build.sh` (needs any x86-64 `gcc`
and `ar`), then rebuild the kernel. A new program is just a new `.c` file
in `c-progs/` with a `main`. `ARCH=aarch64 userspace/build.sh` builds the
same for aarch64 with clang and lld into `userspace/build/aarch64/bin/`
(not committed; `docs/PORTING.md`).

## Program start

The kernel starts a program at `_start` (`libc/src/crt0.c`) with the
bootstrap channel in the first argument register (RDI on x86-64, x0 on
aarch64). The library reads the one message on it
(processargs format, see `SYSCALL.md`), then:

- keeps the standard handles in `rx_proc_self`, `rx_thread_self`,
  `rx_job_default` and `rx_vmar_root` (`<rustux/process.h>`);
- sets up the main thread's thread-local storage (below);
- puts `PA_FD` handles behind their file descriptors and `PA_NS_DIR` as
  the namespace root; takes the current directory from `$PWD`;
- keeps every other handle for `rx_take_startup_handle(info)`;
- builds `argv` and `environ`, sets up stdio, runs the constructors
  (`.init_array`, with `argc, argv, envp`), calls `main(argc, argv, envp)`
  and passes its return value to `exit()`.

## File descriptors

Each fd is a handle plus a kind (`libc/src/fd.c`):

| Kind | Handle | `read` | `write` |
|------|--------|--------|---------|
| console | channel to the console service | one typed line at a time (raw mode: the keys as typed); 0 at end of input | `WRITE` messages of up to 4 KiB |
| log | debug log (`init` only) | not supported | `debuglog_write` |
| file | connection to `fsd` (file or directory) | `READ` requests | `WRITE` requests |
| pipe | socket | waits for bytes; 0 when the writer is gone | waits for room; `EPIPE` when the reader is gone |
| network socket | its data socket once connected (TCP), and a connection to netd | as a pipe (TCP) or one datagram (UDP); `docs/NETWORK.md` | as a pipe (TCP) or one datagram |

`read`, `write`, `close`, `lseek`, `dup`, `dup2`, `pipe`, `pipe2`,
`fstat`, `isatty`, `fcntl` (`F_GETFD`/`SETFD`/`GETFL`/`SETFL`/`DUPFD`),
`ioctl` (terminal modes and size, `FIOCLEX`), `poll` (consoles and pipes
wait; files are always ready), `readv`/`writev`, `pread`/`pwrite` and
`fsync` work on fds. Path calls: `open`, `creat`, `stat`, `access`,
`mkdir`, `unlink`, `rmdir`, `rename`, `remove`, `truncate`, `chdir`,
`fchdir`, `getcwd`, `realpath`, the `*at` calls (`openat`, `fstatat`,
`unlinkat`, `mkdirat`, `renameat`; a file fd remembers its path),
`opendir`/`fdopendir`/`readdir`/`closedir`; stdio has `fopen`, `fdopen`,
`fclose`, `fseek`, `ftell`. `struct stat` and `struct dirent` have musl's
layout (Rust's std reads them). The current directory is a path kept by the
library (and in `$PWD`, so children start there); relative paths, `.` and
`..` are resolved against it before a request goes to `fsd`.

There are no signals: a program writing to a pipe whose reader has ended
gets `EPIPE` from `write`.

## Console

`init` is the console service. Programs' fds 0-2 are copies of one channel
handle; `init` holds the other end.

- **Output:** each `write` sends `[u32 op = 1][bytes]`; `init` prints it on
  the screen.
- **Input, cooked mode** (the default): `init` edits the typed line:
  printable characters are echoed, Backspace removes one character, Ctrl+W
  a word, Ctrl+U the whole line. Enter sends `[u32 op = 2][line + '\n']`
  to whoever reads the console. Ctrl+D sends the line without a newline,
  or an empty message (end of input) on an empty line.
- **Input, raw mode:** each key's bytes as it is typed: characters in
  UTF-8, xterm escape sequences for arrows and function keys
  (`SYSCALL.md`, "Console and keyboard input"). A program switches with
  `tcsetattr()` (`<termios.h>`: `ICANON`, `ECHO`, `ISIG`, `ICRNL`; `VMIN`
  0 with `VTIME` makes `read` wait at most VTIME tenths of a second) or
  `cfmakeraw()`; `tcsetattr` sends `[u32 op = 3][u32 lflag][u32 iflag]`.
  The mode belongs to the console, not the program: the shell sets cooked
  mode before it starts one. `ioctl(fd, TIOCGWINSZ)` gives the terminal's
  size (the channel's `TTY_SIZE` property; the screen's for the text
  console). The line discipline is in the C library (`<rustux/ldisc.h>`,
  DESKTOP.md step F7), shared by init and pseudo-terminals
  (`posix_openpt`, `APPS.md`).
- **Keyboard layouts:** `/etc/keymap` names the layout (`us` built in;
  `de` and `uk` in `/usr/share/keymaps`, a text file per layout, format in
  `c-progs/keymap.h`), applied by the input service `inputd` (desktop step
  F3, `INPUT.md`). The shell's `loadkeys NAME` changes it.
- **Screen:** a VT100/xterm terminal (colours, cursor movement, the
  alternate screen, UTF-8 with box drawing and accented letters);
  Shift+PgUp/PgDn scroll back 500 lines.
- **Ctrl+C:** `init` drops the typed line and raises
  `RX_CONSOLE_SIGNAL_INTERRUPT` (`USER_SIGNAL_0`) on the programs' end. The
  shell, waiting for its program, kills it, clears the signal and throws
  away unread input. Programs don't see the signal themselves (no Unix
  signals).


## Starting programs

```c
#include <rustux/process.h>

char *argv[] = { "echo", "hello", 0 };
rx_handle_t proc;
if (rx_spawn("/bin/echo", argv, NULL /* our environment */, RX_SPAWN_CLONE_ALL,
             NULL, 0, &proc) == RX_OK) {
    int64_t code = rx_wait_process(proc);
}
```

`RX_SPAWN_CLONE_STDIO` gives the child fds 0-2 (a file fd becomes a new
connection to the same open file, sharing its offset);
`RX_SPAWN_CLONE_NS` gives it a connection to our namespace root;
`RX_SPAWN_CLONE_ALL` is both. Extra handles are passed as
`rx_spawn_handle_t { info, handle }` (moved into the child).
`rx_spawn_etc` starts the child in a given job (the shell puts each
pipeline in its own job, so Ctrl+C can end all of it), `rx_spawn_image`
from an ELF image in memory (init starts `fsd` this way).

POSIX programs use `posix_spawn`/`posix_spawnp` (`<spawn.h>`; file
actions `adddup2`, `addclose`, `addopen` and `addchdir_np` shape the
child's fds 0-2 and its directory; other fds are not passed on, as if all
were close-on-exec), `waitpid`/`wait` (`WNOHANG`; a killed child reads as
`SIGKILL`, a crashed one as `SIGSEGV`) and `kill` (any signal but 0 ends
the process). A pid is the process's koid. `fork` and `exec` are below.

A file that starts with `#!` is a script: `rx_spawn` (and so
`posix_spawn`) starts the interpreter named on that line, with one
optional argument, the file's path and the arguments (`#!/bin/sh` runs it
with the shell).

A program runs as the user its starter runs as, and only if that user
may execute the file (an x bit for it; root: any x bit) (step 17).
`rx_spawn_as(job, &creds, ...)` (root only) starts it as another user:
`login`, `authd` for `su` and `sudo`, and init for services, do. `getuid`, `setuid`,
`setresuid`, `getgroups`, `setgroups`, `initgroups`, `umask` work on the
kernel's credentials; `crypt` (SHA-512, `$6$`), `getspnam` and the other
`<shadow.h>` calls, and `getpass` are there (docs/USERS.md).

`syslog()`, `vsyslog()`, `openlog()`, `closelog()` and `setlogmask()`
(`<syslog.h>`, step 18) send messages to logd over `/svc/log`; the tag is
the `openlog` ident or `program_invocation_short_name` (argv[0]'s last
part, as glibc has it). A service's stdout and stderr are already in the
log (docs/SERVICES.md).

## fork and exec

Since 2026-12-03 (the server stack: nginx's workers, PHP's children;
`libc/src/fork.c`, the kernel's `process_fork`, `SYSCALL.md`); copy-on-write,
exec in place, signals and descriptors over socketpairs since 2026-12-08
(SV2b):

- **`fork`** (and `vfork`, the same) copies the process: its memory
  (**copied on write**: both share the pages until one of them writes a
  page, so a fork of a large process is quick and costs little memory;
  `mmap(MAP_SHARED | MAP_ANONYMOUS)` memory is shared, for a server's
  processes to share state), its open files (shared as on Unix: one open
  file, one offset; each process gets its own connection to the filesystem
  service), pipes, the console, network sockets (a listening socket's
  connections are each accepted by one of the processes accepting on it; a
  connection's bytes can be read and written by both), the namespace, the
  directory, the environment, the signal handlers and mask. The child has
  only the calling thread; the C library's locks are held across the fork,
  and `pthread_atfork` handlers run. `getppid` gives the parent's id (the
  kernel records who made each process, forked or spawned). The parent can
  `waitpid` and `kill` its forked children like spawned ones.
- **`execve`** (and `execv`, `execvp` searching `PATH`, `execl`, `execlp`,
  `execle`) runs the program **in this process** (the kernel's
  `process_exec`): the same process id, parent, job, credentials and signal
  mask; the open files without `FD_CLOEXEC` (files, pipes, socketpairs,
  the console; 16 at most; network sockets and pseudo-terminals are not
  passed), the directory and the environment given; other threads end;
  handlers go back to their defaults (ignored signals stay ignored). Whoever
  waits for the process gets the program's status. A program that cannot
  be started makes `execve` return -1 (`ENOENT`, `ENOEXEC`, ...) as on Unix.
  (Until SV2b the program started as a new process and this one waited
  for it.)
- **Descriptors over a socketpair** (`sendmsg`/`recvmsg` with
  `SCM_RIGHTS`): files, pipes, socketpair ends and the console pass to the
  process at the other end (a channel beside the socket carries them; they
  come with the next `recvmsg`). Not over network sockets, and network
  sockets and pseudo-terminals do not pass (`EOPNOTSUPP`). The same
  over `AF_UNIX` sockets bound to a path (2026-12-09, `NETWORK.md`).
- `fcntl(F_SETOWN)` and `ioctl(FIOASYNC)` are accepted (no `SIGIO` is
  sent).

`forktest` (`fork.sh` in `runtests`) checks it all.

## Signals

POSIX signals since 2026-12-08 (SV2b; the kernel's half in `SYSCALL.md`
"Signals"; `libc/src/posix.c`):

- **Sending**: `kill(pid, sig)` (`-pid` is pid: no process groups; 0 this
  process), `raise`, `pthread_kill`, the `kill` command (still ends a
  process at once whatever the signal it is given). SIGKILL ends a process
  at once. SIGSTOP stops it, and so do SIGTSTP, SIGTTIN and SIGTTOU when
  not handled or ignored; SIGCONT lets it go on (2026-12-23, job control):
  each thread stops on its way back to user mode, so one blocked in a call
  stops when the call returns. No process groups: the shell signals each
  process of the job itself.
- **Default actions**: SIGCHLD, SIGCONT, SIGURG and SIGWINCH are ignored;
  every other signal ends the process (`WIFSIGNALED`, `WTERMSIG`), as on
  Linux (no core files).
- **Handlers** (`sigaction`, `signal`; `SA_SIGINFO`, `SA_RESETHAND`,
  `SA_NODEFER`, `sa_mask`) run on a thread that does not block the signal,
  **when it waits**: in `poll`, `select`, `ppoll`, `epoll_wait`,
  `nanosleep`, `sleep`, `usleep`, `clock_nanosleep`, `pause`,
  `sigsuspend`, `waitpid`, `sigwait`. Those calls then return `EINTR`
  (`nanosleep` with the time left). A thread that never waits so (a loop
  that only computes) runs the handler at its next such wait: the kernel
  does not interrupt a running thread. A blocked read or write on a pipe,
  a file or a socket is not interrupted either (as if `SA_RESTART`).
- **Masks**: `sigprocmask`, `pthread_sigmask` (per thread, inherited by
  new threads, `fork` and `exec`); a signal blocked by every thread waits
  until one unblocks it (its handler runs then) or `sigwait`,
  `sigwaitinfo`, `sigtimedwait` take it. `sigsuspend` sets a mask for its
  wait. `sigpending` reports none.
- **SIGALRM**: `alarm`, `setitimer`/`getitimer` with `ITIMER_REAL` (a
  thread of the C library's own waits for a kernel timer and sends it);
  not `ITIMER_VIRTUAL` or `ITIMER_PROF`. Not inherited by `fork`.
- **SIGCHLD**: the C library's own: a child it started (fork, posix_spawn,
  spawn) ending runs its handler in those waits.
- **Faults** (W6): SIGSEGV, SIGILL, SIGFPE, SIGBUS and SIGTRAP from the
  CPU go to their handlers at once, on the faulting thread, with the
  registers (`<ucontext.h>`); `docs/SYSCALL.md` "Exceptions".
- Services: a unit's `stop_signal` and `reload_signal` (`SERVICES.md`):
  `svc reload nginx` sends SIGHUP.

`sigtest` (`signals.sh` in `runtests`): faults and signals sent.

## Threads

`<pthread.h>`: `pthread_create`/`join`/`detach`/`exit`/`self`, attributes
(stack size, detached), keys with destructors, `pthread_once`, mutexes
(normal, recursive, error-checking), condition variables (with
`timedwait` on either clock), `sched_yield`. Each thread gets one mapping
for its stack (256 KiB unless set), its copy of the program's
thread-local storage (`__thread`, Rust's `thread_local!`) and its control
block; the FS base points at the block (`object_set_property`,
`SYSCALL.md`). `errno` is per thread.

The kernel has no futex call: futexes are emulated in the library (a
queue of waiting threads per address, each waiting on an event of its
own), and `syscall(SYS_futex, ...)` answers the `FUTEX_WAIT`, `WAIT_BITSET`
and `WAKE` calls Rust's std makes (`syscall` also does `SYS_getrandom` and
`SYS_gettid`; anything else is `ENOSYS`). `malloc` and the filesystem calls
are thread-safe, and so is stdio (2026-12-21): every `FILE` has a
recursive lock that each call takes once (a `printf`'s line comes out
whole when threads print at once), `flockfile`, `ftrylockfile` and
`funlockfile` hold it across calls, and the `_unlocked` forms
(`getc_unlocked`, `putc_unlocked`, `fputs_unlocked`, `fwrite_unlocked`,
`fread_unlocked`, `fgets_unlocked`, `fflush_unlocked`, ...) take none. In a
fork's child every stream is unlocked again; at exit, and in
`fflush(NULL)` for the streams from `fopen`, a stream another thread holds
is not waited for (it is that thread's to flush).

## epoll and eventfd (2026-12-07, W4c)

`<sys/epoll.h>` and `<sys/eventfd.h>`, Linux's interface and numbers
(`libc/src/epoll.c`), so mio, tokio and the Rust crates on them (hyper,
and through them Servo's networking) run unchanged on Rustux:

- **`eventfd`**: a counter in the library and an event object signalled
  (`RX_USER_SIGNAL_0`) while it is not zero; reads take all of it, or 1
  with `EFD_SEMAPHORE`; `EFD_NONBLOCK`; poll and epoll see it readable.
- **`epoll_create1`, `epoll_ctl`, `epoll_wait`, `epoll_pwait`**: the set
  is a list in the library; `epoll_wait` polls its fds with poll's own
  code (any number of them, 16000 at most) and also waits on the set's
  event, which `epoll_ctl` signals, so a set changed by another thread
  (tokio registers sockets while its driver waits) is looked at again at
  once. Level-triggered by default; `EPOLLONESHOT` turns an entry off
  once reported until `EPOLL_CTL_MOD`; `EPOLLET` reports each direction
  (in, out, hang-up) once and then leaves that direction out until the
  program uses the fd again (every call naming an fd bumps its epoch:
  the read or write that ends in `EAGAIN`, as the edge-triggered contract
  asks), which can give an extra report after a partial read but never
  misses one for a program that reads until `EAGAIN`. Closing an fd
  takes it out of every set.
- `poll` (and so `epoll`) no longer fails or crashes when another thread
  closes an fd it is waiting on: that fd reads as `POLLNVAL` (sockets are
  kept alive meanwhile).

Not yet: the state is per process (an eventfd or epoll set copied by
`fork` is a copy, not shared); `EPOLLEXCLUSIVE` is accepted and ignored;
an epoll set inside `poll` is looked at every 10 ms. `epolltest` and
`iotest` (tokio: timers, 64 TCP clients on 4 worker threads, a task woken
from another thread, channels) in `runtests` (`epoll.sh`).

**Files mapped** (`mmap` of a file descriptor, same step): the file's
bytes are copied into fresh memory when it is mapped, which is exact for
`MAP_PRIVATE` and for shared mappings that are only read (Rust's
`memmap2`, fonts, read-only databases); a shared writable mapping of a
file (writes going back to it) is refused with `ENODEV`.

## Other POSIX calls

`mmap` (anonymous memory; files copied in, 2026-12-07), `munmap`, `mprotect`; `sysconf`,
`getauxval` (page size), `getrandom`/`getentropy` (RDRAND mixed with the
clocks), `getopt`/`getopt_long`, `strtod`, `posix_memalign`, `strerror_r`.
Signals: "Signals" above (SV2b). `mmap`'s anonymous memory may be made
executable with `mprotect` (a JIT's code), as on Linux. User ids are all 0 (root) until step 17.
`dl_iterate_phdr` reports the program's own headers; `dlopen`/`dlsym`
find nothing (no dynamic linking).

Users and groups come from `/etc/passwd` and `/etc/group` (`getpwuid`,
`getpwnam`, `getgrgid`, `getgrouplist` and the `_r` forms; one user,
root). `setlocale` knows "C" and UTF-8 locales; `nl_langinfo(CODESET)` is
UTF-8. `statfs`/`fstatfs` ask the file's filesystem (`STATFS`): memory for
tmpfs, clusters for FAT. `<sys/mount.h>` has `rx_mount` (hand a
filesystem server's root connection to `fsd`), `umount`, `umount2`
(`MNT_FORCE`) and `rx_statfs_fd` (step 14, `FS.md` "Mounts"); `sync`
asks every mounted filesystem to write out what it has. Step 15:
`symlink`, `readlink`, `link`, `lstat`, `realpath` (follows links),
`fstatat(AT_SYMLINK_NOFOLLOW)`, the `*at` forms, `chown`/`fchown`/
`lchown` (owners are stored on ext2; not enforced until step 17),
`utimensat`/`futimens`/`utimes` set the access time too, and
`rx_fs_shutdown_all` (`poweroff`, `reboot`). `chmod`, `utimensat`,
`futimens`, `utimes` change modes and modification times (`fsd`'s
`SETATTR`; owners are always root). `umask` (022) is applied to new files
and directories. `<math.h>` has the usual functions on the x87 unit
(`sqrt`, `pow`, `exp`, `log`, `log2`, `log10`, `sin`, `cos`, `floor`,
`fmod`, ...). `sem_*` semaphores, `getrlimit`, `sysinfo`, `clock_getres`.
Services and devices (step 12): `rx_service_connect`/`rx_service_publish`
(`<rustux/service.h>`, `FS.md`); `rx_dev_call`, `rx_devmgr_connect`,
`rx_block_open`, `rx_block_call` (`<rustux/device.h>`,
`<rustux/block.h>`, `DRIVERS.md`); the driver calls in
`<rustux/syscalls.h>` (physical and contiguous VMOs, BTIs, MSI, ACPI
tables, `rx_inw`/`rx_inl`/`rx_outw`/`rx_outl`).
Disks (step 13): `rx_block_list`, `rx_block_info`, `rx_block_read`,
`rx_block_write`, `rx_block_simple` (`<rustux/device.h>`); serving a disk
(`<rustux/blockdev.h>`), driver helpers (`<rustux/driver.h>`), GPT and
MBR tables (`<rustux/gpt.h>`), filesystem signatures
(`<rustux/fsprobe.h>`); see `DRIVERS.md`.
Linux interfaces with nothing behind them fail so callers fall back:
`inotify`, `epoll`, `eventfd`, `sendfile`, `splice` (`ENOSYS`), IPv6
sockets (`EAFNOSUPPORT`); extended attributes are empty. IPv4 sockets are
in `net.c` (network step D2, `docs/NETWORK.md`).

The loader (`libc/src/spawn.c`) checks the file is a static x86-64 ELF,
maps each page with its segment's permissions, maps a 256 KiB stack at
the top of the address space and starts the first thread with the
processargs message. A program in the boot image is not read: `fsd`
hands over the image's VMO (`GET_VMO`, `FS.md`) and the loader maps its
code and read-only data straight from it (shared by every process running
it; only writable segments are copied). That makes starting a program
from `/bin` take a few milliseconds whatever its size.

## The shell

`userspace/c-progs/shell.c` (also `/bin/sh`): a POSIX-style shell with
pipelines, lists, redirections and here-documents, `if`/`while`/`until`/
`for`/`case`, functions, `$(...)`, `$((...))`, `${...}` forms, file name
patterns, and the usual built-ins (`cd`, `export`, `read`, `test`, `local`,
`source`, `eval`, `set -e`/`-x`, ...); `man shell` lists it all. It runs
scripts (`shell FILE`, `shell -c`, `#!/bin/sh`), commands from a pipe or
file on standard input, or interactively at the console.

Interactively: line editing (`lineedit.h`; arrows, Home/End, Ctrl+A/E/B/F,
Ctrl+Left/Right and Alt+B/F by word, Backspace, Delete, Ctrl+D, Ctrl+W,
Ctrl+U, Ctrl+K, Ctrl+L), history with Up/Down (the last 200 lines; since 2026-12-09 kept in
`~/.shell_history`, 0600, so they are there after a restart: `HISTFILE=`
names another file, an empty `HISTFILE` keeps none, a line starting with
a space is not written, `history -c` forgets them all; was: not kept
across reboots), Tab completion of commands and paths (a second Tab lists
the choices). An unfinished command (an open `if`, quote or trailing `|`)
continues on the next line after `> `. The console is in raw mode while a
line is typed and in cooked mode while programs run. Ctrl+C ends what runs
in the foreground (programs, and loops in the shell itself) and sets `$?`
to 130. Exit codes of killed (137) and crashed (139) programs are printed.

There is no `fork`: the shell runs built-ins, functions and compound
commands itself, and starts programs with `rx_spawn`, each command line in
a job of its own. A pipeline of programs runs them at the same time,
connected by pipes. Since 0.2.62 (S1) a pipeline with a built-in,
function or compound command in it runs all at the same time too: each
such part but the last in a child shell (`/bin/shell -c`, given the
shell's variables that are not exported, its functions, aliases, `-e` and
`-x`, its arguments, `$$` and `$?`: what a forked subshell would have),
the last part in the shell itself, so `... | read v` and
`... | while read l; do n=$((n+1)); done` still set the shell's variables
(as ksh and zsh, unlike bash). A part whose reader has gone stops at its
next write, with status 141 (as a writer killed by SIGPIPE): `while true;
do echo y; done | head -1` ends. Traps are not passed (a subshell's are
reset). A part with a here-document still runs as before, the parts one
after another through files in `/tmp` (scripts/run-shell-pipe-test.sh).
A redirection after a compound command (`while read l; do ...; done <
FILE`, `if ...; fi > FILE`) applies to the whole command (before 0.2.62 it
was ignored, and such a loop read the console).
`( ... )` runs in the shell with its variables,
directory and options restored afterwards; `$(...)` captures through a
file in `/tmp`. A program started with `&` runs on but is not followed
(`wait` does nothing). **Job control** (2026-12-23): Ctrl+Z (the line
discipline raises `RX_CONSOLE_SIGNAL_SUSPEND`, as Ctrl+C the interrupt)
stops the programs in the foreground with SIGSTOP and keeps them as a job
("[1]+  Stopped   sleep 300", `$?` 148); `jobs` lists them, `fg [%N]`
continues one in the foreground (keeping its number), `bg [%N]` in the
background; a finished one is told ("Done") before the next prompt, and
stopped jobs end with the shell. Not yet: a program in raw mode (`less`,
`edit`) does not get its mode back after `fg` until it sets it again
(the shell cannot read the console's mode), commands run in the shell
itself (built-ins, loops) cannot be stopped, and programs started with
`&` are not jobs.

## Commands in `/bin`

`COMMANDS.md` lists them: uutils coreutils and findutils, the Rustux
`tools` (`grep`, `less`, `edit`, `tar`, `gzip`, `man`, `diff`), the system
commands and the tests. `help` at the shell gives the short list, `man
NAME` or `NAME --help` the details.

## Time

`time`, `clock_gettime` (`CLOCK_REALTIME`, `CLOCK_MONOTONIC`),
`gettimeofday`, `nanosleep`, `gmtime`/`localtime` (and `_r`), `mktime`,
`timegm`, `strftime`, `ctime`/`asctime`, `clock` (CPU time).

The wall clock comes from the hardware real-time clock at boot. The time
zone is `$TZ`, else `/etc/timezone`: either a POSIX rule
(`CST6CDT,M3.2.0,M11.1.0`) or a zone name looked up in
`/usr/share/zoneinfo/zones` (about 70 common zones with today's rules; no
history of past changes). Both files come from `files/` in the kernel
repository (served under `/boot` and copied to `/etc` at start, so they can
be changed until the next boot).

**A computer that also runs Windows** keeps local time in its hardware
clock. Put `LOCAL` on the third line of `files/etc/adjtime` and the zone
in `files/etc/timezone` (for example `America/Chicago`), rebuild the
image, and `init` corrects the clock at start.

Other system calls in the library: `uname` (kernel version, host name from
`/etc/hostname`), `gethostname`, `getpid` (the process koid).

## Limits for now

- `printf` formats floating point with long double arithmetic: exact to
  about 18 significant digits. `strtod` likewise.
- Every character on the screen is one column wide (no double-width
  characters); the line editor assumes the same.
- Up to 1024 file descriptors (64 until 2026-11-27: a browser on a heavy
  site ran out); arguments and environment together up to
  32 KiB; programs up to 64 MiB.
- No symbolic links (`ln -s` fails) or hard links (`ln` fails), no file
  locking, no `fork`/`exec` (programs are
  started with `rx_spawn` or `posix_spawn`), no Unix signals, IPv4 sockets only,
  files mapped as copies only (no shared writable file mappings), no guard pages below
  thread stacks.
- `stdout` to a file or pipe is fully buffered (flushed at exit or when the
  buffer fills), as on Unix.

## Ported libraries (2026-11-26)

Programs that need more than the C library (the web browser) link against
libraries from elsewhere, built for Rustux in `userspace/ports/` (its
`README.md`): zlib, mbedTLS, nghttp2, Brotli's and Zstandard's decoders,
libcurl, libpng, libjpeg-turbo, FreeType and NetSurf's libraries, into
`userspace/build/sysroot/`. The C library gained what they need:
`setjmp`/`longjmp`, the `scanf` family, `iconv` (musl's), `<libgen.h>`,
`scandir`, `strtof`, `<endian.h>`, the full `<inttypes.h>`, and, for
NetSurf's JavaScript (2026-12-02), `<sys/param.h>`, `strptime` (POSIX's
fields, the C locale) and `cbrt`/`cbrtf`. `libctest` checks them.

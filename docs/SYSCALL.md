# Rustux Kernel - System Call Reference

**Version:** 0.3.0
**ABI Version:** Stable v1
**Date:** 2026-11-01

---

## Table of Contents

1. [Overview](#overview)
2. [Calling Convention](#calling-convention)
3. [Error Handling](#error-handling)
4. [System Call Reference](#system-call-reference)
5. [Implementation Status](#implementation-status)
6. [Example](#example-start-a-child-process-and-talk-to-it)

---

## Overview

The Rustux system call interface provides a stable, cross-architecture ABI for userspace programs to interact with the kernel. The design follows these principles:

- **Stability:** Syscall numbers and semantics are frozen across architectures
- **Object-based:** All operations work on handles with associated rights
- **Deterministic:** Same inputs → same outputs → same errors
- **No arch leakage:** CPU differences are hidden below the ABI

### Architecture Support

| Architecture | Syscall Instruction | Status |
|--------------|---------------------|--------|
| AMD64 (x86_64) | `int 0x80` (see note below) | ✅ Implemented |
| ARM64 (AArch64) | `svc #0` | ✅ Implemented (step A5b, 2026-12) |
| RISC-V | `ecall` | 🔶 ABI defined; the C library's side written |

Programs never write the instruction themselves: C calls `rx_syscall()` from `<rustux/arch.h>` (through `<rustux/syscalls.h>`), and Rust programs call the C library's `__rx_syscall(n, a, b, c, d, e, f)`. Each architecture has its version in `userspace/libc/include/rustux/arch/`; docs/PORTING.md has the rest.

---

## Calling Convention

### AMD64 (x86_64)

```asm
; System call via `syscall` instruction
mov rax, <syscall_number>  ; Syscall number
mov rdi, <arg1>             ; First argument
mov rsi, <arg2>             ; Second argument
mov rdx, <arg3>             ; Third argument
mov r10, <arg4>             ; Fourth argument
mov r8,  <arg5>             ; Fifth argument
mov r9,  <arg6>             ; Sixth argument
syscall                     ; Enter kernel
; Result in rax
```

**Register Usage:**
- `rax`: Syscall number (in) / Return value (out)
- `rdi, rsi, rdx, r10, r8, r9`: Arguments (in order)
- `rcx`: Return address (saved by `syscall`)
- `r11`: RFLAGS (saved by `syscall`)

> **Current implementation (2026-10-31):** the kernel enters system calls through `int 0x80` (vector 0x80, DPL 3), not the `syscall` instruction yet. The registers are the same: number in `rax`, arguments in `rdi, rsi, rdx, r10, r8, r9`, result in `rax`; all other registers are preserved. Programs built with the `syscall` instruction fault with "invalid opcode".

### ARM64 (AArch64)

```asm
; System call via `svc #0` instruction
mov x8,  <syscall_number>   ; Syscall number
mov x0,  <arg1>             ; First argument
mov x1,  <arg2>             ; Second argument
mov x2,  <arg3>             ; Third argument
mov x3,  <arg4>             ; Fourth argument
mov x4,  <arg5>             ; Fifth argument
mov x5,  <arg6>             ; Sixth argument
svc #0                      ; Enter kernel
; Result in x0
```

**Register Usage:**
- `x8`: Syscall number (in)
- `x0-x5`: Arguments (in order); `x0` is the return value (out)
- All other registers are preserved (the same promise as on x86-64)

### RISC-V

```asm
; System call via `ecall` instruction
li a7,  <syscall_number>    ; Syscall number
mv a0,  <arg1>              ; First argument
mv a1,  <arg2>              ; Second argument
mv a2,  <arg3>              ; Third argument
mv a3,  <arg4>              ; Fourth argument
mv a4,  <arg5>              ; Fifth argument
mv a5,  <arg6>              ; Sixth argument
ecall                       ; Enter kernel
; Result in a0
```

**Register Usage:**
- `a7`: Syscall number (in)
- `a0-a5`: Arguments (in order); `a0` is the return value (out)
- All other registers are preserved (the same promise as on x86-64)

---

## Error Handling

### Return Value Convention

All system calls use a unified return value convention:

```text
Success: Return value in rax/x0/a0 (positive or zero)
Failure: Return negative error code
```

### Error Codes

Errors are returned as the negative of these values (`-10` = `ERR_BAD_HANDLE`).
The C header `<rustux/syscalls.h>` (`userspace/libc/include/rustux/`) defines them as `RX_ERR_*`.

| Error Code | Value | Description |
|------------|-------|-------------|
| `ERR_INVALID_ARGS` | 1 | Invalid argument, or a user pointer that is unmapped, read-only when written, or not in the lower half |
| `ERR_NO_MEMORY` | 2 | Out of memory, or the handle table is full (16384 handles; 1024 until 2026-11-29) |
| `ERR_NOT_IMPLEMENTED` | 3 | Syscall is still a stub |
| `ERR_ACCESS_DENIED` | 4 | The handle lacks a required right |
| `ERR_NOT_FOUND` | 5 | Resource not found |
| `ERR_BUSY` | 6 | Resource busy |
| `ERR_IO` | 7 | I/O error |
| `ERR_INTERNAL` | 8 | Internal kernel error |
| `ERR_NOT_SUPPORTED` | 9 | Operation not supported (unknown options or clock) |
| `ERR_BAD_HANDLE` | 10 | Handle is not valid in this process (never existed, closed, or stale) |
| `ERR_WRONG_TYPE` | 11 | Handle refers to an object of the wrong type |
| `ERR_TIMED_OUT` | 12 | Deadline passed before the signals were seen |
| `ERR_SHOULD_WAIT` | 13 | Operation would block |
| `ERR_PEER_CLOSED` | 14 | The other end of a pair was closed |
| `ERR_BUFFER_TOO_SMALL` | 15 | Output buffer too small |
| `ERR_OUT_OF_RANGE` | 16 | Value out of range |
| `ERR_BAD_STATE` | 17 | Object or process in the wrong state |
| `ERR_ALREADY_EXISTS` | 18 | Something is already there (e.g. a mapping at a specific address) |
| `ERR_CANCELED` | 19 | The wait was cancelled (object destroyed, thread killed) |
| `ERR_NO_RESOURCES` | 20 | A limited resource is used up (all 64 MSI vectors taken) |
| `ERR_IO` | 7 | The device reported an error |
| `ERR_IO_REFUSED` | 21 | The device refused the request (a USB endpoint stalled) |

Checks happen in this order: handle valid (`BAD_HANDLE`), object type (`WRONG_TYPE`), rights (`ACCESS_DENIED`), then arguments.

### Checking for Errors (C)

```c
ssize_t result = syscall(SYS_PROCESS_CREATE, arg1, arg2);
if (result < 0) {
    // Error occurred
    int error_code = -result;
    switch (error_code) {
        case 1:  // ERR_NOT_SUPPORTED
            fprintf(stderr, "Syscall not implemented\n");
            break;
        case 2:  // ERR_NO_MEMORY
            fprintf(stderr, "Out of memory\n");
            break;
        // ... other error codes
    }
} else {
    // Success
    handle_t handle = (handle_t)result;
}
```

### Checking for Errors (Rust)

```rust
let result = unsafe { syscall_process_create(arg1, arg2) };
if result < 0 {
    let error_code = -result;
    match error_code {
        1 => eprintln!("Syscall not implemented"),
        2 => eprintln!("Out of memory"),
        // ... other error codes
        _ => eprintln!("Unknown error: {}", error_code),
    }
} else {
    let handle = result as u32;
    // Success
}
```

---

## System Call Reference

### Process & Thread (0x01-0x0F)

| Syscall | Number | Description | Status |
|---------|--------|-------------|--------|
| `PROCESS_CREATE` | 0x01 | Create an empty process in a job | ✅ |
| `PROCESS_START` | 0x02 | Start a process's first thread | ✅ |
| `PROCESS_GET_CREDS` | 0x03 | A process's credentials: user, groups, umask (step 17; was `SPAWN`, removed in step 8) | ✅ |
| `THREAD_START` | 0x04 | Start another thread in a running process | ✅ |
| `THREAD_EXIT` | 0x05 | Exit the current thread | ✅ |
| `PROCESS_EXIT` | 0x06 | Exit the current process | ✅ |
| `HANDLE_CLOSE` | 0x07 | Close a handle | ✅ |
| `THREAD_CREATE` | 0x08 | Create a thread object in a process | ✅ |
| `TASK_KILL` | 0x09 | Kill a job, process or thread | ✅ |
| `OBJECT_GET_INFO` | 0x0A | Query an object (see topics below) | ✅ |
| `PROCESS_SET_CREDS` | 0x0B | Change one's own credentials, or (root) those of a process not started yet (step 17; was `SPAWN_PROCESS`) | ✅ |
| `OBJECT_GET_CHILD` | 0x0C | A job's child job or process, or a process's thread, by koid | ✅ |
| `OBJECT_GET_PROPERTY` | 0x0D | Read a property (`NAME`, a channel's `TTY_SIZE`) | ✅ |
| `OBJECT_SET_PROPERTY` | 0x0E | Set a property (a thread's `REGISTER_FS`, a channel's `TTY_SIZE`) | ✅ |
| `PROCESS_FORK` | 0x0F | A copy of the calling process (POSIX `fork`; 2026-12-03) | ✅ |

**Model** (Zircon): a **job** holds processes and child jobs. A **process**
owns a handle table and an address space and starts with no threads;
`process_start` runs its first thread. A **thread** is what the scheduler
runs. A process ends when its last thread exits, when it calls
`process_exit`, or when it or its job is killed; then its handles are
closed, its memory is freed, and its handle gets `PROCESS_TERMINATED`
(bit 3). A thread's handle gets `THREAD_TERMINATED` (bit 3) when it stops.
A killed thread that is blocked in the kernel wakes up, abandons the call
and exits before it would return to user mode.

Rights: process = BASIC + READ + WRITE + PROPERTY + ENUMERATE + DESTROY +
SIGNAL + MANAGE_PROCESS + MANAGE_THREAD; thread = BASIC + READ + WRITE +
PROPERTY + DESTROY + SIGNAL + MANAGE_THREAD; job = the process rights +
MANAGE_JOB.

**Program start.** A thread starts with its first two arguments in RDI and
RSI and every other register zero. Every program (`init`, started by the
kernel, and all others, started by the C library's loader) gets a
**bootstrap channel** in RDI holding one message in Fuchsia's processargs
format (`<rustux/processargs.h>`):

| Offset | Contents |
|--------|----------|
| 0 | header: `protocol` 0x4150585d, `version` 0x00010000, `handle_info_off`, `args_off`, `args_num`, `environ_off`, `environ_num`, `names_off`, `names_num` (9 × u32) |
| `handle_info_off` | one u32 info word per handle: type in bits 0-7, argument in bits 16-31 |
| `args_off` | `args_num` NUL-terminated arguments (argv[0] first) |
| `environ_off` | `environ_num` NUL-terminated `NAME=value` strings |

The handles travel with the message in the same order as the info words:
the process itself (`PA_PROC_SELF` 1), its first thread
(`PA_THREAD_SELF` 2), its job (`PA_JOB_DEFAULT` 3) and its root VMAR
(`PA_VMAR_ROOT` 4), then any the parent passed. Other types:
`PA_VMO_BOOTFS` 0x1B (the boot image, `init` only), `PA_NS_DIR` 0x20 (the
namespace root: a connection to the filesystem service, `docs/FS.md`),
`PA_FD` 0x30 (a file descriptor; the argument is the fd number in bits
0-11 and its kind in bits 12-15: 1 console, 2 debug log, 3 file, 4 pipe),
`PA_ROOT_RESOURCE` 0x3F (Fuchsia's `PA_RESOURCE`; `init` and drivers),
`PA_KERNEL_INPUT` 0xE0 (the kernel's input channel, `init` only; Rustux's
own), `PA_USER0` 0xF0 and up for a parent's own handles. (Before step 7 the
message was only a u32 tag per handle, and the resource and input tags were
0x20 and 0x21.) The C library reads the message before `main` runs
(`userspace/libc/src/start.c`) and builds it when it starts a program
(`spawn.c`). The kernel's launcher for init gives a 64 KiB stack (the C
library 256 KiB), ending at the root VMAR's end (`0x7fff_ffff_f000`;
riscv64 `0x3f_ffff_f000`); RSP starts 8 below a
16-byte boundary,
as if `_start` had been called; pass a stack pointer aligned the same way
to `process_start` and `thread_start`.

#### PROCESS_CREATE (0x01)

`process_create(rx_handle_t job, const char *name, size_t name_len, uint32_t options, rx_handle_t *proc_out, rx_handle_t *vmar_out)`

Needs `MANAGE_PROCESS` on the job. `options` must be 0. Returns handles to
the new, empty process and to its root VMAR, through which the creator
maps code and a stack into it. `ERR_BAD_STATE` if the job was killed.

#### PROCESS_START (0x02)

`process_start(rx_handle_t proc, rx_handle_t thread, uint64_t entry, uint64_t stack, rx_handle_t arg1, uint64_t arg2)`

Runs `thread` (from `thread_create` on this process; otherwise
`ERR_ACCESS_DENIED`) at `entry` with RSP = `stack`. `arg1` (0 for none) is
**moved** into the new process, also on failure; the thread finds its new
value in RDI and `arg2` in RSI. Needs `WRITE` on both handles; `arg1` needs
`TRANSFER`. `ERR_BAD_STATE` if the process was already started or has
ended.

#### THREAD_CREATE (0x08)

`thread_create(rx_handle_t proc, const char *name, size_t name_len, uint32_t options, rx_handle_t *out)`

Needs `MANAGE_THREAD` on the process. The thread does not run until
`process_start` or `thread_start`.

#### THREAD_START (0x04)

`thread_start(rx_handle_t thread, uint64_t entry, uint64_t stack, uint64_t arg1, uint64_t arg2)`

Starts another thread in a process that is already running (RDI = `arg1`,
RSI = `arg2`). Needs `MANAGE_THREAD`. `ERR_BAD_STATE` if the thread was
started before.

#### THREAD_EXIT (0x05)

`thread_exit()` — does not return. If it was the process's last thread,
the process ends with return code 0.

#### PROCESS_EXIT (0x06)

`process_exit(int64_t return_code)` — does not return. Other threads of
the process are killed. The return code can be read with
`object_get_info`.

#### TASK_KILL (0x09)

`task_kill(rx_handle_t task)` — a job (all its processes and child jobs;
no new processes can be created in it), a process (return code `-1024`,
`ZX_TASK_RETCODE_SYSCALL_KILL`) or a thread. Needs `DESTROY`. Killing a
task that has already ended does nothing. A process killed by a CPU
exception ends with `-1025`. Since step 17 only root (effective uid 0)
may kill another user's process (or a job holding one):
`ERR_ACCESS_DENIED`.

#### PROCESS_GET_CREDS (0x03), PROCESS_SET_CREDS (0x0B)

`process_get_creds(rx_handle_t h, rx_creds_t *out)`,
`process_set_creds(const rx_creds_t *in, rx_handle_t h)` (step 17)

Each process acts as a user: `rx_creds_t` holds the real, effective and
saved user and group ids, up to 16 supplementary groups and the file
mode creation mask (`umask`). A new process gets a copy of its creator's
(`process_create`); the first one (init) is root.

- `get`: `h` 0 is the calling process; otherwise a process handle
  (`INSPECT`), e.g. for `ps`.
- `set` with `h` 0 changes the caller's own: root may set anything;
  others may only choose among their own real, effective and saved ids
  (and must keep their groups), and may always set the umask.
  `ERR_ACCESS_DENIED` otherwise.
- `set` with a process handle (`WRITE`) sets those of a process that has
  not started yet; only root may (`ERR_ACCESS_DENIED`), and only before
  `process_start` (`ERR_BAD_STATE`). This is how `login`, `su` and
  `sudo` start a program as another user (`rx_spawn_as()` in the C
  library) without changing their own.

The C library's `getuid`, `setuid`, `setresuid`, `getgroups`,
`setgroups`, `initgroups`, `umask` (and the rest) use these.

Handles to another user's process or thread (from `object_get_child` on
a job) get at most `BASIC | ENUMERATE | GET_PROPERTY` (look and wait;
not kill, write or manage), unless the caller is root.

#### OBJECT_GET_INFO (0x0A)

`object_get_info(rx_handle_t h, uint32_t topic, void *buf, size_t size, size_t *actual, size_t *avail)`

Topics (Zircon numbers; structs in `<rustux/syscalls.h>`):

| Topic | On | Right | Writes |
|-------|----|-------|--------|
| `HANDLE_BASIC` 2 | any | — | `{ u64 koid; u32 rights; u32 type; u64 related_koid; }` (koid 0 for objects other than tasks; related: a process's job, a thread's process, a job's parent) |
| `PROCESS` 3 | process | `INSPECT` | `{ i64 return_code; i64 start_time; u32 flags (1 STARTED, 2 EXITED); u32 pad; }` |
| `PROCESS_THREADS` 4 | process | `ENUMERATE` | koids (u64) of its running threads |
| `JOB_CHILDREN` 6 | job | `ENUMERATE` | koids of its child jobs |
| `JOB_PROCESSES` 7 | job | `ENUMERATE` | koids of its processes that have not exited |
| `TASK_STATS` 11 | process | `INSPECT` | `{ u64 mem_mapped_bytes; u64 mem_private_bytes; u64 mem_shared_bytes; u64 scaled_shared; }`: memory committed in the VMOs it maps, each counted once, split into private (VMOs only this process holds) and shared (VMOs also held elsewhere, such as the boot image); `scaled_shared` is 0 |
| `TASK_RUNTIME` 25 | process, thread | `INSPECT` | `{ i64 cpu_time; i64 queue_time; i64 page_fault_time; i64 lock_contention_time; }` ns (only `cpu_time` is measured) |
| `INTERRUPT_MSI` 0x1000 | MSI interrupt | `INSPECT` | `{ u64 address; u32 data; u32 vector; }`: what to program into the device (`ERR_BAD_STATE` for an ISA interrupt) |
| `BTI` 0x1001 | BTI | `INSPECT` | `{ u64 minimum_contiguity; u64 aspace_size; u64 pmo_count; u64 quarantine_count; }`: 4096, all addresses, ranges pinned now, 0 |
| `PROCESS_PARENT` 0x1002 | process | `INSPECT` | `u64`: the koid of the process that made it (`process_create`, `process_fork`), 0 for the kernel's; kept by `process_exec` (SV2b: `getppid`) |
| `PROCESS_THREAD_STATES` 0x1003 | process | `INSPECT` | records of 80 bytes, one a thread, as many as fit: `{ u64 koid; u32 tid; u32 state (0 on a CPU, 1 ready, 2 blocked, 3 other); u32 syscall (its number + 1, 0 none); u32 type waited on (object_wait_one's object type, 0 other); u64 ns in that syscall; u64 ns to its deadline (u64 max none); u64 cpu_ns; char name[32]; }` (2026-12-10, DG1: the `threads` command) |
| `PROCESS_DEVICE` 0x1004 | process | `INSPECT` | `{ u64 interrupts; u64 fired; u64 btis; u64 pmts; u64 pinned_bytes; }`: the interrupt objects and BTIs its handles hold (each counted once), how often those interrupts fired, its pinned ranges and their bytes (2026-12-23, AI7: devctl, labtest's limits) |

For the koid lists (and `PROCESS_THREAD_STATES`), as many koids as fit in `size` are written; `actual`
gets how many, `avail` how many exist. For the others both are 1. A buffer
smaller than the struct gives `ERR_BUFFER_TOO_SMALL`.

CPU time is charged when a thread leaves the CPU and on every timer tick
while it keeps it.

#### OBJECT_GET_CHILD (0x0C)

`object_get_child(rx_handle_t h, uint64_t koid, uint32_t rights, rx_handle_t *out)`
— needs `ENUMERATE`. From a job: its child job or process with that koid;
from a process: its thread. `rights` is `RX_RIGHT_SAME_RIGHTS` (the
object type's default rights that the parent handle has too) or a subset
of them: more than the type's is `ERR_INVALID_ARGS`, more than the parent
handle's `ERR_ACCESS_DENIED` (as Zircon; until 2026-12-22 the type's
rights alone were the cap, so a job handle without `DESTROY` gave
children that could be killed). `ERR_NOT_FOUND` if no such child. `ps` and `kill` walk the job tree with it. The look handle that init gives anyone
(`RX_SYSTEM_OP_JOB_LOOK`) has no `DESTROY`, so since then the processes
it reaches cannot be signalled through it: `kill` then asks init
(`RX_SYSTEM_OP_SIGNAL`, 2026-12-23), which sends the signal when the caller
may (root, or the process's own user, the kernel's own rule), never to
init itself. Apps cannot reach `/svc/system`.

#### OBJECT_GET_PROPERTY (0x0D)

`object_get_property(rx_handle_t h, uint32_t property, void *buf, size_t len)`
— needs `GET_PROPERTY`. `PROP_NAME` (3): a process's name (a thread
gives its own if it was given one, else its process's), NUL-terminated, at most 31 bytes. `PROP_TTY_SIZE`
(5) of a channel, with `READ` (channels have no property rights): the
terminal size, `uint16_t` columns then rows (0, 0 if never set), the same
on both ends (DESKTOP.md step F7, `APPS.md`).

#### OBJECT_SET_PROPERTY (0x0E)

`object_set_property(rx_handle_t h, uint32_t property, const void *value, size_t len)`
— `PROP_TTY_SIZE` (5) on a channel, with `WRITE`: `value` is `uint16_t`
columns, rows (`len` 4), set for both ends (a pseudo-terminal's
`TIOCSWINSZ`; init sets the text console's). Else it needs `SET_PROPERTY`:
`PROP_NAME` (3) on a thread, its name (up to 31 bytes; the C library's
`pthread_setname_np` sets it, 2026-12-10); `PROP_REGISTER_FS` (4) on a thread, as in
Zircon: `value` points to a `uint64_t`, the thread's FS base (`len` 8). The
C library points it at the thread's control block, below which the
thread's copy of the program's thread-local storage lies (x86-64 TLS
variant II, `%fs:0` holding the block's own address). It must be a user
address (below the root VMAR's end), else `ERR_INVALID_ARGS`. The kernel
keeps it with the thread and loads it (`IA32_FS_BASE`) whenever the thread
is scheduled; for the calling thread, at once. Threads start with 0.

#### PROCESS_FORK (0x0F) ✅

`process_fork(uint32_t options, rx_handle_t *proc_out)` (2026-12-03, the
server stack: nginx's workers, PHP's children; the C library's `fork`,
`USERSPACE.md` "fork and exec") — a new process in the caller's job, a
copy of the caller:

- **memory**: every mapping at the same address with the same
  permissions. A VMO the process maps writable (and not `FORK_SHARE`) is
  copied once, **on write** (since 2026-12-08, SV2b): the copy shares
  every committed page with the original (each page gets one more owner in
  the PMM's page record, and both VMOs mark it), the parent's writable
  mappings of it become read-only, and the first write to such a page in
  either process copies it (a write fault with the page present), or
  keeps it once its other owners have let go. All its mappings in the
  child show the copy; read-only mappings (program text,
  the boot image's files), device memory (physical, contiguous, wired
  VMOs) and mappings made with `FORK_SHARE` (option `1 << 20` of
  `vmar_map`: mmap's `MAP_SHARED`) are shared;
- **handles**: the same values to the same objects (a channel, a socket,
  a VMO is then held by both), except that a handle to the caller's own
  process, its root VMAR, the calling thread or a copied VMO names the
  child's instead. Connections where requests wait for replies must not be
  used by both at once: the C library gives the child its own (filesystem
  connections, through `CLONE`);
- **credentials and name**: copied;
- **one thread**: a copy of the calling thread (its registers, FPU state
  and FS base), which returns from this call with `FORK_CHILD` (1). The
  caller's other threads are not copied.

- **signals** (SV2b): the handled and ignored signals; the thread's
  mask; nothing pending. Its parent (`getppid`) is the caller.

The parent gets 0 and a process handle (`PROCESS` rights) in `*proc_out`.
`options` must be 0. Errors: `ERR_NO_MEMORY` (the copy did not fit),
`ERR_INVALID_ARGS`; the child is then not made.

#### PROCESS_EXEC (0x3A) ✅

`process_exec(rx_handle_t other, rx_handle_t boot, uint64_t entry,
uint64_t sp)` (2026-12-08, SV2b; the C library's `execve`) — the calling
process becomes another program and keeps its koid (its pid), parent,
job, credentials, signal mask and ignored signals. `other` is a process
made with `process_create` and never started (`DESTROY` right), with the
new program already loaded into its address space (the loader of
`rx_spawn`, a stack mapped); `boot` a channel end holding its processargs
message. The kernel ends the caller's other threads (waiting for them, 5
s at most: `ERR_TIMED_OUT`), exchanges the user halves of the two page
tables and the two address spaces' mappings (`swap_user_halves`), closes
every handle of the process but `boot`, which gets a new value, forgets
the fault entry and the signal handlers, sets the thread pointer to 0
and the name to `other`'s, and ends `other` with the old program's
memory. The thread then starts at `entry` with RSP `sp` and RDI the new
`boot` value, all other registers 0 (as a new process's first thread).
Handled in the int 0x80 entry (it changes the registers the return
restores). Returns only on failure: `ERR_WRONG_TYPE`, `ERR_ACCESS_DENIED`
(not `other`'s owner, or the caller itself), `ERR_BAD_STATE` (`other`
was started).

#### SPAWN (0x03) / SPAWN_PROCESS (0x0B) — removed

Until step 8 the kernel loaded `/bin/<name>` from its ramdisk for these
calls. The kernel now holds no files: it starts only `init`, from the boot
image built into it (`boot_image_find` in `src/process/launch.rs`, which
looks up `bin/init`), and hands `init` the whole image as a VMO. Programs
start others with `rx_spawn()` (`<rustux/process.h>`): the C library reads
the ELF file through the filesystem service, loads it with
`process_create`, `vmo_write`, `vmo_replace_as_executable` and `vmar_map`,
and starts it with `process_start` and a processargs message.

#### HANDLE_CLOSE (0x07) ✅

Close a handle. The object is destroyed when its last handle is closed
(closing one end of an event pair sets `PEER_CLOSED` on the other end).
All handles of a process are closed when it exits.

**Arguments:**
- `arg0`: Handle to close (`0` is accepted and does nothing)

**Returns:** 0, or `ERR_BAD_HANDLE`

---

### Memory / VMO (0x10-0x1F)

| Syscall | Number | Description | Status |
|---------|--------|-------------|--------|
| `VMO_CREATE` | 0x10 | Create a virtual memory object | ✅ |
| `VMO_READ` | 0x11 | Copy bytes out of a VMO | ✅ |
| `VMO_WRITE` | 0x12 | Copy bytes into a VMO | ✅ |
| `VMO_CLONE` | 0x13 | Create a snapshot child VMO | ✅ |
| `VMAR_MAP` | 0x14 | Map a VMO into an address space | ✅ |
| `VMAR_UNMAP` | 0x15 | Remove mappings | ✅ |
| `VMAR_PROTECT` | 0x16 | Change mapping permissions | ✅ |
| `VMO_GET_SIZE` | 0x17 | Size of a VMO | ✅ |
| `VMO_REPLACE_AS_EXECUTABLE` | 0x18 | Add `EXECUTE` to a VMO handle | ✅ |
| `VMO_CREATE_PHYSICAL` | 0x19 | A VMO over device memory (drivers) | ✅ |
| `VMO_SET_CACHE_POLICY` | 0x1A | Cached or uncached mappings | ✅ |
| `VMO_CREATE_CONTIGUOUS` | 0x1B | Physically contiguous memory for DMA | ✅ |

A **VMO** is a piece of memory, a whole number of pages long (at most 1 GiB).
Pages are allocated on first write or when mapped; unwritten memory reads
as zero. Rights: BASIC + READ + WRITE + MAP + GET_PROPERTY + SET_PROPERTY
(no EXECUTE: use `vmo_replace_as_executable` to get a handle whose memory
can be mapped executable).

A **VMAR** is a range of a process's address space. A process's root VMAR
is `[0x1_0000, 0x7fff_ffff_f000)` on x86-64 and aarch64 (48-bit
addresses) and `[0x1_0000, 0x3f_ffff_f000)` on riscv64 (Sv39's 39 bits):
all of user space except the first 64 KiB, so null-pointer accesses fault,
and its last page. Programs started by the kernel get
a handle to it in their bootstrap message; `process_create` returns one for
the new process. The program image and stack are ordinary mappings in it.
Mappings without a fixed address go at or above 4 GiB when there is room.
Root VMAR rights: BASIC + READ + WRITE + EXECUTE. A mapping keeps its VMO
alive after the VMO's handles are closed.

#### VMO_CREATE (0x10)

`vmo_create(uint64_t size, uint32_t options, rx_handle_t *out)` — `size`
is rounded up to whole pages; `options` must be 0. `ERR_OUT_OF_RANGE`
above 1 GiB.

#### VMO_READ (0x11) / VMO_WRITE (0x12)

`vmo_read(rx_handle_t h, void *buf, uint64_t offset, size_t len)` (needs `READ`)
`vmo_write(rx_handle_t h, const void *buf, uint64_t offset, size_t len)` (needs `WRITE`)

`ERR_OUT_OF_RANGE` if `offset + len` is past the end of the VMO.

#### VMO_CLONE (0x13)

`vmo_clone(rx_handle_t h, uint32_t options, uint64_t offset, uint64_t size, rx_handle_t *out)`

Like `zx_vmo_create_child` with `ZX_VMO_CHILD_SNAPSHOT` (`options` 0 or 1):
the child starts as a copy of `[offset, offset + size)` (page-aligned
`offset`; bytes past the parent's end are zero) and the two are
independent afterwards. Needs `DUPLICATE` and `READ`. The copy is made at
once (no copy-on-write yet). C: `rx_vmo_create_child()`.

#### VMO_GET_SIZE (0x17)

`vmo_get_size(rx_handle_t h, uint64_t *size)`

#### VMO_REPLACE_AS_EXECUTABLE (0x18)

`vmo_replace_as_executable(rx_handle_t h, rx_handle_t vmex, rx_handle_t *out)`

Replaces the VMO handle by one with the same rights plus `EXECUTE` (the old
handle is closed, also on failure). `vmex` is not checked yet: any process
may do this.

#### VMO_CREATE_PHYSICAL (0x19)

`vmo_create_physical(rx_handle_t resource, uint64_t paddr, uint64_t size, rx_handle_t *out)`
— needs the root resource. A VMO over `[paddr, paddr + size)` (page
aligned): device registers, a frame buffer, PCI configuration space. The
range must not touch RAM, firmware memory, ACPI tables or the kernel
(everything in the UEFI memory map except memory-mapped I/O and reserved
ranges): `ERR_ACCESS_DENIED`. Its pages are never freed or committed;
`vmo_read`/`vmo_write` give `ERR_NOT_SUPPORTED` (map it); it cannot be
cloned or pinned. Mapped uncached (`UNCACHED_DEVICE`) unless changed.

#### VMO_SET_CACHE_POLICY (0x1A)

`vmo_set_cache_policy(rx_handle_t vmo, uint32_t policy)` — needs
`SET_PROPERTY`. `CACHED` 0, `UNCACHED` 1, `UNCACHED_DEVICE` 2 (both
uncached: PCD and PWT in the page tables), `WRITE_COMBINING` 3 (PWT
alone: the kernel loads a PAT with write-combining in entry 1 on every
CPU, step F2) for physical VMOs only, `ERR_NOT_SUPPORTED` for others (RAM
would be mapped with two memory types). Applies to mappings made
afterwards.

#### VMO_CREATE_CONTIGUOUS (0x1B)

`vmo_create_contiguous(rx_handle_t bti, uint64_t size, uint32_t options, rx_handle_t *out)`
— needs a BTI with `MAP`. Zeroed memory in one physically contiguous run.
`options`: bits 0-7 the log2 of the alignment (0: a page), `0x100`
(`RX_VMO_CONTIGUOUS_LOW`) keeps it below 4 GiB. `ERR_NO_MEMORY` when no
run that long is free. Its device address comes from `bti_pin`.

#### VMAR_MAP (0x14)

`vmar_map(rx_handle_t vmar, uint64_t options | (vmo << 32), uint64_t vmar_offset, uint64_t vmo_offset, uint64_t len, uint64_t *mapped_addr)`

The C wrapper `rx_vmar_map()` has the Zircon signature
(`vmar, options, vmar_offset, vmo, vmo_offset, len, *mapped_addr`).

Options (Zircon values): `PERM_READ` 1, `PERM_WRITE` 2, `PERM_EXECUTE` 4,
`SPECIFIC` 16. Without `SPECIFIC` the kernel picks the lowest free address
and `vmar_offset` must be 0; with it the mapping goes at
`vmar base + vmar_offset` (`ERR_ALREADY_EXISTS` if something is there;
with `SPECIFIC_OVERWRITE` 32 as well, what is there is unmapped and the
new mapping put in its place in one step, as mmap's `MAP_FIXED` needs:
W6). A VMO may be up to 64 GiB.
`len` is rounded up to pages; `vmo_offset` must be page aligned and the
range must lie inside the VMO (`ERR_OUT_OF_RANGE`). Write or execute
without read is `ERR_INVALID_ARGS` (x86 cannot express it).

The VMO handle needs `MAP`; each permission needs the matching right
(`READ`, `WRITE`, `EXECUTE`) on both the VMO and the VMAR handle. Those
rights also cap what `vmar_protect` can grant later.

**Demand paging** (DESKTOP.md step F1): mapping commits nothing. The
VMO's pages already committed are put in the page tables; every other page
is committed (zeroed) and mapped by the page fault handler the first time
the program touches it, so a 1 GiB mapping touched in 10 places costs 40
KiB. Syscalls that read or write user memory (`vmo_read`, `channel_read`,
file I/O, ...) commit the pages of the buffer the same way before they
copy. A page that cannot be committed (out of memory: user pages may not
take the last 8 MiB, which stay for the kernel) kills the process that
touched it with `RETCODE_EXCEPTION`; the kernel goes on. A mapping with no
permissions is never filled in: the C library puts one page of it under
every thread stack (a guard page), so a stack overflow kills the process.
`TASK_STATS` counts committed pages only.

**A buffer taken away during a call** (0.3.0): the kernel checks a
buffer, then copies, and another thread of the program may unmap or
protect the buffer in between. The copy (`arch::usercopy`) is the only
way the kernel touches user memory, and a page fault in it fails the call
with `ERR_INVALID_ARGS` (what was copied before stays copied). Until 0.3.0
the fault came in kernel mode and stopped the machine: any program could
do it.

#### VMAR_UNMAP (0x15)

`vmar_unmap(rx_handle_t vmar, uint64_t addr, uint64_t len)` — removes
whatever is mapped in the page-aligned range, splitting mappings that cross
its edges. `ERR_NOT_FOUND` if nothing was mapped there, `ERR_INVALID_ARGS`
if the range is not inside the VMAR.

#### VMAR_PROTECT (0x16)

`vmar_protect(rx_handle_t vmar, uint32_t options, uint64_t addr, uint64_t len)`

Sets the permissions (options as for `vmar_map`) of a range that must be
completely mapped (`ERR_NOT_FOUND` otherwise). `ERR_ACCESS_DENIED` if a
mapping was made through handles that lacked the right. From no access
back to some, the committed pages go back into the page tables under the
address space's lock (until 0.3.0 after it: an unmap by another thread in
between left entries for a range no longer mapped, which could point at
freed pages).

---

### Handles, Rights and Signals

Every kernel object is reached through a **handle**, a 32-bit value that is
only meaningful in the process that owns it. A handle carries **rights**;
closing a handle never affects other handles to the same object. Handle
values encode a slot and a generation, so a closed handle value is not
reused straight away and stale values fail with `ERR_BAD_HANDLE`.

**Rights** (Zircon values):

| Right | Bit | Allows |
|-------|-----|--------|
| `DUPLICATE` | 0 | `handle_duplicate` |
| `TRANSFER` | 1 | Sending the handle over a channel (planned) |
| `READ` | 2 | Reading state or data |
| `WRITE` | 3 | Changing state (e.g. `timer_set`) |
| `SIGNAL` | 12 | `object_signal` |
| `SIGNAL_PEER` | 13 | `object_signal_peer` |
| `WAIT` | 14 | `object_wait_one` / `object_wait_many` |
| `INSPECT` | 15 | Querying information (`object_get_info`) |
| `ENUMERATE` | 8 | Listing children (planned) |
| `DESTROY` | 9 | `task_kill` |
| `MANAGE_JOB` | 16 | `job_create` on a job |
| `MANAGE_PROCESS` | 17 | `process_create` on a job |
| `MANAGE_THREAD` | 18 | `thread_create`, `thread_start` |
| `SAME_RIGHTS` | 31 | In `handle_duplicate`: keep the original rights |

Default rights: event = BASIC + SIGNAL; event pair = BASIC + SIGNAL + SIGNAL_PEER;
timer = BASIC + WRITE + SIGNAL, where BASIC = DUPLICATE + TRANSFER + WAIT + INSPECT.

**Signals** are 32 bits of state on every object. Bits 24–31 are user signals
that any holder with `SIGNAL` may set or clear; the lower bits belong to the
kernel:

| Signal | Bit | Meaning |
|--------|-----|---------|
| `CHANNEL_READABLE` | 0 | A message is waiting (channels, planned) |
| `CHANNEL_WRITABLE` | 1 | The channel can accept a message (planned) |
| `PEER_CLOSED` | 2 | The other end of a pair was closed |
| `EVENT_SIGNALED` / `TIMER_SIGNALED` | 3 | Event set by a user, or timer deadline reached |
| `USER_SIGNAL_0..7` | 24–31 | Free for programs |

### Waiting

A wait blocks the calling process until any of the requested signals is set
on the object, or the **deadline** passes. Deadlines are absolute times in
nanoseconds on the monotonic clock (`clock_get(0)`); `0` means poll and
`UINT64_MAX` means wait forever. While a process is blocked it uses no CPU;
the scheduler runs other processes or halts the CPU until the next interrupt.
Deadline resolution is the 10 ms scheduler tick.

---

### IPC & Sync (0x20-0x2F)

| Syscall | Number | Description | Status |
|---------|--------|-------------|--------|
| `CHANNEL_CREATE` | 0x20 | Create a channel (two endpoints) | ✅ |
| `CHANNEL_WRITE` | 0x21 | Send bytes and handles | ✅ |
| `CHANNEL_READ` | 0x22 | Receive bytes and handles | ✅ |
| `EVENT_CREATE` | 0x23 | Create an event | ✅ |
| `EVENTPAIR_CREATE` | 0x24 | Create an event pair | ✅ |
| `OBJECT_SIGNAL` | 0x25 | Set/clear signals on an object | ✅ |
| `OBJECT_WAIT_ONE` | 0x26 | Wait on one object | ✅ |
| `OBJECT_WAIT_MANY` | 0x27 | Wait on up to 16384 objects | ✅ |
| `OBJECT_SIGNAL_PEER` | 0x28 | Set/clear signals on the peer of a pair | ✅ |
| `OBJECT_GET_TYPE` | 0x29 | Object type of a handle | ✅ |
| `SOCKET_CREATE` | 0x2A | Create a socket (byte stream, two endpoints) | ✅ |
| `SOCKET_WRITE` | 0x2B | Write bytes | ✅ |
| `SOCKET_READ` | 0x2C | Read bytes | ✅ |

#### EVENT_CREATE (0x23)

`event_create(uint32_t options, rx_handle_t *out)`

- `options` must be 0 (`ERR_INVALID_ARGS` otherwise)
- Writes the new handle to `*out`. Returns 0.

#### EVENTPAIR_CREATE (0x24)

`eventpair_create(uint32_t options, rx_handle_t *out0, rx_handle_t *out1)`

Creates two linked events. Each end can signal the other with
`object_signal_peer`; closing one end sets `PEER_CLOSED` on the other.

#### OBJECT_SIGNAL (0x25)

`object_signal(rx_handle_t h, uint32_t clear_mask, uint32_t set_mask)`

Clears then sets signals on the object. Needs `SIGNAL`. Only user signals
and `EVENT_SIGNALED` (on events and event pairs) may be changed; any other
bit gives `ERR_INVALID_ARGS`. Waiters are woken if the signals change.

#### OBJECT_SIGNAL_PEER (0x28)

`object_signal_peer(rx_handle_t h, uint32_t clear_mask, uint32_t set_mask)`

Same as `object_signal`, applied to the other end of an event pair or a
channel (on a channel only user signals may be changed). Needs
`SIGNAL_PEER`. `ERR_WRONG_TYPE` on any other object,
`ERR_PEER_CLOSED` if the other end is gone.

#### OBJECT_WAIT_ONE (0x26)

`object_wait_one(rx_handle_t h, uint32_t signals, uint64_t deadline, uint32_t *observed)`

Needs `WAIT`. Returns 0 when any bit of `signals` is set, or
`ERR_TIMED_OUT` when the deadline passes. In both cases the object's
current signals are written to `*observed` (which may be NULL).

#### OBJECT_WAIT_MANY (0x27)

`object_wait_many(rx_wait_item_t *items, uint64_t count, uint64_t deadline)`

```c
typedef struct {
    rx_handle_t handle;   // in
    uint32_t waitfor;     // in: signals to wait for
    uint32_t pending;     // out: the object's signals
} rx_wait_item_t;
```

Waits until any item has one of its `waitfor` signals. `count` is 1–16384 (1024 until 2026-11-29)
(the filesystem service waits on every open connection at once).
Every item's `pending` is filled in on return (including on `ERR_TIMED_OUT`).

#### OBJECT_GET_TYPE (0x29)

`object_get_type(rx_handle_t h)` returns the object type: 5 = event,
16 = event pair, 22 = timer (Zircon values). Needs no rights.

#### SOCKET_CREATE (0x2A) / SOCKET_WRITE (0x2B) / SOCKET_READ (0x2C)

`socket_create(uint32_t options, rx_handle_t *out0, rx_handle_t *out1)`
`socket_write(rx_handle_t h, uint32_t options, const void *buf, size_t len, size_t *actual)`
`socket_read(rx_handle_t h, uint32_t options, void *buf, size_t len, size_t *actual)`

A socket is a pair of endpoints carrying a byte stream each way (Zircon's
stream sockets); pipes are sockets. Up to 64 KiB wait in each direction:
`socket_write` writes as much as fits and reports it in `*actual`, or
returns `ERR_SHOULD_WAIT` when nothing fits; `socket_read` returns up to
`len` bytes, `ERR_SHOULD_WAIT` when none are there yet, `ERR_PEER_CLOSED`
when none will come. Writing to a closed peer gives `ERR_PEER_CLOSED`.
Signals: `READABLE` (bit 0), `WRITABLE` (bit 1, room in the peer's
buffer), `PEER_CLOSED` (bit 2), user signals (also through
`object_signal_peer`). Type 14; rights BASIC + READ + WRITE + SIGNAL +
SIGNAL_PEER. `options` must be 0, except `socket_write`'s
`RX_SOCKET_SHUTDOWN_WRITE` (1) with `len` 0 (network step D2): the
endpoint writes no more (half-close, as TCP's FIN); later writes give
`ERR_BAD_STATE`, and the peer reads what is left, then `ERR_PEER_CLOSED`,
and stays `READABLE`.

#### CHANNEL_CREATE (0x20)

`channel_create(uint32_t options, rx_handle_t *out0, rx_handle_t *out1)`

Creates the two endpoints of a channel. A message written to one endpoint
is read from the other. Rights: BASIC + READ + WRITE + SIGNAL + SIGNAL_PEER.
New endpoints have `CHANNEL_WRITABLE` set. When one endpoint is closed the
other gets `PEER_CLOSED` and loses `CHANNEL_WRITABLE`; messages still queued
on it can be read, and handles in messages queued on the closed endpoint
are closed.

#### CHANNEL_WRITE (0x21)

`channel_write(rx_handle_t h, uint32_t options, const void *bytes, uint32_t num_bytes, const rx_handle_t *handles, uint32_t num_handles)`

Needs `WRITE`. At most 65536 bytes and 64 handles (`ERR_OUT_OF_RANGE`).
Each handle sent needs `TRANSFER`; it leaves the caller's handle table and
arrives in the reader's table with the same rights. As in Zircon, the
listed handles are **always consumed**, even when the write fails.
Sending the channel's own handle or its peer gives `ERR_NOT_SUPPORTED`.
Errors: `ERR_PEER_CLOSED` (other end gone), `ERR_SHOULD_WAIT` (1024
messages already queued), `ERR_BAD_HANDLE` (a listed handle is invalid).

#### CHANNEL_READ (0x22)

`channel_read(rx_handle_t h, uint32_t options, void *bytes, rx_handle_t *handles, uint64_t capacity, uint32_t actual[2])`

Needs `READ`. `capacity` packs the buffer sizes: `num_bytes | (num_handles << 32)`.
`actual` (may be NULL) receives the message's byte and handle counts.
A message larger than the buffers stays queued (`ERR_BUFFER_TOO_SMALL`,
its counts in `actual`). The size is checked and the message taken under
the channel's one lock (0.3.0): two threads reading the same channel each
get a whole message that fits their own buffers (before, one could be
given a larger message than the one it was told of, past its buffer).
The C wrapper `rx_channel_read()` in `rx.h` has the Zircon signature
(`num_bytes, num_handles, *actual_bytes, *actual_handles`) and does the
packing.

With `options` `CHANNEL_READ_CREDS` (1, step 17), `actual` must have
room for the two counts and an `rx_sender_t` after them: who wrote the
message (its process koid, real and effective user and group ids, and
supplementary groups, as they were when it wrote it; pid 0 for messages
the kernel writes), and `flags`: `RX_SENDER_SANDBOXED` (1, 0.3.0; the
padding before) when the writer's job has the sandbox policy, an app in
its sandbox (the compositor gives such an app less, `WINDOWS.md`). Servers decide what a request may do by it
(`rx_channel_read_creds()`): the filesystem servers, devmgr, init's
`/svc/system`, authd.

- `ERR_SHOULD_WAIT`: nothing queued (wait for `CHANNEL_READABLE`)
- `ERR_PEER_CLOSED`: nothing queued and the other end is gone
- `ERR_BUFFER_TOO_SMALL`: the next message does not fit; `actual` is
  filled in and the message stays queued

`CHANNEL_READABLE` is set while at least one message is queued.

---

### Jobs & Handles (0x30-0x3F)

| Syscall | Number | Description | Status |
|---------|--------|-------------|--------|
| `JOB_CREATE` | 0x30 | Create a child job | ✅ |
| `HANDLE_DUPLICATE` | 0x31 | Duplicate a handle | ✅ |
| `HANDLE_REPLACE` | 0x32 | Replace a handle with one with fewer rights | ✅ |
| `JOB_SET_POLICY` | 0x33 | Add policy bits to a job (the app sandbox) | ✅ |
| `EXCEPTION_ENTRY` | 0x34 | Where this process's faults go (Exceptions, below) | ✅ |
| `EXCEPTION_RETURN` | 0x35 | Go on after a fault with the registers given | ✅ |
| `SIGNAL_CONFIG` | 0x36 | The signals this process handles and ignores (Signals, below) | ✅ |
| `SIGNAL_MASK` | 0x37 | The signals a thread blocks | ✅ |
| `PROCESS_SIGNAL` | 0x38 | Send a signal to a process or a thread | ✅ |
| `SIGNAL_TAKE` | 0x39 | Take the signals waiting for the calling thread | ✅ |
| `PROCESS_EXEC` | 0x3A | Become another program (above, with `PROCESS_FORK`) | ✅ |

#### Exceptions: EXCEPTION_ENTRY (0x34), EXCEPTION_RETURN (0x35) (2026-12-08, W6)

A program may handle its own faults, as Unix programs do with SIGSEGV and
SIGILL; a JIT needs it (SpiderMonkey's WebAssembly turns its traps,
`ud2` and loads past a memory into a guard region, into errors this way).

`exception_entry(uint64_t entry)` sets where the calling process's faults
go (0: nowhere, the default; a fault ends the process as before, logged
with its `[FAULT]` line). Inherited by `process_fork`; a new process
starts with none. The vectors that can go there: divide error (0),
breakpoint (3, `int3` from user mode), overflow (4), bound (5), invalid
opcode (6), general protection (13), page fault (14) when demand paging
does not resolve it (not when memory runs out), x87 (16), alignment (17)
and SIMD (19). Their entry stubs (`src/arch/amd64/uexc.rs`) keep every
register.

The kernel writes below the faulting thread's stack, past the 128-byte red
zone and 16-byte aligned, a frame of 26 `uint64_t`: r15, r14, r13, r12,
r11, r10, r9, r8, rbp, rdi, rsi, rdx, rcx, rbx, rax, rip, rflags, rsp,
vector, error code, fault address (CR2 for a page fault, else 0) and five
spare, then 512 bytes for the FPU/SSE registers (which the handler saves
itself with `fxsave64` before using them). The thread goes on at `entry`
with RDI pointing at the frame and RSP 8 below it (as after a call).
Writing the frame failing (the stack itself is bad) ends the process.

`exception_return(frame)` (RDI) loads r15...rax, rip, rsp and the
arithmetic and direction flags from the frame (rip and rsp must be user
addresses) and the thread goes on there; the FPU/SSE registers are what
they are at the call. A handler may also leave by `longjmp`; there is no
nesting count, so a handler that faults again and again ends when its
stack does.

On aarch64 (PORTING.md A6b) the faults that go there are aborts demand
paging does not resolve, undefined instructions, `brk`, PC and SP
alignment; the frame (16-byte aligned, 128 bytes below the stack) is
x0-x30, sp, pc, pstate, ESR, FAR and 4 spare (40 `uint64_t`), then v0-v31
and fpsr, fpcr (848 bytes); the thread goes on at `entry` with x0 and sp
at the frame. `exception_return` (x0) loads them all back, the SIMD
registers included, and of pstate only the condition flags.

On riscv64 (PORTING.md R6) they are page faults demand paging does not
resolve, access faults, misaligned accesses, illegal instructions and
`ebreak`; the frame (16-byte aligned, 128 bytes below the stack) is pc,
x1-x31 (Linux's `user_regs_struct` order), scause, stval, whether the
address was mapped (a page fault on a mapping without that access:
SEGV_ACCERR, else SEGV_MAPERR) and a spare word, then f0-f31, fcsr and a
spare word (70 `uint64_t`, 560 bytes); the thread goes on at `entry`
with a0 and sp at the frame. `exception_return` (a0) loads them all
back, of fcsr the flags and rounding mode; tp stays the thread's own.

The C library builds signals on this (`libc/src/posix.c`, `arch/*.c`):
`sigaction` with a handler for SIGSEGV, SIGILL, SIGFPE, SIGBUS or SIGTRAP
sets the entry; its trampoline saves the FPU registers, gives the handler
a `siginfo_t` (`si_code`, `si_addr`) and a `ucontext_t` with Linux's
register layout (`<sys/ucontext.h>`, `REG_RIP`...), and resumes with what
the handler left there. `sigtest` (11 checks, `signals.sh` in `runtests`).

#### Signals: SIGNAL_CONFIG (0x36) to SIGNAL_TAKE (0x39) (2026-12-08, SV2b)

POSIX signals sent by one program to another (`kill`), the kernel's half;
the C library's half is in `USERSPACE.md` "Signals". Signal N (1-64) is
bit N-1 of a 64-bit set.

- `signal_config(uint64_t handled, uint64_t ignored)`: the signals the
  calling process has a handler for, and those it ignores (the C library
  calls it at every `sigaction`). Inherited by `process_fork`; `process_exec`
  forgets the handled ones.
- `signal_mask(uint64_t mask, uint64_t *old, rx_handle_t thread)`: the
  signals the calling thread (or `thread`, one of this process's not
  started yet) blocks from now on, the previous set in `*old` (unless 0).
  SIGKILL (9) and SIGSTOP (19) are never blocked.
- `process_signal(rx_handle_t h, uint32_t n)`: send signal `n` to a
  process, or to one thread (`h` a thread: `pthread_kill`). Rights and
  users as `task_kill` (`DESTROY`; another user's processes only root's).
  SIGKILL ends it at once. An ignored signal is dropped. One nobody
  handles takes its default action: SIGCHLD, SIGCONT, SIGURG and SIGWINCH
  are dropped; any other ends the process with return code -2048 - N
  (`WIFSIGNALED`, `WTERMSIG` = N), unless every thread blocks it, when it
  waits (for `sigwait`). One with a handler waits in the process (or the
  thread) and raises **`SIGNAL_PENDING` (bit 4)** on every thread that
  does not block it, and on the process while anything waits. SIGSTOP
  stops the process (its threads wait on their way back to user mode),
  as do SIGTSTP, SIGTTIN and SIGTTOU when neither handled nor ignored;
  SIGCONT lets it go on, then is handled or ignored like the others; both
  act on the whole process even when sent to a thread (2026-12-23, job
  control). `ERR_BAD_STATE` for a process that has ended.
- `signal_take(uint64_t mask, uint32_t flags, uint64_t *out)`: take the
  waiting signals in `mask` the calling thread does not block (sent to it
  or to its process) into `*out`; flags 1: blocked ones too (`sigwait`);
  flags 2: only the lowest. `SIGNAL_PENDING` follows.

The kernel does not interrupt a thread: the C library waits on its
thread's `SIGNAL_PENDING` beside what it waits for, takes the signals and
runs the handlers itself. `sigtest` (signals sent: 17 checks).

#### JOB_CREATE (0x30)

`job_create(rx_handle_t parent, uint32_t options, rx_handle_t *out)` —
needs `MANAGE_JOB` on the parent. `ERR_BAD_STATE` if the parent was killed.

#### JOB_SET_POLICY (0x33)

`job_set_policy(rx_handle_t job, uint32_t bits)` (FoxDen step FD2) — needs
`MANAGE_JOB`. Adds `bits` to the job's policy; bits are never taken away,
and a job made later under it starts with its parent's. `ERR_INVALID_ARGS`
for an unknown bit. One bit so far, `JOB_POLICY_SANDBOX` 1 (`RX_JOB_SANDBOX`
in `<rustux/syscalls.h>`): a process in such a job gets `ERR_ACCESS_DENIED`
from the calls that reach the system without a handle, before anything
else is looked at:

| Refused | Why |
|---------|-----|
| `process_set_creds` 0x0B | changing one's own user (root's programs only; an app never acts as another user) |
| `vmo_create_physical` 0x19, `vmo_create_contiguous` 0x1B | memory for drivers |
| `clock_set_utc` 0x44 | the system's clock |
| `debug_write` 0x50, `debuglog_create` 0x53 | the kernel's console and log |
| 0x80-0x89 | the driver calls (interrupts, I/O ports, PCI, DMA) |
| 0x92-0x9C | power, ACPI, USB, firmware variables, the display |
| `system_get_firmware` 0x9E | the computer's make and model (an app is not told which computer it runs on) |

The audit (step FD2) went through every call: all the others act on a
handle the process holds (and are as safe as what it was given), or on
itself (its own threads, memory, time, randomness, waiting). Its root,
a view of the filesystem (`FS.md` "Views"), decides which files and
services it reaches; the job decides that a root resource, had it one,
would get it nothing. `appctl` (`docs/FOXDEN.md`) sets the bit before it
starts an app.

#### HANDLE_REPLACE (0x32)

`handle_replace(rx_handle_t h, uint32_t rights, rx_handle_t *out)` — like
`handle_duplicate`, but the old handle is closed (also on failure) and no
`DUPLICATE` right is needed. (0x32 was a planned `handle_transfer`; handles
move between processes over channels instead.)

#### HANDLE_DUPLICATE (0x31)

`handle_duplicate(rx_handle_t h, uint32_t rights, rx_handle_t *out)`

Creates a second handle to the same object. Needs `DUPLICATE`. `rights` is
`SAME_RIGHTS` or a subset of the original rights; asking for a right the
original lacks gives `ERR_INVALID_ARGS`. Use this to hand out a weaker
handle, e.g. one that can only wait.

---

### Drivers and resources (0x80-0x8F)

| Syscall | Number | Description | Status |
|---------|--------|-------------|--------|
| `INTERRUPT_CREATE` | 0x80 | Bind a legacy ISA IRQ to a handle | ✅ (IRQs 1 and 12) |
| `INTERRUPT_WAIT` | 0x81 | Block until the IRQ fires | ✅ |
| `INTERRUPT_ACK` | 0x82 | Re-arm the IRQ | ✅ |
| `INTERRUPT_DESTROY` | 0x83 | Cancel waits on the interrupt | ✅ |
| `IOPORTS_REQUEST` | 0x84 | Let the calling process use I/O ports | ✅ |
| `IOPORTS_RELEASE` | 0x85 | Give the ports back | ✅ |
| `RESOURCE_CREATE` | 0x86 | Make a narrower resource from the root resource | ✅ |
| `BTI_CREATE` | 0x87 | A bus transaction initiator (DMA for one device) | ✅ |
| `BTI_PIN` | 0x88 | Pin VMO pages, get their device addresses | ✅ |
| `PMT_UNPIN` | 0x89 | Release pinned pages | ✅ |

Drivers run as ordinary processes. Both calls that reach hardware need the
**root resource** (object type 15, rights DUPLICATE + TRANSFER + WRITE +
INSPECT), which the kernel gives only to `init`; `init` passes copies to
the drivers it starts. Without it, ports stay closed: a user `in`/`out` to a
port the process was not granted raises #GP and the process is killed
(exit code -1025). The first driver is the PS/2 keyboard (`/bin/ps2kbd`,
source `userspace/c-progs/ps2kbd.c`).

From step 12 the device manager (`devmgr`) holds the root resource and
gives each PCI driver only what its device needs: physical VMOs for its
BARs, an IOPORT resource for an I/O BAR, MSI interrupt objects and a BTI
(`docs/DRIVERS.md`).

#### RESOURCE_CREATE (0x86)

`resource_create(rx_handle_t parent, uint32_t kind, rx_handle_t *out, uint64_t base, uint64_t size)` —
`parent` must be the root resource. Kinds: 1, **power** (restart and
power off with `system_powerctl`; `init` makes one for the shell, which
passes it on to the programs it runs, `PA_POWER_RESOURCE` 0xE1), and 2,
**I/O ports** `[base, base + size)` (at most 65536), which
`ioports_request` accepts for ports in that range (devmgr gives one to a
driver whose device has an I/O BAR). `base` and `size` are ignored for
power.

#### INTERRUPT_CREATE (0x80)

`interrupt_create(rx_handle_t resource, uint32_t irq, uint32_t options, rx_handle_t *out)`

With `options` 0, binds legacy ISA `irq` (1, the PS/2 keyboard, and 12,
the PS/2 mouse (desktop step F3), are wired up; others give
`ERR_NOT_SUPPORTED`) to a new interrupt
object (type 9). With `options` `0x100` (`RX_INTERRUPT_MSI`, `irq` 0) it
takes a free **MSI vector** (64 of them, 0x40-0x7F; `ERR_NO_RESOURCES`
when all are taken): `object_get_info(INTERRUPT_MSI)` tells the address
and data to write into the device's MSI capability or MSI-X table (a
fixed, edge-triggered message to the boot CPU). Closing the last handle
frees the vector. With `options` `0x200` (`RX_INTERRUPT_PCI_INTX`) it
binds a PCI device's **wired interrupt**, `irq` its requester ID (bus <<
8 | device << 3 | function) | pin << 16 (pin 1-4, INTA-INTD:
configuration register 0x3D), where the kernel has no MSI (riscv64 with
the PLIC alone: the pin's PLIC source from the device tree's
`interrupt-map`, the pin swizzled at each bridge above the device;
`ERR_NOT_SUPPORTED` elsewhere and with ACPI). Level-triggered and
possibly shared: when the line fires, the device asserting it has its
pin turned off (Interrupt Disable) and its object triggered, until the
ack; the other devices on the line go on (one without PCI 2.3's
Interrupt Status: the line masked until every object on it has been
acked).
`ERR_ALREADY_EXISTS` if another interrupt object holds the IRQ. While
bound, the kernel's interrupt handler only records the IRQ and wakes the
waiting thread; the driver reads the device itself. Closing the last handle
unbinds it (for example when the driver is killed).

#### INTERRUPT_WAIT (0x81)

`interrupt_wait(rx_handle_t h, uint64_t *timestamp, uint64_t deadline)` — needs `WAIT`.
Returns at once if the IRQ fired since the last wait, otherwise blocks
until it does; `timestamp` (may be NULL) receives the monotonic time of
the firing. One thread at a time (`ERR_BAD_STATE` for a second).
`ERR_CANCELED` after `interrupt_destroy` or when the thread is killed.
`deadline` (step 13): monotonic nanoseconds after which the wait fails
with `ERR_TIMED_OUT`; 0 waits for ever (Zircon's call has no deadline;
the C library's `rx_interrupt_wait` passes 0, `rx_interrupt_wait_until`
a deadline). Disk drivers use it so a lost interrupt cannot hang them.

#### INTERRUPT_ACK (0x82) / INTERRUPT_DESTROY (0x83)

`interrupt_ack(rx_handle_t h)` and `interrupt_destroy(rx_handle_t h)` —
need `WRITE`. ISA IRQs and MSIs are edge-triggered and never masked, so
for them `ack` has nothing to re-enable; a wired PCI interrupt's line
(`RX_INTERRUPT_PCI_INTX`) is let through again, so the driver acks once
it has quieted its device. `destroy` makes the current and later waits
return `ERR_CANCELED`.

#### IOPORTS_REQUEST (0x84) / IOPORTS_RELEASE (0x85)

`ioports_request(rx_handle_t resource, uint16_t port, uint32_t len)` and
`ioports_release(...)` — grant or take back `in`/`out` on ports
`[port, port + len)` for the **calling process** (all its threads). The
kernel keeps a 64 Ki-bit permission bitmap per process and loads it into
the TSS when one of its threads runs. `resource` is the root resource or
an I/O port resource covering the range.

#### BTI_CREATE (0x87)

`bti_create(rx_handle_t resource, uint32_t options, uint64_t bti_id, rx_handle_t *out)`
— needs the root resource; `options` 0. A BTI (object type 24, rights
BASIC + READ + WRITE + MAP) stands for one device's DMA (devmgr uses
bus:device.function as the id). Without an IOMMU the device sees
physical addresses.

#### BTI_PIN (0x88)

`bti_pin(rx_handle_t bti, uint32_t options, rx_handle_t vmo, uint64_t offset, uint64_t size, uint64_t *addrs, rx_handle_t *pmt)`
— the kernel takes `bti | options << 32` in the first register (six
registers in all). Needs `MAP` on both handles, and `READ`/`WRITE` on the
VMO for `RX_BTI_PERM_READ` (1) / `RX_BTI_PERM_WRITE` (2), one of which is
required. Commits and pins `[offset, offset + size)` (page multiples) and
writes each page's device address to `addrs` (`size / 4096` entries), or
just the first with `RX_BTI_CONTIGUOUS` (8, contiguous VMOs only). The
pages stay put until `pmt_unpin` or the PMT handle (object type 26) is
closed. Physical VMOs cannot be pinned (`ERR_NOT_SUPPORTED`). A process
that forks while one of its VMOs has pins gives the child a copy of that
VMO at once, not pages shared copy-on-write: the pinned pages stay the
parent's (0.3.0).

#### PMT_UNPIN (0x89)

`pmt_unpin(rx_handle_t pmt)` — releases the pages and closes the handle.

---

### Time (0x40-0x4F)

| Syscall | Number | Description | Status |
|---------|--------|-------------|--------|
| `CLOCK_GET` | 0x40 | Get current time | ✅ |
| `TIMER_CREATE` | 0x41 | Create a timer object | ✅ |
| `TIMER_SET` | 0x42 | Arm a timer | ✅ |
| `TIMER_CANCEL` | 0x43 | Disarm a timer | ✅ |
| `CLOCK_SET_UTC` | 0x44 | Set the wall clock | ✅ |

#### CLOCK_GET (0x40)

`clock_get(uint32_t clock_id)` returns nanoseconds. Clock 0 is monotonic
(from the calibrated TSC, counting from power-on); it is the clock used for
all deadlines. Clock 1 is UTC: ns since 1970, set at boot from the CMOS
real-time clock (read as UTC; the century from the FADT's century register
when there is one).

#### CLOCK_SET_UTC (0x44)

`clock_set_utc(rx_handle_t resource, int64_t utc_ns, uint64_t flags, int64_t rtc_secs)`
— needs the root resource. `init` uses it when `/etc/adjtime` says the
hardware clock keeps local time (as Windows does), correcting by the
offset of the zone in `/etc/timezone`, and for `RX_SYSTEM_OP_SET_TIME`
(`timedatectl set-time`, timesyncd, and the C library's `clock_settime`
and `settimeofday`, so `date -s`; root only). With `flags` bit 0
(`RX_CLOCK_SET_RTC`, `rx_clock_set_utc_rtc()`, 2026-12-22) the hardware
clock is written too, to `rtc_secs` (seconds since 1970 in its own zone:
`init` passes UTC, or local time when `/etc/adjtime` says LOCAL): on x86
the CMOS clock, its updates held while it is written, in its own format
(BCD or binary, 12 or 24 hours, the FADT's century register).
`ERR_NOT_SUPPORTED` (the wall clock still set) on aarch64 and riscv64,
whose clock is UEFI's (its runtime services are not kept after boot);
`ERR_OUT_OF_RANGE` for a year outside 2000-2399. Other flags:
`ERR_INVALID_ARGS`.

### System (0x90-0x9F)

| Syscall | Number | Description | Status |
|---------|--------|-------------|--------|
| `SYSTEM_GET_VERSION` | 0x90 | Kernel version string | ✅ |
| `SYSTEM_GET_STATS` | 0x91 | Memory, CPUs, uptime | ✅ |
| `SYSTEM_POWERCTL` | 0x92 | Restart or power off | ✅ |
| `ACPI_TABLE_READ` | 0x93 | Copy an ACPI table (drivers) | ✅ |
| `USB_LIST` | 0x94 | USB mass-storage devices (step 13) | ✅ |
| `USB_OPEN` | 0x95 | A handle to one | ✅ |
| `USB_BULK` | 0x96 | One bulk transfer | ✅ |
| `USB_CONTROL` | 0x97 | A control request to its interface | ✅ |
| `USB_CLEAR_HALT` | 0x98 | Recover a bulk endpoint | ✅ |
| `USB_RESET` | 0x99 | Reset a stuck device's port; it is enumerated again | ✅ |
| `EFI_VARIABLE` | 0x9A | Read, write and list the firmware's UEFI variables (step 19) | ✅ |
| `DISPLAY_CLAIM` | 0x9B | The boot framebuffer and the claim on the screen (step F2) | ✅ |
| `DISPLAY_CONSOLE` | 0x9C | Show the text console or the claim holder's graphics; redirect the console into a driver's memory (F8) | ✅ |
| `USB_DEVICES` | 0x9D | Every USB device the kernel enumerated: hubs, keyboards, pointers, storage, and those it left alone (FoxLabs AI0) | ✅ |
| `SYSTEM_GET_FIRMWARE` | 0x9E | The firmware's names, read before ExitBootServices: the firmware vendor, UEFI version, SMBIOS BIOS, system and board (never serial numbers or the UUID); `key=value` lines (FoxLabs AI1) | ✅ |

`system_get_version(char *buf, size_t len)` writes
`Rustux <version> (git <hash>, built <date>) x86_64` with a NUL and
returns its length (`ERR_BUFFER_TOO_SMALL` if it does not fit).

`system_get_firmware(char *buf, size_t len, size_t *actual)` (FoxLabs
AI1, 2026-12-22) copies the firmware's names, `key=value` lines, as much
as fits, and puts their whole length in `*actual`: `firmware.vendor`,
`firmware.revision`, `uefi.version` (from the system table), and from the
SMBIOS tables `smbios.version`, `bios.vendor`, `bios.version`,
`bios.date` (type 0), `system.manufacturer`, `system.product`,
`system.version`, `system.family` (type 1), `board.manufacturer`,
`board.product`, `board.version` (type 2). The kernel reads them before
ExitBootServices; the serial numbers, asset tags and UUID are never read,
and placeholders ("To be filled by O.E.M.", "Default string") are left
out. Needs no handle; sandboxed apps are refused. `hwinfo` shows them.

`system_get_stats(rx_system_stats_t *s)` writes `{ u64 total_bytes;
u64 free_bytes; u64 boot_time; u64 uptime; u64 cpus; u64 idle_time;
u64 threads; u64 console_cols; u64 console_rows; }`: memory the kernel
manages and how much is free, the monotonic time the kernel started, ns
since then, CPUs online, ns all CPUs spent halted, threads running, and
the size of the screen console in characters (0 without a screen; step
10). Needs no handle. The second argument is the buffer's size: programs
built before step 10 pass 56 bytes and get the first seven fields.

`system_powerctl(rx_handle_t resource, uint32_t cmd)` — needs the root or
the power resource. `cmd` 1 restarts: the FADT reset register, then the
8042 keyboard controller, then port 0xCF9, then a triple fault. `cmd` 2
powers off through ACPI S5 (the `_S5_` values from the DSDT written with
SLP_EN to the PM1 control registers); it returns `ERR_NOT_SUPPORTED` only
if that did not work. Nothing is synced first (there are no disks yet).

`acpi_table_read(rx_handle_t resource, uint32_t signature, uint32_t index, void *buf, size_t len)`
— needs the root resource. Copies the `index`th ACPI table with this
signature (four ASCII bytes, little endian: `MCFG` is 0x4746434D; the
C wrapper takes the string) into `buf` and returns the table's length;
`len` 0 just returns the length. The DSDT is found through the FADT.
`ERR_NOT_FOUND` if there is none. devmgr reads MCFG for PCI Express
configuration space.

#### USB mass storage (0x94-0x99, step 13)

The xHCI driver stays in the kernel (it serves the USB keyboards from
the timer tick). For mass-storage devices (class 8, bulk-only protocol
0x50) it sets the configuration and the two bulk endpoints up during
enumeration and moves bytes on request; SCSI is the userspace
`usb-storage` driver's (`docs/DRIVERS.md`). A **USB device** handle
(object type 40, rights `BASIC | READ | WRITE`) names a device by an id
that is never reused; once it is unplugged every call on the handle fails
with `ERR_PEER_CLOSED`.

`usb_list(rx_handle_t resource, rx_usb_info_t *buf, size_t count)` —
root resource. Fills up to `count` records `{ u32 id; u16 vid, pid; u8
class, subclass, protocol, speed; u8 root_port, interface; u8 pad[2];
char product[48]; }` (64 bytes) and returns how many devices there are.

`usb_open(rx_handle_t resource, uint32_t id, rx_handle_t *out)` — root
resource; `ERR_NOT_FOUND` if `id` is not present.

`usb_bulk(rx_handle_t h, uint32_t options, void *buf, size_t len, uint64_t timeout_ms)`
— one transfer on the bulk IN (`options` bit 0, needs `READ`) or OUT
(needs `WRITE`) endpoint, at most 64 KiB; `timeout_ms` 0 means 5 s (at
most 30 s). Returns the bytes moved (fewer on a short packet).
`ERR_IO_REFUSED`: the endpoint stalled (BOT: clear it, then read the
status); `ERR_TIMED_OUT`: the endpoint was stopped and its ring emptied;
`ERR_IO`: another transfer error.

`usb_control(rx_handle_t h, const uint8_t setup[8], void *buf, size_t len)`
— needs `WRITE`. A control request to the device's storage interface or
its endpoints (class requests: Get Max LUN, Bulk-Only Reset), or
GET_DESCRIPTOR / GET_STATUS to the device; IN data (at most 4096 bytes)
or none. Returns the bytes received; `ERR_INVALID_ARGS` for anything
else (no SET_ADDRESS, SET_CONFIGURATION, ...).

`usb_clear_halt(rx_handle_t h, uint32_t options)` — needs `WRITE`.
Brings the IN (bit 0) or OUT endpoint back to an empty ring and clears
the device's halt (CLEAR_FEATURE): a halted endpoint with Reset
Endpoint, a running or stopped one by stopping it and adding it again
(so the controller's data toggle matches the device's).

`usb_reset(rx_handle_t h)` — needs `WRITE` (step 15). The last resort
for a device that no longer answers even after a Bulk-Only Reset: its
root port is reset and everything behind it enumerated again, as after
unplugging it. The device comes back with a new id (this handle and the
driver holding it are done; devmgr starts a new driver).

`usb_devices(resource, rx_usb_dev_t *buf, count)` (FoxLabs AI0,
2026-12-10) — root resource. Every USB device the kernel's xHCI driver
enumerated, driven or not: controller, slot (0 when the kernel left it or
its setup failed), root port, hub depth and route, speed, kind (hub,
keyboard, pointer, storage, other, failed), the device descriptor's IDs
and class and the first interface's class, the storage id for
`usb_open`. Returns how many there are. devmgr serves it as `LIST_USB`
(`lsusb`); devices behind a root port are forgotten when it is
disconnected.

`usb_bulk` matches a completion by the TRB it names, so an old event of
the endpoint (the "stopped" event after an earlier time-out, a
completion that came too late) is not taken for the current transfer's.
On a time-out the kernel logs the endpoint's state and dequeue pointer
(still on the transfer's TRB: the device never took or gave the data),
the controller's status and the port's.

#### UEFI variables (0x9A, step 19)

`efi_variable(u32 op, rx_efi_var_t *v)` with `rx_efi_var_t { u8 guid[16];
u32 attributes; u32 name_len; u64 name; u64 data; u64 data_len; }` (the
GUID in EFI's memory layout, the name UTF-16 with `name_len` units
including its NUL):

- `RX_EFI_VAR_GET` (0, anyone): the data into `data` (room `data_len`);
  `attributes` and `data_len` are written back. `ERR_NOT_FOUND`;
  `ERR_BUFFER_TOO_SMALL` with the size needed in `data_len`.
- `RX_EFI_VAR_SET` (1, root: the caller's effective uid 0): `data_len`
  bytes with `attributes` (1 non-volatile, 2 boot services, 4 runtime);
  no data deletes the variable. `ERR_ACCESS_DENIED` for others or a
  write-protected variable.
- `RX_EFI_VAR_NEXT` (2, anyone): `name` (room `name_len` units; "" to
  start) and `guid` become the next variable's; `ERR_NOT_FOUND` at the
  end.

`ERR_NOT_SUPPORTED` when there are no runtime services (`noefi`, or
SetVirtualAddressMap failed). At boot the kernel moves the runtime
services to its own addresses (`src/efi.rs`): code and data at their
direct-map address, runtime MMIO uncached in the MMIO window, then
SetVirtualAddressMap while the boot identity map is still there. Calls
are serialised, run with interrupts off and keep the caller's SSE
registers. `c-progs/efivar.h` wraps it (strings, load options, device
paths) for `efibootmgr`, `bootctl` and `mount`.

#### The boot framebuffer (0x9B, 0x9C, step F2)

`display_claim(root, rx_display_info_t *info, rx_handle_t *vmo,
rx_handle_t *claim)` (the root resource): `info` gets `{ u64 phys; u64
vmo_size; u32 width, height; u32 stride (bytes); u32 red, green, blue
(32-bit pixel masks) }` of the framebuffer UEFI GOP set up, `vmo` a
physical VMO over it (write-combining; the first pixel at `phys & 0xFFF`)
and `claim` a display claim object (type 41, rights BASIC and WRITE).
One claim at a time: `ERR_BUSY` while one exists, `ERR_NOT_FOUND`
without a framebuffer (GOP missing, BltOnly, or masks other than the two
byte orders).

`display_console(claim, mode)`: `RX_DISPLAY_TEXT` (0) shows the kernel's
text console (it draws its whole text again), `RX_DISPLAY_GRAPHICS` (1)
stops it drawing (it keeps its text and the log everything) so the claim
holder's pixels stay; `RX_DISPLAY_QUERY` (2, any handle) returns which is
shown. When the claim's last handle closes, the console is shown; a
kernel panic shows it whatever the claim. `devmgr` claims the framebuffer
and gives it to the display service (`docs/DISPLAY.md`).

`display_console(claim, mode, vmo)`, step F8, for a display driver whose
device shows only its own memory (virtio-gpu): `RX_DISPLAY_REDIRECT` (3)
makes the console draw into `vmo` instead of the framebuffer (a
contiguous VMO with WRITE, at least the framebuffer's stride times height:
`ERR_INVALID_ARGS` otherwise); the kernel keeps a reference to it and
draws the whole console there at once. `RX_DISPLAY_UNREDIRECT` (4) goes
back to the framebuffer, as does closing the claim. `RX_DISPLAY_DRAWN`
(5) returns 1 if the console drew anything since the last time it was
asked, so the driver copies it to the device only then. A kernel panic
draws into the redirected memory: with virtio-gpu it is not seen.

`system_get_stats` (0x91) has two more fields after the console size
(step F6): the kernel heap's size and the bytes of it in use (`free` shows
them). The heap is a sixteenth of the memory, between 16 and 256 MB; the
page lists of VMOs no longer take 4 KiB per chunk for small VMOs (a
chunk is as long as the VMO), and running out of heap for one gives the
caller `ERR_NO_MEMORY` (a page fault: the process is killed) instead of a
kernel panic.

Since 0.2.61 (A3, System Monitor's graph of each CPU) it has, after those
eleven fields, the number of CPUs online (at most 64) and each one's ns
halted (`idle_ns`), in their order: a caller whose buffer is larger than
the eleven fields gets as many as fit; one built before passes its own
size and gets what it had.

USB polling (keyboards, port changes) runs in the timer tick; events
that arrive while a transfer or command waits for its own completion are
kept and handed to it afterwards, so typing during disk transfers is not
lost.

#### TIMER_CREATE (0x41)

`timer_create(uint32_t options, uint32_t clock_id, rx_handle_t *out)`

`options` must be 0 and `clock_id` 0 (monotonic).

#### TIMER_SET (0x42)

`timer_set(rx_handle_t h, uint64_t deadline, uint64_t slack)`

Needs `WRITE`. Clears `TIMER_SIGNALED` and arms the timer;
`TIMER_SIGNALED` is set once the monotonic clock reaches `deadline`.
`slack` is accepted and ignored. Setting an armed timer re-arms it.

#### TIMER_CANCEL (0x43)

`timer_cancel(rx_handle_t h)` — needs `WRITE`. Disarms the timer;
`TIMER_SIGNALED` is left as it was.

---

## Implementation Status

All the object syscalls are implemented (checklist step 3). Test programs
in `/bin`, run from the shell:

| Program | Covers | Checks |
|---------|--------|--------|
| `objtest` | handles, rights, events, event pairs, waiting, timers, channels, VMOs, VMARs | 94 |
| `ipctest` | processes, threads, jobs, `task_kill`, two processes exchanging a message and a handle over a channel | 31 |
| `spawntest` | starts `/bin/true` 300 times; process clean-up | 1 |
| `drvtest` | driver calls refused without the root resource; a direct port read kills the program (exit code -1025 expected) | 5 |
| `smptest` | threads on several CPUs: speed-up, SSE registers across migrations, TLB shootdown, cross-CPU wake-ups | 6 |

`libctest` (50 checks) covers the C library, `fstest` (64) the filesystem
service, file descriptors and pipes, `systest` (39) process and system
information, clocks and time zones. Sources are in
`userspace/c-progs/`; `<rustux/syscalls.h>` has C wrappers for every call
above with Zircon-style signatures (`docs/USERSPACE.md`).

### Debugging

`debug_cpu()` (0x51) returns the index of the CPU running the caller;
`debug_cpu_count()` (0x52) the number of CPUs running the scheduler. Used
by `smptest`.

`debuglog_create(rx_handle_t resource, uint32_t options, rx_handle_t *out)`
(0x53) returns a debug log handle (type `LOG` 12). With `options` 0 it
needs the root resource and the handle writes (rights BASIC + READ + WRITE
+ SIGNAL): `debuglog_write(rx_handle_t h, uint32_t options, const void
*buf, size_t len)` (0x54, needs `WRITE`, `len` at most 4096) prints the
bytes on the kernel console and the debug port; with `options`
`RX_LOG_WRITE_NO_SCREEN` (0x1, 0.3.0) not on the screen, only into the
log (a handle made with `RX_LOG_FLAG_RING`) and the debug port: devmgr
writes its drivers' output so. Other options: `ERR_INVALID_ARGS`. `init`, the console
service, prints everything the programs write through it. With
`RX_LOG_FLAG_READABLE` (0x40000000) it needs no resource and the handle
only reads the **kernel log**: `debuglog_read(rx_handle_t h, uint32_t
options, void *buf, size_t len)` (0x55, needs `READ`) returns the next
bytes not read through that handle (the kernel keeps the last 64 KiB of
what it printed for debugging) and `ERR_SHOULD_WAIT` when there are none
(`dmesg`).

### Console and keyboard input

Since step 4 the kernel does not hand out keystrokes. The PS/2 keyboard is
driven by `/bin/ps2kbd`; the USB keyboard driver is still in the kernel,
polled on the timer tick. Since step 10 both send **key events**, not
characters: 4 bytes each, `{ u8 usage; u8 modifiers; u8 flags; u8 0 }`
with the HID usage (page 7, the same for every layout), the HID modifier
byte (bit 0 left Ctrl, 1 left Shift, 2 left Alt, 3 left GUI, 4-7 the right
ones), and flags bit 0 = pressed (else released), bit 1 = the device
repeats held keys itself (PS/2 typematic). `ps2kbd` writes them to `init`
over a channel; the kernel's USB driver over the kernel input channel
(`PA_KERNEL_INPUT`). Modifier keys come as their own events (usages
0xE0-0xE7) too.

Since step 7 `init` is the **console service**. It turns key events into
bytes with the keyboard layout (built-in US; others in
`/usr/share/keymaps/NAME`, chosen by `/etc/keymap`, reloaded on request
from the shell's `loadkeys`), as xterm does: UTF-8 characters, Ctrl codes,
Alt as an ESC prefix, `ESC [ A`-`D` for the arrows, `ESC [ n ~` for
Insert/Delete/PgUp/PgDn/F5-F12, `ESC O P`-`S` for F1-F4, xterm modifier
parameters (`ESC [ 1 ; 5 C` for Ctrl+Right). It repeats held USB keys
itself (after 500 ms, every 33 ms). Shift+PgUp/PgDn scroll the screen
console's history (500 lines).

In **cooked** mode (the default) `init` edits the typed line (echo,
Backspace, Ctrl+U, Ctrl+W), sends it to the program reading the console on
Enter, and prints what programs write. In **raw** mode the bytes of each
key go to the program as they are typed. A program's fds 0-2 are handles
to the console channel; the protocol (`<rustux/console.h>`) is a 32-bit op
per message: `WRITE` (1, program → console), `INPUT` (2, console →
program; a line, or a key's bytes in raw mode; no bytes = end of input from
Ctrl+D) and `SET_MODE` (3, program → console: `u32 lflag, u32 iflag` with
the termios bits `ICANON`, `ECHO`, `ISIG` and `ICRNL`; `tcsetattr()` sends
it). With `ISIG` Ctrl+C raises `USER_SIGNAL_0` on the programs' end of the
channel; the shell then kills the program in the foreground and clears it.
The shell's `restart-kbd` command asks `init` (over a control channel,
`PA_USER0`) to kill the keyboard driver, which `init` then restarts.

The screen console (`src/drivers/display/console.rs`) is a VT100/xterm
terminal: cursor movement and positioning, erasing, insert/delete of
characters and lines, scroll regions, 16, 256 and 24-bit colours, bold,
underline and reverse, the alternate screen (`ESC [ ? 1049 h`), cursor
visibility, autowrap, save/restore cursor, UTF-8 with box drawing, blocks,
accented Latin letters and a few symbols. A line feed also returns to
column 0 (newline mode, `ESC [ 20 l` turns it off), since there is no tty
layer adding the carriage return. Programs ask for its size with
`ioctl(TIOCGWINSZ)` (from `system_get_stats`).

### Unix-style calls (removed in step 8)

`write` (0x60), `read` (0x61), `open` (0x62), `close` (0x63), `lseek`
(0x64), `getpid` (0x70), `getppid` (0x71), `spawn` (0x03) and
`spawn_process` (0x0B) are gone, with the kernel's ramdisk, its VFS and its
per-process fd table: the C library provides file descriptors on top of
handles (console channels, filesystem connections, sockets), like
Fuchsia's `fdio`, and the filesystem service holds the files. `yield`
(0x72) stays (tests, and the C library waits with it when the console's
queue is full).

---

## Example: start a child process and talk to it

Abridged from `userspace/c-progs/ipctest.c`, which runs a copy of its own
image in the child:

```c
#include <rustux/process.h>             // rx_job_default, rx_vmar_root, ...

int main(void) {

    rx_handle_t proc, vmar, thread, c0, c1;
    rx_process_create(rx_job_default, "child", 5, 0, &proc, &vmar);
    // ... map code (a VMO made executable with rx_vmo_replace_as_executable)
    //     and a stack into the child through `vmar` ...
    rx_thread_create(proc, "main", 4, 0, &thread);
    rx_channel_create(0, &c0, &c1);
    rx_process_start(proc, thread, entry, stack_top - 8, c1, 0);  // c1 moves

    rx_object_wait_one(c0, RX_CHANNEL_READABLE, RX_TIME_INFINITE, 0);  // blocks
    char buf[64];
    rx_handle_t handles[4];
    uint32_t nb, nh;
    rx_channel_read(c0, 0, buf, handles, sizeof buf, 4, &nb, &nh);

    rx_object_wait_one(proc, RX_PROCESS_TERMINATED, RX_TIME_INFINITE, 0);
    rx_info_process_t info;
    rx_object_get_info(proc, RX_INFO_PROCESS, &info, sizeof info, 0, 0);
    rx_exit(info.return_code);
}
```

---

## References

- **Zircon Syscalls:** https://fuchsia.dev/fuchsia-src/reference/syscalls
- **Linux Syscalls:** https://man7.org/linux/man-pages/man2/syscalls.2.html
- **AMD64 ABI:** https://gitlab.com/x86-psABIs/x86-64-ABI

---

*Last Updated: 2025-01-18*
*Author: Rustux Kernel Team*
*License: MIT*

// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// Process startup and spawning in the Rustux C library.

#ifndef RUSTUX_PROCESS_H
#define RUSTUX_PROCESS_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#include <rustux/syscalls.h>
#include <stddef.h>

// Handles from the bootstrap message (0 if not given)
extern rx_handle_t rx_proc_self, rx_thread_self, rx_job_default, rx_vmar_root;

// Take another bootstrap handle by its info word (e.g. RX_PA_USER0);
// 0 if there is none. Each handle can be taken once.
rx_handle_t rx_take_startup_handle(uint32_t info);

// File descriptor kinds (also bits 12-15 of a PA_FD info word's argument)
#define RX_FD_NONE    0
#define RX_FD_CONSOLE 1   // a channel to the console service
#define RX_FD_LOG     2   // a debug log handle (output only)
#define RX_FD_FILE    3   // a connection to the filesystem service (file or directory)
#define RX_FD_PIPE    4   // a socket
#define RX_FD_PTY     5   // a pseudo-terminal's master (posix_openpt; not passed to programs)
#define RX_FD_SOCKET  6   // a network socket (net.c; not passed to programs)
#define RX_FD_INFO(fd, kind) RX_PA_HND(RX_PA_FD, (uint32_t)(fd) | ((uint32_t)(kind) << 12))

// The namespace root (a directory connection to the filesystem service),
// 0 if there is none yet. rx_ns_set_root() replaces it (init does this
// once fsd runs); the old one is closed.
rx_handle_t rx_ns_root(void);
void rx_ns_set_root(rx_handle_t root);

// Put handle `h` (of kind `kind`) behind file descriptor `fd`, closing
// what was there. Returns 0 or -1 (errno set).
int rx_fd_bind(int fd, int kind, rx_handle_t h);
// The handle behind `fd` (0 if none); the fd keeps owning it
rx_handle_t rx_fd_handle(int fd);
// A new handle for what `fd` refers to (a copy, or for a file a connection
// sharing its offset), to pass to another process; *kind gets its RX_FD_*
rx_handle_t rx_fd_export(int fd, int *kind);
// Errno value for a negative rx_status_t
int rx_status_to_errno(rx_status_t s);

// rx_spawn flags
#define RX_SPAWN_CLONE_STDIO 1u   // the child gets copies of fds 0, 1 and 2
#define RX_SPAWN_CLONE_NS    2u   // the child gets a connection to our namespace root
#define RX_SPAWN_CLONE_ALL   (RX_SPAWN_CLONE_STDIO | RX_SPAWN_CLONE_NS)

typedef struct {
    uint32_t info;       // e.g. RX_PA_USER0
    rx_handle_t handle;  // moved into the child
} rx_spawn_handle_t;

// Start the program in the file at `path` with `argv` (NULL-terminated;
// NULL means just the path) and `envp` (NULL: the caller's environment),
// in our job. `handles` are moved into the child, even on failure. Returns
// 0 and a process handle in *proc_out (wait for RX_PROCESS_TERMINATED), or
// a negative rx_status_t (errno is set too: ENOENT, ENOEXEC, ...).
rx_status_t rx_spawn(const char *path, char *const argv[], char *const envp[], uint32_t flags,
                     const rx_spawn_handle_t *handles, uint32_t nhandles, rx_handle_t *proc_out);
// The same in `job`
rx_status_t rx_spawn_etc(rx_handle_t job, const char *path, char *const argv[], char *const envp[],
                         uint32_t flags, const rx_spawn_handle_t *handles, uint32_t nhandles,
                         rx_handle_t *proc_out);
// The same from an ELF image in memory, named `name`
rx_status_t rx_spawn_image(rx_handle_t job, const char *name, const void *elf, size_t len,
                           char *const argv[], char *const envp[], uint32_t flags,
                           const rx_spawn_handle_t *handles, uint32_t nhandles, rx_handle_t *proc_out);

// As rx_spawn_etc, the child acting as `creds` (root only: login, su,
// sudo). The program must be one those credentials may run.
rx_status_t rx_spawn_as(rx_handle_t job, const rx_creds_t *creds, const char *path, char *const argv[],
                        char *const envp[], uint32_t flags, const rx_spawn_handle_t *handles, uint32_t nhandles,
                        rx_handle_t *proc_out);

// Wait for a process to end and return its exit code (closes `proc`)
int64_t rx_wait_process(rx_handle_t proc);

// System services: malloc's memory committed when mapped (ENOMEM from
// malloc instead of being ended by a page fault when memory runs out)
void rx_malloc_commit(int on);

#ifdef __cplusplus
}
#endif

#endif

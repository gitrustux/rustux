// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

#ifndef _SYS_TYPES_H
#define _SYS_TYPES_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#include <stddef.h>
#include <stdint.h>

typedef long ssize_t;
typedef long off_t;
typedef int pid_t;
typedef unsigned int uid_t;
typedef unsigned int gid_t;
typedef unsigned int id_t;
// The BSD names (nginx and others use them)
typedef unsigned char u_char;
typedef unsigned short u_short;
typedef unsigned int u_int;
typedef unsigned long u_long;
typedef char *caddr_t;
typedef unsigned int mode_t;
typedef long time_t;
typedef long suseconds_t;
typedef unsigned int useconds_t;
typedef unsigned long ino_t;
// (as musl's for the architecture: Rust's libc crate assumes its layouts)
#if defined(__x86_64__)
typedef unsigned long nlink_t;
typedef long blksize_t;
#else
typedef unsigned int nlink_t;
typedef int blksize_t;
#endif
typedef long blkcnt_t;
typedef unsigned long dev_t;
typedef int clockid_t_;
typedef unsigned long pthread_t;
typedef unsigned int pthread_key_t;
typedef int pthread_once_t;
typedef union { int __i[14]; unsigned long __s[7]; } pthread_attr_t;
typedef union { int __i[10]; void *__p[5]; } pthread_mutex_t;
typedef struct { unsigned __attr; } pthread_mutexattr_t;
typedef union { int __i[12]; void *__p[6]; } pthread_cond_t;
typedef struct { unsigned __attr; } pthread_condattr_t;
typedef union { int __i[14]; void *__p[7]; } pthread_rwlock_t;
typedef struct { unsigned __attr[2]; } pthread_rwlockattr_t;

#ifdef __cplusplus
}
#endif

#endif

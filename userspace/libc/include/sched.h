// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

#ifndef _SCHED_H
#define _SCHED_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif
#include <sys/types.h>

// Scheduling policies and CPU sets (2026-12-08, W5: OpenH264's threads).
// The kernel schedules threads itself: policies and priorities are
// accepted and not acted on, a CPU set names every processor
#define SCHED_OTHER 0
#define SCHED_FIFO 1
#define SCHED_RR 2
#define SCHED_BATCH 3
#define SCHED_IDLE 5
struct sched_param { int sched_priority; };
int sched_get_priority_max(int policy);
int sched_get_priority_min(int policy);
int sched_getscheduler(pid_t pid);
int sched_setscheduler(pid_t pid, int policy, const struct sched_param *p);
int sched_getparam(pid_t pid, struct sched_param *p);
int sched_setparam(pid_t pid, const struct sched_param *p);

#define CPU_SETSIZE 1024
typedef struct { unsigned long __bits[CPU_SETSIZE / (8 * sizeof(unsigned long))]; } cpu_set_t;
#define __CPU_WORD(i) ((i) / (8 * sizeof(unsigned long)))
#define __CPU_BIT(i) (1UL << ((i) % (8 * sizeof(unsigned long))))
#define CPU_ZERO(s) __builtin_memset((s), 0, sizeof(cpu_set_t))
#define CPU_SET(i, s) ((i) < CPU_SETSIZE ? ((s)->__bits[__CPU_WORD(i)] |= __CPU_BIT(i)) : 0)
#define CPU_CLR(i, s) ((i) < CPU_SETSIZE ? ((s)->__bits[__CPU_WORD(i)] &= ~__CPU_BIT(i)) : 0)
#define CPU_ISSET(i, s) ((i) < CPU_SETSIZE ? (((s)->__bits[__CPU_WORD(i)] & __CPU_BIT(i)) != 0) : 0)
static inline int __cpu_count(const cpu_set_t *s) {
    int n = 0;
    for (unsigned i = 0; i < sizeof(s->__bits) / sizeof(s->__bits[0]); i++) n += __builtin_popcountl(s->__bits[i]);
    return n;
}
#define CPU_COUNT(s) __cpu_count(s)
int sched_getaffinity(pid_t pid, size_t size, cpu_set_t *set);
int sched_setaffinity(pid_t pid, size_t size, const cpu_set_t *set);

int sched_yield(void);
#ifdef __cplusplus
}
#endif

#endif

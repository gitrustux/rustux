// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// threadtest: threads in the C library (checklist step 10): thread-local
// storage, create/join/detach, mutexes, condition variables, keys, once,
// errno per thread, sleeping and timed waits

#include <errno.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <rustux/syscalls.h>

static int passed, failed;

static void check(const char *name, int ok) {
    if (ok) passed++;
    else { failed++; printf("  FAIL %s\n", name); }
}

static __thread int tls_init = 42;
static __thread long tls_zero[8];

static void *tls_worker(void *arg) {
    long ok = tls_init == 42 && tls_zero[3] == 0;
    tls_init = (int)(long)arg;
    tls_zero[3] = (long)arg;
    usleep(10000);
    ok = ok && tls_init == (int)(long)arg && tls_zero[3] == (long)arg;
    return (void *)ok;
}

// Threads that wait together until told to end (600 at once)
static pthread_mutex_t hold_m = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t hold_cv = PTHREAD_COND_INITIALIZER;
static int held_alive, hold_go;

static void *held_worker(void *arg) {
    (void)arg;
    pthread_mutex_lock(&hold_m);
    held_alive++;
    while (!hold_go) pthread_cond_wait(&hold_cv, &hold_m);
    pthread_mutex_unlock(&hold_m);
    return 0;
}

static pthread_mutex_t m = PTHREAD_MUTEX_INITIALIZER;
static long counter;

static void *count_worker(void *arg) {
    (void)arg;
    for (int i = 0; i < 20000; i++) {
        pthread_mutex_lock(&m);
        counter++;
        pthread_mutex_unlock(&m);
    }
    return 0;
}

static pthread_cond_t cv = PTHREAD_COND_INITIALIZER;
static int ready, consumed;

static void *consumer(void *arg) {
    (void)arg;
    pthread_mutex_lock(&m);
    while (!ready) pthread_cond_wait(&cv, &m);
    consumed++;
    pthread_mutex_unlock(&m);
    return 0;
}

static void *errno_worker(void *arg) {
    (void)arg;
    errno = 0;
    close(-1); // EBADF in this thread only
    return (void *)(long)(errno == EBADF);
}

static pthread_key_t key;
static int destroyed;
static void key_dtor(void *v) { __atomic_fetch_add(&destroyed, (int)(long)v, __ATOMIC_SEQ_CST); }

static void *key_worker(void *arg) {
    pthread_setspecific(key, arg);
    return (void *)(long)(pthread_getspecific(key) == arg);
}

static int once_runs;
static pthread_once_t once = PTHREAD_ONCE_INIT;
static void once_fn(void) { once_runs++; }
static void *once_worker(void *arg) {
    (void)arg;
    pthread_once(&once, once_fn);
    return 0;
}

// stdio's locks (2026-12-21): threads printing long lines at once into
// one stream; every line must come out whole
enum { PRINTERS = 4, LINES = 300 };
static void *print_worker(void *arg) {
    FILE *f = arg;
    char pad[121];
    memset(pad, 'a' + (int)(pthread_self() % 26), 120);
    pad[120] = 0;
    for (int i = 0; i < LINES; i++) {
        // one call, whole: vfprintf holds the lock across the format
        // (its pieces would otherwise be another thread's to split)
        fprintf(f, "<%s%c\n", pad, '>');
        // several calls, whole only inside flockfile (POSIX makes each
        // call atomic, not a run of them)
        flockfile(f);
        putc_unlocked('[', f);
        fputs_unlocked(pad, f);
        fputs_unlocked("]\n", f);
        funlockfile(f);
    }
    return 0;
}

static volatile int detached_ran;
static void *detached_worker(void *arg) {
    (void)arg;
    detached_ran = 1;
    return 0;
}

// Two threads reading one channel (the 0.3.0 review): one with a 16-byte
// buffer, one with a large one, while a third writes 8- and 2000-byte
// messages. The kernel checked a message's size, then took the next one,
// so the small reader could be given a large message past its buffer.
#define RACE_MSGS 20000
static rx_handle_t race_rd;
static volatile int race_got, race_bad;
static void *race_writer(void *a) {
    rx_handle_t w = (rx_handle_t)(uintptr_t)a;
    static char big[2000];
    memset(big, 'B', sizeof big);
    for (int i = 0; i < RACE_MSGS;) {
        rx_status_t r = rx_channel_write(w, 0, big, (i & 1) ? 2000 : 8, 0, 0);
        if (r == RX_OK) i++;
        else sched_yield();
    }
    return 0;
}
static void *race_reader(void *a) {
    int smallbuf = a != 0;
    struct { char buf[16]; char guard[4096]; } *s = malloc(sizeof *s);
    char *large = malloc(4096);
    memset(s->guard, 0x5A, sizeof s->guard);
    while (__atomic_load_n(&race_got, __ATOMIC_SEQ_CST) < RACE_MSGS) {
        uint32_t nb = 0, nh = 0;
        rx_status_t r = smallbuf ? rx_channel_read(race_rd, 0, s->buf, 0, 16, 0, &nb, &nh)
                                 : rx_channel_read(race_rd, 0, large, 0, 4096, 0, &nb, &nh);
        if (r == RX_OK) {
            if (smallbuf && nb > 16) __atomic_add_fetch(&race_bad, 1, __ATOMIC_SEQ_CST);
            __atomic_add_fetch(&race_got, 1, __ATOMIC_SEQ_CST);
        } else sched_yield();
    }
    for (size_t i = 0; i < sizeof s->guard; i++)
        if (s->guard[i] != 0x5A) { __atomic_add_fetch(&race_bad, 1, __ATOMIC_SEQ_CST); break; }
    free(s);
    free(large);
    return 0;
}
static void channel_race(void) {
    rx_handle_t w;
    if (rx_channel_create(0, &w, &race_rd) != RX_OK) { check("channel_create for the race", 0); return; }
    pthread_t t[3];
    pthread_create(&t[0], 0, race_writer, (void *)(uintptr_t)w);
    pthread_create(&t[1], 0, race_reader, (void *)1);
    pthread_create(&t[2], 0, race_reader, 0);
    for (int i = 0; i < 3; i++) pthread_join(t[i], 0);
    rx_handle_close(w);
    rx_handle_close(race_rd);
    if (race_bad || race_got != RACE_MSGS) printf("  (%d messages read by two threads, %d past the small buffer)\n", race_got, race_bad);
    check("two threads reading one channel: none given a message past its buffer", race_bad == 0 && race_got == RACE_MSGS);
}

int main(void) {
    printf("threadtest: threads, locks and thread-local storage\n");
    pthread_t t[8];
    void *r;

    check("TLS initial values in main", tls_init == 42 && tls_zero[0] == 0);
    tls_init = 7;
    int ok = 1;
    for (long i = 0; i < 4; i++) ok &= pthread_create(&t[i], 0, tls_worker, (void *)(i + 100)) == 0;
    for (int i = 0; i < 4; i++) { pthread_join(t[i], &r); ok &= r == (void *)1; }
    check("each thread has its own TLS copy", ok);
    check("main's TLS untouched", tls_init == 7 && tls_zero[3] == 0);

    for (int i = 0; i < 4; i++) pthread_create(&t[i], 0, count_worker, 0);
    for (int i = 0; i < 4; i++) pthread_join(t[i], 0);
    check("mutex: 4 x 20000 increments", counter == 80000);

    for (int i = 0; i < 3; i++) pthread_create(&t[i], 0, consumer, 0);
    usleep(20000);
    pthread_mutex_lock(&m);
    ready = 1;
    pthread_cond_broadcast(&cv);
    pthread_mutex_unlock(&m);
    for (int i = 0; i < 3; i++) pthread_join(t[i], 0);
    check("condition variable broadcast wakes all", consumed == 3);

    pthread_mutex_lock(&m);
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    ts.tv_nsec += 50000000;
    if (ts.tv_nsec >= 1000000000) { ts.tv_sec++; ts.tv_nsec -= 1000000000; }
    struct timespec a, b;
    clock_gettime(CLOCK_MONOTONIC, &a);
    int tr = pthread_cond_timedwait(&cv, &m, &ts);
    clock_gettime(CLOCK_MONOTONIC, &b);
    pthread_mutex_unlock(&m);
    long ms = (b.tv_sec - a.tv_sec) * 1000 + (b.tv_nsec - a.tv_nsec) / 1000000;
    check("cond_timedwait times out after 50 ms", tr == ETIMEDOUT && ms >= 45 && ms < 500);

    errno = 0;
    pthread_create(&t[0], 0, errno_worker, 0);
    pthread_join(t[0], &r);
    check("errno is per thread", r == (void *)1 && errno == 0);

    pthread_key_create(&key, key_dtor);
    pthread_setspecific(key, (void *)1000);
    for (long i = 1; i <= 3; i++) pthread_create(&t[i], 0, key_worker, (void *)i);
    ok = 1;
    for (int i = 1; i <= 3; i++) { pthread_join(t[i], &r); ok &= r == (void *)1; }
    check("keys: own value per thread", ok && pthread_getspecific(key) == (void *)1000);
    check("keys: destructors run at thread exit", destroyed == 6);

    for (int i = 0; i < 6; i++) pthread_create(&t[i], 0, once_worker, 0);
    for (int i = 0; i < 6; i++) pthread_join(t[i], 0);
    check("pthread_once runs once", once_runs == 1);

    pthread_mutexattr_t ma;
    pthread_mutexattr_init(&ma);
    pthread_mutexattr_settype(&ma, PTHREAD_MUTEX_RECURSIVE);
    pthread_mutex_t rm;
    pthread_mutex_init(&rm, &ma);
    check("recursive mutex", pthread_mutex_lock(&rm) == 0 && pthread_mutex_lock(&rm) == 0 &&
                             pthread_mutex_unlock(&rm) == 0 && pthread_mutex_unlock(&rm) == 0 &&
                             pthread_mutex_trylock(&rm) == 0 && pthread_mutex_unlock(&rm) == 0);
    check("trylock of a held mutex -> EBUSY", pthread_mutex_lock(&m) == 0 && pthread_mutex_trylock(&m) == EBUSY &&
                                               pthread_mutex_unlock(&m) == 0);

    {
        char path[] = "/tmp/threadtest-XXXXXX";
        int fd = mkstemp(path);
        FILE *f = fd >= 0 ? fdopen(fd, "w+") : 0;
        ok = f != 0;
        for (int i = 0; ok && i < PRINTERS; i++) ok = pthread_create(&t[i], 0, print_worker, f) == 0;
        for (int i = 0; ok && i < PRINTERS; i++) pthread_join(t[i], 0);
        int lines = 0, whole = 0;
        if (ok) {
            fflush(f);
            rewind(f);
            char line[256];
            while (fgets(line, sizeof line, f)) {
                lines++;
                size_t n = strlen(line);
                char o = line[0], c = o == '<' ? '>' : ']';
                int same = n == 123 && (o == '<' || o == '[') && line[121] == c && line[122] == '\n';
                for (size_t k = 2; same && k < 121; k++) same = line[k] == line[1];
                if (!same && lines - whole < 3)
                    printf("  (line %d, %zu bytes: %.20s...%s", lines, n, line, n > 20 ? line + n - 6 : "\n");
                whole += same;
            }
            fclose(f);
            unlink(path);
        }
        int good = ok && lines == 2 * PRINTERS * LINES && whole == lines;
        if (!good) printf("  (stdio: %d lines of %d, %d whole)\n", lines, 2 * PRINTERS * LINES, whole);
        check("stdio: lines from 4 threads at once come out whole", good);
        flockfile(stdout);
        check("ftrylockfile: the holder may take it again", ftrylockfile(stdout) == 0);
        funlockfile(stdout);
        funlockfile(stdout);
    }

    pthread_attr_t attr;
    pthread_attr_init(&attr);
    pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
    pthread_attr_setstacksize(&attr, 64 * 1024);
    check("detached thread", pthread_create(&t[0], &attr, detached_worker, 0) == 0);
    for (int i = 0; i < 100 && !detached_ran; i++) usleep(1000);
    check("  ran", detached_ran);
    // Many short threads: memory is given back
    ok = 1;
    for (int i = 0; i < 200 && ok; i++) {
        ok = pthread_create(&t[0], 0, detached_worker, 0) == 0 && pthread_join(t[0], 0) == 0;
    }
    check("200 threads created and joined", ok);

    // More threads alive at once than the system once had room for (256
    // threads and processes in all, before 2026-12-10)
    enum { MANY = 600 };
    static pthread_t many[MANY];
    pthread_attr_t small;
    pthread_attr_init(&small);
    pthread_attr_setstacksize(&small, 64 * 1024);
    int made = 0;
    while (made < MANY && pthread_create(&many[made], &small, held_worker, 0) == 0) made++;
    int alive = 0;
    for (int i = 0; i < 5000; i++) {
        pthread_mutex_lock(&hold_m);
        alive = held_alive;
        pthread_mutex_unlock(&hold_m);
        if (alive >= made) break;
        usleep(1000);
    }
    pthread_mutex_lock(&hold_m);
    hold_go = 1;
    pthread_cond_broadcast(&hold_cv);
    pthread_mutex_unlock(&hold_m);
    int joined = 0;
    for (int i = 0; i < made; i++) joined += pthread_join(many[i], 0) == 0;
    printf("  (%d threads made, %d alive at once, %d joined)\n", made, alive, joined);
    check("600 threads alive at once, then joined", made == MANY && alive == MANY && joined == MANY);

    channel_race();

    printf("threadtest: %d passed, %d failed\n", passed, failed);
    return failed;
}

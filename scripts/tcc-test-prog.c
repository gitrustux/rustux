/* The tcc test's program (scripts/run-tcc-test.sh): compiled by tcc on
   Rustica, it uses the C library the way small programs do. Each line it
   prints is a check the test looks for. */
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static int constructed;
__attribute__((constructor)) static void early(void) { constructed = 42; }

/* (tcc -run cannot have thread-local variables: TinyCC's own limit) */
#ifdef NO_TLS
static int mine;
#else
static __thread int mine;
#endif
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static long total;

static void *worker(void *arg) {
    mine = (int)(intptr_t)arg;
    for (int i = 0; i < 100000; i++) {
        pthread_mutex_lock(&lock);
        total++;
        pthread_mutex_unlock(&lock);
    }
    return (void *)(intptr_t)(mine * 10);
}

static int cmp(const void *a, const void *b) { return *(const int *)a - *(const int *)b; }

int main(int argc, char **argv) {
    printf("constructor: %d\n", constructed);
    /* the heap: many blocks, one large */
    int n = 100000;
    int *v = malloc(n * sizeof *v);
    for (int i = 0; i < n; i++) v[i] = (i * 7919) % n;
    qsort(v, n, sizeof *v, cmp);
    int sorted = 1;
    for (int i = 1; i < n; i++) sorted &= v[i - 1] <= v[i];
    printf("qsort: %s\n", sorted ? "sorted" : "NOT sorted");
    free(v);
    /* floating point and the maths library */
    char buf[64];
    snprintf(buf, sizeof buf, "%.4f %.2e %g", sqrt(2.0), pow(10, -3) * 1.5, strtod("2.5e1", 0));
    printf("maths: %s\n", buf);
    /* files */
    FILE *f = fopen("/tmp/tcc-file.txt", "w");
    fprintf(f, "line %d\n", 7);
    fclose(f);
    f = fopen("/tmp/tcc-file.txt", "r");
    int k = 0;
    fscanf(f, "line %d", &k);
    fclose(f);
    printf("file: %d\n", k);
    errno = 0;
    int fd = open("/no/such/file", O_RDONLY);
    printf("errno: %d %s\n", fd, errno == ENOENT ? "ENOENT" : strerror(errno));
    /* threads, their own thread-local variables */
    pthread_t t[4];
    for (intptr_t i = 0; i < 4; i++) pthread_create(&t[i], 0, worker, (void *)(i + 1));
    long sum = 0;
    for (int i = 0; i < 4; i++) {
        void *r;
        pthread_join(t[i], &r);
        sum += (intptr_t)r;
    }
    mine = 5;
    printf("threads: total %ld, returned %ld, main's own %d\n", total, sum, mine);
    printf("args: %d %s\n", argc, argc > 1 ? argv[1] : "-");
    printf("env: %s\n", getenv("TCCTEST") ? getenv("TCCTEST") : "-");
    return 3;
}

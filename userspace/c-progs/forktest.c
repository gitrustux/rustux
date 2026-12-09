// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// forktest: fork (2026-12-03, the server stack's second step; the
// `process_fork` call, libc/src/fork.c): the child's copy of memory,
// MAP_SHARED memory, getpid/getppid, waitpid's status, pipes, open files
// shared (and their offset), files opened after the fork, a forked child
// that forks, many forks without leaking, a fork beside another thread,
// a listening socket shared by several children that each accept, and
// fork then exec.

#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/sysinfo.h>
#include <time.h>
#include <sys/wait.h>
#include <unistd.h>

static int failed;

static void check(int ok, const char *what) {
    printf("  %s %s\n", ok ? "ok  " : "FAIL", what);
    if (!ok) failed++;
}

static int exit_status(pid_t pid) {
    int st = -1;
    if (waitpid(pid, &st, 0) != pid) return -1;
    return WIFEXITED(st) ? WEXITSTATUS(st) : -1;
}

static int global = 1;
static volatile int spin_stop;

static void *spinner(void *arg) {
    (void)arg;
    while (!spin_stop) usleep(1000);
    return 0;
}

int main(int argc, char **argv) {
    // (exec in place: the program run by exec says its ids, its fd 3)
    if (argc > 1 && !strcmp(argv[1], "--ids")) {
        printf("%ld %ld %d\n", (long)getpid(), (long)getppid(), (int)write(3, "x", 1));
        return 0;
    }
    printf("forktest: fork\n");
    pid_t me = getpid();

    // 1. The basics: two returns, the ids, the exit status
    pid_t pid = fork();
    if (pid == 0) _exit(getppid() == me && getpid() != me ? 7 : 1);
    check(pid > 0 && pid != me, "fork returns the child's id in the parent");
    check(exit_status(pid) == 7, "the child sees 0, its own id and its parent's (getppid); waitpid gets its status");

    // 2. Memory: the child's writes are its own; the heap works in it
    char *heap = malloc(100000);
    memset(heap, 'p', 100000);
    pid = fork();
    if (pid == 0) {
        int ok = global == 1 && heap[99999] == 'p';
        global = 2;
        memset(heap, 'c', 100000);
        char *more = malloc(1 << 20);
        ok = ok && more && (memset(more, 1, 1 << 20), 1);
        _exit(ok ? 0 : 1);
    }
    check(exit_status(pid) == 0, "the child has a copy of the memory (globals, the heap) and can allocate");
    check(global == 1 && heap[0] == 'p' && heap[99999] == 'p', "the child's writes do not reach the parent");
    free(heap);

    // 3. MAP_SHARED memory is the same in both; MAP_PRIVATE is copied
    volatile int *sh = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    volatile int *pv = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    sh[0] = 5;
    pv[0] = 5;
    pid = fork();
    if (pid == 0) {
        sh[0] = 42;
        pv[0] = 42;
        _exit(0);
    }
    exit_status(pid);
    check(sh[0] == 42, "MAP_SHARED memory is shared with the child");
    check(pv[0] == 5, "MAP_PRIVATE memory is the child's own");

    // 4. A pipe made before the fork
    int p[2];
    pipe(p);
    pid = fork();
    if (pid == 0) {
        close(p[0]);
        const char *m = "through the pipe";
        write(p[1], m, strlen(m));
        _exit(0);
    }
    close(p[1]);
    char buf[256] = { 0 };
    ssize_t n = 0, k;
    while ((k = read(p[0], buf + n, sizeof buf - 1 - (size_t)n)) > 0) n += k;
    close(p[0]);
    exit_status(pid);
    check(strcmp(buf, "through the pipe") == 0, "a pipe from the child to the parent (end of file once it exits)");

    // 5. A file open before the fork: one offset; files opened after
    const char *path = "/tmp/forktest.txt";
    int fd = open(path, O_RDWR | O_CREAT | O_TRUNC, 0644);
    write(fd, "parent1 ", 8);
    pid = fork();
    if (pid == 0) {
        write(fd, "child ", 6);
        int g = open("/tmp/forktest-child.txt", O_WRONLY | O_CREAT | O_TRUNC, 0644);
        int ok = g >= 0 && write(g, "mine", 4) == 4 && close(g) == 0;
        _exit(ok ? 0 : 1);
    }
    int cst = exit_status(pid);
    write(fd, "parent2", 7);
    lseek(fd, 0, SEEK_SET);
    memset(buf, 0, sizeof buf);
    read(fd, buf, sizeof buf - 1);
    close(fd);
    check(strcmp(buf, "parent1 child parent2") == 0, "an open file is shared, offset and all (as on Unix)");
    int g = open("/tmp/forktest-child.txt", O_RDONLY);
    memset(buf, 0, sizeof buf);
    if (g >= 0) { read(g, buf, sizeof buf - 1); close(g); }
    check(cst == 0 && strcmp(buf, "mine") == 0, "the child opens and writes files of its own");
    unlink(path);
    unlink("/tmp/forktest-child.txt");

    // 6. A child that forks
    pid = fork();
    if (pid == 0) {
        pid_t q = fork();
        if (q == 0) _exit(3);
        _exit(exit_status(q) == 3 ? 4 : 1);
    }
    check(exit_status(pid) == 4, "a forked child forks and waits for its own child");

    // 7. Many forks
    int ok = 1;
    for (int i = 0; i < 100 && ok; i++) {
        pid = fork();
        if (pid == 0) _exit(i & 0x7F);
        ok = pid > 0 && exit_status(pid) == (i & 0x7F);
    }
    check(ok, "100 forks in a row, each waited for");

    // 8. Fork while another thread runs: the child has one thread
    pthread_t t;
    pthread_create(&t, 0, spinner, 0);
    pid = fork();
    if (pid == 0) {
        char *x = malloc(1000);
        _exit(x ? 9 : 1);
    }
    check(exit_status(pid) == 9, "fork beside another thread (the child has only the caller's)");
    spin_stop = 1;
    pthread_join(t, 0);

    // 9. A listening socket shared by three children, each accepting
    int ls = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in a;
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    a.sin_port = htons(47123);
    int one = 1;
    setsockopt(ls, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
    int lok = bind(ls, (struct sockaddr *)&a, sizeof a) == 0 && listen(ls, 16) == 0;
    pid_t kids[3];
    for (int i = 0; i < 3; i++) {
        kids[i] = fork();
        if (kids[i] == 0) {
            // each serves two connections: replies with its own id
            for (int j = 0; j < 2; j++) {
                int c = accept(ls, 0, 0);
                if (c < 0) _exit(1);
                char line[32];
                int len = snprintf(line, sizeof line, "%d\n", (int)getpid());
                write(c, line, (size_t)len);
                close(c);
            }
            _exit(0);
        }
    }
    close(ls);
    int answers = 0, distinct = 0;
    pid_t seen[6];
    for (int i = 0; i < 6; i++) {
        int c = socket(AF_INET, SOCK_STREAM, 0);
        if (connect(c, (struct sockaddr *)&a, sizeof a) == 0) {
            memset(buf, 0, sizeof buf);
            n = 0;
            while ((k = read(c, buf + n, sizeof buf - 1 - (size_t)n)) > 0) n += k;
            pid_t who = (pid_t)atoi(buf);
            int known = 0;
            for (int j = 0; j < answers; j++) known |= seen[j] == who;
            if (!known) distinct++;
            if (who > 0) seen[answers++] = who;
        }
        close(c);
    }
    int all = 1;
    for (int i = 0; i < 3; i++) all = all && exit_status(kids[i]) == 0;
    check(lok && answers == 6 && all, "three children accept from one listening socket: 6 connections answered");
    check(distinct == 3, "every child served some of them");

    // 10. fork and exec: the program gets the pipe as its stdout; its exit
    //     status is the forked child's
    pipe(p);
    pid = fork();
    if (pid == 0) {
        dup2(p[1], 1);
        close(p[0]);
        close(p[1]);
        execlp("echo", "echo", "from", "exec", (char *)0);
        _exit(127);
    }
    close(p[1]);
    memset(buf, 0, sizeof buf);
    n = 0;
    while ((k = read(p[0], buf + n, sizeof buf - 1 - (size_t)n)) > 0) n += k;
    close(p[0]);
    check(strcmp(buf, "from exec\n") == 0 && exit_status(pid) == 0, "fork, then exec a program with a pipe as its output (execlp, PATH)");
    // Descriptors over a socketpair (SCM_RIGHTS, SV2b): the child sends
    // a pipe's write end; the parent writes into it and reads the other end
    {
        int sp[2], pp[2];
        socketpair(AF_UNIX, SOCK_STREAM, 0, sp);
        pipe(pp);
        pid = fork();
        if (pid == 0) {
            char c = 'f';
            struct iovec iov = { &c, 1 };
            char ctl[CMSG_SPACE(sizeof(int))];
            memset(ctl, 0, sizeof ctl);
            struct msghdr mh;
            memset(&mh, 0, sizeof mh);
            mh.msg_iov = &iov;
            mh.msg_iovlen = 1;
            mh.msg_control = ctl;
            mh.msg_controllen = sizeof ctl;
            struct cmsghdr *cm = CMSG_FIRSTHDR(&mh);
            cm->cmsg_level = SOL_SOCKET;
            cm->cmsg_type = SCM_RIGHTS;
            cm->cmsg_len = CMSG_LEN(sizeof(int));
            memcpy(CMSG_DATA(cm), &pp[1], sizeof(int));
            _exit(sendmsg(sp[1], &mh, 0) == 1 ? 0 : 1);
        }
        close(pp[1]);
        char c = 0;
        struct iovec iov = { &c, 1 };
        char ctl[CMSG_SPACE(sizeof(int))];
        struct msghdr mh;
        memset(&mh, 0, sizeof mh);
        mh.msg_iov = &iov;
        mh.msg_iovlen = 1;
        mh.msg_control = ctl;
        mh.msg_controllen = sizeof ctl;
        ssize_t got = recvmsg(sp[0], &mh, 0);
        struct cmsghdr *cm = CMSG_FIRSTHDR(&mh);
        int passed = -1;
        if (cm && cm->cmsg_type == SCM_RIGHTS) memcpy(&passed, CMSG_DATA(cm), sizeof(int));
        int wrote = passed >= 0 ? (int)write(passed, "via", 3) : -1;
        if (passed >= 0) close(passed);
        memset(buf, 0, sizeof buf);
        int st = exit_status(pid);
        n = (int)read(pp[0], buf, sizeof buf - 1);
        check(got == 1 && c == 'f' && wrote == 3 && n == 3 && !strcmp(buf, "via") && st == 0,
              "a descriptor passed over a socketpair (SCM_RIGHTS) works in the other process");
        close(pp[0]);
        close(sp[0]);
        close(sp[1]);
    }

    // exec in place (SV2b): the same process id and parent; a descriptor
    // with FD_CLOEXEC is closed, one without kept
    pipe(p);
    pid = fork();
    if (pid == 0) {
        dup2(p[1], 1);
        int keep = open("/dev/null", O_WRONLY);
        dup2(keep, 3);
        fcntl(3, F_SETFD, FD_CLOEXEC);
        close(p[0]);
        close(p[1]);
        execl("/bin/forktest", "forktest", "--ids", (char *)0);
        _exit(127);
    }
    close(p[1]);
    memset(buf, 0, sizeof buf);
    n = 0;
    while ((k = read(p[0], buf + n, sizeof buf - 1 - (size_t)n)) > 0) n += k;
    close(p[0]);
    long epid = 0, eppid = 0;
    int ew = 0;
    sscanf(buf, "%ld %ld %d", &epid, &eppid, &ew);
    check(epid == pid && eppid == me && ew < 0 && exit_status(pid) == 0,
          "exec keeps the process id and parent; a descriptor with FD_CLOEXEC is closed");
    pid = fork();
    if (pid == 0) {
        char *const v[] = { "false", 0 };
        execvp("false", v);
        _exit(127);
    }
    check(exit_status(pid) == 1, "the exec'd program's exit status reaches waitpid");
    pid = fork();
    if (pid == 0) {
        execl("/nothing/here", "here", (char *)0);
        _exit(errno == ENOENT ? 5 : 1);
    }
    check(exit_status(pid) == 5, "exec of a missing file fails with ENOENT (and returns)");

    // Copy-on-write (SV2b, 2026-12-08): a fork shares the memory until one
    // side writes; 64 MiB touched, then forked: free memory barely moves,
    // each side's writes stay its own, and forks are quick
    {
        size_t big = 64u << 20;
        char *m = mmap(0, big, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        for (size_t i = 0; i < big; i += 4096) m[i] = (char)(i >> 12);
        int p2c[2], c2p[2];
        pipe(p2c);
        pipe(c2p);
        struct sysinfo si;
        sysinfo(&si);
        unsigned long before = si.freeram;
        pid = fork();
        if (pid == 0) {
            struct sysinfo s2;
            sysinfo(&s2);
            long used = (long)before - (long)s2.freeram;
            char c;
            // the parent's first: does the child still see the old byte?
            read(p2c[0], &c, 1);
            int ok = m[0] == 0 && m[4096] == 1;
            m[8192] = 'c';   // the child's write
            write(c2p[1], "x", 1);
            _exit(ok && used < (8l << 20) ? 0 : 1 + (used >= (8l << 20)));
        }
        m[0] = 'p';          // the parent's write, before the child reads
        write(p2c[1], "x", 1);
        char c;
        read(c2p[0], &c, 1);
        int st = exit_status(pid);
        check(st == 0, "copy-on-write: 64 MiB forked without being copied; the parent's write unseen by the child");
        check(m[0] == 'p' && m[8192] == 2, "the child's write unseen by the parent");
        struct timespec t0, t1;
        clock_gettime(CLOCK_MONOTONIC, &t0);
        int all = 1;
        for (int i = 0; i < 20; i++) {
            pid = fork();
            if (pid == 0) _exit(m[4096] == 1 ? 0 : 1);
            all &= exit_status(pid) == 0;
        }
        clock_gettime(CLOCK_MONOTONIC, &t1);
        long ms = (t1.tv_sec - t0.tv_sec) * 1000 + (t1.tv_nsec - t0.tv_nsec) / 1000000;
        check(all, "20 forks of a 64 MiB process, each child reading it");
        if (getenv("FORKTEST_TIME")) printf("  (20 forks of 64 MiB: %ld ms)\n", ms);
        munmap(m, big);
        close(p2c[0]); close(p2c[1]); close(c2p[0]); close(c2p[1]);
    }

    printf("forktest: %s\n", failed ? "FAILED" : "all passed");
    return failed != 0;
}

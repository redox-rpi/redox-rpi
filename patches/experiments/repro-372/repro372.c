/* #372 reproducer: <threads> threads sleep <usec> in a loop for <sec>
 * seconds; optional disk load (a thread writing 1 MiB blocks with fsync to
 * <file>). A watchdog reports a thread whose sleep has not returned for 1 s
 * with its line of /scheme/sys/context. */
#include <fcntl.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#define MAXT 64
static volatile long last[MAXT];
static volatile long count[MAXT];
static volatile long worst[MAXT];
static volatile int stop;
static long usec;

static long now_us(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000L + t.tv_nsec / 1000; }

static void *sleeper(void *a) {
    long i = (long)a;
    struct timespec t = { usec / 1000000, (usec % 1000000) * 1000 };
    while (!stop) {
        long t0 = now_us();
        last[i] = t0;
        nanosleep(&t, NULL);
        long d = now_us() - t0;
        if (d > worst[i]) worst[i] = d;
        count[i]++;
    }
    return NULL;
}

static const char *file;
static long disk_mb;
static void *disk(void *a) {
    (void)a;
    static char buf[1 << 20];
    memset(buf, 0x5a, sizeof buf);
    while (!stop) {
        int fd = open(file, O_WRONLY | O_CREAT | O_TRUNC, 0644);
        if (fd < 0) { perror("disk open"); return NULL; }
        for (int i = 0; i < 32 && !stop; i++) { if (write(fd, buf, sizeof buf) != sizeof buf) { perror("disk write"); break; } disk_mb++; if (i % 4 == 3) fsync(fd); }
        close(fd);
    }
    unlink(file);
    return NULL;
}

static void dump(void) {
    FILE *f = fopen("/scheme/sys/context", "r"); char l[512]; int first = 1; int pid = getpid();
    if (!f) return;
    while (fgets(l, sizeof l, f)) {
        if (first) { printf("  CTX %s", l); first = 0; continue; }
        if (atoi(l) == pid) printf("  CTX %s", l);
    }
    fclose(f);
}

int main(int argc, char **argv) {
    if (argc < 4) { fprintf(stderr, "repro372 <threads> <usec> <sec> [disk-file]\n"); return 2; }
    int n = atoi(argv[1]); usec = atol(argv[2]); int sec = atoi(argv[3]); file = argc > 4 ? argv[4] : NULL;
    if (n > MAXT) n = MAXT;
    pthread_t t[MAXT], d;
    long start = now_us();
    for (long i = 0; i < n; i++) { last[i] = start; pthread_create(&t[i], NULL, sleeper, (void *)i); }
    if (file) pthread_create(&d, NULL, disk, NULL);
    int stuck[MAXT] = {0}, nstuck = 0;
    while (now_us() - start < sec * 1000000L) {
        usleep(200000);
        long now = now_us();
        for (int i = 0; i < n; i++)
            if (!stuck[i] && now - last[i] > 1000000) {
                long c = count[i]; usleep(1000);
                if (count[i] == c && now_us() - last[i] > 1000000) {
                    stuck[i] = 1; nstuck++;
                    printf("R372 STUCK thread %d after %ld sleeps, %.1f s into the run, asleep %.1f s\n", i, c, (last[i] - start) / 1e6, (now - last[i]) / 1e6);
                    dump(); fflush(stdout);
                }
            }
    }
    stop = 1;
    usleep(300000);
    long total = 0, w = 0;
    for (int i = 0; i < n; i++) { total += count[i]; if (!stuck[i] && worst[i] > w) w = worst[i]; }
    for (int i = 0; i < n; i++) if (stuck[i] && count[i] > 0 && now_us() - last[i] < 1000000) printf("R372 thread %d woke up again later\n", i);
    printf("R372 RESULT %d threads x %ld us, %d s%s: %ld sleeps, %d stuck, worst returned sleep %ld us, disk %ld MiB\n",
           n, usec, sec, file ? " + disk" : "", total, nstuck, w, disk_mb);
    fflush(stdout);
    _exit(0);
}

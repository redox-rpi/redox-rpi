/* #1116 (stop variant): as repro1116, but the run ends at the first sleep
 * longer than <limit> us: the threads stop, and only then the main thread
 * reads /scheme/sys/switchlog once and prints every line from 60 ms before
 * that sleep to 20 ms after it. So reading the log (a long kernel call)
 * cannot cause the outlier it shows. The original comment follows.
 *
 * #1116: <threads> threads sleep <usec> in a loop for <sec> seconds and
 * keep a histogram of every sleep (100 us steps up to 20 ms). A sleep
 * longer than <limit> us is an outlier: for the first 8 of them the main
 * thread prints the lines of /scheme/sys/switchlog (kernel experiment
 * sched-trace) from the sleep's start to its end, so one sees what ran on
 * each CPU meanwhile. Times are CLOCK_MONOTONIC in us, the same clock as
 * the switchlog's. */
#include <fcntl.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#define MAXT 64
#define BUCKETS 201		/* 0..199: 100 us each, 200: 20 ms and more */
#define MAXOUT 8

static long usec, limit;
static volatile int stop;
static long hist[MAXT][BUCKETS];
static long count[MAXT], worst[MAXT];
static long long sum[MAXT];

static volatile int nout;
static long out_t0[MAXOUT], out_t1[MAXOUT];
static int out_thread[MAXOUT];
static volatile int out_done;
static pthread_mutex_t out_lock = PTHREAD_MUTEX_INITIALIZER;

static long now_us(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000L + t.tv_nsec / 1000; }

static void *sleeper(void *a) {
    long i = (long)a;
    struct timespec t = { usec / 1000000, (usec % 1000000) * 1000 };
    while (!stop) {
        long t0 = now_us();
        nanosleep(&t, NULL);
        long t1 = now_us();
        long d = t1 - t0;
        long b = d / 100;
        hist[i][b < BUCKETS - 1 ? b : BUCKETS - 1]++;
        sum[i] += d;
        if (d > worst[i]) worst[i] = d;
        count[i]++;
        if (d > limit) {
            pthread_mutex_lock(&out_lock);
            int k = nout;
            if (k < MAXOUT) { out_t0[k] = t0; out_t1[k] = t1; out_thread[k] = (int)i; }
            nout = k + 1;
            pthread_mutex_unlock(&out_lock);
        }
    }
    return NULL;
}

static char logbuf[1 << 20];

static void dump(int k) {
    int fd = open("/scheme/sys/switchlog", O_RDONLY);
    if (fd < 0) { printf("T1116 %d no /scheme/sys/switchlog\n", k); return; }
    long n = 0, r;
    while (n < (long)sizeof logbuf - 1 && (r = read(fd, logbuf + n, sizeof logbuf - 1 - n)) > 0) n += r;
    close(fd);
    logbuf[n] = 0;
    long a = out_t0[k] - 60000, b = out_t1[k] + 20000;
    printf("T1116 %d outlier thread %d slept %ld us, from %ld to %ld\n", k, out_thread[k], out_t1[k] - out_t0[k], out_t0[k], out_t1[k]);
    for (char *l = logbuf, *e; *l; l = e + 1) {
        e = strchr(l, '\n');
        if (!e) break;
        *e = 0;
        int cpu; long t;
        if (sscanf(l, "%d %ld", &cpu, &t) == 2 && t >= a && t <= b)
            printf("T1116 %d %+ld %s\n", k, t - out_t0[k], l);
    }
    fflush(stdout);
}

int main(int argc, char **argv) {
    if (argc < 4) { fprintf(stderr, "repro1116s <threads> <usec> <sec> [limit-us, default 5000]\n"); return 2; }
    int n = atoi(argv[1]); usec = atol(argv[2]); int sec = atoi(argv[3]); limit = argc > 4 ? atol(argv[4]) : 5000;
    if (n > MAXT) n = MAXT;
    pthread_t t[MAXT];
    long start = now_us();
    for (long i = 0; i < n; i++) pthread_create(&t[i], NULL, sleeper, (void *)i);
    while (now_us() - start < sec * 1000000L && !nout)
        usleep(20000);
    if (nout) usleep(25000);   /* let the 20 ms after the outlier be logged */
    stop = 1;
    usleep(300000);
    if (nout) dump(0);
    long total = 0, w = 0; long long s = 0; long h[BUCKETS] = {0};
    for (int i = 0; i < n; i++) {
        total += count[i]; s += sum[i]; if (worst[i] > w) w = worst[i];
        for (int b = 0; b < BUCKETS; b++) h[b] += hist[i][b];
    }
    for (int b = 0; b < BUCKETS; b++)
        if (h[b]) printf("H1116 %d threads x %ld us: %5d-%5d us %ld\n", n, usec, b * 100, b == BUCKETS - 1 ? 999999 : b * 100 + 99, h[b]);
    printf("R1116 RESULT %d threads x %ld us, %d s: %ld sleeps, mean %ld us, worst %ld us, %d over %ld us\n",
           n, usec, sec, total, total ? (long)(s / total) : 0, w, nout, limit);
    fflush(stdout);
    _exit(0);
}

/* #1116: idle cost of the scheduler. Sleeps <sec> seconds (default 60),
 * then counts per CPU, from /scheme/sys/switchlog (experiment sched-trace),
 * what happened in that time: wakeup IPIs (I 0), other interrupts, and
 * context switches. The switchlog keeps the last 4096 events per CPU; a CPU
 * whose oldest event is newer than the start is counted from that event,
 * so the rates per second compare. */
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static long now_us(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000L + t.tv_nsec / 1000; }
static char buf[4 << 20];

int main(int argc, char **argv) {
    int sec = argc > 1 ? atoi(argv[1]) : 60;
    long t0 = now_us();
    /* sleep() ends early on a signal without a handler (redox-rpi #1156) */
    for (unsigned left = sec; left; ) left = sleep(left);
    long t1 = now_us();
    int fd = open("/scheme/sys/switchlog", O_RDONLY);
    if (fd < 0) { printf("IDLE1116 no /scheme/sys/switchlog\n"); return 1; }
    long n = 0, r;
    while (n < (long)sizeof buf - 1 && (r = read(fd, buf + n, sizeof buf - 1 - n)) > 0) n += r;
    close(fd);
    buf[n] = 0;
    long ipi[8] = {0}, irq[8] = {0}, sw[8] = {0}, oldest[8];
    for (int i = 0; i < 8; i++) oldest[i] = -1;
    for (char *l = buf, *e; *l; l = e + 1) {
        e = strchr(l, '\n');
        if (!e) break;
        *e = 0;
        int cpu; long t; char k; int a;
        if (sscanf(l, "%d %ld %c %d", &cpu, &t, &k, &a) < 3 || cpu < 0 || cpu > 7) continue;
        if (k != 'S' && k != 'I') continue;
        if (oldest[cpu] < 0 || t < oldest[cpu]) oldest[cpu] = t;
        if (t < t0 || t > t1) continue;
        if (k == 'S') sw[cpu]++;
        else if (a == 0) ipi[cpu]++;
        else irq[cpu]++;
    }
    for (int c = 0; c < 8; c++) {
        if (oldest[c] < 0) continue;
        long from = oldest[c] > t0 ? oldest[c] : t0;
        double s = (t1 - from) / 1e6;
        printf("IDLE1116 cpu %d over %.1f s%s: wakeup IPIs %ld (%.1f/s), other IRQs %ld (%.1f/s), switches %ld (%.1f/s)\n",
               c, s, oldest[c] > t0 ? " (the ring's last events only)" : "",
               ipi[c], ipi[c] / s, irq[c], irq[c] / s, sw[c], sw[c] / s);
    }
    return 0;
}

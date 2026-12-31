/* race N MODE: N services that never answer, four callers each, calls and the end of the service at random times within 3 ms.
 * MODE exit: the service's process ends. MODE close: two callers are killed first, then the process removes the service and lives on. */
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>
long redox_read_v1(size_t, void *, size_t); long redox_write_v1(size_t, const void *, size_t); long redox_fsync_v1(size_t); long redox_dup_v1(size_t, const void *, size_t);
static char b[65536 + 4096]; static long s, f;
static long act(int k) { char *p = (char *)(((long)b + 4095) & ~4095L); return k == 0 ? redox_read_v1(f, p, 65536) : k == 1 ? redox_write_v1(f, p + 10, 20000) : k == 2 ? redox_fsync_v1(f) : redox_dup_v1(f, "x", 1); }
static void mem(long *h, long *fr) { char l[200]; FILE *m = fopen("/scheme/sys/memory", "r"); *h = *fr = -1; while (m && fgets(l, 200, m)) { sscanf(l, "KernelHeapUsed: %ld", h); sscanf(l, "MemFree: %ld", fr); } if (m) fclose(m); }
int main(int c, char **v) {
    int n = atoi(v[1]), closes = !strcmp(v[2], "close"), hung = 0, other = 0, ok = 0, early = 0, bad = 0; long h0 = 0, f0 = 0, h, fr; srand(7);
    for (int i = 0; i < n; i++) {
        if (i == n / 4) mem(&h0, &f0); if (i % 100 == 99) { printf("RACE at %d\n", i + 1); fflush(stdout); }
        int w[2], d0 = rand() % 3000, d[4]; for (int k = 0; k < 4; k++) d[k] = rand() % 3000; pipe(w); int p = fork();
        if (!p) { close(w[0]); long e[4] = {0}; int q[4]; s = redox_dup_v1(open("/scheme/namespace/scheme-creation-cap", O_RDONLY), "create-scheme", 13); f = redox_dup_v1(s, e, 32); if (f < 0) _exit(3);
            for (int k = 0; k < 4; k++) { q[k] = fork(); if (!q[k]) { close(s); usleep(d[k]); int kk = c > 3 ? atoi(v[3]) : (i + k) % 4; if (kk == 9) _exit(0); long r = act(kk); char x = -r; write(w[1], &x, 1); _exit(0); } }
            close(w[1]); usleep(d0); if (!closes) _exit(0);
            usleep(2000); kill(q[0], 9); kill(q[1], 9); usleep(1000); close(s); int st; for (int k = 0; k < 4; k++) { int t = 0; while (waitpid(q[k], &st, WNOHANG) != q[k] && ++t < 1000) usleep(2000); if (t >= 1000) { kill(q[k], 9); waitpid(q[k], &st, 0); _exit(4); } }
            memset(b, 1, sizeof b); _exit(0); }
        close(w[1]); int st, wt = 0; while (waitpid(p, &st, WNOHANG) != p && ++wt < 5000) usleep(2000); if (wt >= 5000) { printf("RACE round %d: service process %d does not end, delays %d %d %d %d service %d\n", i, p, d[0], d[1], d[2], d[3], d0); fflush(stdout); int o = fork(); if (!o) { execl("/usr/bin/ps", "ps", (char *)0); _exit(9); } waitpid(o, &st, 0); kill(p, 18); usleep(500000); printf("RACE after SIGCONT: %d\n", waitpid(p, &st, WNOHANG)); kill(p, 9); usleep(500000); printf("RACE after SIGKILL: %d\n", waitpid(p, &st, WNOHANG)); return 1; } if (st) { bad++; if (bad < 4) printf("RACE round %d service status %x\n", i, st); }
        fcntl(w[0], F_SETFL, O_NONBLOCK); char x; int got = 0, t = 0; long r;
        while (t < 1500) { r = read(w[0], &x, 1); if (r == 1) { got++; if (x == 19) ok++; else { other++; if (other < 6) printf("RACE round %d error %d\n", i, x); } } else if (r == 0) break; else { usleep(2000); t++; } }
        if (t >= 1500) { hung++; if (hung < 6) printf("RACE round %d hangs, %d answers, delays %d %d %d %d service %d\n", i, got, d[0], d[1], d[2], d[3], d0), fflush(stdout); if (hung == 5) return 1; } early += 4 - got; close(w[0]);
    }
    mem(&h, &fr); printf("RACE %s kind %s rounds=%d enodev=%d other=%d no-answer=%d rounds-hung=%d service-bad=%d heap%+ld free%+ld kB\n", v[2], c > 3 ? v[3] : "all", n, ok, other, early, hung, bad, h - h0, fr - f0); return 0;
}

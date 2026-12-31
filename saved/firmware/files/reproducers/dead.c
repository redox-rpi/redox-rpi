/* dead: what callers see when their service is ended by SIGKILL. A ramfs (test build) of its own is the service.
 *   dead busy   one call is being handled and others are queued when the service dies; then new calls
 *   dead idle   no call is open when the service dies; then new calls */
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#define RD 1024
#define WR 512
long redox_sys_call_v0(size_t, void *, size_t, size_t, const unsigned long *, size_t);
long redox_openat_v1(size_t, const char *, size_t, unsigned, unsigned);
long redox_read_v1(size_t, void *, size_t); long redox_write_v1(size_t, const void *, size_t);
long redox_fsync_v1(size_t); long redox_close_v1(size_t);
static void nap(long ms) { struct timespec t = {ms / 1000, ms % 1000 * 1000000}; nanosleep(&t, 0); }
static pid_t sp; static long d, f; static char b[4096];
static long service(void) {
    int pp[2]; char e[32]; long fd = -1; if (pipe(pp)) return -1;
    sp = fork();
    if (!sp) { close(pp[0]); snprintf(e, sizeof e, "%d", pp[1]); setenv("INIT_NOTIFY", e, 1); execl("/usr/bin/ramfs", "ramfs", "dead", (char *)0); _exit(9); }
    close(pp[1]); long r = redox_sys_call_v0(pp[0], &fd, 8, RD | (1 << 11) | (1 << 14), 0, 0); close(pp[0]); return r < 0 ? r : fd;
}
static const char *nm[8] = {"call being handled", "call", "open", "read", "write", "fsync", "close", "fstat"};
static long act(int k) {
    unsigned long q[3] = {0xF00D, 1, k ? 0 : 60000};
    switch (k) { case 0: case 1: return redox_sys_call_v0(d, b, 4096, RD, q, 3); case 2: return redox_openat_v1(d, "g", 1, O_CREAT | O_RDWR, 0);
    case 3: return redox_read_v1(f, b, 100); case 4: return redox_write_v1(f, b, 100); case 5: return redox_fsync_v1(f); case 6: return redox_close_v1(f);
    default: { unsigned long m[3] = {0xF00D, 0, 0}; return redox_sys_call_v0(d, 0, 0, 0, m, 3); } }
}
static pid_t p[16]; static int st[16], done[16];
static void go(const char *w, int i, int k) { p[i] = fork(); if (!p[i]) { long r = act(k); printf("dead %s %s: returns %ld\n", w, nm[k], r); fflush(stdout); _exit(0); } }
static int look(int from, int to) { int n = 0; for (int i = from; i < to; i++) if (p[i] && !done[i]) { if (waitpid(p[i], &st[i], WNOHANG) == p[i]) done[i] = 1; else n++; } return n; }
static void show(const char *w, int from, int to, int base) { for (int i = from; i < to; i++) if (p[i] && !done[i]) printf("dead %s %s: still waits\n", w, nm[i - base]); fflush(stdout); }
int main(int c, char **v) {
    nm[7] = "call without payload"; int busy = c > 1 && !strcmp(v[1], "busy"); d = service(); f = redox_openat_v1(d, "f", 1, O_CREAT | O_RDWR, 0); printf("dead service %ld file %ld write %ld\n", d < 0 ? d : 0, f < 0 ? f : 0, redox_write_v1(f, b, 4096)); fflush(stdout);
    if (busy) { go("queued", 0, 0); nap(300); for (int k = 1; k < 8; k++) go("queued", k, k); nap(500); look(0, 8); }
    int s; kill(sp, 9); waitpid(sp, &s, 0); printf("dead service ended, status %x\n", s); fflush(stdout);
    nap(3000); look(0, 8); show("queued", 0, 8, 0);
    for (int k = 1; k < 8; k++) { go("after", 7 + k, k); nap(100); } nap(3000); look(8, 15); show("after", 8, 15, 7);
    for (int i = 0; i < 15; i++) if (p[i] && !done[i]) kill(p[i], SIGTERM);
    nap(1000); printf("dead after SIGTERM: %d wait\n", look(0, 15));
    for (int i = 0; i < 15; i++) if (p[i] && !done[i]) kill(p[i], SIGKILL);
    nap(1000); printf("dead after SIGKILL: %d wait\n", look(0, 15)); fflush(stdout);
    if (busy) { p[0] = done[0] = 0; go("after the waiting callers are gone", 0, 1); nap(1000); if (look(0, 1)) { printf("dead after the waiting callers are gone call: still waits\n"); kill(p[0], 9); } }
    return 0;
}

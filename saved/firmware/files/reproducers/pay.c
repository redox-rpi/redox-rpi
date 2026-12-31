/* pay MODE TOUCHED: a process serves a file; its child reads from it into 4 pages, and a second thread of the child changes the mapping of these pages while the service has the request.
 * Modes: none gone rw ro file shm prot half. The service then writes 4 pages of 0x55, reads them back and answers. */
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
#define L 16384
long redox_read_v1(size_t, void *, size_t); long redox_dup_v1(size_t, const void *, size_t);
static int a[2], b[2], t[2]; static char *P; static char *M; static int ff = -1; static char z[L];
static int x(const char *m) { return !strcmp(M, m); }
static void *un(void *u) { char c; void *r = P; int e = 0; read(a[0], &c, 1);
    if (x("prot")) e = mprotect(P, L, PROT_READ); else if (x("half")) e = munmap(P + 8192, 8192); else if (!x("none") && !x("priv")) e = munmap(P, L);
    if (e) e = errno;
    if (x("rw")) r = mmap(P, L, 3, MAP_PRIVATE | MAP_ANON | MAP_FIXED, -1, 0);
    if (x("ro")) r = mmap(P, L, 1, MAP_PRIVATE | MAP_ANON | MAP_FIXED, -1, 0);
    if (x("file")) r = mmap(P, L, 1, MAP_SHARED | MAP_FIXED, ff, 0);
    if (x("shm")) r = mmap(P, L, 3, MAP_SHARED | MAP_FIXED, ff, 0);
    printf("PAY thread: unmap/protect error %d, new map %s\n", e, r == P ? "ok" : "failed"); fflush(stdout); write(b[1], &c, 1); return 0; }
static void show(const char *w) { char c; printf("PAY %s pages:", w); for (int i = 0; i < 4; i++) { if (write(t[1], P + i * 4096, 1) == 1) { read(t[0], &c, 1); printf(" %02x", c & 255); } else printf(" --"); } printf("\n"); fflush(stdout); }
static int serve(long s) { unsigned char q[64], r[16]; long v; char c = 0; for (;;) { if (read(s, q, 64) != 64) return 1; if (q[0] == 27 || q[0] == 3) return 0; if (q[1] & 1) continue; memset(r, 0, 16); memcpy(r + 4, q + 4, 4); v = 0;
        if (q[0] == 5) { char *p = *(char **)(q + 16); long n = *(long *)(q + 24), bad = 0; write(a[1], &c, 1); read(b[0], &c, 1); memset(p, 0x55, n); for (long i = 0; i < n; i++) bad += p[i] != 0x55; printf("PAY service: wrote %ld, %ld read back wrong\n", n, bad); fflush(stdout); v = n; }
        memcpy(r + 8, &v, 8); write(s, r, 16); } }
int main(int c, char **v) { long e[4] = {0}, s, f; int st; char k = 0; M = v[1]; pipe(a); pipe(b); pipe(t);
    ff = open("/tmp/pay.dat", O_RDWR | O_CREAT | O_TRUNC, 0644); memset(z, 'f', L); write(ff, z, L);
    s = redox_dup_v1(open("/scheme/namespace/scheme-creation-cap", O_RDONLY), "create-scheme", 13); f = redox_dup_v1(s, e, 32); int p = fork();
    if (!p) { close(s); alarm(8); pthread_t h; P = x("priv") ? mmap(0, L, 3, MAP_PRIVATE, open("/tmp/pay.dat", O_RDONLY), 0) : x("pin") ? mmap(0, L, 3, MAP_SHARED, ff, 0) : mmap(0, L, 3, MAP_PRIVATE | MAP_ANON, -1, 0); if (x("priv")) { for (int i = 0; i < L; i += 4096) if (P[i] != 'f') printf("PAY bad file\n"); } else if (v[2][0] == '1') memset(P, 'a', L); pthread_create(&h, 0, un, 0);
        long r = redox_read_v1(f, P, L); pthread_join(h, 0); printf("PAY %s touched=%s call=%ld\n", M, v[2], r); show("after the call");
        if (x("file") || x("shm") || x("priv")) { int g = open("/tmp/pay.dat", O_RDONLY); read(g, z, L); int n = 0; for (int i = 0; i < L; i++) n += z[i] != 'f'; printf("PAY file bytes changed: %d\n", n); }
        if (x("prot")) mprotect(P, L, 3); else { if (!x("half")) munmap(P, L); P = mmap(P, L, 3, MAP_PRIVATE | MAP_ANON | MAP_FIXED, -1, 0); show("fresh map"); } fflush(stdout);
        M = "none"; for (int i = 0; i < 20; i++) { write(b[1], &k, 1); r = redox_read_v1(f, P, L); if (r != L || P[L - 1] != 0x55) printf("PAY later call %ld\n", r); } printf("PAY done %s\n", v[1]); fflush(stdout); _exit(0); }
    close(f); st = serve(s); int w; waitpid(p, &w, 0); if (w) printf("PAY caller status %x\n", w); return st; }

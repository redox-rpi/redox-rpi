/* big2: calls a service answers into a payload of whole pages without CallFlags::READ (redox-rpi #1202), as uid 1000.
 *   big2 one pty|uds|net|gfx [path]    each flag form once, 2 pages; then a normal call
 *   big2 limit                         udsd writes 64 pages: EFAULT; udsd lives
 *   big2 loop N                        N calls, kernel memory before and after
 *   big2 svc                           test ramfs writes 1..64 pages and reads them back
 *   big2 cow                           payload is copy-on-write after fork, shared, or a file page
 *   big2 kill N                        N callers ended with SIGKILL while the service holds 16 copies
 *   big2 die N                         N services ended with SIGKILL while they hold 16 copies (root)
 *   big2 par N                         N processes, 200 calls of 64 pages each */
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <netinet/in.h>
#include <time.h>
#include <unistd.h>
#define PG 4096L
#define WR 512
#define RD 1024
static char *b;
static long raw(long fd, void *p, long n, long fl, const long *m) {
    register long x0 __asm__("x0") = fd, x1 __asm__("x1") = (long)p, x2 __asm__("x2") = n, x3 __asm__("x3") = fl, x4 __asm__("x4") = (long)m, x8 __asm__("x8") = 0x2300CA11;
    __asm__ volatile("svc 0" : "+r"(x0) : "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x8) : "memory");
    return x0;
}
static void nap(long ms) { struct timespec t = {ms / 1000, ms % 1000 * 1000000}; nanosleep(&t, 0); }
static void mem(const char *w) {
    char l[128]; FILE *f = fopen("/scheme/sys/memory", "r"); printf("big2 mem %s:", w);
    while (f && fgets(l, sizeof l, f)) if (strstr(l, "Free") || strstr(l, "HeapUsed")) { l[strcspn(l, "\n")] = 0; printf(" %s;", l); }
    if (f) fclose(f);
    printf("\n");
}
long redox_sys_call_v0(size_t fd, void *p, size_t n, size_t fl, const unsigned long *m, size_t mn);
static pid_t sp; /* the test service: a ramfs of its own, root of its scheme is returned */
static long service(void) {
    int pp[2]; char e[32]; long fd = -1;
    if (pipe(pp)) return -1;
    sp = fork();
    if (!sp) {
        close(pp[0]); snprintf(e, sizeof e, "%d", pp[1]); setenv("INIT_NOTIFY", e, 1);
        execl("/usr/bin/ramfs", "ramfs", "big2", (char *)0); execl("/scheme/initfs/bin/ramfs", "ramfs", "big2", (char *)0);
        perror("ramfs"); _exit(9);
    }
    close(pp[1]); long r = redox_sys_call_v0(pp[0], &fd, 8, RD | (1 << 11) | (1 << 14), 0, 0); close(pp[0]);
    if (r < 0 || fd == -1) { printf("big2: no service, r=%ld fd=%lx\n", r, fd); return -1; }
    return fd;
}
static long m[3] = {3, SO_SNDBUF, 0};
static int us(void) { return socket(AF_UNIX, SOCK_DGRAM, 0); }
static int sum(long n) { int s = 0; for (long i = 0; i < n; i++) s += b[i] != 0x55; return s; }
static void fill(long n, int gfx) { memset(b, 0x55, n); if (gfx) { memset(b, 0, 40); *(long *)(b + 16) = n - 40; } }
int main(int c, char **v) {
    if (c < 2) return 2;
    setvbuf(stdout, 0, _IOLBF, 0);
    b = mmap(0, 80 * PG, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    const char *k = c > 2 ? v[2] : ""; int n = atoi(k), gfx = !strcmp(k, "gfx"); long fd = 0;
    long root = -1; const char *gp = c > 3 ? v[3] : access("/scheme/display.rpi/1", F_OK) ? "/scheme/display.vesa/1" : "/scheme/display.rpi/1";
    if (gfx) printf("big2 gfx display %s\n", gp);
    if (gfx && (root = open(gp, O_RDWR | O_CLOEXEC)) < 0) perror("open as root");
    if (!strcmp(v[1], "svc") || !strcmp(v[1], "cow") || !strcmp(v[1], "kill")) root = service();
    if (!strcmp(v[1], "die")) { /* root: a ramfs of its own per round, killed while it holds 16 copies */
        long q[3] = {0xF00D, 64, 3000}; int gone = 0;
        for (int i = 0; i < n + 5; i++) {
            if (i == 5) { nap(500); mem("before"); }
            long d = service(); pid_t s = sp; if (d == -1) return 1;
            pid_t p = fork(); if (!p) { long r = raw(d, b, 64 * PG, (c > 3 ? RD : WR) | 3, q); if (i < 2) printf("big2 die: caller r=%ld\n", r); _exit(r == -19 ? 7 : 1); }
            nap(60); int st; kill(s, 9); waitpid(s, &st, 0); nap(40); pid_t e = waitpid(p, &st, WNOHANG); if (e == 0) { gone++; kill(p, 9); waitpid(p, &st, 0); } close(d);
        }
        nap(1000); mem("after"); printf("big2 die %d done, %d callers still waited after the service was gone\n", n + 5, gone); return 0;
    }
    if (setgid(1000) | setuid(1000)) { perror("setuid"); return 2; }
    if (!strcmp(v[1], "one")) {
        if (!strcmp(k, "pty")) { m[0] = 7; m[1] = 0; }
        else if (gfx) { m[0] = 0; m[1] = 0; fd = open(gp, O_RDWR | O_CLOEXEC); if (fd < 0) { perror("open as uid 1000"); fd = root; } }
        else fd = !strcmp(k, "uds") ? us() : socket(AF_INET, SOCK_DGRAM, 0);
        const char *fn[] = {"READ", "WRITE", "none", "none, read-only memory"}; long fl[] = {RD, WR, 0, 0};
        for (int i = 0; i < 4; i++) {
            fill(2 * PG, gfx); if (i == 3) mprotect(b, 2 * PG, PROT_READ);
            long r = raw(fd, b, 2 * PG, fl[i] | 2, m); if (i == 3) mprotect(b, 2 * PG, PROT_READ | PROT_WRITE);
            printf("big2 %s uid=%d flags %s: r=%ld, %d bytes changed\n", k, (int)getuid(), fn[i], r, sum(2 * PG) - (gfx ? 29 : 0));
        }
    } else if (!strcmp(v[1], "limit")) {
        fd = us(); long l[] = {15, 16, 17, 64};
        for (int i = 0; i < 4; i++) { fill(64 * PG, 0); long r = raw(fd, b, l[i] * PG, WR | 2, m); printf("big2 limit %ld pages: r=%ld, %d bytes changed\n", l[i], r, sum(64 * PG)); }
    } else if (!strcmp(v[1], "loop")) {
        fd = us(); long bad = 0; for (int i = 0; i < 50; i++) raw(fd, b, 64 * PG, WR | 2, m);
        for (int q = 0; q < 8; q++) { /* even rounds: READ, as before the fix; odd rounds: copies */
            nap(2000); mem(q & 1 ? "copies, before" : "READ, before");
            for (int i = 0; i < n; i++) bad += raw(fd, b, (i % 64 + 1) * PG, (q & 1 ? (i & 1 ? WR : 0) : RD) | 2, m) < -14;
        }
        nap(2000); mem("end"); printf("big2 loop 8 * %d done, %ld unexpected\n", n, bad);
    } else if (!strcmp(v[1], "kill")) { /* ramfs holds 16 copies for 30 ms; the caller dies meanwhile */
        int ok = 0;
        for (int i = 0; i < n + 20; i++) {
            if (i == 20) { nap(300); mem("before"); }
            pid_t p = fork();
            if (!p) { long q[3] = {0xF00D, 64, 30}; raw(root, b, 64 * PG, WR | 3, q); _exit(0); }
            nap(15); kill(p, 9); int st; waitpid(p, &st, 0); nap(25); ok += WIFSIGNALED(st);
        }
        nap(5000); mem("after"); printf("big2 kill %d done, %d ended by the signal\n", n + 20, ok);
    } else if (!strcmp(v[1], "svc")) { /* what the service reads back, and the result */
        long pg[] = {1, 15, 16, 17, 64};
        for (int f = 0; f < 3; f++) for (int i = 0; i < 5; i++) { long q[3] = {0xF00D, pg[i], 0}; fill(64 * PG, 0); long r = raw(root, b, 64 * PG, (f == 0 ? RD : f == 1 ? WR : 0) | 3, q);
            printf("big2 svc %s, %ld of 64 pages written: r=%ld, %d bytes changed\n", f == 0 ? "READ" : f == 1 ? "WRITE" : "none", pg[i], r, sum(64 * PG)); }
    } else if (!strcmp(v[1], "cow")) { /* the pages are copy-on-write after fork; also a shared and a file page */
        long q[3] = {0xF00D, 2, 0}; const char *fn[] = {"READ", "WRITE", "none"}; long fl[] = {RD, WR, 0};
        char *sh = mmap(0, 2 * PG, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
        int ff = open("/usr/bin/big2", O_RDONLY); char *fp = mmap(0, 2 * PG, PROT_READ, MAP_PRIVATE, ff, 0); char keep[2 * PG]; memcpy(keep, fp, 2 * PG);
        for (int i = 0; i < 3; i++) {
            fill(2 * PG, 0); memset(sh, 0x55, 2 * PG); int st;
            if (!fork()) { long r = raw(root, b, 2 * PG, fl[i] | 3, q); printf("big2 cow %s: child r=%ld, %d bytes changed in the child\n", fn[i], r, sum(2 * PG)); _exit(0); }
            wait(&st); printf("big2 cow %s: %d bytes changed in the parent\n", fn[i], sum(2 * PG));
            if (!fork()) { long r = raw(root, b, 2 * PG, fl[i] | 3, q); _exit(r < 0); } else { long r = raw(root, b, 2 * PG, fl[i] | 3, q); printf("big2 cow %s: parent itself r=%ld, %d bytes changed\n", fn[i], r, sum(2 * PG)); wait(&st); }
            if (i) { long r = raw(root, sh, 2 * PG, fl[i] | 3, q); int c2 = 0; for (int j = 0; j < 2 * PG; j++) c2 += sh[j] != 0x55; printf("big2 shared %s: r=%ld, %d bytes changed\n", fn[i], r, c2); }
            { long r = raw(root, fp, 2 * PG, fl[i] | 3, q); printf("big2 file page %s: r=%ld, %s\n", fn[i], r, memcmp(fp, keep, 2 * PG) ? "CHANGED" : "unchanged"); }
        }
    } else if (!strcmp(v[1], "par")) {
        mem("before"); for (int i = 0; i < n; i++) if (!fork()) { fd = us(); long bad = 0; for (int j = 0; j < 200; j++) bad += raw(fd, b, 64 * PG, WR | 2, m) != -14; _exit(bad != 0); }
        nap(1000); mem("during"); int st, bad = 0; for (int i = 0; i < n; i++) { wait(&st); bad += st != 0; } nap(500); mem("after"); printf("big2 par %d done, %d with a wrong result\n", n, bad);
    }
    if (sp && kill(sp, 9)) printf("big2: the test service is gone\n");
    int o = 0; socklen_t ol = sizeof o; fd = us(); int r = getsockopt(fd, SOL_SOCKET, SO_SNDBUF, &o, &ol); printf("big2 normal getsockopt afterwards: %d\n", r); return 0;
}

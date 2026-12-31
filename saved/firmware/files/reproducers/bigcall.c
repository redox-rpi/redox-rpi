/* bigcall: an ordinary user's call that a service answers into a payload of two
 * whole pages, without CallFlags::READ (redox-rpi #1193, what #1198 leaves open).
 *   bigcall pty|uds|net */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <unistd.h>
static char b[12288];
static long raw(long fd, void *p, long n, long fl, const long *m) {
    register long x0 __asm__("x0") = fd, x1 __asm__("x1") = (long)p, x2 __asm__("x2") = n, x3 __asm__("x3") = fl, x4 __asm__("x4") = (long)m, x8 __asm__("x8") = 0x2300CA11;
    __asm__ volatile("svc 0" : "+r"(x0) : "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x8) : "memory");
    return x0;
}
int main(int c, char **v) {
    if (c < 2) return 2;
    if (setgid(1000) | setuid(1000)) { perror("setuid"); return 2; }
    long m[2], fd = 0; char *p = (char *)(((long)b + 4095) & ~4095L);
    if (!strcmp(v[1], "pty")) { m[0] = 7; m[1] = 0; }
    else { m[0] = GETSOCKOPT; m[1] = SO_SNDBUF; fd = !strcmp(v[1], "uds") ? socket(AF_UNIX, SOCK_DGRAM, 0) : socket(AF_INET, SOCK_DGRAM, 0); }
    printf("bigcall %s uid=%d fd=%ld\n", v[1], (int)getuid(), fd);
    printf("bigcall %s with READ, two pages: %ld\n", v[1], raw(fd, p, 8192, 1024 | 2, m));
    printf("bigcall %s no READ, 64 bytes: %ld\n", v[1], raw(fd, p, 64, 2, m));
    printf("bigcall %s no READ, two pages ...\n", v[1]); fflush(stdout); usleep(300000);
    long r = raw(fd, p, 8192, 2, m);
    printf("bigcall %s no READ, two pages: %ld\n", v[1], r); return 0;
}

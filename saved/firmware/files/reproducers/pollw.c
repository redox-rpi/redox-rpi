/* pollw: a service answers the registration of poll() and ends while a process polls its file; a second process starts to poll afterwards. */
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>
#include <errno.h>
long redox_dup_v1(size_t, const void *, size_t); long redox_read_v1(size_t, void *, size_t);
int main(void) { long e[4] = {0}, s, f; int st, p[2]; s = redox_dup_v1(open("/scheme/namespace/scheme-creation-cap", O_RDONLY), "create-scheme", 13); f = redox_dup_v1(s, e, 32);
    for (int k = 0; k < 2; k++) { p[k] = fork(); if (!p[k]) { close(s); if (k) usleep(2500000); struct pollfd q = {f, POLLIN, 0}; int r = poll(&q, 1, 6000), er = errno; char c; printf("POLLW %s: poll=%d revents=%x errno=%d then read=%ld\n", k ? "starts later" : "was waiting", r, q.revents, r < 0 ? er : 0, redox_read_v1(f, &c, 1)); fflush(stdout); _exit(0); } }
    int w = fork(); if (!w) { unsigned char q[64], r[16]; alarm(2); for (;;) { if (read(s, q, 64) != 64) return 1; printf("POLLW service: opcode %d flags %d\n", q[0], q[1]); fflush(stdout); if (q[1] & 1) continue; memset(r, 0, 16); memcpy(r + 4, q + 4, 4); write(s, r, 16); } }
    close(s); close(f); waitpid(w, &st, 0); printf("POLLW service ended %x\n", st); fflush(stdout); waitpid(p[0], &st, 0); waitpid(p[1], &st, 0); printf("POLLW done\n"); return 0; }

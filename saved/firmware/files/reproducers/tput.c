/* tput file PATH MiB | tcp IP PORT MiB: one line with MB/s */
#include <arpa/inet.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>
static char b[65536];
int main(int c, char **v) {
    if (c < 4) return 2;
    int tcp = !strcmp(v[1], "tcp"); long n = atol(v[tcp ? 4 : 3]) << 20, d = 0; int f; struct timespec a, e;
    memset(b, 0x5a, sizeof b);
    if (tcp) { struct sockaddr_in s = {0}; s.sin_family = AF_INET; s.sin_port = htons(atoi(v[3])); inet_pton(AF_INET, v[2], &s.sin_addr);
        f = socket(AF_INET, SOCK_STREAM, 0); if (connect(f, (void *)&s, sizeof s)) { perror("connect"); return 1; } }
    else { unlink(v[2]); f = open(v[2], O_WRONLY | O_CREAT | O_TRUNC, 0644); if (f < 0) { perror("open"); return 1; } }
    clock_gettime(CLOCK_MONOTONIC, &a);
    while (d < n) { long w = write(f, b, sizeof b); if (w <= 0) { perror("write"); return 1; } d += w; }
    if (tcp) { shutdown(f, SHUT_WR); char x; read(f, &x, 1); } else fsync(f);
    clock_gettime(CLOCK_MONOTONIC, &e); close(f); if (!tcp) unlink(v[2]);
    double t = e.tv_sec - a.tv_sec + (e.tv_nsec - a.tv_nsec) / 1e9;
    printf("tput %s %ld MiB %.2f s %.2f MB/s\n", v[1], n >> 20, t, n / 1e6 / t); return 0;
}

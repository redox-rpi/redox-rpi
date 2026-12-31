/* sleeprace N: N rounds; a process and its four children sleep 0 to 3 ms each and end. No signals, no service calls. Does every sleep return? */
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/wait.h>
#include <unistd.h>
#include <signal.h>
int main(int c, char **v) { int n = atoi(v[1]), hung = 0; srand(7);
    for (int i = 0; i < n && hung < 3; i++) { int d0 = rand() % 3000, d[4]; for (int k = 0; k < 4; k++) d[k] = rand() % 3000; int p = fork();
        if (!p) { int q[4], st; for (int k = 0; k < 4; k++) { q[k] = fork(); if (!q[k]) { usleep(d[k]); _exit(0); } } usleep(d0); usleep(2000); usleep(1000); for (int k = 0; k < 4; k++) waitpid(q[k], &st, 0); _exit(0); }
        int st, t = 0; while (waitpid(p, &st, WNOHANG) != p && ++t < 4000) usleep(2000);
        if (t >= 4000) { hung++; printf("SLEEP round %d: process %d hangs, delays %d %d %d %d own %d\n", i, p, d[0], d[1], d[2], d[3], d0); fflush(stdout); int o = fork(); if (!o) { execl("/usr/bin/ps", "ps", (char *)0); _exit(9); } waitpid(o, &st, 0);
            for (int k = p; k < p + 6; k++) kill(k, SIGCONT); usleep(800000); int r = waitpid(p, &st, WNOHANG); printf("SLEEP after SIGCONT: %s\n", r == p ? "ends" : "still hangs"); if (r != p) { for (int k = p; k < p + 6; k++) kill(k, 9); waitpid(p, &st, 0); } } }
    printf("SLEEP rounds=%d hangs=%d\n", n, hung); return 0; }

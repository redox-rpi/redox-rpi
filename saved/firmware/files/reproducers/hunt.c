/* hunt N: run khp N times; if one takes over 40 s, show ps, send SIGKILL once more to its child and see whether khp goes on */
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>
int main(int c, char **v) {
    int n = atoi(v[1]), hang = 0;
    for (int i = 0; i < n; i++) {
        int p = fork(), st, t = 0; if (!p) { execl("/usr/bin/khp", "khp", (char *)0); _exit(9); }
        while (waitpid(p, &st, WNOHANG) != p) {
            usleep(100000); if (++t % 400) continue;
            hang++; printf("HUNT round %d: khp (PID %d) still runs after %d s\n", i, p, t / 10); fflush(stdout); { int w, r = fork(); if (!r) { int o = open("/tmp/ps.txt", O_WRONLY | O_CREAT | O_TRUNC, 0644); dup2(o, 1); execl("/usr/bin/ps", "ps", (char *)0); _exit(9); } waitpid(r, &w, 0); printf("HUNT ps status %x\n", w); }
            FILE *f = fopen("/tmp/ps.txt", "r"); char l[256]; int q, k = 0, all = 0;
            while (f && fgets(l, sizeof l, f)) { all++; if (strstr(l, "khp") && !strstr(l, "hunt")) { printf("HUNT ps: %s", l); if (sscanf(l, "%d", &q) == 1 && q != p) k = q; } }
            if (f) fclose(f);
            printf("HUNT ps has %d lines; second SIGKILL to %d\n", all, k); if (k) kill(k, 9);
            for (t = 0; t < 300 && waitpid(p, &st, WNOHANG) != p; t++) usleep(100000);
            printf("HUNT khp %s\n", t < 300 ? "went on and ended" : "still hangs"); fflush(stdout); if (t >= 300) return 1; break;
        }
    }
    printf("HUNT %d rounds, %d hangs\n", n, hang); return 0;
}

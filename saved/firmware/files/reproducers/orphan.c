/* orphan N MODE: N processes with four children each; no services. MODE orphan: the children end after their parent. MODE wait: the parent waits for them. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>
static void mem(long *h, long *fr) { char l[200]; FILE *m = fopen("/scheme/sys/memory", "r"); *h = *fr = -1; while (m && fgets(l, 200, m)) { sscanf(l, "KernelHeapUsed: %ld", h); sscanf(l, "MemFree: %ld", fr); } if (m) fclose(m); }
int main(int c, char **v) { int n = atoi(v[1]), w = !strcmp(v[2], "wait"), st; long h, f, h0, f0; mem(&h0, &f0);
    for (int i = 1; i <= n; i++) { int p = fork(); if (!p) { for (int k = 0; k < 4; k++) if (!fork()) { if (!w) usleep(3000); _exit(0); } if (w) for (int k = 0; k < 4; k++) wait(&st); _exit(0); }
        waitpid(p, &st, 0); usleep(5000); if (i % 100 == 0) { usleep(300000); mem(&h, &f); printf("ORPHAN %s after %d: heap%+ld free%+ld kB\n", v[2], i, h - h0, f - f0); h0 = h; f0 = f; } }
    return 0; }

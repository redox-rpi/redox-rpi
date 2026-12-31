#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/socket.h>
static int lis(int port) {
    struct sockaddr_in a;
    int s = socket(AF_INET, SOCK_STREAM, 0);
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_port = htons(port);
    if (bind(s, (struct sockaddr *)&a, sizeof a) || listen(s, 8)) { perror("listen"); exit(1); }
    return s;
}
int main(int c, char **v) {
    int i, s, n = atoi(v[2]);
    if (v[1][0] == 105) { /* i <count>: idle ports for 20 s */
        for (i = 0; i < n; i++) lis(9000 + i);
        puts("IDLE-PORTS"); fflush(stdout);
        sleep(20);
        return 0;
    }
    s = lis(8080); /* a <count> <wait>: a plain accept loop, waits again after <count> */
    puts("ACCEPT-READY"); fflush(stdout);
    sleep(atoi(v[3]));
    for (i = 0;; i++) {
        int k;
        if (i == n) sleep(atoi(v[3]));
        k = accept(s, 0, 0);
        if (k < 0) { perror("accept"); continue; }
        usleep(20000);
        write(k, "ok", 2);
        close(k);
    }
    return 0;
}

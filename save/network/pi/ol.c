#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <arpa/inet.h>
static void q(const char *what, int f, int lv, int opt) {
    int v = -1; socklen_t l = sizeof v;
    int r = getsockopt(f, lv, opt, &v, &l);
    printf("OL %s r=%d len=%u value=%d\n", what, r, (unsigned)l, v);
}
int main(void) {
    int d = socket(AF_UNIX, SOCK_DGRAM, 0);
    q("uds-dgram SO_SNDBUF", d, SOL_SOCKET, SO_SNDBUF);
    q("uds-dgram SO_DOMAIN", d, SOL_SOCKET, SO_DOMAIN);
    q("uds-dgram SO_TYPE", d, SOL_SOCKET, SO_TYPE);
    q("uds-dgram SO_ERROR", d, SOL_SOCKET, SO_ERROR);
    int s = socket(AF_UNIX, SOCK_STREAM, 0);
    q("uds-stream SO_SNDBUF", s, SOL_SOCKET, SO_SNDBUF);
    q("uds-stream SO_DOMAIN", s, SOL_SOCKET, SO_DOMAIN);
    q("uds-stream SO_ACCEPTCONN", s, SOL_SOCKET, SO_ACCEPTCONN);
    int t = socket(AF_INET, SOCK_STREAM, 0);
    q("tcp-new SO_SNDBUF", t, SOL_SOCKET, SO_SNDBUF);
    q("tcp-new SO_RCVBUF", t, SOL_SOCKET, SO_RCVBUF);
    struct sockaddr_in a; memset(&a, 0, sizeof a);
    a.sin_family = AF_INET; a.sin_port = htons(5701); a.sin_addr.s_addr = htonl(INADDR_ANY);
    printf("OL tcp bind=%d listen=%d\n", bind(t, (struct sockaddr *)&a, sizeof a), listen(t, 1));
    q("tcp-bound SO_SNDBUF", t, SOL_SOCKET, SO_SNDBUF);
    q("tcp-bound SO_RCVBUF", t, SOL_SOCKET, SO_RCVBUF);
    q("tcp-bound SO_TYPE", t, SOL_SOCKET, SO_TYPE);
    q("tcp-bound TCP_NODELAY", t, IPPROTO_TCP, TCP_NODELAY);
    int u = socket(AF_INET, SOCK_DGRAM, 0);
    a.sin_port = htons(5702);
    printf("OL udp bind=%d\n", bind(u, (struct sockaddr *)&a, sizeof a));
    q("udp-bound SO_SNDBUF", u, SOL_SOCKET, SO_SNDBUF);
    q("udp-bound SO_RCVBUF", u, SOL_SOCKET, SO_RCVBUF);
    printf("OL done\n");
    return 0;
}

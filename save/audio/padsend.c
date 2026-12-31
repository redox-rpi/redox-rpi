/* padsend: writes one orbclient controller event to inputd's producer, as
   usbhidd and dwc2d do for a gamepad. Test tool for #1417 (QEMU has no
   gamepad).
   padsend button <n> <0|1>     n: 1 = A ... 11 = guide, 144 up, 145 down,
                                146 right, 147 left
   padsend axis <n> <value>     n: 48 = X ... 53 = RZ */
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

struct event { int64_t code, a, b; };

int main(int argc, char **argv) {
    if (argc != 4 || (strcmp(argv[1], "button") && strcmp(argv[1], "axis"))) {
        fprintf(stderr, "usage: padsend button|axis <n> <value>\n");
        return 2;
    }
    int is_button = strcmp(argv[1], "button") == 0;
    struct event ev;
    ev.code = is_button ? 21 : 20;
    ev.a = (int64_t)(uint16_t)atoi(argv[2]) << 32;
    ev.b = is_button ? (atoi(argv[3]) != 0) : (int64_t)(int32_t)atoi(argv[3]);
    int fd = open("/scheme/input/producer", O_RDONLY);
    if (fd < 0) { perror("padsend: /scheme/input/producer"); return 1; }
    if (write(fd, &ev, sizeof ev) != (ssize_t)sizeof ev) { perror("padsend: write"); return 1; }
    close(fd);
    return 0;
}

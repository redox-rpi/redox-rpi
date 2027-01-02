## Regression set (16 pass, 0 fail, 7 skip in 332 s)

| Check | Result | Detail |
|---|---|---|
| basics | PASS | 7 of 7 pass in 26 s |
| signals-stop | PASS | inputd 10, logd 2; after STOP/CONT: {'logd': '2', 'inputd': '10'}; /scheme/log line on the serial console |
| waitpid | PASS | WAITPID-OK status=7 |
| fs-heap | PASS | 20000 opens and closes on /tmp: kernel heap in use 1710 -> 1714 KB (+4 KB, limit 256; #1121) |
| fs-wake | PASS | 40 opens while a second process writes every 0.3 s: mean 9 ms, worst 21 ms (limit 500 ms; #1123) |
| unix-socket | PASS | UNIX-OK |
| sig-pipe | SKIP | no /usr/share/sig-pipe/check.ion or no tcc (experiments sig-pipe, tcc) |
| scanf-pipe | SKIP | no /usr/share/scanf-pipe/check.ion or no tcc (experiments scanf-pipe, tcc) |
| kill-time | SKIP | no /usr/share/kill-time/check.ion or no tcc (experiments kill-time, tcc) |
| kill-heap | PASS | 4 rounds of 300 children killed in pause(): kernel heap in use 1802 -> 1754 -> 1792 -> 1832 KB (+30 KB after the first round, limit 200; #1129) |
| tcc | PASS | 94.7 s; all 5 steps and TCC-TEST done; bench total 662.8 ms; tcc.c built in 2385 ms |
| dns-outside | PASS | static.redox-os.org: resolves (0.56 s) |
| dns | PASS | name server 10.0.2.3; unknown names: nosuch-4c879b.invalid 0.25 s; nosuch-4c879b 0.23 s (limit 1 s) |
| dns-silent | PASS | silent name server 10.0.2.99: fully qualified 6.6 s Try again (limit 10 s), short name 6.6 s Try again (limit 15 s); set back: resolves again |
| launcher-sopwith | SKIP | no /usr/share/ui/apps/70_sopwith (experiment orbital-apps) |
| detach-heap | PASS | 1000 threads detached after they ended: kernel heap in use 1851 -> 1851 KB (+0 KB, limit 24; #1131) |
| ifconfig-mac | PASS | ifconfig shows 52:54:00:12:34:57, as netstack has it |
| gamepad-console | SKIP | no gamepad-test (experiment gamepad-test) |
| bugreport | SKIP | no /usr/bin/bugreport (experiment bugreport) |
| oom | SKIP | no /usr/bin/oomtest (experiment oom-test) |
| tcp | PASS | 1 MiB from the build host in 2.4 s, 0.4 MiB/s, SHA-256 matches |
| end | PASS | devsh answers; used 88204 KB at the start, 90668 KB now |
| serial | PASS | 0 bad lines; no pcid, no rtcd |

## Own QEMU boots

| Check | Result | Detail |
|---|---|---|
| tcp-reset | PASS | the guest read every byte that arrived before the reset |

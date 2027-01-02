# Experiment: debug-ring-test, the kernel serial output test (#1116)

Test only. `/usr/share/debug-ring-test/debugw.c` (needs `tcc`) writes to
`/scheme/debug`:

    tcc -o dw /usr/share/debug-ring-test/debugw.c
    ./dw time 10         # 10 writes of 4096 bytes, each timed (DWT, DWR lines)
    ./dw lines 4 500     # 4 threads, 500 numbered lines each (DWL lines)
    ./dw panic 500       # 500 numbered lines, then a kernel panic

The kernel patch adds `/scheme/sys/panic_test` (root only): a write of
`panic` panics the kernel. With it a row checks that output still queued
for the serial port and the panic message both come out.

The serial log is checked with a short script: every `DWL` line whole, and
each thread's numbers from 0 in order, none missing.

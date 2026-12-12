# Experiment: sched-trace, a trace of context switches and interrupts (#1116)

Test only. The kernel keeps each CPU's last 4096 context switches and
interrupts with their time and lists them in `/scheme/sys/switchlog`:
`CPU TIME_US S DEBUG_ID NAME` for a switch to that context,
`CPU TIME_US I HWIRQ` for an interrupt. Times are CLOCK_MONOTONIC in µs.

`/usr/share/sched-trace/repro1116.c` (needs `tcc`) lets threads sleep in a
loop, keeps a histogram of every sleep and prints the switchlog around the
first 8 sleeps that are longer than a limit:

    tcc -o r /usr/share/sched-trace/repro1116.c
    ./r 4 1000 30        # 4 threads, 1 ms, 30 s, limit 5000 us

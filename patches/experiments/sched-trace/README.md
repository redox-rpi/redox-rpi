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

Syscalls and page faults that ran at least 200 µs on one CPU without a
context switch (so with interrupts masked, nothing else ran there) are
listed too, from a separate ring of 1024 per CPU that lasts a whole run:
`CPU START_US X DURATION_US NR ARG0` for a syscall (NR and ARG0 as the
kernel got them, ARG0 in hex), `CPU START_US P DURATION_US FLAGS ADDR` for a
page fault. The longest of a run:

    grep -E ' [XP] ' /scheme/sys/switchlog | sort -k4 -n -r | head -40

# Experiment: proc-maps, where a process's memory goes (#853, RFC 0007)

Test only. `/scheme/sys/maps` lists every grant of every user address
space, with its resident pages:

    == PID NAME
    BASE  PAGES pages rwx KIND resident private P shared S

- KIND: `anon` (allocated), `cowfile` (allocated, copy on write from a
  file), `shared`, `phys`, `external` (borrowed from another address
  space), `fmap` (borrowed from a scheme).
- `private`: resident pages mapped only by this address space; `shared`:
  resident pages with more than one reference (copy on write after fork,
  shared memory, file pages).

`/usr/share/proc-maps/tiny.c` is a program that only sleeps, for a
static and a dynamic build with `tcc`.

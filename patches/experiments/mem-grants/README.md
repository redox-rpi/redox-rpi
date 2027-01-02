# Grants and their resident pages (experiment `mem-grants`)

Issue [#852](https://github.com/redox-rpi/redox-rpi/issues/852). A
diagnostic helper for memory per process. `/scheme/sys/grants` lists every
user address space, headed by the PID and name of its first context, and
each grant in it:

```
== 20 /usr/bin/sudo
0x000000400000     448 kB r-x priv    428 kB shared      0 kB phys     0 kB Allocated
```

- base address and size of the grant, its page flags;
- `priv`: pages in memory mapped only here (as PRIVATE in `ps`);
- `shared`: pages also mapped elsewhere (copy on write after fork, the
  zeroed page, file pages, shared memory);
- `phys`: device memory;
- the kind of grant (`Allocated`, `AllocatedShared`, `PhysBorrowed`,
  `External`, `FmapBorrowed`).

Every page of every grant is looked up, so reading the file takes a while
with many processes. Test images only.

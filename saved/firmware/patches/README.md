# Saved patches (firmware area)

Changes to upstream sources that are not a patch in `patches/` yet. Kept
here when the build host was cleared (2026-12-31); not part of any build.

| file | source | what |
|---|---|---|
| kernel-munmap-time.patch | kernel, `src/context/memory.rs` | test only: logs where a `munmap` of 1 ms or more spends its time (#1116 investigation) |
| redoxfs-cachetrace.patch | redoxfs at 44d993b6 (with our patch "cache: size from REDOXFS_CACHE_MB", #807) | test only: traces cache hits and misses; `src/bin/cachetrace.rs` prints the trace |

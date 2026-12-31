# save/architect/patches

Changes in clones of upstream sources that are not a patch in redox-rpi. Saved when the old build host was freed (2026-12-31). Not for merging as they are.

- redoxfs/0001-TEMP-read-path-profiler: a temporary profiler of the redoxfs read path, used to measure #1431. Debug only.
- kernel/0001-Revert-Only-add-to-local-wakeups: a revert of an upstream scheduler commit, tried during the upstream bump (#1367). Not adopted.
- base/0001-TEST-ONLY-a-marker-file: a marker file so a second build differs; used for the QEMU test of #1518.
- rust-std/0001-std-set_times-with-utimensat-on-redox.diff: Rust std and libc: File::set_times on Redox through utimensat (UTIME_NOW/UTIME_OMIT), for cp -p (#1232). Not yet a recipe patch.

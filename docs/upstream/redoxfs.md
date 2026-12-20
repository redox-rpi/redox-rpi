# RedoxFS: pointers for upstream

Notes for the user, who reports to Redox. The first two problems were found
in RedoxFS `c988cb8` and are still in upstream master `db847d8`, the commit
we pin now (PR #146; `src/mount/redox/scheme.rs` and `src/transaction.rs`
unchanged).

**Upstream master `5ba45a6` (2026-11-01):** both are still there. The line
numbers below are one higher in `src/mount/redox/scheme.rs` there
(`frename_internal` 739, `validate_new_link` 610, `write` 934);
`src/filesystem.rs` is unchanged. Our four patches rebased onto `5ba45a6`,
ready for a merge request:
[redoxfs-5ba45a6/](redoxfs-5ba45a6/) (`0001` = our `0036`, `0002`–`0004` =
`0037`–`0039`; only import lines changed, after upstream's 2024 edition
switch). Checked: `git am` onto `5ba45a6`, `cargo check --target
aarch64-unknown-redox` without warnings, `cargo test` on Linux 47 passed.
Not run on a Pi: we keep pinning `db847d8`, because `5ba45a6` breaks Unix
sockets for us (PR #146).

## `rename` on a RedoxFS other than the root one

- **What breaks:** `mv /scheme/data/a /scheme/data/b` fails with
  `No such file or directory (os error 2)`, with absolute and relative names,
  on every RedoxFS mounted under a scheme other than the root filesystem.
  Found when `ssh-keygen -A` could not move its keys into place (our #57).
- **Why:** relibc's `renameat2` sends `frename` the target as an absolute
  path with the scheme (`/scheme/data/b`). `frename_internal`
  (`src/mount/redox/scheme.rs:738`) checks that the scheme is its own
  (lines 766–776), then walks the whole path from the filesystem root
  (`TreePtr::root()`, lines 784–788), so it looks for a directory `scheme`.
  `validate_new_link` (line 609, used by `flink`) already strips the own
  scheme (lines 641–645). The root filesystem works only because its paths
  carry no scheme.
- **Reproduce:** QEMU raspi3b with a RedoxFS data partition mounted as
  `/scheme/data`: `echo x > /scheme/data/a; mv /scheme/data/a /scheme/data/b`.
- **Our fix:** `patches/redoxfs/0036` (PR #72): strip the own scheme from
  both paths in `frename_internal`, like `validate_new_link`.
- **Tested:** QEMU and Pi 3B+ test 83.

## Small writes write about 28 times the data

- **What breaks:** a file written in 4 KiB `write` calls sends about 28
  times its size to the disk (QEMU: 1 MiB file, 28.4 MiB written). The same
  on x86_64. On a Pi SD card, copying 1 MiB with `dd bs=4k` takes 12.7 s.
- **Why:** every `write` call is one transaction: `write`
  (`src/mount/redox/scheme.rs:933`) calls `self.fs.tx(...)` (line 943), and
  `FileSystem::tx` (`src/filesystem.rs:242`) commits at its end. A record
  is up to 128 KiB (`RECORD_LEVEL` 5, `src/lib.rs:16`) and copy-on-write, so
  each 4 KiB write rewrites the record as large as its data so far (21.3
  times for a whole record), plus the node, the tree path, the allocator log
  block and the header (about 7 blocks, another 7 times).
- **Reproduce:** `scripts/redoxfs-write-amp.py` (QEMU, counts the bytes
  written to the disk image for 4 KiB, 64 KiB and 1 MiB calls).
- **Related upstream work:** RedoxFS
  [#51](https://gitlab.redox-os.org/redox-os/redoxfs/-/work_items/51),
  [#57](https://gitlab.redox-os.org/redox-os/redoxfs/-/work_items/57).
- **Our workaround:** `patches/redoxfs/0037`–`0039` (PR #73): the scheme
  collects consecutive small writes of one handle and writes whole records,
  at the latest after 2 s. 4 KiB writes: 28.4 → 1.3 times. On-disk format
  unchanged. A fix in RedoxFS itself might rather keep one transaction open
  across calls.
- **Tested:** QEMU, Pi 3B+ tests 46, 70 and 121 (no effect on large writes).

## Opening a disk that isn't RedoxFS reads up to 256 MiB, past its end

- **What breaks:** `redoxfs` on a partition without RedoxFS prints
  `RedoxFS: IO ERROR: Value too large for defined data type (os error 75)`
  and fails with EIO when the partition is smaller than 256 MiB, and reads
  65536 blocks one at a time before failing with ENOENT when it is larger.
  Harmless (nothing is written before a valid header is found), but
  misleading in logs and slow on a large partition (our #159: the data
  service mounting a 32 MiB FAT partition in QEMU).
- **Why:** `FileSystem::open` (`src/filesystem.rs:42`, `db847d8`) tries
  every block in `0..65536` as a header and reads it with `disk.read_at(…)?`,
  without looking at `disk.size()`. Reading past the end of the partition
  returns EOVERFLOW, which `src/disk/file.rs` prints as `IO ERROR`.
- **Reproduce:** QEMU raspi3b, network-boot image without a data partition:
  the boot log shows the lines for `/scheme/disk.mmc/0p1` (the EFI
  partition). Or `redoxfs /scheme/disk.mmc/0p1 x` by hand.
- **Possible fix:** limit the loop to `min(65536, disk.size()? / BLOCK_SIZE)`.
  We don't patch it: our images mount only real RedoxFS partitions.

## futimens stores UTIME_NOW and UTIME_OMIT as a date in 1970 (bug)

Our [#1232](https://github.com/redox-rpi/redox-rpi/issues/1232).

- **Where:** `utimens` in `src/mount/redox/resource.rs`, for files and for
  directories. relibc passes both values on in `tv_nsec`, also for a NULL
  `times`. `ramfs` in base does the same (`futimens` in
  `ramfs/src/scheme.rs`); `virtio-fsd` handles them.
- **Our fix:** redoxfs `0052`. We do not patch `ramfs`.

## A file shows old content after it was shortened or overwritten

Our #1275 and #197. Upstream master on 2026-12-19 is `581378a`, the commit
we pin; all line numbers are for `src/transaction.rs` there. No error is
reported in any of these cases, and the wrong content is on the disk.

- **What breaks:**
  1. A file overwritten in place (`cat >`, `cp`, `dd`) with data that ends in
     zeros keeps old bytes in its last record. The same pointer leaks the
     last record of every removed file.
  2. A file shortened and then written behind its new end (`lseek`,
     `pwrite`) shows the old bytes in the gap instead of zeros.
  3. A file of up to about 3 KB (inline data), shortened to 0 and made longer
     with `ftruncate`, shows its old bytes.
  4. With more than about 1000 files removed while open, only a part of
     them is freed.
- **Why:**
  1. `truncate_node_inner` (line 1909) rounds the end of the old records
     down, so the pointer to the last, partly filled one stays.
     `write_node_inner_records` (line 1967) takes a record behind the size as
     empty and writes nothing when the new data is zeros.
  2. `write_node_inner_records` only raises the size (line 2042); nothing
     clears the rest of the last record. Inline data the same (line 2065).
  3. The grow loop of `truncate_node_inner` stops at a record boundary
     (line 1891), also at 0 for inline data.
  4. `release_unused_nodes` (line 1291) relinks its list newest block first.
- **Reproduce:** on Linux with FUSE, no Pi needed:
  `head -c 5000 /dev/urandom > x; head -c 5000 /dev/zero > z; cat z > x; cmp z x`,
  or all cases with `scripts/test-redoxfs-overwrite.py`.
- **Our fix:** `patches/redoxfs/0049` (1), `0051` (2 and 3), `0050` (4). On-disk
  format unchanged.
- **Tested:** FUSE build on Linux with the script (fails without each of the
  three patches), upstream's own `cargo test` (47 passed, needs
  `RUST_MIN_STACK=67108864`, also without our patches).

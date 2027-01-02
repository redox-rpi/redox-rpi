# SD card

## State

- `bcm2835-sdhostd` (sdhost controller, the one Linux uses) is the default
  SD driver (base patches `0025`–`0028`, #6): 2.5 times faster writing and
  2.9 times faster reading than `bcm2835-sdhcid`, which no longer starts.
  `0028` divides the SD clock for the firmware's highest core clock (from
  `rpi-firmwared`). Transfer statistics at boot stay an experiment
  (`sdhost-stats`, `0029`).
- Kernel `0008` frees a thread that ends itself when its syscall returns
  (was experiment `ctx-leak-fix`, #31); without it the kernel ran out of
  memory under SD load.
- Pi test #61 (2026-10-29, `v0.3.0-dev-212-gc9fcc6d+x12cb`): standard
  checks and `scripts/sd-stress.py` with 2 restarts pass, no file lost or
  changed.
- v0.3.0-rc1, an SD card image with sdhost as the only driver and the root
  filesystem on the card, passed on a real Pi 3B+ on 2026-10-28.
- SD card stress test (`scripts/sd-stress.py`, 2026-10-28): both drivers
  pass on the same commit (256 MiB, 1000 small files, 5 restarts, no file
  lost or changed); 256 MiB at 3.2 MB/s with sdhcid, 5.7 MB/s with sdhost.
- `rename` works on every RedoxFS, not only the root one
  ([#57](https://github.com/redox-rpi/redox-rpi/issues/57)): redoxfs `0036`,
  default with branch `redoxfs-rename`; before, `mv` on
  `/scheme/data` failed with os error 2. Pi test 83 passed on 2026-10-30.
- RedoxFS collects small consecutive writes into whole records
  ([#16](https://github.com/redox-rpi/redox-rpi/issues/16)): redoxfs
  `0037`–`0039`, default with branch `t16-write-amp`. Before, every `write`
  rewrote its 128 KiB record plus about 7 metadata blocks, 28 times the data
  for 4 KiB writes; now 1.3 times. On the Pi (test 70, 2026-10-30) 1 MiB
  copied at `bs=4k` takes 0.49 s instead of 12.7 s; data waits at most 2 s.
  Pi tests 175 and 177 (2026-11-01, RedoxFS `db847d87`,
  [#155](https://github.com/redox-rpi/redox-rpi/issues/155)): 4 KiB writes
  0.12–0.24 → 2.7–3.9 MB/s, 64 KiB 2.4–2.7 → 3.1–6.5 MB/s, 1 MiB unchanged
  (4–11 MB/s, the card's own pauses). The sdhost driver isn't the limit:
  larger commands (experiment `sdhost-bigreq`, branch `sd-write-speed`)
  gain nothing.
  redoxfs `0040` collects up to 1 MiB instead of one record before
  writing, so the metadata is written once per MiB, as for a 1 MiB write.
  Pi test 230 (2026-11-04): 4 MiB in 4 KiB calls 283 → 86 card requests;
  4 KiB writes 1.9–3.7 → 3.9–5.4 MB/s, 64 KiB 1.1–5.5 → 5.1–8.8 MB/s,
  1 MiB unchanged.
  Still an upstream problem (RedoxFS
  [#51](https://gitlab.redox-os.org/redox-os/redoxfs/-/work_items/51),
  [#57](https://gitlab.redox-os.org/redox-os/redoxfs/-/work_items/57)); the
  user reports it to Redox (pointers for that, also for the rename bug #57:
  [docs/upstream/redoxfs.md](../upstream/redoxfs.md)).
- Release card without a data partition
  ([#1252](https://github.com/redox-rpi/redox-rpi/issues/1252), PR
  [#1289](https://github.com/redox-rpi/redox-rpi/pull/1289)):
  `make-sdcard.sh --card-root --data-size 0` puts the root last, and `growfs`
  grows it to the whole card on the first boot, with one restart. Pi test
  1136 part A (3B+, 2026-12-21): 243 → 60842 MiB, login 31 s after power-on.
  Cards with the default options keep their data partition.

## Later

- [#24](https://github.com/redox-rpi/redox-rpi/issues/24) a small release image that grows to the whole card on the
  first boot, with a welcome app (milestone v0.4.0). Welcome app:
  experiment `welcome` (branch `welcome-app`) asks for keyboard layout, time
  zone, hostname, root password and Wi-Fi on the first boot, before login;
  passes in QEMU and on the Pi (test 78), pull request open.
- sdhost with DMA instead of PIO, after the DMA plan in [#21](https://github.com/redox-rpi/redox-rpi/issues/21)
  (milestone v0.4.0): prototype `sdhost-dma` (branch `sdhost-dma`) passes
  in QEMU; Pi test #42.
- sdhost for the card frees the Arasan controller for Wi-Fi.

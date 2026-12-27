# Complete /scheme listings (was experiment `ns-list-snapshot`)

**Default since PR #80:** base `0321` (moved to `patches/base/`) is in
every image. `--experiment ns-list-snapshot` is still accepted and does
nothing, so older commands keep working. This page stays as the patch's
documentation.

Issue: [#79](https://github.com/redox-rpi/redox-rpi/issues/79). Found while checking the USB hotplug pull
request #68: in 1 of 36 QEMU boots, netstack
said "no network adapter found" although `dwc2d` had registered
`network.usb` before it reported ready.

- **base `0321`:** `initnsmgr` (the namespace manager in `bootstrap`) keeps
  a namespace's scheme names in hash maps (its own, and since base `0266`
  those it inherits from its parent), and `getdents` on `/scheme` paged
  through them by position. relibc reads a directory 512 bytes
  at a time, so listing about 40 schemes takes several `getdents` calls.
  When a scheme is registered between two of them and the map grows, it is
  rebuilt in another order, and the listing skips or repeats names. At
  boot, `sudo --daemon` (`oneshot_async`) registers `sudo` while netstack,
  the next unit, lists `/scheme` for a `network.*` scheme. Each listing now
  goes through the names as they were when it started, sorted, and the
  copy is dropped when the directory is closed.

## Why it is rare

[`tools/nslist-model`](../../../tools/nslist-model) is a small host program (`cargo run` in that folder) that does
what `initnsmgr` did: the names in a hashbrown 0.15.5 map (the version
`bootstrap` uses), listed in 512-byte pages, with `sudo` registered after
the first, second or third page. With 15 to 61 schemes, the listing loses
names only when the map holds exactly 28 or 56 schemes: then the insert
grows the table and reorders it, and 2 to 12 names go missing, sometimes
`network.usb`. Which names depends on the hash seed. At boot this needs
the scheme count to hit such a threshold just when `sudo` registers in the
middle of netstack's listing, which matches the 1 in 36 QEMU boots seen.

Starting `ramfs` instances to make the race frequent did not work in
QEMU: started from a shell or a unit, `ramfs` panicked ("Interrupted
system call").

## Tests

- `scripts/test-scheme-list.sh [image]` (QEMU): netstack found the network scheme, `/scheme` lists every
  scheme once, sorted, and twice the same.
- Pi: a normal boot with this experiment (standard checks); the race is
  too rare to show there directly.

## Results

- QEMU (`v0.3.0-dev-372-g6d1e186+x99f7`): `scripts/test-scheme-list.sh`
  passes. The image before the fix fails only the order check, because
  its listing comes in hash map order.
- Pi: test 100 ([report](https://github.com/redox-rpi/redox-rpi/blob/main/docs/test-reports.md#2026-10-30-v030-dev-372-g6d1e186x99f7), Pi test agent): **3 of 3 boots pass**:
  37 schemes, each listed once and sorted, one `network.usb_lan78xx`, no
  "no network adapter found", standard checks 300/300.

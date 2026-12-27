# System update (design)

How a running Pi moves to a new release with `pkg`: kernel, initfs, boot
files, relibc and base included, and comes back to the previous system by
itself if the new one does not boot. Issue
[#1512](https://github.com/redox-rpi/redox-rpi/issues/1512); no code yet.

## Starting point

- **Release card** (v0.11.0, [release-process.md](../release-process.md)):
  a direct card. The Pi firmware starts `kernel8.img` (`tools/rpi-boot-stub`
  with the kernel) and the `initramfs` (initfs) from the FAT partition.
  `cmdline.txt` names the RedoxFS root on partition 2 by UUID. No U-Boot,
  no Redox bootloader. The FAT is 63 MiB with 46.7 MB free (v0.10.0); the
  boot files are 14.3 MB.
- **`pkg update`** replaces packages one by one in the root. Packages
  `kernel`, `base-initfs`, `base`, `relibc`, `ion`, `pkg`, `libgcc` and
  `libstdcxx` are "protected" in pkgutils: they cannot be removed. Nothing
  copies a new kernel or initfs to the FAT, so a card's boot files change
  only with a new card.
- **Upstream Redox** keeps the kernel and initfs as package files in the
  root (`/usr/lib/boot/kernel`, `/usr/lib/boot/initfs`). Its UEFI
  bootloader loads them from RedoxFS, so `pkg update` changes them in place
  for the next boot. There is no second set and no way back. I found no
  A/B, snapshot or rollback work in the sources we pin: pkgutils `fe21bfd`,
  the bootloader, and RedoxFS `bf55de2`, which has no snapshots. This
  design keeps upstream's model of the kernel and initfs as normal
  packages, and adds the slot and the swap only where the Pi needs them.
- **Earlier attempt:** branch `rpi-update` had two slots and tryboot, but
  its slots held the whole system in the initramfs. That no longer fits
  card-root cards ([boot.md](boot.md)).

## Firmware facts

- The Pi 3 firmware we ship has the same A/B features as the Pi 4: its
  `bootcode.bin` names `autoboot.txt`, `boot_partition`, `tryboot`,
  `tryboot.txt` and `tryboot_a_b`. Its `start.elf` has `[tryboot]` and a
  boot watchdog ("Set watchdog partition %u timeout %us").
- **Tryboot:** after a reset with the firmware's one-shot tryboot flag, the
  firmware reads `tryboot.txt` instead of `config.txt`. Any later reset or
  power cycle reads `config.txt` again. Linux sets the flag with
  `reboot "0 tryboot"` (mailbox `SET_REBOOT_FLAGS`). On the Pi 4/5 this is
  documented. On the Pi 3B+ it works (Test 1285): `reboot --try` boots
  `tryboot.txt` once, and a plain reboot or a power cycle boots
  `config.txt` again. The firmware's `reboot_flags` property reads `none`
  on the try boot, so the system cannot ask the firmware whether it is a
  try boot; sysupdate's own `trying` marker says so.
- **`os_prefix`** makes the firmware take the kernel, initramfs and
  devicetree from a folder, so two slots can share one FAT partition.
  `cmdline=` picks the command line file.
- **Boot watchdog:** `kernel_watchdog_timeout` makes the firmware start
  the BCM2835 watchdog before it hands over. If nobody feeds it, the Pi
  resets, and that reset carries no tryboot flag. The watchdog's counter
  holds at most about 16.8 s (20 bits of 16 µs ticks): on the Pi 3B+ a
  value of 60 printed `timeout 60s` but reset about 17 s later (Test
  1285). So `tryboot.txt` asks for 15 s, and the first feed must come
  within that time of the firmware's hand-over: from `bootwatch` early
  in the initfs (#1513). The network boot path (U-Boot and the
  bootloader's prompt) is too slow for that; a direct card goes from the
  firmware to the stub and the kernel.

## Options compared

| | Two boot partitions (`autoboot.txt`, `tryboot_a_b`) | Two folders on one FAT (`os_prefix`, `tryboot.txt`) | Boot counter (firmware-independent) |
|---|---|---|---|
| Card layout | a third partition: cards already written must be repartitioned | unchanged: only new folders on the FAT | unchanged |
| Pi 4/400 | documented | documented | not needed |
| Pi 3B+/Zero 2 W | in the firmware, untested | in the firmware, untested | works anywhere |
| Who picks the slot | firmware | firmware | our code, so the initfs or a stub must write the FAT on every boot |
| Fallback after a hang | watchdog reset, without the flag | the same | needs a watchdog anyway, plus a counter written early in boot |

## Recommendation

**Two slots on one FAT with `os_prefix`, switched by tryboot, guarded by
the boot watchdog. The root follows the slot.**

1. **One system version** is one release's `system.toml`: the exact hashes
   of the system set: `kernel`, `base` (with the initfs), `relibc`, `ion`,
   `pkgutils`, `libgcc`, `libstdcxx` and `rpi-boot-stub`. These are
   pkgutils' protected packages as our builds name them (upstream's
   `base-initfs` and `pkg` are no packages here), plus the boot files. The
   set is closed: none of them needs a package outside it. The kernel,
   relibc and base always move together.
2. **Boot files:** the package `rpi-boot-stub` holds `kernel8.img` under
   `/usr/lib/boot/rpi/`; the initramfs is `base`'s `/usr/lib/boot/initfs`.
   The FAT has `slots/a/` and `slots/b/` with these files and a
   `system-version`. `config.txt` names the active slot.
3. **Stage:** `sysupdate stage` installs the new system set with
   `pkg --root` into `/var/lib/sysupdate/next/` and copies its boot files
   into the free slot. Then it writes `tryboot.txt` for that slot and
   reboots with the tryboot flag. Nothing in the running root changes.
4. **The root follows the slot:** before any root daemon starts, `sysswap`
   in the initfs compares the slot's version with the root's. If the slot
   is newer and the root has the staged set, it moves the staged files in
   and the old ones to `prev/`. If the slot is older and `prev/` holds its
   set (a fallback), it moves them back. A journal finishes or undoes a
   swap that a power cut interrupted. A kernel therefore always runs with
   its own relibc and base.
5. **Confirm:** after a try boot, `bootwatch` feeds the watchdog until
   `sysupdate confirm` has checked the system: init finished, login and
   `pkg` run, mounts present, no panic in this boot's log. Then it stops
   the watchdog and writes `config.txt` for the new slot. `config.txt` is
   padded to exactly 512 bytes, so this commit is one sector written in
   place, and it is the only write that changes the default.
6. **Fallback:** a hang, a panic or a failed check means no confirm. The
   watchdog resets the Pi, the firmware boots `config.txt` (the old slot),
   and `sysswap` puts the old root back. A power cut does the same.
7. **User packages** are not touched by the swap. After the confirm,
   `pkg update` brings them to the same release, so they match the new
   relibc. Packages the release no longer has are listed, not removed.
8. **Space:** the second slot takes 14 MB on the FAT; it fits.
   `next/`/`prev/` take the size of the system set in the root (about 60–80
   MB, measured in step 4) until the next update. The Zero 2 W has the
   same card layout, so nothing differs there.

**If step 1 shows that tryboot does not work on the Pi 3 family:** keep
the slots, the swap and the confirm. Replace tryboot with a counter that
`sysswap` keeps in the root: a try boot that has not been confirmed after
two starts makes the initfs boot the old slot's set and rewrite
`config.txt`. This needs the FAT driver in the initfs, so it is the second
choice.

**Not covered:** the firmware files themselves (`bootcode.bin`,
`start*.elf`, `fixup*.dat`) are read before any slot is chosen, so they
cannot fall back. They change only when a release says so, as a separate
step after a confirmed boot. The Pi 400 card still boots through U-Boot
and the live bootloader. It gets slots once it boots directly; tryboot is
documented there.

## Steps

| # | Issue | What | Needs |
|---|---|---|---|
| 1 | [#1519](https://github.com/redox-rpi/redox-rpi/issues/1519) | tryboot on the Pi 3 family, `reboot --try` | — |
| 2 | [#1513](https://github.com/redox-rpi/redox-rpi/issues/1513) | `bootwatch`: the watchdog during a try boot | 1 |
| 3 | [#1514](https://github.com/redox-rpi/redox-rpi/issues/1514) | two slots on the FAT, the `rpi-boot-stub` package | — |
| 4 | [#1515](https://github.com/redox-rpi/redox-rpi/issues/1515) | `sysupdate stage` | 1, 3, [#1501](https://github.com/redox-rpi/redox-rpi/pull/1501) |
| 5 | [#1516](https://github.com/redox-rpi/redox-rpi/issues/1516) | `sysswap`: the root follows the slot | 3, 4 |
| 6 | [#1517](https://github.com/redox-rpi/redox-rpi/issues/1517) | confirm, commit, rollback, user packages | 2, 5 |
| 7 | [#1518](https://github.com/redox-rpi/redox-rpi/issues/1518) | the release publishes `system.toml` and `rpi-boot-stub` | 4 |

Steps 1 and 3 can start at once. Step 1 decides between tryboot and the
counter before step 4 is written.

## Test plan

QEMU's raspi3b runs no Pi firmware, so it cannot test tryboot. It tests
everything after the firmware:

- **QEMU, forced failures:** direct boot of slot b with a staged set: the
  root becomes new. Then slot a: the root returns to the old set, byte for
  byte. QEMU killed at ten points during the swap: every next boot has a
  consistent root. A staged kernel that panics, then slot a: the old root.
  Confirm and rollback in both directions.
- **Pi rows:**
  - tryboot one-shot, power cycle and watchdog fallback on the 3B+, then
    the Zero 2 W (step 1);
  - `bootwatch` keeps a try boot alive, and a killed `bootwatch` resets
    the Pi (step 2);
  - a full update from one build to the next on a direct card. Then the
    same with a staged kernel that panics: the Pi is back on the old
    version without a person touching it, and `sysupdate status` says why
    (step 6).

# Experiment: no-growfs, the card keeps its partition sizes

Leaves growfs (base patch `0155`, #24) out of the initfs (#1262). Without the
experiment the first boot of a `--card-root` card extends the last partition
to the end of the card, restarts and grows the RedoxFS on it. With it the
first boot does neither: the partitions keep the sizes they have in the
image, and the rest of the card stays unused.

For the release card of
[rpi-open-firmware](https://github.com/redox-rpi/rpi-open-firmware), which
has a fixed size (rpi-open-firmware#56). All other images keep growfs.

```bash
scripts/build-image.sh --release-netboot --experiment quiet-boot --experiment no-growfs
scripts/make-sdcard.sh --direct <harddrive.img> --card-root --data-size 64
```

`--root-free` and `--data-size` of `make-sdcard.sh` then decide for good how
much room the card has.

`base/0001` adds a block to base's `Makefile` that runs after the initfs's
units and programs are in place and before the initfs ID of rootcheck is taken.
It removes `45_growfs.service`, `growfs` and
`redoxfs-resize`, and takes the unit's name out of `requires_weak` in
`50_rootfs.service`: init reports a unit it cannot find. The build stops if a
unit still names growfs.

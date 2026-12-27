# Experiment: mkcard, write an SD card image on Redox

Adds [`tools/mkcard`](../../../tools/mkcard) to the image (#989). mkcard
writes an MBR partition table into an image file (or a whole disk), formats
the first partition as FAT and fills it from a folder, and writes RedoxFS
partitions or copies filesystem images into the others. It is the on-target
counterpart of `scripts/make-sdcard.sh`.

```bash
scripts/build-image.sh --experiment mkcard
```

On the target, a card with the boot files of the running system and an
empty RedoxFS in the rest:

```text
mkdir /tmp/boot && cp /path/to/boot/files/* /tmp/boot/
mkcard /tmp/card.img --size 128 --boot /tmp/boot --redoxfs rest
```

mkcard without arguments lists all options.

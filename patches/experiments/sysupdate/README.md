# Experiment: sysupdate, stage the next system next to the running one

Step 4 of the system update ([#1512](https://github.com/redox-rpi/redox-rpi/issues/1512),
[docs/topics/system-update.md](../../../docs/topics/system-update.md)), issue
[#1515](https://github.com/redox-rpi/redox-rpi/issues/1515). The tool is
[`tools/sysupdate`](../../../tools/sysupdate); this experiment puts it and
`fatfsd` (experiment `redox-fatfs2`) into an image.

```bash
scripts/build-image.sh --experiment sysupdate
```

It needs a direct card with boot slots (`make-sdcard.sh --direct … --slots`,
[#1527](https://github.com/redox-rpi/redox-rpi/pull/1527)) and the
`rpi-boot-stub` package ([#1528](https://github.com/redox-rpi/redox-rpi/pull/1528)),
which brings `/usr/lib/boot/rpi/kernel8.img`.

```
sysupdate status
sysupdate check https://…/system.toml
sysupdate stage https://…/system.toml
reboot --try          # #1519; until then: config.txt by hand
```

What `stage` writes, and what it leaves alone: [tools/sysupdate/README.md](../../../tools/sysupdate/README.md).

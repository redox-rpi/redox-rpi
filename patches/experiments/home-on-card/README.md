# Experiment: home-on-card, home directories that survive power-off

A network-boot image runs its root filesystem from RAM: settings, saved
games and pictures in `/home` are gone at power-off
([#1320](https://github.com/redox-rpi/redox-rpi/issues/1320)). With this
experiment they are kept on the SD card's data partition. The system still
comes from the server, so a new image is used at the next boot and the files
stay.

[`tools/home-on-card`](../../../tools/home-on-card) runs at every boot
before the login and the desktop (`02_home-on-card.service`):

1. It mounts the card's second partition at `/scheme/data`, instead of
   `60_data.service`, which comes after the login. It gives up after 20 s.
2. It writes a small file to the card and reads it back.
3. For every user with a home directory in `/home` it makes
   `/scheme/data/home/<name>`, on the first boot with the files from the
   image, and replaces `/home/<name>` by a link to it. The first copy has a
   temporary name until it is complete.
4. It adds the scheme `data` to the lists in `/etc/login_schemes.toml`.
   Without that only root can follow the link.

If a step fails (no card, no data partition, a card that cannot be written),
`/home` stays in RAM as without the experiment, and one line says so.

The files on the card win: if a newer image has other files in its `/home`,
they are not copied to a card that has a home directory already.

Programs that keep their files outside the home directory are not covered.

```bash
scripts/build-image.sh --experiment home-on-card
scripts/qemu-raspi3b.sh --test --data --run "ls -l /home"
```

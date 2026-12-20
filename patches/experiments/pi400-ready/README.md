# pi400-ready: the desktop starts by itself (internal image)

For the all-in-one network-boot image of the Pi 400
(`build-image.sh --pi400-netboot`). List it last.

- Orbital starts at boot with the session of `user`, without a login.
  When the session ends, it starts again.
- Launcher entries to power off and to restart, each with a question first.

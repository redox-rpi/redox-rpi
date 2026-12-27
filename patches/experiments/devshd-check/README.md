# Experiment devshd-check (test only)

Adds `devshd` (the development shell on TCP 2323) to a card image so
`scripts/check-pkg-install.py` (#1652) can install and run packages over devsh
on a root with headroom:

```
scripts/build-image.sh --sdcard --experiment devshd-check --keymap de
scripts/check-pkg-install.py --image upstream/redox/build/aarch64/sdcard/harddrive.img \
    --repo /path/to/repo.toml --repo-url http://10.0.2.2:8080/pkg/<repo>
```

The netboot image already has devshd but caps the root at 256 MiB (U-Boot's
unpack region), too small for the bigger packages; the `--sdcard` image has a
1 GiB root but no devshd. This experiment bridges that for the QEMU check.
Never use it on a release card — a release card ships no dev shell.

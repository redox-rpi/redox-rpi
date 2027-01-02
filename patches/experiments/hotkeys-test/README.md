# Experiment hotkeys-test (test only)

For [#936](https://github.com/redox-rpi/redox-rpi/issues/936) and
[redox-rpi/apps#3](https://github.com/redox-rpi/apps/issues/3): the
`hotkeys` package, built from redox-rpi/apps (the recipe is a copy of
`recipes/tools/hotkeys/recipe.toml` there), and a test `/etc/hotkeys.toml`.
Needs base patch 0302 (the `inputd` hotkeys handle), which every image has.

The package belongs to apps, so this experiment is only for QEMU checks and
pi-tests rows; release images install it with `pkg install hotkeys`.

The test config binds:

| Keys | Command | Shows |
|---|---|---|
| Super+1, Super+2, Super+3 | `ddc set input #1`, `#2`, `#3` | the monitor switches input (DDC/CI; needs `ddc`, Pi 4/400 or `ddcd`) |
| Super+9 | `touch /home/user/hotkeys-9` | the file appears, owned by `user` |
| Ctrl+Alt+8 | `touch /home/user/hotkeys-8` | the same with other modifiers |

With the desktop:

```bash
scripts/build-image.sh --experiment timesync --experiment rpi-fb --experiment orbital \
    --experiment orbital-apps --experiment cosmic-apps-source --experiment desktop \
    --experiment hotkeys-test
```

`hotkeys --check` lists the bindings and the user the commands run as.

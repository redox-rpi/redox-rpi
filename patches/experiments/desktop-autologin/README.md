# Experiment: desktop-autologin, the desktop at boot without a login

For the Pi 400 daily card. The card boots straight into Orbital, logged in as `user` (no password), with no login window and no key press. Build it after the desktop experiments:

    --experiment rpi-fb --experiment orbital --experiment orbital-apps \
    --experiment cosmic-apps-source --experiment desktop --experiment desktop-autologin

The experiment only adds the package `desktop-autologin` (`tools/desktop-autologin/`). Its files come from that package, not from `[[files]]`, so `pkg update` fixes them on a card that is already written (#1487). `pkg install desktop-autologin` on a card with the desktop does the same as the experiment, from the next boot on.

| File | What it does |
|---|---|
| `/usr/lib/init.d/20_orbital` | waits for `30_console.target`, so the text console gets VT 2 first, then starts `desktop-autologin` |
| `/usr/bin/desktop-autologin` | as root: Orbital on VT 3, as in experiment `orbital`, with the session through `desktop-runas user` (as the `desktop` command does) in place of `orblogin`; afterwards `poweroff` or `reboot` when the launcher asked for it, else the text console on VT 2 |
| `/usr/bin/desktop-autologin-session` | `desktop-session` without the welcome window: `oomnotice`, and the launcher in the foreground (the session ends when it does) with `LAUNCHER_POWER_FILE=/tmp/desktop.power` |

- **Shut down** and **Restart** in the launcher's menu take the place of Exit (#1489, orbutils patch 0006): the launcher writes `poweroff` or `reboot` to `/tmp/desktop.power` and ends; the session runs as `user`, so `desktop-autologin`, as root, carries it out once Orbital has ended. If Orbital ends some other way, the screen shows the text console's login on VT 2 (also Super+F2), and the `desktop` command starts the desktop again from there. On the Pi, Shut down halts the system; the power stays on.
- The package owns `20_orbital`, as `orbital-boot` from experiment `orbital` does; experiment `desktop` leaves `orbital-boot` out, so the two are never installed together. This experiment's config writes an empty `30_console_switch`: upstream's `inputd -A 2` showed the console login on VT 2 for a moment before Orbital took VT 3 (pi-tests Test 1270). `desktop-autologin` switches to VT 2 itself when the desktop ends. The file stays a config file because pkg does not replace a file a config already wrote.
- The serial console is unchanged and still shows `redox login:`, so automated rows and `pi-test.py` work as before.
- With `quiet` (experiment `quiet-boot`) the boot screen stays until Orbital draws.

Users of their own come later. Until then everything runs as `user`, whose password is empty in upstream's `base.toml`.

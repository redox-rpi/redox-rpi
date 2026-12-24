# Experiment: desktop-autologin, the desktop at boot without a login

For the Pi 400 daily card. The card boots straight into Orbital, logged in as `user` (no password), with no login window and no key press. Build it after the desktop experiments:

    --experiment rpi-fb --experiment orbital --experiment orbital-apps \
    --experiment cosmic-apps-source --experiment desktop --experiment desktop-autologin

| Part | What it does |
|---|---|
| `20_orbital` | Orbital on VT 3 at boot, as in experiment `orbital`. It runs the session through `desktop-runas user` (as the `desktop` command does) in place of `orblogin` |
| `30_console_switch` | empty: the screen stays on Orbital's VT |
| `/usr/bin/desktop-autologin-session` | `desktop-session` without the welcome window: `oomnotice`, and the launcher in the foreground (the session ends when it does) |

- **Exit** in the launcher's menu ends the session, and Orbital ends with it (`ORBITAL_EXIT_WITH_SESSION`). inputd then shows the text console with its normal login (on the Pi 400 with `quiet` its VT is 3, VT 2 stays empty; pi-tests Test 1258), and the `desktop` command starts the desktop again from there.
- The serial console is unchanged and still shows `redox login:`, so automated rows and `pi-test.py` work as before.
- With `quiet` (experiment `quiet-boot`) the boot screen stays until Orbital draws.

Users of their own come later. Until then everything runs as `user`, whose password is empty in upstream's `base.toml`.

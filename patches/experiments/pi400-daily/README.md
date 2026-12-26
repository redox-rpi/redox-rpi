# Experiment: pi400-daily, the Pi 400 daily card's apps

Card contents for the Pi 400 daily card (`redox-rpi-pi400-daily`), on top of
`orbital`, `orbital-apps`, `cosmic-apps-source`, `desktop` and
`desktop-autologin`:

| Change | How |
|---|---|
| COSMIC Text Editor in the launcher | `cosmic-edit` from source, with the faster icon lookups of [`cosmic-apps-source`](../cosmic-apps-source/README.md) (its recipe) |
| `nano` in the terminal | upstream recipe `text/nano`, from source (`kibi` is already on every card) |
| no games | `rpi-games`, `sopwith`, `ri-li` and their SDL libraries set to `ignore`; `pkg install rpi-games` (or `sopwith`, `ri-li`) brings them back from the card's package repository |

`ignore` drops a package from the image only. A later experiment's entry
wins over an earlier one, so `pi400-daily` comes after `orbital-apps` in the
experiment list.

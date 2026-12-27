# ddc: DDC/CI to the monitor

Package `ddc`, in every image (#693): `ddcd`, which serves `/scheme/ddc`
(RFC 0008), the `ddc` tool and `ddcd`'s init service
(`/usr/lib/init.d/16_ddcd.service`).

The source is not here: both programs live in
[redox-rpi/vc4d](https://github.com/redox-rpi/vc4d) (GPL-2.0-only), and
[`recipe.toml`](recipe.toml) builds a pinned commit of it. Unlike the other
tools it has its own `[source]`, which `scripts/build-image.sh` keeps.

```sh
ddc detect
ddc get input
ddc set input 15
ddc get brightness
```

`ddcd` drives the DDC controller itself, so it works next to any display
driver. With `vc4d` as the display driver it ends at once and `vc4d`
serves `/scheme/ddc`. Only root may open `/scheme/ddc`, unless experiment
`rpi-fb` (group `display`) is in the image.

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
driver, and the package needs no other one (the `i2c` package is bus 1,
not the HDMI DDC bus). `pkg install ddc` starts it at once through a
package trigger (`ddcd --background`, #1741), and its service starts it at
every boot. When `ddcd` does not run, `ddc` says so; as root,
`ddcd --background` starts it again. With `vc4d` as the display driver it ends at once and `vc4d`
serves `/scheme/ddc`. Only root may open `/scheme/ddc`, unless experiment
`rpi-fb` (group `display`) is in the image.

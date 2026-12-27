# DDC/CI tool ddc (was experiment `ddc`)

**Default since #693:** package `ddc` (`ddcd`, the `ddc` tool and `ddcd`'s
init service) is in every image; its recipe is
[`tools/ddc/recipe.toml`](../../../tools/ddc/recipe.toml), a pinned commit
of [redox-rpi/vc4d](https://github.com/redox-rpi/vc4d). `--experiment ddc`
is still accepted and does nothing, so older commands keep working.

Added for [#1257](https://github.com/redox-rpi/redox-rpi/issues/1257), so
that the nightly stable image could switch the monitor back to its other
input after HDMI tests:

```sh
ddc get input
ddc set input 15
```

`ddcd` drives the DDC controller itself, so it works next to any display
driver; with `vc4d` it ends and `vc4d` serves `/scheme/ddc`. Without
`rpi-fb`'s login change only root may open `/scheme/ddc`.

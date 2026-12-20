# Experiment: ddc, the DDC/CI tool alone

For [#1257](https://github.com/redox-rpi/redox-rpi/issues/1257). Only the
package `ddc` of experiment [rpi-fb](../rpi-fb/README.md) (#958): `ddcd`
serves `/scheme/ddc` (RFC 0008), with the `ddc` tool and `ddcd`'s init
service. `ddcd` drives the DDC controller itself, so it needs none of
`rpi-fb`'s patches and works next to any display driver.

Used by the nightly stable image (`config/stable-image.conf`), so that a
test on the lab Pi can switch the monitor back to its other input:

```sh
ddc get input
ddc set input 15
```

The recipe is `rpi-fb`'s (`recipes/other/ddc/recipe.toml` is a link to
it), so both build the same vc4d commit. With `rpi-fb` this experiment is
not needed and not allowed (`conflicts`). Without `rpi-fb`'s login change
only root may open `/scheme/ddc`.

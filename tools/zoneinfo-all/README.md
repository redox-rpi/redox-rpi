# zoneinfo-all

All time zones for `/usr/share/zoneinfo`, as a package to install with
`pkg install zoneinfo-all` (#714). The image itself has only the zones of
the base package [zoneinfo](../zoneinfo/); this package has every other
zone, so the two own no file twice. `tz --list` shows the zones that are
installed.

| File | From |
|---|---|
| `tzdata.zi` | IANA tzdata 2026f, from the Ubuntu package `tzdata` 2026f-0ubuntu0.26.04.1 (`/usr/share/zoneinfo/tzdata.zi`) |
| `zone1970.tab` | the same |

The recipe compiles `tzdata.zi` with the build host's `zic`. When the base
package gets another zone, add it to `BASE` in `recipe.toml` as well.
To update, copy both files from a newer `tzdata` and note the version here.

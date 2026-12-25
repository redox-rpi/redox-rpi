# Experiment: sdl1-orbital, SDL 1.2 with fixes to its Orbital video driver

For [#1230](https://github.com/redox-rpi/redox-rpi/issues/1230). Upstream's
`recipes/libs/sdl1`, pinned, with four patches to the Orbital video driver.
Each fixes a fault that any SDL 1.2 program meets on Orbital. The patches
used to be in experiment [`tuxtype`](../tuxtype/README.md). They live here
so that other SDL 1.2 programs can use them without building Tux Typing.

| Patch | Fault without it |
|---|---|
| `orbital-fullscreen.patch` | The driver reported the display as 0x0, so a program that opens the full screen at the current size got "Invalid width or height" ([#920](https://github.com/redox-rpi/redox-rpi/issues/920)). SDL_FULLSCREEN now opens a window without border at the top left corner, as Orbital has no full screen mode. |
| `orbital-text-input.patch` | Orbital sends a key's character as a separate TextInput event, which the driver ignored: `keysym.unicode` was 0 for every key (Tux Typing counted every key as a mistake, Pi test 829). |
| `orbital-small-window.patch` | Orbital fits a resizable window into the screen, so the window can be smaller than asked for. The program then drew past the window's buffer: NetSurf's 800x600 window crashed on a 640x480 display (#1230, PR #1245). |
| `orbital-cursor.patch` | `ORBITAL_ShowWMCursor` had no return value, so SDL could draw a software pointer next to Orbital's ([#1228](https://github.com/redox-rpi/redox-rpi/issues/1228)). |

The recipe also keeps SDL's `loadso` (upstream builds with
`--disable-loadso`): Tux Paint loads its Magic tools with `SDL_LoadObject`.

**Use:** the experiment only replaces the recipe. It installs nothing, and
the experiments that build SDL 1.2 programs need it: `tuxtype`, `netsurf`,
and through `tuxtype` also `tuxpaint`. Give it before them, for example
`--pkg-only sdl1-orbital --pkg-only tuxtype --pkg-only netsurf`.
build-image.sh refuses a build that leaves it out.

Not covered: `orbital-apps` (Ri-li) still builds with upstream's SDL 1.2
unless this experiment is in the build too.

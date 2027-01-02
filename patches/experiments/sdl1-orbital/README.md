# Experiment: sdl1-orbital, SDL 1.2 with fixes to its Orbital video driver

For [#1230](https://github.com/redox-rpi/redox-rpi/issues/1230). Upstream's
`recipes/libs/sdl1`, pinned, with four patches to the Orbital video driver,
one to its timer thread and a joystick driver.
Each fixes a fault that any SDL 1.2 program meets on Redox. The patches
used to be in experiment [`tuxtype`](../tuxtype/README.md). They live here
so that other SDL 1.2 programs can use them without building Tux Typing.

| Patch | Fault without it |
|---|---|
| `orbital-fullscreen.patch` | The driver reported the display as 0x0, so a program that opens the full screen at the current size got "Invalid width or height" ([#920](https://github.com/redox-rpi/redox-rpi/issues/920)). SDL_FULLSCREEN now opens a window without border at the top left corner, as Orbital has no full screen mode. |
| `orbital-text-input.patch` | Orbital sends a key's character as a separate TextInput event, which the driver ignored: `keysym.unicode` was 0 for every key (Tux Typing counted every key as a mistake, Pi test 829). |
| `orbital-small-window.patch` | Orbital fits a resizable window into the screen, so the window can be smaller than asked for. The program then drew past the window's buffer: NetSurf's 800x600 window crashed on a 640x480 display (#1230, PR #1245). |
| `orbital-cursor.patch` | `ORBITAL_ShowWMCursor` had no return value, so SDL could draw a software pointer next to Orbital's ([#1228](https://github.com/redox-rpi/redox-rpi/issues/1228)). |
| `timer-thread-sleep.patch` | A program that starts SDL's timer subsystem got a thread that checked its timers every 1 ms for the program's whole life. The thread now sleeps until the next timer is due, at most 10 ms ([#1303](https://github.com/redox-rpi/redox-rpi/issues/1303)). |
| `orbital-joystick.patch` | SDL 1.2 had no joystick driver for Redox, so SDL 1.2 games (PrBoom, LTris) saw no gamepad ([#1417](https://github.com/redox-rpi/redox-rpi/issues/1417)). The driver, as SDL2's, has one joystick, "Redox OS Controller", with 6 axes and 15 buttons in SDL2's numbering; the Orbital event loop feeds it the controller events of usbhidd, dwc2d and btd (USB and Bluetooth pads). |

The recipe also keeps SDL's `loadso` (upstream builds with
`--disable-loadso`): Tux Paint loads its Magic tools with `SDL_LoadObject`.

**Use:** the experiment only replaces the recipe. It installs nothing, and
the experiments that build SDL 1.2 programs need it: `tuxtype`, `netsurf`,
and through `tuxtype` also `tuxpaint`. Give it before them, for example
`--pkg-only sdl1-orbital --pkg-only tuxtype --pkg-only netsurf`.
build-image.sh refuses a build that leaves it out.

`orbital-apps` has the same recipe (`recipes/libs/sdl1`, a copy that
`scripts/check-experiments.py` keeps equal, #1701), so an image with
`orbital-apps` has this SDL 1.2 too, in any order. Before, such an image
without this experiment kept upstream's SDL 1.2, and a Tux Paint or Tux
Typing installed from a package repository then failed there: pkg keeps
the installed `sdl1` (Tux Paint: "Invalid width or height").

# RFC 0008: A display-control interface for Redox (DDC/CI)

| | |
|---|---|
| Status | Draft |
| Created | 2026-12-04 |
| Related | [#913](https://github.com/redox-rpi/redox-rpi/issues/913) (DDC/CI and the `ddc` tool), [#917](https://github.com/redox-rpi/redox-rpi/issues/917) (monitor app), redox-rpi/vc4d#37 (`/scheme/ddc`), PR [#914](https://github.com/redox-rpi/redox-rpi/pull/914) (vc4d pin), [RFC 0005](0005-generic-extensions.md) (generic extensions) |
| Releases | after the decision; step 1 (vc4d#37) can land on its own |

## Summary

Monitors take commands over DDC/CI (VESA DDC/CI with the MCCS command set)
on the same I2C lines the EDID comes from. With them a program can set
brightness, contrast, volume, the input source and the power mode. #913
made this work on the Pi: vc4d offers `/scheme/ddc`, and the `ddc` tool
speaks MCCS through it. On the lab Pi 400 with an HP 27 monitor,
brightness, volume, input switching, standby and wake all work.

This RFC turns that scheme into a **standard interface** that any Redox
display driver can offer, so tools and apps do not depend on vc4d:

- One small scheme per driver, `ddc.<driver>`, with one file per connector.
- Raw DDC/CI transfers at I2C address 0x37 only. The driver does not write
  to any other address, so the EDID EEPROM stays protected.
- Access for root and one configurable group.
- The MCCS logic stays in user space, in a library that the `ddc` tool and
  the monitor app share.

## Motivation

- **Users:** a person can dim the screen at night, switch the monitor to
  another computer, or put it to standby from Redox, without the monitor's
  buttons. A kiosk or a desktop can do the same on a timer.
- **No such interface in Redox today:** Redox has no i2c-dev, and its
  display drivers (vesad, virtio-gpud, ihdgd for Intel) expose only
  framebuffers. On Linux, ddcutil reaches the monitor through `/dev/i2c-*`,
  which the DRM drivers create for each connector's DDC bus.
- **Not vc4d-only:** the Pi's `rpi-fbd` (firmware framebuffer, MIT) could
  offer the same interface. So could the Intel driver ihdgd (through GMBUS
  and DP AUX), and a USB daemon for monitors that use the USB HID monitor
  control class. Each of these would want the same scheme shape, so that
  one tool works with all of them.
- **No ddcutil port:** ddcutil needs GLib and the Linux `I2C_RDWR` ioctl.
  The MCCS subset people use is small: Get VCP, Set VCP, capabilities, and
  the waits between messages. That fits in a few hundred lines of Rust.

## Today (vc4d#37)

- **The scheme:** vc4d registers `/scheme/ddc`. Opening the scheme root
  needs uid 0.
  - Each `write` is one I2C write transaction to address 0x37 of 1–32
    bytes. The bytes are the ones after the address byte: source address
    0x51, length, payload and checksum.
  - Each `read` is one read transaction of 1–64 bytes.
  - If the monitor does not acknowledge, the call fails with `EIO`.
- **Bus sharing:** a mutex serialises these transfers with vc4d's own EDID
  reads.
- **Hardware:** it runs on the BCM283x (BSC2) and on the BCM2711 (HDMI0's
  I2C controller, with chained transfers for reads over 32 bytes). On the
  BCM2711 the bus belongs to the firmware until vc4d reads the EDID
  (`/etc/vc4d-edid-on`).
- **The tool:** `ddc` (vc4d `src/bin/ddc.rs`) offers `detect`, `get`, `set`
  and `caps`. It builds the MCCS messages with the host-tested `ddcci/`
  crate.
- **Gaps:**
  - `ls /scheme/ddc` fails: there is no directory listing.
  - There is one connector only.
  - Access is root only.
  - The tool and the crate are GPL, because they live in the vc4d
    repository. They hold no Linux-derived code.

## Proposal

### 1. Naming: `ddc.<driver>`, one file per connector

Redox scheme names are global, so two drivers cannot both register `ddc`.
The display drivers already use one name per driver (`display.vesa`,
`display.vc4`, `display.rpi`, `display.virtio-gpu`, `display.ihdg.<n>`). DDC/CI follows the same rule:

```
/scheme/ddc.vc4/hdmi0
/scheme/ddc.vc4/hdmi1          (Pi 4 and 400, when the second port is driven)
/scheme/ddc.rpi/hdmi0          (if rpi-fbd offers it)
/scheme/ddc.usb-monitor/0      (a USB HID monitor, later)
```

- Listing the scheme root (`getdents`) returns the connectors that have a
  DDC bus. That fixes `ls`.
- Connector names follow the driver's own names for its outputs, the same
  names as in its `display.*` scheme where it has them.
- Tools find all monitors by listing `/scheme/` for `ddc.*` and then each
  scheme root. The `ddc` tool gets `--display ddc.vc4/hdmi0` and uses the
  only connector when there is just one.

vc4d#37 today registers `ddc` with no connector path. The rename is cheap
before it is merged and widely used; see open question 1.

### 2. What a connector file does

| Call | Meaning |
|---|---|
| `write(buf)` | one I2C write transaction to 0x37, 1–32 bytes, starting with the source address byte |
| `read(buf)` | one I2C read transaction from 0x37 of `buf.len()` bytes, 1–64 |
| errors | `EIO`: no acknowledge, timeout; `EINVAL`: length out of range; `EBUSY`: the bus is busy with the driver's own work and the driver chose not to wait |
| `fstat` | a character device |

- **The driver does no MCCS:** no checksums, no waits, no retries. The
  library does those. This keeps every driver's part to the two transfers
  it already has for the EDID, with a different address.
- **Serialisation:** each driver keeps its own transfers (EDID reads, mode
  changes, HDCP if it ever comes) apart from DDC/CI ones, with a lock or by
  serving both from one thread.
- **Optional read-only file:** `edid` next to each connector file returns
  the raw EDID the driver read. It is useful for tools that want to name
  the monitor, and harmless, since it cannot write.

### 3. Allowed addresses

- **Only 0x37 (DDC/CI).** The driver builds the address byte itself.
  A client cannot reach 0x50 (EDID EEPROM, which some monitors leave
  writable), 0x30 (E-DDC segment pointer) or 0x3A (HDCP).
- **No opcode filter in the driver,** see open question 3. The MCCS
  standard lets a monitor take vendor-specific commands, and a few of them
  (factory reset VCP 0x04, saving settings 0x0C) change stored settings.
  None can damage a monitor in the way a bad EDID write can.

### 4. Access

- **Root always.**
- **One group** (for example `display`) that the driver reads from its
  config, so a desktop session that does not run as root can use the
  monitor app. The driver checks `CallerCtx::gid` at open.
- **No per-user policy** beyond that. The monitor is shared hardware like
  the screen and the speakers.

### 5. The library and the tools

- The `ddcci` crate (messages, checksums, reply parsing, VCP names) and the
  `ddc` tool move out of the vc4d repository into an MIT-licensed home,
  `tools/ddc/` in `redox-rpi`. They are our own code from the published
  standards, with nothing taken from Linux, and they work with any driver
  that offers this interface. vc4d keeps only its scheme, which stays
  GPL like the rest of vc4d.
- The crate gets a small `Monitor` type that opens a connector file and
  does the waits and retries, so the tool and the app share it.
- The **monitor app** (#917) builds on that type: sliders for brightness
  and volume, standby, and the input buttons the monitor lists in its
  capability string. Input codes are the monitor's own; the lab HP 27 uses
  15, 17 and 19 for DVI, HDMI and USB, which are not the MCCS values.

### 6. Other drivers

| Driver | How it could offer `ddc.*` | Effort |
|---|---|---|
| vc4d (Pi 3, 3B+, Zero 2 W, Pi 4, 400) | exists (vc4d#37); rename and connector path | XS |
| rpi-fbd (Pi, firmware framebuffer, MIT) | maps the BSC2 or BCM2711 HDMI I2C itself; new MIT code from the Broadcom manual, not vc4d's | S |
| ihdgd (Intel) | GMBUS for HDMI and DVI, DP AUX I2C-over-AUX for DisplayPort | M, inside that driver's work |
| virtio-gpud, vesad | no DDC bus; no scheme | — |
| USB monitor daemon | USB HID monitor control class (VESA): VCP codes as HID reports; offers the same file, with MCCS frames translated to reports | M, later |

### 7. Upstream

Once two drivers or two boards offer the interface, it is a candidate for
upstream Redox:

- the interface description, as a short spec in the driver docs;
- the MIT library and the `ddc` tool as a cookbook recipe;
- the scheme in upstream display drivers that have a DDC bus.

Proposing it upstream is the maintainer's decision (see RFC 0005: no
upstream posts from sessions).

## Not in this RFC

- No change to how the mode is chosen. EDID reading and mode setting stay
  in each driver (graphics topic, #876).
- No HDMI-CEC. CEC is a different bus, with its own controller on the Pi.
- No backlight control of built-in panels (DSI, eDP). Those go through the
  panel's PWM or the GPU, not DDC/CI. A later interface could share the
  app.
- No Linux-style generic I2C access (`i2c-dev`). That would be a separate
  RFC with its own safety questions.

## Open questions

1. **Rename before vc4d#37 merges?** Renaming to `ddc.vc4/hdmi0` now costs
   one small change to the scheme and the tool, plus a rerun of the Test 832
   steps. Merging as `/scheme/ddc` and renaming later means a second
   change to the tool and the docs.
   - Proposal: merge vc4d#37 as tested, and rename in step 2 together
     with the directory listing.
2. **The group's name and where it is configured:** a group in the image's
   user database plus a line in each driver's service file, or a central
   file such as `/etc/display-control`.
3. **An opcode filter:** should the driver pass only MCCS opcodes (Get
   VCP, Set VCP, capabilities, timing report, save settings) and refuse
   vendor-specific ones? For: smaller risk from a buggy or hostile client.
   Against: monitors with useful vendor commands; the group already limits
   who can write.
4. **Where the library lives:** in `tools/` in `redox-rpi`, or in its own
   repository that upstream could take as is.

## Steps

| Step | Content |
|---|---|
| 1 | vc4d#37 and PR #914 as tested in Tests 832 and 833: `/scheme/ddc`, the `ddc` tool |
| 2 | `ddc.vc4/hdmi0`, directory listing, optional `edid` file; `ddc --display`; Test 832 steps again |
| 3 | Group access in vc4d; the group in the image |
| 4 | Move `ddcci` and `ddc` to `tools/ddc/` (MIT), with the `Monitor` type; vc4d keeps the scheme |
| 5 | Monitor app (#917) on top of step 4 |
| 6 | Optional: `ddc.rpi` in rpi-fbd |
| 7 | Upstream proposal, if the maintainer wants it |

# Network configuration file

`/etc/net/config.toml` says how the network starts
([#622](https://github.com/redox-rpi/redox-rpi/issues/622)). It has one
section per interface.

```toml
[interface.eth0]
ipv4 = "dhcp"
ipv6 = "slaac"
```

## Keys

Per `[interface.<name>]` section:

| Key | Values | Now |
|---|---|---|
| `boards` | list of board names, e.g. `["raspi3bp"]` | used: the section applies only on these boards (see Board names); missing means every board |
| `ipv4` | `"dhcp"`, `"static"`, `"off"` (default `"off"`) | used |
| `ipv6` | `"slaac"`, `"off"` (default `"off"`) | used, on `eth0` only; any other value (`"static"` too, not there yet) gives one line and no IPv6 |
| `address` | `"192.168.1.20/24"` | with `ipv4 = "static"`: needed, address and prefix length |
| `router` | `"192.168.1.1"` | with `ipv4 = "static"`: optional, the default route |
| `dns` | `["192.168.1.1"]` | with `ipv4 = "static"`: optional; the first entry is the name server |
| `wifi` | `"on"`, `"off"` (default `"off"`) | Wi-Fi interfaces only, experiment `wifi` (#927): whether the Wi-Fi driver powers the chip and joins; off, it prints one line and leaves the chip without power. `net-setup` applies a change at once (#956) |
| `ssid` | `"<network name>"` | with `wifi = "on"`: the network to join; empty: the driver takes `/etc/net/wifi` or waits |
| `psk` | `"<passphrase>"` | with `wifi = "on"`: WPA2 passphrase, 8 to 63 characters; empty or missing: an open network. `net-setup wifi` (as root) offers the networks the driver sees and asks for the passphrase without showing it, and writes all three keys |

A file with `ssid` and `psk` is readable by root only (the experiment image ships it with mode 600). Any other key is an error: dhcpd prints one line and starts nothing from
the file, so a key from a newer image is not silently ignored.

## Editing on the Pi

With the experiment `wifi`, `net-setup` (as root, #928) shows the file and
what runs now, and edits it without touching comments or other sections:

```
net-setup                          # setup and state
net-setup dhcp eth0
net-setup static eth0 192.168.1.20/24 router 192.168.1.1 dns 192.168.1.1
net-setup off eth1
net-setup wifi                     # network from the scan list or typed, passphrase (not shown); Wi-Fi on
net-setup wifi off
net-setup wifi scan                # the networks the Wi-Fi driver sees
net-setup wifi from wifi.txt       # network and passphrase from a file (below)
net-setup apply                    # apply the file after an edit by hand
```

While Wi-Fi is on, the driver offers a scan list (`/scheme/wifi.wlan0`,
#942): `net-setup wifi` shows it numbered, strongest first, and takes a
number or a typed name; an open network from the list needs no
passphrase. With Wi-Fi off the chip has no power and there is no list:
enter `0` to switch Wi-Fi on and list the networks, or type the name
(#1267). `net-setup` also shows the driver's state (radio on and waiting,
or joined and the link).

`net-setup` shows the network name, which is not secret; Enter at the
name question keeps the current one. For that same network, Enter at the
passphrase question keeps the passphrase too (Test 915). The passphrase
is never shown.

## Wi-Fi from a file

For a Pi without a keyboard (#1337): put a plain text file `wifi.txt` on
the card's boot partition (`REDOXBOOT` on a computer) before the boot:

```
# Lines with # are ignored
ssid=Example network
psk=example passphrase
```

At boot, `49_wifi-file.service` (package `wifi`) runs
`net-setup wifi from-card` before the Wi-Fi driver starts: it takes the
settings into this file, switches Wi-Fi on, then overwrites `wifi.txt`
with zeros and deletes it. The console and the log get one line with the
length of name and passphrase, never the text.

- No `psk` line, or an empty one: an open network. The lengths are those
  of `net-setup wifi`: name 1 to 32 bytes, passphrase 8 to 63 characters.
- One pair of `"` around a value goes, so a value can start or end with a
  space. Key names in any case; `wifi.txt.txt` is taken too (Windows
  hides the ending).
- Windows line ends, a UTF-8 BOM and UTF-16 (Notepad's "Unicode") work. A
  file saved as RTF (TextEdit's default on a Mac) is refused with a line
  that says so; use Format → Make Plain Text.
- A file with an error stays, and so do the old settings; the line names
  the line number and the problem, nothing from the file. The boot goes
  on.
- macOS's `._wifi.txt` next to it is deleted too, never read.
- After a network boot the root is in RAM and would forget the settings,
  so the file stays on the card.
- A power cut while the file is erased leaves the file, or a file that
  starts with zeros (for a file of several blocks, perhaps with the rest of
  the text after them); the next boot finishes the job. A file that starts
  with a zero byte is never taken as settings. A cut while a long file is
  deleted may leave a few clusters used by no file (lost space, as `fsck`
  calls it). Overwriting is no strong
  protection on an SD card, which may keep the old block elsewhere.
- If the boot partition is open for writing elsewhere (`fatfsd` started
  by hand), the settings are taken and the file stays, with a line.

`net-setup wifi from <file>` does the same with any file, for example on a
USB stick (`net-setup wifi from /scheme/usb0/wifi.txt`), applies it at once
like `net-setup wifi`, and leaves the file where it is.

## Scripts

`net-setup wifi hidden` is for scripts over the serial console, which is
often logged (#1311): no list of networks, both questions without echo,
and it prints only the length of both, never the name.
[`wifi-config.py`](../patches/experiments/wifi/wifi-config.py) uses it.
Until v0.10.0 this was a command of its own, which only wrote the file.

Switching Wi-Fi on (`net-setup wifi`, `net-setup wifi on`)
also sets `ipv4 = "dhcp"` on wlan0 when it has no IPv4 setting or has it
off, so the join gets an address (#952). A static address stays.

A change takes effect at once, without a reboot (#956). After writing
the file, `net-setup` asks dhcpd and the Wi-Fi driver to read it again
(`reload` on `/scheme/dhcpd` and `/scheme/wifi.wlan0`; reading the file
starts the reload, opening it alone does not, #1004), waits until the
change has taken effect (at most 15 s, 45 s when Wi-Fi comes on) and
prints the new state. It does that also when the file already says
what was asked, since the running setup may not follow it yet (after an
edit by hand, #994):

- Wi-Fi off: the driver leaves the network and powers the chip down;
  dhcpd drops the wlan0 lease when the link goes down.
- Wi-Fi on: the driver powers the chip up and joins; dhcpd asks for a
  lease once the link is up.
- A new network name or passphrase: the driver leaves the old network
  and joins the new one.
- `dhcp`, `static`, `off`: dhcpd drops the address and routes of that
  interface and starts the new setting, as at boot. Other interfaces go
  on.

The setting is in the file, so it also holds after a reboot. When a
service is not running (an image without the scheme), `net-setup` says
so and the change takes effect at the next boot.

## Board names

dhcpd reads the board from the devicetree when it starts (the root
`compatible`), so the same image works on every board. A `boards` entry
matches either a short name or any root `compatible` string:

| Short name | Board | devicetree |
|---|---|---|
| `raspi3bp` | Pi 3 Model B+ (also QEMU raspi3b with our scripts, which pass the 3B+ devicetree) | `raspberrypi,3-model-b-plus` |
| `raspi3b` | Pi 3 Model B | `raspberrypi,3-model-b` |
| `zero2w` | Pi Zero 2 W | `raspberrypi,model-zero-2-w` |
| `raspi4b` | Pi 4 Model B | `raspberrypi,4-model-b` |
| `pi400` | Pi 400 | `raspberrypi,400` |

A SoC name such as `brcm,bcm2711` (Pi 4 and Pi 400) also works.

## Interface names

netstack names the wired interfaces `eth0`, `eth1`, … in the order it finds
them, and Wi-Fi `wlan0`, …. `eth0` is the first wired adapter on every
board: the LAN7800 on the Pi 3B+, GENET on the Pi 4 and Pi 400, a USB
adapter on the Zero 2 W.

## What starts

- `ipv4 = "dhcp"`: dhcpd asks for an address on that interface once its
  link is up (#560): within 60 s, else one line and quiet retries every
  30 s; a cable plugged in again starts over.
- `ipv4 = "static"`: dhcpd sets `address` as soon as the interface
  appears (one line `DHCP: eth0 fixed address …`), link or not, and keeps
  it when the link goes down. `router` and `dns` are used like those of a
  DHCP lease: the first wired interface with a router gets the default
  route and the name server. A missing or malformed `address`, `router` or
  `dns` gives one line and nothing starts on that interface.
- `ipv6 = "slaac"` on `eth0`: dhcpd switches IPv6 on as soon as the
  interface appears (netcfg `ifaces/eth0/ipv6`, see below). netstack then
  takes the link-local address, sends a router solicitation and takes the
  addresses and default route from router advertisements (#27). On any
  other interface: one line, nothing starts.
- `ipv6 = "off"` or no `ipv6` key: no IPv6 on that interface, not even a
  link-local address.
- `ipv4 = "off"`, or no section for the interface: nothing.
- No file: dhcpd exits at once, without a line. A file that starts
  nothing: dhcpd stays, idle, so `net-setup` can start something later.

IPv6 can also be switched at run time: `cat /scheme/netcfg/ifaces/eth0/ipv6`
gives `slaac` or `off`; `echo off > /scheme/netcfg/ifaces/eth0/ipv6` drops
the IPv6 addresses and routes, `echo slaac > …` starts SLAAC again.

dhcpd reads the file when it starts and on `reload` (#956). On reload, a
file that does not parse leaves the setup in use (one line).
The `ipv6` key follows the file on reload too: an interface no longer set
to `slaac` gets `off` (its IPv6 addresses and routes go), a new one
starts SLAAC.

## Defaults

- Every image built from `config/raspi3bp-sdcard.toml` (the 3B+ card and
  network-boot images, the Zero 2 W image, the Pi 400 images): `eth0` with
  `ipv4 = "dhcp"` and `ipv6 = "slaac"`.
- The minimal console card (`scripts/console-image.sh --minimal`, the
  open-firmware release card): no file (it removes `etc/net`), so no
  network starts.

## Examples

A fixed address instead of DHCP:

```toml
[interface.eth0]
ipv4 = "static"
address = "192.168.1.20/24"
router = "192.168.1.1"
dns = ["192.168.1.1"]
```

No network on this image: remove the file, or set

```toml
[interface.eth0]
ipv4 = "off"
ipv6 = "off"
```

IPv4 only, no IPv6:

```toml
[interface.eth0]
ipv4 = "dhcp"
ipv6 = "off"
```

IPv6 only:

```toml
[interface.eth0]
ipv4 = "off"
ipv6 = "slaac"
```

## Upstream files

`/etc/net/ip`, `ip_subnet`, `ip_router` and `dns` stay as in upstream Redox:
netstack reads them once at start as defaults. `config.toml` does not
replace or rewrite them; a fixed address goes to netstack at run time
(netcfg), not into these files.

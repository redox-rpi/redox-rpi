# Wi-Fi over SDIO (experiment `wifi`)

Wi-Fi on the Pi 3B+ (CYW43455), the Pi Zero 2 W (CYW43436 family), the
Pi 3B (CYW43438) and, as a first step, the Pi 400 (CYW43456,
[#1199](https://github.com/redox-rpi/redox-rpi/issues/1199)); issues [#26](https://github.com/redox-rpi/redox-rpi/issues/26),
[#783](https://github.com/redox-rpi/redox-rpi/issues/783) and
[#1030](https://github.com/redox-rpi/redox-rpi/issues/1030). All boards wire
the chip to GPIO 34-39; ALT3 connects them to the Arasan controller, which
is free because the SD card runs on sdhost (default since base `0027`), on
the Pi 400 on EMMC2.

```bash
scripts/build-image.sh --experiment wifi            # Pi 3B+ and Pi 3B
scripts/build-image.sh --zero2w --experiment wifi   # Pi Zero 2 W
scripts/build-image.sh --experiment pi400 --experiment pi400-mem --experiment wifi   # Pi 400
```

Since #915 the code is in the default base patches `0187`-`0205` (they
were this experiment's `0110`-`0186`; the old number is in each patch's
history). Base builds neither the driver nor its service, so an image
without Wi-Fi has only the source of `bcm2835-sdiod`, plus the dhcpd
changes (`0198`, `0202`, `0204`) and `wifi_power` (`0187`). The driver,
its init service and the dependencies come in the package `wifi`
(`recipes/other/wifi/`, built from base's source with `same_as`):
`pkg install wifi` pulls in `wifi-firmware` and `net-setup`. This
experiment adds that package and the `wlan0` section of
`/etc/net/config.toml` to the image.

- base `0187`: `rpi-firmwared` gets `/scheme/rpi-firmware/wifi_power`, the
  3B+ chip's WL_REG_ON line on the firmware GPIO expander (pin 129).
- base `0188`: `bcm2835-sdiod` (installed to `/usr/lib/drivers` and started
  by `50_bcm2835-sdiod.service`, both from the package `wifi`). It refuses to run when GPIO 48-53 are ALT3
  (SD card on the Arasan), then:
  - switches WL_REG_ON off and on,
  - puts GPIO 34-39 on ALT3 with pull-ups on 35-39,
  - resets the Arasan at 400 kHz, CMD0, CMD5, CMD3, CMD7,
  - reads the CCCR and the CIS vendor/device (expect vendor `0x02d0`),
  - enables function 1, requests the ALP clock,
  - reads the ChipCommon chip ID at `0x18000000` with CMD52 (bytes) and
    CMD53 (4 bytes), then again with CMD53 at 25 MHz on 4 data lines.
- base `0189`: after the chip ID it lists the backplane cores from the
  enumeration ROM, holds the ARM, writes firmware and NVRAM, reads both
  back, starts the ARM, waits for the HT clock and function 2, and asks the
  firmware over the SDPCM/BCDC control channel for `ver` and
  `cur_etheraddr`.
- base `0190`: then it loads the regulatory data (CLM blob), brings the
  radio up, scans and lists the networks (channel and dBm; see `0116`).
  With `/etc/net/wifi`:

  ```
  ssid=<network name>
  psk=<passphrase, 8 to 63 characters; leave the line out for an open network>
  ```

  it joins that network, WPA2-PSK through the firmware's own supplicant,
  and waits for `link up` and `WPA2 keys in place`.
- base `0191`: after the join the driver stays and registers
  `network.wlan0`. netstack takes it as `wlan0`, and dhcpd gets a lease on
  it (the image's `/etc/net/config.toml` has `[interface.wlan0]`; the
  default route stays on `eth0` while the cable has a lease). Ethernet
  frames go out and come in on SDPCM channel 2. The driver polls the chip
  every 2 ms while idle (the interrupt is not wired up yet) and logs
  `N frames in, M out, …` once a minute when the counters changed.
  - The firmware supplicant gets the PMK as 64 hex digits, as from Linux'
    brcmfmac. The driver computes it from the passphrase with
    PBKDF2-HMAC-SHA1 (`psk.rs`, tested with the IEEE 802.11 annex J
    vectors).
  - `/etc/net/wifi` also takes `ssid_hex=` and `psk_hex=`.
- base `0192`: the Pi Zero 2 W.
  - The board comes from the devicetree. WL_REG_ON is GPIO 41; the chip's
    32.768 kHz sleep clock is GPCLK2 on GPIO 43, which the driver starts
    from the 19.2 MHz oscillator if the firmware did not.
  - The CYW43430/43436 run their firmware on an ARM Cortex-M3 with RAM in
    a SOCRAM core at backplane address 0, not on the 43455's Cortex-R4;
    the download and start follow brcmfmac (ISC).
  - Firmware, NVRAM and CLM by chip ID and revision, as Raspberry Pi OS
    links them for the Zero 2 W: chip `0xaa6c` and `0xa9a6` revision 2 or
    later take `brcmfmac43436-sdio.*`, `0xa9a6` revision 1 takes
    `brcmfmac43436s-sdio.*` (no CLM file; the firmware has its own data).
    `bcm2835-sdiod fw=<name>` loads other files, `bcm2835-sdiod standard`
    the 43455's standard firmware instead of the minimal one.
  - It asks the firmware for `sup_wpa` and prints whether the firmware has
    its own supplicant (the 43436S firmware's build tag says `idsup`; for
    the 43436 firmware only the chip can tell).
  - `wlan0` reports its link state: up after the join, then as the
    firmware's link events say, so netstack and dhcpd (#777) follow it.
- base `0193`: the log names no networks. The scan list shows the number
  of networks and each one's channel and dBm; the join prints `joining
  <ssid>`, `link up (<bssid>)` and `joined <ssid>`. `bcm2835-sdiod debug`
  (alone or with `standard` or `fw=<name>`) adds names, BSSIDs and
  security, for a run at home, never for a report.
- base `0194`: SDPCM superframes (glom channel 3) are split into their
  frames; SET_SSID success plus the WPA2 keys count as link up when the
  firmware sends no LINK event.
- base `0195`: without settings the boot driver keeps the radio up and
  waits for them instead of exiting (a copy started from a login shell is
  in another namespace, and netstack does not see it).
- base `0196`: data frames never wait for firmware credit; up to 64 queue
  and go out when credit comes.
- base `0197`: between polls the driver waits on an event queue (scheme
  requests or a 2 ms timer of the time scheme), not in `thread::sleep`.
- base `0198` and `0199`: Wi-Fi is switched in `/etc/net/config.toml`
  (#927), the network setup file (`docs/network-config.md`):

  ```toml
  [interface.wlan0]
  ipv4 = "dhcp"
  wifi = "on"              # default and image template: "off"
  ssid = "<network name>"
  psk = "<passphrase>"     # empty for an open network
  ```

  dhcpd accepts these keys (`0121`). The driver reads them when it starts
  (`0122`): with `wifi = "off"`, no `wlan0` section or no file it prints
  one line (`bcm2835-sdiod: Wi-Fi off (…)`) and exits before it touches
  the hardware. `boards` applies as in dhcpd. With Wi-Fi on and an empty
  `ssid` it takes `/etc/net/wifi` (`ssid=`, `psk=`, `ssid_hex=`,
  `psk_hex=`; written by `wifi-config.py` over devsh) or waits for either.
  The image's file has mode 600, since it can hold the passphrase.
- base `0200`: a join the access point does not take (no answer to the
  first AUTH, link down or deauth during the handshake, no link in 20 s)
  is tried again (#953): the driver disassociates, waits 5 s, doubling up
  to 60 s, and joins again, without end, logging each try as
  `join failed (…), try N; again in S s`. Setup errors still end it.
- base `0201`: the control scheme `wifi.wlan0` (#942), for root only:
  `status` (`state=waiting|joined`, `network=`, `link=up|down`) and
  `scan`, which scans when opened (about 3 s) and gives one line per
  network name, strongest first: signal in dBm, channel, security and
  the name, by tabs. The driver serves it while it waits for the
  settings and after the join, from the same event loop as
  `network.wlan0`; requests wait while it joins. `net-setup wifi`
  shows the list numbered; `net-setup wifi scan` prints it. The log
  still names no networks. The control path waits by yielding, not with
  thread::sleep, which does not return in the driver once it serves
  network.wlan0 (Test 831; Test 857 hung on a scan after the join).
- base `0202`: dhcpd's control scheme `dhcpd` (#956), for root only:
  reading `reload` makes dhcpd read `/etc/net/config.toml` again; an
  interface whose setting changed loses its address and routes and starts
  over with the new one (`DHCP: reload, new setting for eth0`). `status`
  gives the lines of `/tmp/dhcpd.status`. With a file dhcpd stays even
  when it starts nothing.
- base `0203`: Wi-Fi on and off without a reboot (#956). With Wi-Fi off
  the driver stays, the chip without power, and serves `wifi.wlan0`
  (`state=off`). `reload` there reads `[interface.wlan0]` again: off
  leaves the network and powers the chip down, on powers it up and
  joins, new settings leave the old network and join the new one. The
  states are `off`, `waiting`, `joining` (with `try` and the last
  `error`) and `joined`; join retries (#953) run in the driver's loop, so
  `status` answers while it tries again. `network.wlan0` stays registered
  after the first join, its link down while not joined. `net-setup`
  reloads dhcpd and the driver after every change and prints the new
  state.
- base `0204`: dhcpd sends Discover and Request again when no answer
  comes: after 1 s, then 2 s, then every 4 s, within the 5 s an exchange
  may take (#973). The first Discover after a Wi-Fi join is often lost;
  with one 5 s wait `net-setup wifi on` took 14 s instead of 7 s in 2 of 3
  runs (Test 879).
- base `0205`: a join that receives no frame at all in 30 s is left and
  done again, once per join (#954). In Test 850 a join after a first
  AUTH with status 2 logged `WPA2 keys in place`, but no DHCP answer
  came and the access point dropped the link a minute later. A working
  network sends at least the DHCP offer and some broadcasts in that time.
- base `0214`: both `reload` files start the reload on the first read
  of a handle, not on open, so a tool that opens the path only to check
  it starts nothing; one `cat` gives one reload (#1004).
- base `0242`: the Pi 400. Controller, pins and power line (`wifi_power`)
  as on the 3B+; the pull-ups are in the BCM2711's own registers. The chip
  has the CYW43455's ID `0x4345`, but revision 9: a CYW43456, which takes
  `brcmfmac43456-sdio.*`. This firmware has no supplicant (it refuses
  `sup_wpa`, Test 1078), and there is no second variant, so the driver does
  the WPA2 handshake itself (base `0325`, below).
  `/usr/lib/drivers/bcm2835-sdiod once` as root
  scans without any settings and prints what the firmware says about
  itself: its capability list and the answer to `sup_wpa`.
- base `0274`: the Pi 3B (#1030).
  - The board comes from the devicetree (`raspberrypi,3-model-b`). Its
    WL_REG_ON is pin 1 of the firmware GPIO expander, as on the 3B+, so
    `wifi_power` (rpi-firmwared) now also answers on board type 0x08. The
    driver starts the sleep clock on GPIO 43 if the firmware has not, as on
    the Zero 2 W.
  - Firmware by board, chip ID and revision: the 3B's CYW43438 reads as
    chip `0xa9a6` revision 1, like the Zero 2 W's CYW43436S. On the 3B it
    takes `brcmfmac43430-sdio.*` (the Cypress 43430 firmware, its CLM and
    the 43430 NVRAM), on the Zero 2 W still `brcmfmac43436s-sdio.*`.
  - A board file `<name>.<compatible>.<ext>` is taken first on every board,
    else the plain one.
- recipe `wifi-firmware` (`tools/wifi-firmware/`): downloads the firmware,
  CLM and NVRAM files and the Cypress and Broadcom licences from pinned
  commits of RPi-Distro/firmware-nonfree and linux-firmware, checks their
  SHA-256 and installs them to `/usr/lib/firmware/brcm/`. The files may be
  redistributed in binary form only, unchanged; they never go into this
  repository.
- `net-setup` (`tools/net-setup/`, #928): shows the setup file and what
  runs now, and edits it: `net-setup dhcp|off <iface>`, `net-setup static
  <iface> <a.b.c.d/len> [router <ip>] [dns <ip>]`, `net-setup wifi` (the
  current name shown, a new name typed visibly, the passphrase without
  echo, Wi-Fi on) and `net-setup wifi on|off`. Changes take effect at
  once. It shows the network name (#942), never the passphrase.
  `net-setup wifi hidden` is for scripts: it asks for both without echo and
  prints only their lengths (#1311).

It prints lines starting with `bcm2835-sdiod:` and ends with
`bcm2835-sdiod: OK` or `bcm2835-sdiod: FAILED` and the reason. Without the
firmware files it stops after the chip ID (still `OK`). With the
settings it prints `OK` after the join and keeps running. In QEMU
the Arasan has no card behind it, so the probe ends with a CMD5 timeout.

## Settings for the Pi tests

Network names and passphrases are never committed or printed. For the Pi
tests the settings stay in `~/.config/redox-rpi/wifi` on the build host
(mode 600, `ssid=` and `psk=` lines), which the user creates.
[`wifi-config.py`](wifi-config.py) writes them to a running Pi and prints
only byte counts:

- over devshd: `wifi-config.py <host> 2323 ~/.config/redox-rpi/wifi`
  writes `/etc/net/wifi`; Wi-Fi must be on (`net-setup wifi on`). With
  `--apply` it then runs `net-setup apply`, so the Pi joins without a
  reboot;
- over the serial console, with a root shell at its prompt:
  `wifi-config.py --serial <tty> <serial log> ~/.config/redox-rpi/wifi`.
  It runs `net-setup wifi hidden`, which writes `/etc/net/config.toml` with
  Wi-Fi on and applies it at once. Each value is sent only after its prompt
  appears in the serial log (the logger keeps reading the console; the
  script writes to the tty and reads the log). At the end it checks that
  neither value reached the log. Images before v0.11.0 need the script of
  their version.

Both end with `net-setup apply: applied`, `partly` (the Wi-Fi driver or
dhcpd is not running) or `failed`.

## On the Pi

Pi 3B+ (branch `wifi`/`wifi-sdio`, 2026-10-29 to 2026-11-04): chip ID
`0x4345` rev 6 over CMD52/CMD53 (Test 57), firmware 7.45.241 and 7.45.265
started with version and MAC (Test 60), CLM loaded, radio up and 10-15
networks scanned (Tests 77, 91). The join (Test 110) has not run yet.

Pi 3B+ with `0110`-`0120`: join, `wlan0` lease and gateway ping (Test
834). Pi Zero 2 W (CYW43436S): chip ID `0xa9a6` rev 1, firmware
7.45.96.s1, scan, settings over serial, join, `wlan0` lease and gateway
ping (Test 713).

Pi 3B: not run on a board yet (#1030).

- base `0325`: the WPA2 handshake in the driver, for firmware that answers
  -23 (unsupported) to `sup_wpa`, on any board (#1203). WPA2-PSK with CCMP
  only. The handshake is in the crate `wpa2-psk` (base `0244`), without I/O
  and with its own tests; `supplicant.rs` feeds it the access point's EAPOL
  frames and sets the keys in the firmware (`wsec_key`).
  - It needs random numbers that nobody can predict and takes them from
    `/scheme/rand/seeded` (base `0246`). Without them it does not answer the
    access point, so the join fails and is tried again.
  - It stays in charge after the join: the access point renews its keys from
    time to time. When the association is lost, the driver joins again.
  - The log has `WPA2 pairwise key set` and `WPA2 group key N set`, never a
    key. Keys are wiped from memory after use; the passphrase stays in memory
    while Wi-Fi is on, and in the settings file.

Not yet: rejoining after the link drops on firmware with its own supplicant,
the chip's interrupt, scanning from netstack or a settings tool.

# Redox on the Raspberry Pi 3 Model B: Ethernet and Wi-Fi test card

Thank you for testing! This card checks two new drivers on the **Pi 3 Model B** (not the 3B+):

- the built-in Ethernet (LAN9514), [redox-rpi#1002](https://github.com/redox-rpi/redox-rpi/pull/1002);
- the built-in Wi-Fi (CYW43438), [redox-rpi#1033](https://github.com/redox-rpi/redox-rpi/pull/1033).

The card contains no network names or passwords. You type your own Wi-Fi details on the Pi. They stay on the card and never show on the screen. Please don't include them in anything you send back.

## What you need

- A Raspberry Pi 3 Model B, its power supply, an SD card of 1 GB or more.
- An HDMI screen and a USB keyboard (US layout).
- An Ethernet cable to your router, and a 2.4 GHz WPA2 Wi-Fi network.
- A phone to take photos of the screen.

## Steps

1. **Write the card** with Raspberry Pi Imager ("Use custom") or balenaEtcher. The file is `redox-rpi-pi3b-test-v0.9.0-dev-46-gf367aec6+x83a9.img.xz`; check it against the `.sha256` file that comes with it.
2. **Boot with the cable plugged in.** Put in the card, plug in the Ethernet cable, screen and keyboard, then power on. After about half a minute you see `redox login:`. Log in as `root` with the password `password`.
3. **Ethernet.** Type these commands and take a photo after each:
   ```
   grep -a LAN9514 /var/log/boot.log
   cat /scheme/dhcpd/status
   ```
   The first should show a line `dwc2d: LAN9514 at address …`. The second should show `eth0: bound <address> via <router>`. Then ping your router (the address after `via`) and do a download:
   ```
   ping -c 10 <router>
   pkg install libvorbis
   ```
   Photo of the ping summary and of the end of the `pkg` output.
4. **Wi-Fi.** **Unplug the Ethernet cable**, then type:
   ```
   net-setup wifi
   ```
   Pick your network from the list (or type its name), then type the passphrase (it is not shown). Wait about 30 seconds, then:
   ```
   cat /scheme/wifi.wlan0/status
   cat /scheme/dhcpd/status
   ```
   The first should say `state=joined`, the second `wlan0: bound <address> via <router>`. If they don't after a minute, type `reboot`, log in again and repeat these two commands. Then:
   ```
   ping -c 10 <router>
   pkg install libiconv
   ```
   Photo of each.
5. **Wi-Fi log.** Type:
   ```
   grep -a -E "bcm2835-sdiod: (Pi|chip|loaded|firmware|joined|FAILED|OK)|wifi_power|GPCLK2|DHCP: wlan0" /var/log/boot.log
   ```
   Photo of the screen. If the text scrolls away, add `| head -20`, then repeat with `| tail -20`.
6. **Done.** Type `net-setup wifi off` if you don't want the Pi to keep using your Wi-Fi, then unplug the power.

## What to send back

- The photos from steps 3 to 5.
- Whether each part worked: Ethernet (address, ping, download) and Wi-Fi (joined, address, ping, download).
- Anything odd: a hang, a red error, a line with `panic`.
- If something fails and you can spare the card: the card itself, or an image of it, holds the full boot log in `/var/log/`. It also holds your Wi-Fi passphrase in `/etc/net/config.toml`. Say so when you send it, and we delete that file first, without reading it.

Please send the photos and notes to the person who gave you the card.

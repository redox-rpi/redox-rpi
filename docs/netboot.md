# Network boot

Boot Redox on a real Pi straight from the build server: the SD card only
holds the Pi firmware, U-Boot and a boot script. On every power-on U-Boot
fetches the current Redox image from the build server. Build, power-cycle,
watch the serial console; no SD card swapping.

This is a setup for **developers**. To just try Redox on a Pi, flash the SD
card image from the
[latest release](https://github.com/redox-rpi/redox-rpi/releases) instead.
There are no prebuilt network boot files: the SD card stores your server's
address, so you build them on your own server.

## What you need

- A **build server**: x86_64 Linux that can build Redox, see
  [build-host.md](build-host.md). It also serves the image over TFTP and
  HTTP, so it must be on the same LAN as the Pi and should have a fixed
  address (a DHCP reservation in the router).
- A **Raspberry Pi 3 Model B+** with Ethernet to that LAN and a DHCP server
  (your router).
- A microSD card of at least 1 GB.
- Optional, but recommended: a USB serial adapter on the Pi's UART
  ([hardware.md](hardware.md)). The bootloader's menu still waits for
  **Enter** there (see Limits).

In the commands below, `<server-ip>` is your build server's LAN address,
`/srv/tftp` the directory it serves.

The network boot image (`config/raspi3bp.toml`) also contains `devshd`, a
remote shell on port 2323 without encryption or extra password (it runs
`login`). Use it only on a LAN you trust; it is not in the release image.

```
Pi firmware → U-Boot ─┬─ DHCP (router) ───────────── IP address
                      ├─ TFTP (build server) ─────── netboot.scr
                      └─ HTTP (build server :8080) ─┬─ harddrive.img.gz → unzip in RAM → blkmap disk
                         (TFTP as fallback)         └─ bootloader-live.efi → copies RedoxFS into RAM → kernel
```

The flow is tested in QEMU's `virt` machine (virtio network, QEMU's built-in
TFTP server) up to `redox login:`. On the Pi, U-Boot reaches the network
through the USB Ethernet chip: LAN7800 on the Pi 3B+, RTL8152 on our Zero 2 W
HATs. Both drivers are in our U-Boot build.

## One-time setup on the build server

```sh
sudo apt-get install -y mtools tftpd-hpa
sudo install -d -o "$USER" /srv/tftp
```

`tftpd-hpa` serves `/srv/tftp` on UDP port 69. Give the server a fixed
address in the router (DHCP reservation), since the SD card stores it.
Set up the HTTP server as well (section "Transfer time" below); U-Boot
loads the image over HTTP on port 8080 and falls back to TFTP only if that
fails.

## After every build

```sh
scripts/build-image.sh
scripts/netboot.sh --server <server-ip> --tftp-dir /srv/tftp
```

Then power-cycle the Pi.

## The SD card

```sh
scripts/build-uboot.sh
scripts/make-sdcard.sh --tftp-dir /srv/tftp --keymap de
```

`--keymap de` writes `KEYMAP=de` into `cmdline.txt`, so the card starts
with the German layout; lab and other internal cards use it. Without it
the layout is US, as on release cards (#36). The layout's own place is
`/etc/keymap` in the image (`build-image.sh --keymap de`, #1089), but a lab
card boots whatever image is on TFTP, also ones built without it, so lab
cards keep `KEYMAP=` on the command line, which wins over the file.

Run this once, after the first `scripts/netboot.sh`: it takes `boot.scr`,
which holds `<server-ip>`, from the TFTP directory. Writes
`build/sdcard-netboot.img` (1 GiB, any card of that size or larger). Flash it
with Raspberry Pi Imager ("Use custom") or `dd`. If the server's address
changes, run `scripts/netboot.sh` with the new one and make a new card.

| Partition | Size | Content |
|---|---|---|
| 1, FAT32 | 63 MiB | Pi firmware (pinned release), [`config/config.txt`](../config/config.txt), our U-Boot, `boot.scr` |
| 2, RedoxFS | 960 MiB (`--data-size`) | Data that survives a reboot, mounted at **`/scheme/data`** |

`boot.scr` fetches `redox/netboot.scr` from the server, so changes to the boot
script also only need `scripts/netboot.sh`, not a new card.

### Boot menu

`netboot.scr` starts with a boot menu ([#243](https://github.com/redox-rpi/redox-rpi/issues/243),
[`config/bootmenu.cmd`](../config/bootmenu.cmd)), on HDMI and serial: arrow
keys and Enter on a USB keyboard or the serial console. After 3 seconds
without a key it boots the default.

| entry | network-boot card | card with Redox (`make-sdcard.sh --local`) |
|---|---|---|
| This SD card | – | default |
| Network: `redox/` | default | yes |
| Network: `stable/` | yes | yes |

The first network entry is the directory the script came from, the second
`stable/` (or `redox/` when the script came from `stable/`).
The menu waits 3 s on cards with Redox on them. On a network-only card it
is skipped (delay 0, #890): it has only network entries, and the wait slowed
every lab boot. `setenv redox_menu_delay 3; saveenv` in U-Boot brings it back
on that card; `scripts/netboot.sh --menu-delay <s>` sets the wait for all
cards (`0` skips the menu, `-1` waits for a key).
Cards with Redox on them get the menu as their `boot.scr` (`boot-local.scr`
from `netboot.sh`), so they no longer network-boot by accident. The menu needs
a U-Boot with `bootmenu` (since #243); an older one on a card boots the
default without showing it.

## A Pi in daily use: system on the card, kernel from the server

For a Pi that people use every day, and not for tests
([#1320](https://github.com/redox-rpi/redox-rpi/issues/1320)). The server
gives only the kernel and the initfs; the system, the programs and the home
directories are on the SD card. So the system is not limited to 256 MiB, it
does not take RAM, and files stay. Written for the Pi 400 (`--board pi4`),
which needs a card driver in the image (experiment `pi400`).

One image makes both sides, and they must come from the same one:

```sh
img=<harddrive.img>; v=<version>; m=<its manifest in build/manifests/>
tools/redoxfs-file/target/release/redoxfs-file $img uuid 7265646f-7872-7069-2d72-6f6f74000001
for d in daily daily/$v; do
    scripts/netboot.sh --server <server-ip> --board pi4 --dir $d --tftp-dir /srv/tftp \
        --retry --card-root --image $img --manifest $m
done
scripts/make-sdcard.sh --local $img --board pi4 --data-size 0 --dir daily \
    --tftp-dir /srv/tftp --boot-version $v --manifest $m --out build/daily.img
```

- **The same UUID on every card.** The initfs finds the root by it, so the
  kernel of a later version also finds cards that are in use already.
  Setting it changes the image's hash; `--manifest` names the manifest that
  belongs to it. Set it in a copy of the image.
- **A directory of its own** (`daily` here), which no test and no nightly
  build writes to. Below it is one directory for each version. `boot.scr`
  on the card comes from `daily/`, everything else from `daily/<version>/`.
- **The card** has two partitions: FAT32 (63 MiB) with the Pi firmware,
  U-Boot and `boot.scr`, and the root. The root grows to the end of the card
  at the first start, with one restart in between.
- **One card image for several Pis.** Each Pi has its own MAC address, so
  the router gives each its own IP address. They all have the same host
  name: leave out the experiment `mdns`, or change `/etc/hostname`.

### Without the server

When the cable is out, the server is off or the files are missing, the
screen says which of these it is, and the Pi starts the kernel and the initfs
on the card (`redox-bootloader.efi` on partition 1, and `usr/lib/boot` on the
root). It asks the server again at the next start. U-Boot waits about 16 s
for a server that is off.

A network-boot card without a system (`netboot.sh --retry` alone, without
`--boot-version`) has nothing to start. It shows the same message and tries
again every 10 seconds.

### Which version a card starts

`redox-boot.txt` on partition 1 names it, in one line: `redox_version=<version>`.
Keep a version's directory on the server as long as a card names it.

### Update and way back

Each version on the server has the packages of its build next to it
(`scripts/publish-pkg-repo.sh --image <its harddrive.img> --out
/srv/tftp/daily/<version>/pkg`), every installed package with the image's
hash. Kernel, initfs and system must change together:

1. Make the card's `pkg` take the new version's packages: the line in
   `/etc/pkg.d/40_redox-rpi` names `http://<server-ip>:8080/daily/<version>/pkg`.
2. `pkg --yes update`.
3. Name the new version on the card:
   `fatfsd /scheme/disk.mmc/0p0 boot &`, then
   `echo "redox_version=<version>" > /scheme/boot/redox-boot.txt`
   (experiment `redox-fatfs2`), then `reboot`.

The way back is the same with the older version: `pkg update` compares
hashes, not version numbers, so it installs the older packages too. A
package that the older set does not have comes from the next repository in
`/etc/pkg.d`, so give every version a complete set. If step 2 stops in
the middle, run it again: the card still starts its old kernel, which
belongs to the packages it had.

For a directory without versions, `netboot.sh --keep-previous` keeps the image
before as `<dir>.previous`, and `netboot.sh --back --dir <dir>` exchanges the
two.

## What the Pi loads

Three places decide it:

| Where | What it decides | Changed by |
|---|---|---|
| `boot.scr` on the SD card | server address and TFTP directory (`<dir>/netboot.scr`) | a new card (`make-sdcard.sh --dir`) |
| `<dir>/` on the server | the image (`harddrive.img.gz`), the bootloader, `netboot.scr` | `scripts/netboot.sh --dir <dir>` |
| U-Boot variables | `redox_dir`, `redox_server`, `redox_http`, the RAM addresses | `setenv` on the serial console before `netboot.scr` runs |

So the normal way to change what a Pi boots is to run `scripts/netboot.sh`
with another image: every card that names that directory boots it on the
next power cycle. Boards that need different images get different
directories: the Pi 3B+ uses `redox/`, the Zero 2 W `redox-zero2w/`. The
manifest of the image in a directory is `<dir>/manifest.toml`
([versioning.md](versioning.md)).

To boot another directory once, without a new card, stop U-Boot's countdown
on the serial console and run:

```
setenv redox_dir backup/; usb start; dhcp; setenv serverip <server-ip>
tftpboot ${scriptaddr} redox/netboot.scr; source ${scriptaddr}
```

## Pi Zero 2 W

The Zero has 512 MB RAM and no Ethernet of its own: U-Boot reaches the
network through the RTL8152 on the Ethernet/USB hub HAT. It gets its own
image, 128 MiB instead of 256, and its own directory:

```sh
scripts/build-image.sh --zero2w
scripts/netboot.sh --server <server-ip> --board zero2w --tftp-dir /srv/tftp
scripts/make-sdcard.sh --tftp-dir /srv/tftp --dir redox-zero2w --keymap de \
    --boot-size 32 --data-size 0 --out build/sdcard-netboot-zero2w.img
```

The card is 32 MiB, small enough for a 64 MB SD card, with no data
partition. The same card boots a Pi 3 as well, with the Zero's image.

Tested in QEMU's `virt` machine with `-m 512` and the Zero's RAM addresses
(`redox_img_addr`/`redox_gz_addr` 128 and 256 MiB above the start of RAM):
it boots to `redox login:`.

On a real Zero 2 W, U-Boot gets DHCP and loads `netboot.scr` over TFTP
through the HAT's RTL8152, but the HTTP transfer of the image fails with
`Rx: failed to receive: -5` from U-Boot's r8152 driver. So `--board zero2w`
loads everything over TFTP (`--tftp-only`, `redox_http none`): slower, about
a minute for the image.

TFTP with U-Boot's default 1468-byte blocks failed the same way on the
Zero, after a few dozen KiB of the image. The driver receives into a
2048-byte buffer (`RTL8152_AGG_BUF_SZ`), and the adapter packs frames that
arrive close together into one USB transfer; two full-size frames do not
fit. `--board zero2w` therefore also sets `tftpblocksize 512`
(`--tftp-blocksize`). With it, a real Zero 2 W loaded the whole image and
booted Redox to the login prompt (2026-10-27). It is slow: many minutes for
the 42 MB image, at times only a few KB/s, not timed exactly. A larger
receive buffer in U-Boot's driver would allow full blocks and HTTP again. The experiment
[`uboot-r8152`](../patches/experiments/uboot-r8152/) tries that ([#778](https://github.com/redox-rpi/redox-rpi/issues/778)).

The Redox system itself runs from RAM and starts fresh on every boot; keep
anything worth keeping in `/scheme/data`. It is a scheme path, not `/data`:
Redox does not follow symlinks into another scheme. Mounting a RedoxFS
partition by path and finding the data again after a reboot is tested in
QEMU; the netboot card's own layout only on real hardware.

### A Zero 2 W as a development system

A Zero 2 W with the Ethernet HAT can run as a development system that
keeps its files: the card holds only the boot files and a large data
partition, and the image comes from the server on every boot. A new image
on the server needs no new card, and the data partition is kept.

- **Directory:** a directory of its own, for example `homenode-zero2w/`,
  not the test Zero's `redox-zero2w/`, so a test that stages an image for
  another Zero does not replace it.
- **Card:** a network-boot card for that directory, with the data
  partition sized to the card. RedoxFS does not grow, so the size is
  chosen when the card is made: about 5 % below the card's nominal size,
  because cards of the same nominal size differ. For a 32 GB card:

  ```sh
  scripts/make-sdcard.sh --tftp-dir /srv/tftp --dir homenode-zero2w --keymap de \
      --boot-size 32 --data-size 28900 --out build/homenode-zero2w.img
  ```

  A card of another size needs its own card image.
- **Data:** Redox mounts the card's second partition at `/scheme/data`
  at every boot. With experiment `pkg-persist` in the image,
  `pkg-persist install <package>` installs onto the data partition and
  copies the package back into `/` after every boot, also after an image
  swap ([pkg-persist](../patches/experiments/pkg-persist/README.md)).
- **A newer image:** build it with `--zero2w` (128 MiB at most) and the
  experiments the system needs, for example `pkg-hold`, `pkg-repo` and
  `pkg-persist`, then put it into the directory:

  ```sh
  scripts/netboot.sh --server <server-ip> --board zero2w \
      --dir homenode-zero2w --tftp-dir /srv/tftp --image <harddrive.img>
  ```

  The Zero boots it on the next power cycle; `<dir>/manifest.toml` names
  the build. To go back, run the same command with the older image.
- **Tests** on such a Zero stage into its directory and put the
  development image back afterwards. They never write or format the
  card's data partition.

## Without SD card (firmware network boot)

The Pi 3B+ boot ROM can network-boot by itself when there is no SD card in
it: it fetches the Pi firmware over TFTP, the firmware loads U-Boot, and
U-Boot continues as above. Tested on our Pi 3B+ with the build server on
Wi-Fi ([test report](test-reports.md)): it boots to the login prompt
without card, and with the netboot card back in it boots from the card as
before.

```
Boot ROM ─ DHCP (router + dnsmasq proxy) ─ TFTP bootcode.bin
  → bootcode.bin ─ TFTP start.elf, config.txt, devicetree, u-boot.bin
  → U-Boot (u-boot-net) ─ TFTP redox/netboot.scr → as above
```

This only adds files to the TFTP root and does not change `redox/`: a Pi
with the netboot SD card in it keeps booting from the card, so it does not
get in the way of other tests.

```sh
scripts/build-uboot.sh rpi-net <server-ip>
scripts/netboot-firmware.sh --tftp-dir /srv/tftp
```

`rpi-net` is U-Boot with the steps of `boot.scr` built in as its boot
command, since without a card there is no `boot.scr`.

The boot ROM waits for a DHCP answer with "Raspberry Pi Boot" in it, which
a home router does not send. dnsmasq adds it as a **proxy DHCP server** next
to the router: it hands out no addresses and answers only PXE requests from
Pi network adapters. U-Boot and Redox send no PXE requests and are not
affected. What it needs (dnsmasq, for example): proxy mode for your network
(`dhcp-range=<network>,proxy`), the boot service
`pxe-service=0,"Raspberry Pi Boot"`, and TFTP pointing at the server
running `tftpd-hpa` on `/srv/tftp`.

To test: take the SD card out, power on, and watch
the logs of the proxy DHCP and TFTP services. The TFTP log shows which
files the Pi asks for. If it asks for `<serial>/start.elf`, the files can go
there instead with `--serial <serial>`, so each Pi gets its own.

Notes:

- Our Pi fetched everything from the TFTP root; it needed neither a
  `<serial>/` directory nor a card with only `bootcode.bin`. If a Pi's boot
  ROM gives up, such a card lets the newer network code from that file do
  the network boot.
- A card without `bootcode.bin` works like no card: the boot ROM skips it
  and boots from the network (tested, [test report](test-reports.md)). So a
  card for SD driver tests needs no boot files and may be rewritten freely;
  rename `bootcode.bin` on a normal card to try it.
- Without card there is no data partition: `/scheme/data` is missing
  (`RedoxFS: IO ERROR` at boot).
- Later (T15) `u-boot.bin` can be replaced by the Redox kernel and initfs.

## Testing the flow in QEMU

```sh
scripts/build-uboot.sh qemu
scripts/netboot.sh --server 10.0.2.2 --board qemu --tftp-dir build/tftp-qemu
qemu-system-aarch64 -M virt -cpu cortex-a53 -smp 4 -m 2048 \
    -bios build/u-boot-qemu/u-boot.bin \
    -netdev user,id=n0,tftp=build/tftp-qemu -device virtio-net-device,netdev=n0 \
    -serial mon:stdio -display none
```

Stop U-Boot's countdown with a key, then:

```
setenv autoload no; dhcp; setenv serverip 10.0.2.2
tftpboot ${scriptaddr} redox/netboot.scr; source ${scriptaddr}
```

## Transfer time

TFTP sends one small block and waits for the acknowledgement, so every
millisecond of network latency counts (the build server is on Wi-Fi). Two
measures make it fast:

- The 256 MiB image is mostly empty space: `scripts/netboot.sh` gzips it to
  about 42 MB and U-Boot unpacks it in RAM.
- The image and the bootloader come over **HTTP** with U-Boot's `wget`
  (lwIP network stack), TFTP is only the fallback. TCP does not wait for every
  block.

| Transfer of the image | Time |
|---|---|
| TFTP, uncompressed (Mac over Wi-Fi) | 8:47 min |
| TFTP, gzip (Mac over Wi-Fi) | 1:19 min |
| HTTP, gzip (Mac over Wi-Fi) | 3.6 s |
| HTTP, gzip (QEMU on the server) | 0.55 s |

The HTTP server serves `/srv/tftp` on port 8080. Any static file server
works if it meets the requirements in
[build-host.md](build-host.md#what-the-http-server-serves) (no
compression, no HTTPS redirect, `Content-Length`); for a quick test on
your own machine, `python3 -m http.server 8080 --directory /srv/tftp`.

### SD card images for download

SD card images to test, such as release candidates, go to
`/srv/tftp/sdcard/` on the build server, not to anyone's own computer,
always through `scripts/publish-sdcard.sh`
([ci.md](topics/ci.md#image-server)): it names the file, writes the
checksum, the card's `/.uuid` and `index.json`, and never overwrites. The
same HTTP server offers them at
`http://<server>:8080/sdcard/<name>.img.xz`, so SwiftFlash
(`swiftflash source add redox http://<server>:8080/sdcard/`, then
`sudo swiftflash redox:<family>`) or `curl` flashes them straight from
there. Release candidates are family `redox-rpi`, version
`v<version>-rc<N>`.

## Limits

- The bootloader's resolution menu still waits for **Enter** on the serial
  console.
- RAM: the unpacked image (256 MiB) sits at 256 MiB, the compressed one
  after it, and the bootloader copies the 253 MiB RedoxFS once more. That
  fits the Pi 3B+ (1 GB), but not the Zero 2 W (512 MB), which gets the
  128 MiB image (`--board zero2w`, see above). Transferring only the
  RedoxFS partition would save more.
- Image size: a network-boot image is at most **256 MiB** (128 MiB on the
  Zero 2 W). U-Boot unpacks it between `redox_img_addr` and `redox_gz_addr`.
  Raising `redox_gz_addr` lets a larger image unpack, but then the live
  bootloader's copy of the RedoxFS overwrites the image, its hash check
  fails and it stops with a setup panic; the Pi needs a power cycle (pi-tests
  Test 881, #979). So `scripts/build-image.sh` stops when a network-boot
  image (`minimal`, `--release-netboot`, `--zero2w`) is larger, and
  `scripts/netboot.sh` refuses to stage one. A config or experiment that
  raises `filesystem_size` above that does not network-boot.
- EFI partition: 1 MiB in the 256 MiB images (`efi_partition_size = 1`;
  the Pi 3B+ and the Pi 400, #1068). A network boot never reads it, so the
  rest goes to the RedoxFS. The Zero 2 W image keeps 8 MiB: the live copy
  of the RedoxFS takes RAM, which the Zero has least of.
- On the Zero 2 W, Redox has no network driver for the HAT's RTL8152 yet
  (experiment `rtl8152`, branch `rtl8152`): without it, only the serial
  console reaches the shell.

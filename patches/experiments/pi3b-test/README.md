# Experiment: pi3b-test, one command that tests a Pi 3 Model B

For testers of the Wi-Fi on the Pi 3 Model B
([#1030](https://github.com/redox-rpi/redox-rpi/issues/1030)) who have only a
screen and a keyboard. Adds [`tools/pi3b-test`](../../../tools/pi3b-test).
Test only: no release has it.

```bash
scripts/build-image.sh --release-netboot --experiment wifi --experiment bugreport \
    --experiment pi3b-test --no-test-experiments --log-server off
python3 -c 'print("redox-rpi Pi 3B test report\n(no test has run yet)".ljust(512 * 1024, "\n"), end="")' > /tmp/PI3BTEST.TXT
scripts/make-sdcard.sh --direct <harddrive.img> --card-root --boot-file /tmp/PI3BTEST.TXT --out <card.img>
```

On the Pi, as root: `net-setup wifi`, then `pi3b-test`.

## What it tests

Board and build, CPUs and memory, temperature and throttling, 32 MiB written
to the card and read back, USB devices, eth0 (link, address, ping, name
lookup), 300 program starts, the Wi-Fi chip and its firmware, the join, the
address of wlan0; then, with the Ethernet cable out, the router over Wi-Fi
(`wlan0-router`: does Wi-Fi carry packets), the internet behind it
(`wlan0-internet`: a ping or port 443 is enough; a router can keep a device
out, or want a start page accepted first), a download with a checksum and a
second join; last the panic and crash lines of the log. Every test has a time
limit and gives one PASS, FAIL or SKIP line.

It asks for the cable once. If the cable stays in for two minutes, it
switches eth0 off in `/etc/net/config.toml` and puts the file back later.

## The report

`PI3BTEST.TXT` on the FAT boot partition, so any computer can read it from
the card. Redox has no FAT driver: the file is made with its full size when
the image is built (`--boot-file`), and `pi3b-test` overwrites only the
sectors of its contents, after checking that the file is in one piece and
starts with its mark. No FAT table or directory entry changes. It is written
again after every test, so the results before a hang are there too. A copy is
in `/home/root/pi3b-test.txt`.

It has the results, the driver lines of `/var/log/boot.log` and the output of
[`bugreport`](../bugreport/README.md). Taken out before it is written: the
network name and the passphrase, MAC addresses, the board's serial number,
IPv6 addresses and public IPv4 addresses. Private IPv4 addresses stay.
Nothing is sent anywhere.

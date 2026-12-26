# Network

## State

- LAN7800 (Pi 3B+ onboard Ethernet) in `dwc2d`: DHCP, TCP from the LAN.
- RTL8152/RTL8153 USB Ethernet (base patch `0020`, since v0.2.0): the
  Zero 2 W gets its time over the HAT's RTL8152.
  `scripts/adapter-dhcp-log.py` reads a serial log with times
  (`~/bin/zero-serial`) and reports per boot the adapter and the seconds
  to the DHCP address (REQ-NET-2, #492).
- `devshd`: remote shell on port 2323, unencrypted, LAN only, never in
  release images.
- Several adapters (#81): netstack opens every `network.*` scheme, also
  later ones (`eth*`, `wlan*`); dhcpd leases each and keeps one default
  route, wired before Wi-Fi. `testnetd` is a fake adapter with a DHCP
  server for tests. dhcpd follows the link state (#764).
- `ifconfig` shows the real MAC address (netutils `0002`, #171, #444).
- Name lookups use the DHCP name server and domain, with timeouts (relibc
  `0018`, base `0088`, #290).
- netstack answers ping (base `0120`, #177), closes TCP with FIN (base
  `0089`, #184), frees accepted connections (base `0049`, #88), lists
  netcfg directories (base `0056`, #105). A kernel fix stops a page leak
  per open of a scheme root (kernel `0057`, #114).
- dwc2d no longer waits on inputd in its main loop (#344), the cause of
  the netstack stalls of #92 and #217. Experiment `netstack-watch` stays
  on in test images.
- IPv6 SLAAC and IPv4 multicast are experiments (#82); multicast and the
  LAN7800 multicast hash filter are default patches (#194, #216).
- A restarted driver can register its scheme name again (#128, #117).
- Long downloads: netstack does 7.4 MB/s; the hang of #119 came from card
  writes. A stale ARP entry stays in use while ARP asks again, and buffered
  data is read before `ENOTCONN` (#140, #141).

## Next

- [#622](https://github.com/redox-rpi/redox-rpi/issues/622) one network
  config file, `/etc/net/config.toml` ([network-config.md](../network-config.md)):
  it decides which interfaces get DHCP (base `0116`) and which get IPv6
  with `ipv6 = "slaac"` (base `0213`, #908); a fixed address comes later.
  The minimal card has no file and starts no network.
- [#45](https://github.com/redox-rpi/redox-rpi/issues/45) SSH server
  instead of devshd (experiment `sshd`): key logins, sessions as the user,
  host keys and `authorized_keys` on the data partition, controlling tty
  (#828), MaxStartups and ClientAliveInterval (#860). OpenSSH 10.6p1:
  PR [#873](https://github.com/redox-rpi/redox-rpi/pull/873) (#190),
  Test 785. Ctrl-C while a program starts:
  [#55](https://github.com/redox-rpi/redox-rpi/issues/55).
- [#860](https://github.com/redox-rpi/redox-rpi/issues/860) and
  [#859](https://github.com/redox-rpi/redox-rpi/issues/859) Zero 2 W hangs:
  the memory part is fixed by #863; the silent hang is the firmware's clock
  switch (rpi-open-firmware #139, fix #140).
- [#53](https://github.com/redox-rpi/redox-rpi/issues/53) adapters that
  come and go: dhcpd lease renewal at T1, a lease dropped at its end or on
  a NAK (base `0158`, PR
  [#874](https://github.com/redox-rpi/redox-rpi/pull/874), replaces #118;
  `scripts/test-dhcpd-renew.sh`), Test 785.
- Confirm the Zero 2 W's IP address and TCP (`timesync -n` worked).
- [#26](https://github.com/redox-rpi/redox-rpi/issues/26) Wi-Fi: experiment `wifi`
  (PR [#785](https://github.com/redox-rpi/redox-rpi/pull/785), #783) joins a
  WPA2-PSK network through the firmware supplicant on the Pi 3B+ (Test 834)
  and the Zero 2 W (Test 713); `bcm2835-sdiod` stays as `network.wlan0`,
  netstack takes it as `wlan0` and dhcpd leases it. The boot driver waits
  for `/etc/net/wifi`, or `/etc/net/config.toml`, written by
  `net-setup wifi` on the Pi or by `wifi-config.py` (devsh or serial) from `~/.config/redox-rpi/wifi` on the
  build server (made by the user, never committed). Next: the installable
  package `wifi`
  ([#915](https://github.com/redox-rpi/redox-rpi/issues/915)) and timesync
  retrying once wlan0 is up
  ([#919](https://github.com/redox-rpi/redox-rpi/issues/919)).
- [#37](https://github.com/redox-rpi/redox-rpi/issues/37) mDNS: the Pi
  answers as `redox-rpi.local` and announces `_devsh._tcp` and `_ssh._tcp`
  (PR #93 merged, Pi tests 96 and 123).

## Later

- [#26](https://github.com/redox-rpi/redox-rpi/issues/26) Wi-Fi on the Pi 3B+ and Zero 2 W (milestone v0.6.0); it would be the
  first Wi-Fi in Redox.
- [#27](https://github.com/redox-rpi/redox-rpi/issues/27) IPv6 in `netstack` (milestone v0.6.0); Matter runs over IPv6.
  Analysis (2026-10-28, our pinned `base` and `relibc`):
  - **netstack** does Ethernet and ARP itself (`link/ethernet.rs`) and
    runs smoltcp 0.13 only as an IP-level interface (`Medium::Ip`).
    Turning on `proto-ipv6` gives IPv6 sockets, ICMPv6 and MLD, but not
    neighbor discovery or SLAAC: smoltcp only does those on an Ethernet
    interface. So netstack needs its own neighbor discovery next to ARP,
    must accept IPv6 frames (EtherType 0x86DD) and multicast MAC addresses
    (33:33:…), and IPv6 in the router, route table, `netcfg` and the
    socket paths (`[addr]:port`). The code has about ten places that
    assume IPv4 only. Estimate: one to two weeks.
  - **SLAAC**: smoltcp parses router advertisements, but its SLAAC needs the
    Ethernet interface, so netstack has to send router solicitations and
    form the addresses itself (a few days). Alternative: one smoltcp
    Ethernet interface per device, which brings ARP, neighbor discovery and
    SLAAC from smoltcp, but rewrites netstack's link and router layers and
    moves far from upstream.
  - **DHCPv6**: not in smoltcp, and Redox's `dhcpd` is IPv4 only. Matter
    does not need it; the DNS server can come from the router advertisement
    (RDNSS option). A DHCPv6 client is about a week.
  - **relibc**: `AF_INET6` and `sockaddr_in6` exist and `inet_pton` handles
    IPv6, but `socket()` refuses everything except `AF_INET` and
    `AF_UNIX`, and the address conversions in `bind`, `connect`,
    `accept`, `sendto` and the like are IPv4 only (about a week). DNS asks
    for A records only and `gethostbyname2(AF_INET6)` is a TODO; AAAA
    lookups and IPv6 name servers are a few days.
  - **Multicast** (mDNS, also over IPv4): netstack drops all multicast
    frames today, there are no group joins through relibc
    (`IP_ADD_MEMBERSHIP`, `IPV6_JOIN_GROUP`), and the LAN7800 driver only
    lets its own and broadcast addresses through (the RTL815x driver
    accepts all multicast).
  - **Upstream**: no IPv6 work on netstack. relibc has had small IPv6
    changes in 2026 (`inet_pton`, symbols); its maintainers note that IPv6
    functions are of little use without IPv6 sockets. Changes here stay
    patches in our fork, since Redox takes no AI-generated contributions.
  - Order: multicast and IPv6 in netstack, then relibc sockets and AAAA,
    then SLAAC; all testable in QEMU (`-device usb-net` or virtio).
- SSH and Bluetooth ([wish list](../../ROADMAP.md#wish-list-help-wanted)).

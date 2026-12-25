# sysupdate

Stages the next release's system next to the running one (step 4 of the
system update, [docs/topics/system-update.md](../../docs/topics/system-update.md),
[#1515](https://github.com/redox-rpi/redox-rpi/issues/1515)).

```
sysupdate status                    running version, boot slots, staged system
sysupdate check <system.toml|URL>   a release's system version against the running one
sysupdate stage <system.toml|URL>   install it next to the running one, fill the free slot
```

Options: `--root DIR` (default `/`), `--boot DIR` (the FAT, default
`/scheme/boot`; `fatfsd --boot-device` is started when it is not served),
`--pkg PATH`.

## system.toml

A release publishes it (#1518):

```toml
version = "v0.12.0"                              # build ID, as in slots/<x>/system-version
repository = "flat https://…/releases/download/v0.12.0"   # optional /etc/pkg.d line
[packages]                                       # name = blake3 of the package
kernel = "…"
base = "…"
base-initfs = "…"
relibc = "…"
ion = "…"
pkg = "…"
libgcc = "…"
libstdcxx = "…"
rpi-boot-stub = "…"
```

All nine packages must be there. Without `repository`, the packages come
from the running system's `/etc/pkg.d`.

## What `stage` does

1. Reads the active slot from `config.txt` (`os_prefix=slots/<x>/`). The
   other slot is the free one. If `tryboot.txt` exists, a try boot is
   pending: stage stops.
2. Installs the system set into `/var/lib/sysupdate/next/` with
   `pkg --root` (patches/pkgutils 0006), with the same repositories,
   signatures and dependencies as a normal install. `next/` is a pkg root
   of its own: `next/etc/pkg/packages.toml` and `next/var/lib/packages/`
   tell sysswap ([#1516](https://github.com/redox-rpi/redox-rpi/issues/1516))
   which files belong to the set.
3. Checks every package's blake3 in `next/etc/pkg/packages.toml` against
   system.toml. A repository that serves other packages stops the stage
   and `next/` is removed.
4. Fills the free slot: `system-version` is removed first, then
   `kernel8.img` (from `next/usr/lib/boot/rpi/`), `initramfs` (from
   `next/usr/lib/boot/initfs`), the active slot's devicetrees and
   `overlays/`, and `cmdline.txt` with `BOOT_SLOT=<free>`. Every file is
   read back. `system-version` comes last, so a slot cut short by a power
   loss never claims a version.
5. Writes `tryboot.txt`: `config.txt` with the free slot. The firmware
   reads it only after `reboot --try` (#1519).
6. Writes `next/staged` with the version, last. sysswap takes `next/`
   only with this file.

Nothing in the running root outside `/var/lib/sysupdate`, and nothing in
the active slot or `config.txt` changes.

## Tests

- `cargo test`: system.toml, packages.toml, the slot choice, `tryboot.txt`
  and `cmdline.txt`.
- `./test-host.sh`: `stage` on directories with a stand-in pkg. The
  running root and slot a must stay byte for byte, a pending try boot and
  a wrong relibc hash must stop it.

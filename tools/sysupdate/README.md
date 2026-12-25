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

A release publishes it next to its `repo.toml`, written by
`scripts/publish-pkg-repo.sh --system <version> [--system-repository <line>]`
from the hashes in that `repo.toml`, and checked by
`scripts/check-pkg-repo.py` (#1518). Like `repo.toml` it is not signed:
the packages it names are, and stage checks each one's hash.

```toml
version = "v0.12.0"                              # build ID, as in slots/<x>/system-version
repository = "flat https://…/releases/download/v0.12.0"   # optional /etc/pkg.d line
[packages]                                       # name = blake3 of the package
kernel = "…"
base = "…"
relibc = "…"
ion = "…"
pkgutils = "…"
libgcc = "…"
libstdcxx = "…"
rpi-boot-stub = "…"
```

All eight packages must be there: the ones pkg protects, plus
`rpi-boot-stub`. pkg's list names upstream's `base-initfs` and `pkg`; in
our builds the initfs is part of `base` and pkg's package is `pkgutils`. Without `repository`, the packages come
from the running system's `/etc/pkg.d`.

## What `stage` does

1. Reads the active slot from `config.txt` (`os_prefix=slots/<x>/`). The
   other slot is the free one. It stops if `tryboot.txt` exists (a try boot
   is pending) or `/var/lib/sysupdate/journal` exists (a swap is not
   finished). An old `next/` is removed, also one that a fallback left.
2. Installs the system set into `/var/lib/sysupdate/next/root/` with
   `pkg --root` (patches/pkgutils 0006), with the same repositories,
   signatures and dependencies as a normal install.
3. Checks every package's blake3 in `next/root/etc/pkg/packages.toml`
   against system.toml. If the repository serves other packages, stage
   stops and removes `next/`.
   It also stops if pkg installed a package that system.toml does not
   name (a dependency outside the set). The set must be closed, or that
   package's files would stay in `next/root` without being swapped.
4. Writes `next/files` and `next/absent` (below), and removes the files
   that do not change from `next/root`.
5. Fills the free slot:
   - removes `system-version` first;
   - writes `kernel8.img` (from `next/root/usr/lib/boot/rpi/`), `initramfs`
     (from `next/root/usr/lib/boot/initfs`; from `/` when the new set does
     not change it) and the active slot's devicetrees and `overlays/`;
   - writes `cmdline.txt` with `BOOT_SLOT=<free>` and
     `SYSTEM_VERSION=<version>`;
   - reads every file back;
   - writes `system-version` last, so a slot cut short by a power loss
     never claims a version.
6. Writes `tryboot.txt`: `config.txt` with the free slot. The firmware
   reads it only after `reboot --try` (#1519).
7. Writes `next/system-version`, last.

Nothing in the running root outside `/var/lib/sysupdate`, and nothing in
the active slot or `config.txt` changes.

## The staged set: the contract with sysswap

sysswap ([#1516](https://github.com/redox-rpi/redox-rpi/issues/1516)) moves
the set in on the try boot. `/var/lib/sysupdate/` is on the root's file
system, so its moves are renames.

| Path | What |
|---|---|
| `next/root/` | the new set, a pkg root: `usr/…`, `etc/pkg/packages.toml`, `var/lib/packages/<name>.pkgar_head` |
| `next/files` | the paths that change, relative to `/`, one per line. A path changes when its entry (blake3 and mode) differs between the old set's `.pkgar_head` (`/var/lib/packages/<name>.pkgar_head`) and the new set's (in `next/root`), or when only one of them has it. The per-package lists `var/lib/packages/<name>.*` count by their bytes. Leaves out `var/lib/sysupdate/*` and `usr/lib/redox-rpi/system-version`. Paths that do not change (e.g. `dev/null`) are left out, and their copies are removed from `next/root` |
| `next/absent` | the paths in `files` that the new set does not have |
| `next/system.toml` | the staged system.toml (sysswap does not read it) |
| `next/system-version` | the version, written last: sysswap ignores a `next/` without it |
| `journal` | sysswap's, while a swap runs: stage refuses |
| `prev/` | sysswap's: stage leaves it alone |

The free slot's `cmdline.txt` carries `SYSTEM_VERSION=`, because the
initfs cannot read the FAT. `/usr/lib/redox-rpi/system-version` is written
by sysswap. sysupdate reads it as the running version, else the active
slot's `system-version`.

## Tests

- `cargo test`: system.toml, packages.toml, the slot choice, `tryboot.txt`
  and `cmdline.txt`, the `.pkgar_head` reader, `files` and `absent`.
- `./test-host.sh`: `stage` on directories with a stand-in pkg. The
  running root and slot a must stay byte for byte, a pending try boot and
  a wrong relibc hash, a dependency outside the set and an unfinished
  swap must stop it.

#!/usr/bin/env bash
# Host test of `sysupdate stage` (#1515): a running root and a FAT with
# slot a as directories, and a stand-in pkg that installs the system set
# into --root and records the hashes as pkg does. Checks that the free
# slot and tryboot.txt are written, the staged tree has the files, and
# nothing of the running root or slot a changed. Then a repository with
# the wrong relibc: stage must stop and leave no next/.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cargo build -q --manifest-path "$here/Cargo.toml"
bin="$here/target/debug/sysupdate"
t="$(mktemp -d)"; trap 'rm -rf "$t"' EXIT
H() { printf '%064d' "$1"; }
set_names="kernel base relibc ion pkgutils libgcc libstdcxx rpi-boot-stub"
# A pkgar-core 0.2 head with these paths: tools/sysupdate/src/lib.rs.
mkhead() { python3 -c '
import struct, sys
paths = sys.argv[2:]
h = bytearray(136); h[128:132] = struct.pack("<I", len(paths))
for p in paths:
    e = bytearray(308); e[52:52 + len(p)] = p.encode(); h += e
open(sys.argv[1], "wb").write(h)' "$@"; }
export -f mkhead

mkdir -p "$t/root/etc/pkg.d" "$t/root/usr/bin" "$t/root/tmp" "$t/boot/slots/a/overlays"
echo "flat https://example.org/v0.11.0" > "$t/root/etc/pkg.d/50_redox-rpi"
echo old-relibc > "$t/root/usr/bin/relibc-marker"
mkdir -p "$t/root/var/lib/packages" "$t/root/usr/lib/boot"
# The initfs does not change in this update: same entry in both heads, so it
# is not in files, leaves next/root, and slot b gets the running one.
echo same-initfs > "$t/root/usr/lib/boot/initfs"
for n in $set_names; do mkhead "$t/root/var/lib/packages/$n.pkgar_head" "usr/share/$n/common"; done
mkhead "$t/root/var/lib/packages/base.pkgar_head" usr/share/base/common usr/lib/boot/initfs
mkhead "$t/root/var/lib/packages/relibc.pkgar_head" usr/share/relibc/common usr/lib/old-only.so
mkhead "$t/root/var/lib/packages/nano.pkgar_head" usr/bin/nano
printf 'arm_64bit=1\nos_prefix=slots/a/\nenable_uart=1\n' > "$t/boot/config.txt"
echo old-kernel > "$t/boot/slots/a/kernel8.img"
echo old-initfs > "$t/boot/slots/a/initramfs"
echo "REDOXFS_UUID=1 quiet BOOT_SLOT=a" > "$t/boot/slots/a/cmdline.txt"
echo v0.11.0 > "$t/boot/slots/a/system-version"
echo dtb > "$t/boot/slots/a/bcm2710-rpi-3-b-plus.dtb"
echo ovl > "$t/boot/slots/a/overlays/disable-bt.dtbo"

# The stand-in pkg: --root DIR --yes install NAMES…; RELIBC_HASH overrides.
cat > "$t/pkg" <<'PKG'
#!/usr/bin/env bash
set -e
[ "$1" = --root ] && [ "$3" = --yes ] && [ "$4" = install ] || { echo "pkg: bad args $*" >&2; exit 1; }
r="$2"; shift 4
[ -f "$r/etc/pkg.d/10_sysupdate" ] || [ -f "$r/etc/pkg.d/50_redox-rpi" ] || { echo "pkg: no pkg.d" >&2; exit 1; }
case "$r" in */var/lib/sysupdate/next/root) ;; *) echo "pkg: --root $r is not next/root" >&2; exit 1 ;; esac
mkdir -p "$r/etc/pkg" "$r/usr/lib/boot/rpi" "$r/var/lib/packages"
echo new-kernel8 > "$r/usr/lib/boot/rpi/kernel8.img"
echo same-initfs > "$r/usr/lib/boot/initfs"
i=1; : > "$r/etc/pkg/packages.toml"
for n in "$@" ${EXTRA_DEP:-}; do
  h=$(printf '%064d' $i); [ "$n" = relibc ] && [ -n "${RELIBC_HASH:-}" ] && h=$RELIBC_HASH
  printf '[installed.%s]\nremote = "x"\nblake3 = "%s"\n\n' "$n" "$h" >> "$r/etc/pkg/packages.toml"
  if [ "$n" = base ]; then
    mkhead "$r/var/lib/packages/$n.pkgar_head" "usr/share/$n/common" "usr/share/$n/new" usr/lib/boot/initfs
  else
    mkhead "$r/var/lib/packages/$n.pkgar_head" "usr/share/$n/common" "usr/share/$n/new"
  fi
  i=$((i+1))
done
PKG
chmod +x "$t/pkg"
{ echo 'version = "v0.12.0"'; echo 'repository = "flat https://example.org/v0.12.0"'; echo '[packages]'
  i=1; for n in $(echo $set_names | tr ' ' '\n' | sort); do echo "$n = \"$(H $i)\""; i=$((i+1)); done; } > "$t/system.toml"

snap() { (cd "$t" && find root boot/config.txt boot/slots/a -type f -not -path 'root/var/lib/sysupdate/*' | sort | xargs sha256sum); }
before="$(snap)"
run() { "$bin" --root "$t/root" --boot "$t/boot" --pkg "$t/pkg" "$@"; }
run check "$t/system.toml" | grep -q "update: v0.11.0 -> v0.12.0"
run stage "$t/system.toml"
after="$(snap)"
[ "$before" = "$after" ] || { echo "FAIL: the running root or slot a changed"; diff <(echo "$before") <(echo "$after"); exit 1; }
b="$t/boot/slots/b"
[ "$(cat $b/kernel8.img)" = new-kernel8 ] && [ "$(cat $b/initramfs)" = same-initfs ]
[ "$(cat $b/system-version)" = v0.12.0 ]
grep -qx "REDOXFS_UUID=1 quiet BOOT_SLOT=b SYSTEM_VERSION=v0.12.0" $b/cmdline.txt
[ -f $b/bcm2710-rpi-3-b-plus.dtb ] && [ -f $b/overlays/disable-bt.dtbo ]
grep -qx "os_prefix=slots/b/" "$t/boot/tryboot.txt" && grep -qx "enable_uart=1" "$t/boot/tryboot.txt"
n="$t/root/var/lib/sysupdate/next"
[ "$(cat $n/system-version)" = v0.12.0 ] && cmp -s "$t/system.toml" $n/system.toml
grep -qx "flat https://example.org/v0.12.0" $n/root/etc/pkg.d/10_sysupdate
[ ! -e $n/root/usr/lib/boot/initfs ] && [ -f $n/root/usr/lib/boot/rpi/kernel8.img ] && [ ! -e $n/staged ]
! grep -q -e usr/lib/boot/initfs -e common $n/files
grep -qx usr/share/relibc/new $n/files && grep -qx usr/lib/old-only.so $n/files
grep -qx var/lib/packages/relibc.pkgar_head $n/files
! grep -q nano $n/files
[ "$(cat $n/absent)" = usr/lib/old-only.so ]
[ $(wc -l < $n/files) -eq $((8 * 2 + 1)) ]
run status | tee "$t/status"
grep -q "slot b: v0.12.0" "$t/status" && grep -q "staged: v0.12.0" "$t/status" && grep -q "try boot: slot b" "$t/status"
# A pending try boot blocks a second stage.
if run stage "$t/system.toml" 2>/dev/null; then echo "FAIL: staged over a pending try boot"; exit 1; fi
# Wrong relibc in the repository: no next/, a clear message.
rm "$t/boot/tryboot.txt"
if RELIBC_HASH=$(printf 'f%063d' 0) run stage "$t/system.toml" 2> "$t/err"; then echo "FAIL: wrong relibc accepted"; exit 1; fi
grep -q "relibc: f000" "$t/err" && [ ! -e "$n" ]
# A dependency outside the set: no next/, the package named.
if EXTRA_DEP=libfoo run stage "$t/system.toml" 2> "$t/err"; then echo "FAIL: open set accepted"; exit 1; fi
grep -q "needs libfoo" "$t/err" && [ ! -e "$n" ]
# An unfinished swap blocks staging.
mkdir -p "$t/root/var/lib/sysupdate"; touch "$t/root/var/lib/sysupdate/journal"
if run stage "$t/system.toml" 2> "$t/err"; then echo "FAIL: staged during a swap"; exit 1; fi
grep -q "journal" "$t/err"
echo "test-host: pass"

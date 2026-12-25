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
set_names="kernel base base-initfs relibc ion pkg libgcc libstdcxx rpi-boot-stub"

mkdir -p "$t/root/etc/pkg.d" "$t/root/usr/bin" "$t/root/tmp" "$t/boot/slots/a/overlays"
echo "flat https://example.org/v0.11.0" > "$t/root/etc/pkg.d/50_redox-rpi"
echo old-relibc > "$t/root/usr/bin/relibc-marker"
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
mkdir -p "$r/etc/pkg" "$r/usr/lib/boot/rpi"
echo new-kernel8 > "$r/usr/lib/boot/rpi/kernel8.img"
echo new-initfs > "$r/usr/lib/boot/initfs"
i=1; : > "$r/etc/pkg/packages.toml"
for n in "$@"; do
  h=$(printf '%064d' $i); [ "$n" = relibc ] && [ -n "${RELIBC_HASH:-}" ] && h=$RELIBC_HASH
  printf '[installed.%s]\nremote = "x"\nblake3 = "%s"\n\n' "$n" "$h" >> "$r/etc/pkg/packages.toml"
  i=$((i+1))
done
PKG
chmod +x "$t/pkg"
{ echo 'version = "v0.12.0"'; echo 'repository = "flat https://example.org/v0.12.0"'; echo '[packages]'
  i=1; for n in $(echo $set_names | tr ' ' '\n' | sort); do echo "$n = \"$(H $i)\""; i=$((i+1)); done; } > "$t/system.toml"

before="$( (cd "$t" && find root boot/config.txt boot/slots/a -type f | sort | xargs sha256sum) )"
run() { "$bin" --root "$t/root" --boot "$t/boot" --pkg "$t/pkg" "$@"; }
run check "$t/system.toml" | grep -q "update: v0.11.0 -> v0.12.0"
run stage "$t/system.toml"
after="$( (cd "$t" && find root boot/config.txt boot/slots/a -type f -not -path 'root/var/*' | sort | xargs sha256sum) )"
[ "$before" = "$after" ] || { echo "FAIL: the running root or slot a changed"; diff <(echo "$before") <(echo "$after"); exit 1; }
b="$t/boot/slots/b"
[ "$(cat $b/kernel8.img)" = new-kernel8 ] && [ "$(cat $b/initramfs)" = new-initfs ]
[ "$(cat $b/system-version)" = v0.12.0 ]
grep -qx "REDOXFS_UUID=1 quiet BOOT_SLOT=b" $b/cmdline.txt
[ -f $b/bcm2710-rpi-3-b-plus.dtb ] && [ -f $b/overlays/disable-bt.dtbo ]
grep -qx "os_prefix=slots/b/" "$t/boot/tryboot.txt" && grep -qx "enable_uart=1" "$t/boot/tryboot.txt"
n="$t/root/var/lib/sysupdate/next"
[ "$(cat $n/staged)" = v0.12.0 ] && cmp -s "$t/system.toml" $n/system.toml
grep -qx "flat https://example.org/v0.12.0" $n/etc/pkg.d/10_sysupdate
run status | tee "$t/status"
grep -q "slot b: v0.12.0" "$t/status" && grep -q "staged: v0.12.0" "$t/status" && grep -q "try boot: slot b" "$t/status"
# A pending try boot blocks a second stage.
if run stage "$t/system.toml" 2>/dev/null; then echo "FAIL: staged over a pending try boot"; exit 1; fi
# Wrong relibc in the repository: no next/, a clear message.
rm "$t/boot/tryboot.txt"
if RELIBC_HASH=$(printf 'f%063d' 0) run stage "$t/system.toml" 2> "$t/err"; then echo "FAIL: wrong relibc accepted"; exit 1; fi
grep -q "relibc: f000" "$t/err" && [ ! -e "$n" ]
echo "test-host: pass"

#!/usr/bin/env bash
# QEMU check for the patch releases in pkg-repo's line (#1295), on a release
# card (built with --release):
#
# 1. the card names its package release with the channel file, and holds the
#    key for github.com;
# 2. with a test repository in that line and no channel file yet, pkg warns
#    and installs the package of its own release;
# 3. the channel file then names the next patch release: `pkg update` alone
#    brings the newer package, with no change on the card;
# 4. without access to the channel file, pkg warns and works as before: an
#    update changes nothing, and a new install takes the card's own release.
#
# The test repository has one small package, channel-test, in two releases
# v0.11.0 and v0.11.1, signed with a key made for this run. Redox's own
# repository is taken away on the card, so that `pkg update` touches nothing
# else. The card is copied, the original stays as it is.
#
# Usage: qemu-channel-check.sh <card>
# Needs build/tools/bin/pkgar and pkgar-keys; the script installs them as
# scripts/publish-pkg-repo.sh does. CHANNEL_PORT (default 18179) serves the
# repository on 127.0.0.1, nothing may listen on the port after it. Prints
# PASS or FAIL per step; exit status 0 when every step passes.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
card="${1:?card image}"
port="${CHANNEL_PORT:-18179}"
tools="$ROOT/build/tools"
for tool in pkgar pkgar-keys; do
    [ -x "$tools/bin/$tool" ] ||
        cargo install -q --locked --root "$tools" "$tool" --version 0.2.4 --features cli || exit 2
done
work="$(mktemp -d)"
server="" helper=""
trap 'kill $server $helper 2>/dev/null; rm -rf "$work"' EXIT
www="$work/www"
mkdir -p "$www/channel" "$work/fw"

# The two package releases.
"$tools/bin/pkgar-keys" gen --plaintext --skey "$work/key.toml" --pkey "$work/key.pub.toml" || exit 2
for patch in 0 1; do
    dir="$www/download/v0.11.$patch"
    mkdir -p "$dir" "$work/stage/usr/share"
    echo "channel-test of v0.11.$patch" > "$work/stage/usr/share/channel-test"
    "$tools/bin/pkgar" create --pkey "$work/key.pub.toml" --skey "$work/key.toml" \
        --archive "$dir/channel-test.pkgar" "$work/stage" || exit 2
    # blake3 of the entries: bytes 96 to 127 of the header
    hash="$(od -An -tx1 -j96 -N32 "$dir/channel-test.pkgar" | tr -d ' \n')"
    cat > "$dir/channel-test.toml" <<EOF
name = "channel-test"
version = "0.11.$patch"
target = "aarch64-unknown-redox"
blake3 = "$hash"
source_identifier = ""
commit_identifier = ""
time_identifier = "2027-01-0$((patch + 1))T00:00:00Z"
storage_size = 32
network_size = $(stat -c %s "$dir/channel-test.pkgar")
depends = []
EOF
    printf '[packages]\nchannel-test = "%s"\n' "$hash" > "$dir/repo.toml"
    cp "$work/key.pub.toml" "$dir/id_ed25519.pub.toml"
done

# Kernel, initramfs and cmdline.txt (the root's UUID) of this very card.
copy="$work/card.img"
cp "$card" "$copy" || exit 2
read -r fat_start fat_sectors < <(partx -g -o START,SECTORS -n 1 "$copy")
dd if="$copy" of="$work/fat" bs=512 skip="$fat_start" count="$fat_sectors" status=none
mcopy -s -n -i "$work/fat" ::/ "$work/fw/" > /dev/null || { echo "cannot read the boot partition of $card" >&2; exit 2; }

# The steps are an ion script the card fetches: as one long command line ion
# drops everything after a command that fails to start.
steps="$www/steps.ion"
url="http://10.0.2.2:$port"
closed="http://10.0.2.2:$((port + 1))"
pkg_step() {
    echo "pkg --yes $2 &> /tmp/p.txt; echo $1-STATUS \$?; cat /tmp/p.txt"
    echo "cat /usr/share/channel-test; echo $1-END"
}
{
    echo "echo CARD-STATUS; cat /etc/pkg.d/40_redox-rpi /etc/pkg/packages.toml; echo CARD-END"
    echo "mv /etc/pkg.d/50_redox /tmp/50_redox"
    echo "echo \"flat $url/download/v0.11.0 channel $url/channel/v0.11\" > /etc/pkg.d/40_redox-rpi"
    pkg_step OWN "install channel-test"
    echo "echo CHANNEL-NOW; sleep 15"
    pkg_step NEWER "update"
    echo "echo \"flat $url/download/v0.11.0 channel $closed/channel/v0.11\" > /etc/pkg.d/40_redox-rpi"
    pkg_step CLOSED "update"
    echo "pkg --yes remove channel-test"
    pkg_step AGAIN "install channel-test"
} > "$steps"

python3 -m http.server "$port" --bind 127.0.0.1 --directory "$www" > "$work/http.log" 2>&1 &
server=$!
log="$ROOT/images/qemu-test.log"
rm -f "$log"
# The patch release comes out while the card runs.
(
    until grep -aqs '^CHANNEL-NOW' "$log"; do sleep 1; done
    echo v0.11.1 > "$www/channel/v0.11"
) &
helper=$!

"$ROOT/scripts/qemu-raspi3b.sh" --direct "$work/fw" --image "$copy" --usb-net \
    --timeout "${QEMU_TIMEOUT:-1800}" --run "curl -s -o /tmp/steps.ion $url/steps.ion" \
    --run "ion /tmp/steps.ion" > "$work/qemu.out" 2>&1
status=$?

out="$(tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g')"
fail=0
check() { if [ "$2" = 0 ]; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
between() { sed -n "/^$1-STATUS/,/^$1-END\$/p" <<< "$out"; }
has() { between "$1" | grep -aqE -- "$2"; }
# Exit status 0, and the package of this release.
works() { has "$1" "^$1-STATUS 0\$" && has "$1" "^channel-test of $2\$"; }
check "QEMU run" $status
pkg_url='https://github\.com/redox-rpi/pkg/releases/download'
channel_url='https://raw\.githubusercontent\.com/redox-rpi/pkg/main/channel'
has CARD "^flat $pkg_url/(v[0-9]+\.[0-9]+)\.[0-9]+ channel $channel_url/\1\$"
check "the card's line names its package release and the channel file" $?
between CARD | grep -aA1 '^\[pubkeys\."github\.com"\]$' |
    grep -aqxF "$(grep '^pkey' "$ROOT/patches/experiments/pkg-repo/id_ed25519.pub.toml")"
check "the card holds the key for github.com" $?
works OWN v0.11.0 && has OWN "warning: .*/channel/v0\.11: .*404"
check "no channel file: a warning, and the card's own release" $?
works NEWER v0.11.1
check "pkg update alone brings the next patch release" $?
works CLOSED v0.11.1 && has CLOSED "warning: .*/channel/v0\.11: "
check "no access to the channel file: a warning, and the update changes nothing" $?
works AGAIN v0.11.0 && has AGAIN "warning: .*/channel/v0\.11: "
check "no access to the channel file: an install takes the card's own release" $?
echo "--- log"
grep -aE -- "-(STATUS|END)|^channel-test of|^pkg: |rror:|PANIC|UNHANDLED" <<< "$out" | tail -60
[ "$status" = 0 ] || tail -20 "$work/qemu.out"
cp "$log" "$ROOT/images/pkg-channel.log"
exit $fail

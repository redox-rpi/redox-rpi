#!/usr/bin/env bash
# Host test for scripts/build-id.sh: which options change the build ID, and
# that no build replaces the manifest of another image (#1191).
#
#   scripts/test-build-id.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
. "$ROOT/scripts/build-id.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fails=0

# check <text> <wanted> <got>
check() {
    if [ "$2" = "$3" ]; then echo "PASS $1"; else echo "FAIL $1: wanted '$2', got '$3'"; fails=$((fails + 1)); fi
}
differ() {
    if [ "$2" != "$3" ]; then echo "PASS $1"; else echo "FAIL $1: both '$2'"; fails=$((fails + 1)); fi
}

plain="$(build_options_part "" "" "")"
de="$(build_options_part de "" "")"
log="$(build_options_part "" 192.0.2.1 "")"
server="$(build_options_part "" "" 192.0.2.1)"
check "a plain build has no option part" "" "$plain"
check "the part is +o and four hex digits" ok "$([[ "$de" =~ ^\+o[0-9a-f]{4}$ ]] && echo ok)"
check "the same options give the same part" "$de" "$(build_options_part de "" "")"
differ "another keyboard layout" "$de" "$(build_options_part fr "" "")"
differ "a log server" "$plain" "$log"
differ "a build server" "$plain" "$server"
differ "a log server is not a build server" "$log" "$server"
differ "a layout and a log server" "$de" "$(build_options_part de 192.0.2.1 "")"
check "the log server's address does not count" "$log" "$(build_options_part "" 192.0.2.99:514 "")"
check "the build server's address does not count" "$server" "$(build_options_part "" "" 192.0.2.99)"

# put <hash> <name>: writes a manifest the way build-image.sh does.
put() {
    local file
    file="$(manifest_file "$TMP" "$2" "$1")"
    printf '[outputs]\n"harddrive.img" = "%s"\n' "$1" > "$file"
    basename "$file"
}
check "the first manifest has the plain name" netboot-v1.toml "$(put aaaa netboot-v1)"
check "the same image replaces its manifest" netboot-v1.toml "$(put aaaa netboot-v1)"
check "another image gets a free name" netboot-v1-2.toml "$(put bbbb netboot-v1)"
check "and the next one too" netboot-v1-3.toml "$(put cccc netboot-v1)"
check "the second image finds its own again" netboot-v1-2.toml "$(put bbbb netboot-v1)"
check "the first manifest is untouched" 1 "$(grep -c aaaa "$TMP/netboot-v1.toml")"
echo "build_id = \"v2\"" > "$TMP/netboot-v2.toml"
check "an unfinished manifest is replaced" netboot-v2.toml "$(put dddd netboot-v2)"

[ "$fails" = 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"

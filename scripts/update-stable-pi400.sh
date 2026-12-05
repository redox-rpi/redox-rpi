#!/usr/bin/env bash
# Nightly stable image for the lab Pi 400 (#939): build the stable image's
# commit with config/stable-image-pi400.conf, boot it twice on the Pi 400 and
# make it the Pi 400's stable image if both boots pass.
#
# scripts/update-stable.sh runs it after the 3B+ image passed, in the same
# clone and on the same commit; by hand:
#
#   scripts/update-stable-pi400.sh [--no-push]
#
#   --no-push   do not commit, push or open an issue; print what would be done
#
# The Pi 400 has no network under Redox yet (no GENET driver) and no power
# plug, so everything goes over its serial console: the log
# REDOX_PI400_SERIAL_LOG (default ~/redox-rpi/logs/serial-pi400.log, written
# by the host's serial logger, the only reader of the port) and printf to
# REDOX_PI400_SERIAL. If the Pi 400 hangs, only a person brings it back.
#
# Steps:
#   1. Skip if REDOX_PI400_SERIAL is not set, or a row in the test queue is
#      "on the Pi 400".
#   2. Build; the image goes to /srv/tftp/backup-pi400-<build ID>/
#      (harddrive.img.gz, manifest.toml).
#   3. Stage it in /srv/tftp/pi400/ (the files the Pi test agent stages; its
#      *.325 files stay), reboot over the serial console (U-Boot prompt after
#      a failed load: "boot", up to 3 times), and check two boots: login
#      prompt, root login, usbhidd in ps, no panic, UNHANDLED or RELIBC PANIC.
#   4. Pass: /srv/tftp/stable-pi400 points to the backup; the "Stable image,
#      Pi 400" block in lab.md and reports/stable-pi400-<date>.md in
#      redox-rpi/pi-tests.
#   5. Fail: stage the previous stable-pi400 image (or the files that were
#      staged before) again, reboot, and open or update the issue
#      "Nightly: main fails on the Pi 400".
#
# Never fails the caller: exit 0 on skip and pass, 1 on fail.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
. "$ROOT/scripts/lab-env.sh"
REPO=redox-rpi/redox-rpi
TESTS="${PI_TESTS_CLONE:-$HOME/pi-tests-stable}"
TFTP=/srv/tftp
STAGE="$TFTP/pi400"
STABLE_LINK="$TFTP/stable-pi400"
TOKEN_FILE="$HOME/.config/redox-rpi/github-token"
ISSUE_TITLE="Nightly: main fails on the Pi 400"
SERIAL_LOG="${REDOX_PI400_SERIAL_LOG:-$HOME/redox-rpi/logs/serial-pi400.log}"
# Seconds from "reboot" to the login prompt (U-Boot over TFTP, the image is
# about 80 MB).
BOOT_TIMEOUT=600

push=1
while [ $# -gt 0 ]; do
    case "$1" in
        --no-push) push=0; shift ;;
        *) echo "unknown argument: $1" >&2; exit 1 ;;
    esac
done

log() { echo "$(date -u +%H:%M:%S) pi400: $*"; }

git_push() {
    git -C "$1" -c credential.helper= \
        -c "credential.helper=!f() { echo username=x-access-token; printf 'password='; tr -d '[:space:]' < '$TOKEN_FILE'; echo; }; f" \
        push -q origin HEAD:main
}

github() {
    curl -fsS -H @<(printf 'Authorization: Bearer %s\n' "$(tr -d '[:space:]' < "$TOKEN_FILE")") \
        -H "Accept: application/vnd.github+json" "$@"
}

# 1. Is there a Pi 400, and is it free?
if [ -z "${REDOX_PI400_SERIAL:-}" ]; then
    log "REDOX_PI400_SERIAL not set in $lab_env_file, no Pi 400 image"
    exit 0
fi
SERIAL_DEV="$REDOX_PI400_SERIAL"
if [ ! -c "$SERIAL_DEV" ] || [ ! -r "$SERIAL_LOG" ]; then
    log "no serial console ($SERIAL_DEV) or no serial log ($SERIAL_LOG), no Pi 400 image"
    exit 0
fi
[ -d "$TESTS/.git" ] || git clone -q "https://github.com/redox-rpi/pi-tests" "$TESTS"
if ! queue="$(PI_TESTS_CLONE="$TESTS" scripts/pi-tests-queue.sh)"; then
    log "cannot read the test queue, not touching the Pi 400"
    exit 0
fi
if grep -q '^| .*\*\*on the Pi 400\*\*' <<< "$queue"; then
    log "a test is on the Pi 400 (queue.md), not touching it"
    exit 0
fi

# 2. Build.
mapfile -t options < <(grep -v '^#' config/stable-image-pi400.conf | tr -s ' \t' '\n' | grep -v '^$')
log "building with: ${options[*]}"
if ! scripts/build-image.sh "${options[@]}"; then
    log "the build failed, the Pi 400 keeps its image"
    exit 1
fi
manifest="$(readlink -f build/manifests/netboot-latest.toml)"
build_id="$(sed -n 's/^build_id = "\(.*\)"$/\1/p' "$manifest")"
backup="$TFTP/backup-pi400-$build_id"
mkdir -p "$backup"
gzip -c upstream/redox/build/aarch64/minimal/harddrive.img > "$backup/harddrive.img.gz"
cp "$manifest" "$backup/manifest.toml"
(cd "$backup" && sha256sum harddrive.img.gz manifest.toml > SHA256SUMS)
log "built $build_id, files in $backup"

# The files to go back to on a fail: the stable image, or what was staged.
if [ -d "$STABLE_LINK" ]; then
    previous="$(readlink -f "$STABLE_LINK")"
else
    previous="$(mktemp -d)"
    cp -p "$STAGE/harddrive.img.gz" "$STAGE/manifest.toml" "$previous/"
fi
previous_id="$(sed -n 's/^build_id = "\(.*\)"$/\1/p' "$previous/manifest.toml")"

# 3. Stage, boot twice, check.
stage() {
    cp "$1/harddrive.img.gz" "$STAGE/harddrive.img.gz.new"
    mv "$STAGE/harddrive.img.gz.new" "$STAGE/harddrive.img.gz"
    cp "$1/manifest.toml" "$STAGE/manifest.toml"
}

size() { stat -c %s "$SERIAL_LOG"; }

# The serial log after byte <start>, without colour codes and CR.
since() {
    tail -c +"$(($1 + 1))" "$SERIAL_LOG" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | tr -d '\r'
}

# One character every 0.15 s, then Enter: the console drops faster input.
serial_type() {
    local text=$1 i
    for ((i = 0; i < ${#text}; i++)); do
        printf '%s' "${text:i:1}" > "$SERIAL_DEV"
        sleep 0.15
    done
    printf '\r' > "$SERIAL_DEV"
}

# Wait until <pattern> appears after byte <start>; at most <timeout> s.
wait_serial() {
    local start=$1 pattern=$2 timeout=$3 t=0
    while [ "$t" -lt "$timeout" ]; do
        since "$start" | grep -aq "$pattern" && return 0
        sleep 1; t=$((t + 1))
    done
    return 1
}

# Log in as root if the login prompt waits; nothing happens in a shell.
serial_login() {
    local start
    start="$(size)"; serial_type ''
    wait_serial "$start" 'login: \|# *$' 15 || true
    if since "$start" | grep -aq 'login: '; then
        start="$(size)"; serial_type root
        wait_serial "$start" 'assword:' 20 || return 1
        start="$(size)"; serial_type password
        wait_serial "$start" '# *$' 30 || return 1
    fi
}

# Reboot from the console and wait for the login prompt; at a U-Boot prompt
# after a failed load, type "boot" (up to 3 times). Sets boot_start.
reboot_pi400() {
    local tries=0 t=0
    serial_login || true
    boot_start="$(size)"
    serial_type reboot
    while [ "$t" -lt "$BOOT_TIMEOUT" ]; do
        if since "$boot_start" | grep -aq 'redox login:'; then
            sleep 20   # drivers still log after the prompt
            return 0
        fi
        if since "$boot_start" | tail -c 200 | grep -aq 'U-Boot> *$'; then
            [ "$tries" -lt 3 ] || { log "U-Boot prompt again after 3 retries"; return 1; }
            tries=$((tries + 1)); log "U-Boot prompt, typing boot ($tries)"
            serial_type boot
        fi
        sleep 3; t=$((t + 3))
    done
    log "no login prompt after $BOOT_TIMEOUT s"
    return 1
}

# Checks of the boot that started at byte $boot_start; FAIL/PASS lines.
check_boot() {
    local n=$1 start text ok=1
    text="$(since "$boot_start")"
    if grep -aq "redox-rpi v.*$build_id" <<< "$text"; then
        echo "PASS boot $n banner: $(grep -a 'redox-rpi v' <<< "$text" | tail -1 | cut -c1-120)"
    else
        echo "FAIL boot $n banner: $build_id not in the banner"; ok=0
    fi
    if grep -aqE 'panicked at|UNHANDLED|Not an SVC induced|RELIBC PANIC' <<< "$text"; then
        echo "FAIL boot $n faults: $(grep -aE 'panicked at|UNHANDLED|Not an SVC induced|RELIBC PANIC' <<< "$text" | head -3 | cut -c1-160 | paste -sd ' ' -)"
        ok=0
    else
        echo "PASS boot $n faults: no panic, UNHANDLED or RELIBC PANIC"
    fi
    if ! serial_login; then
        echo "FAIL boot $n login: no root shell on the serial console"; return 1
    fi
    echo "PASS boot $n login"
    start="$(size)"; serial_type 'ps | grep usbhidd'
    sleep 5
    if since "$start" | grep -a usbhidd | grep -avq 'grep'; then
        echo "PASS boot $n usbhidd running"
    else
        echo "FAIL boot $n usbhidd not running"; ok=0
    fi
    [ "$ok" = 1 ]
}

output="$(mktemp)"
trap 'rm -f "$output"' EXIT
stage "$backup"
log "staged $build_id in $STAGE"
passed=0
if reboot_pi400; then
    check_boot 1 >> "$output" || true
    if reboot_pi400; then
        check_boot 2 >> "$output" || true
        serial_type exit
        grep -q '^FAIL ' "$output" || passed=1
    else
        echo "FAIL boot 2: no login prompt" >> "$output"
    fi
else
    echo "FAIL boot 1: no login prompt" >> "$output"
fi
sed 's/^/  /' "$output"

# 4. Pass.
if [ "$passed" = 1 ]; then
    ln -sfn "$(basename "$backup")" "$STABLE_LINK"
    log "$build_id is the Pi 400's stable image"
    date="$(date -u +%Y-%m-%d)"
    git -C "$TESTS" fetch -q origin
    git -C "$TESTS" checkout -q --detach origin/main
    python3 - "$build_id" "$date" "$TESTS/lab.md" <<'EOF'
import re, sys
build_id, date, path = sys.argv[1:]
text = open(path).read()
block = (f"<!-- stable-image-pi400: written by scripts/update-stable-pi400.sh -->\n"
         f"**Pi 400:** `{build_id}`, tested {date} over the serial console, two boots\n"
         f"([report](reports/stable-pi400-{date}.md)). The files are in\n"
         f"`/srv/tftp/backup-pi400-{build_id}/`, and `/srv/tftp/stable-pi400` points\n"
         f"to them. To restore: copy `harddrive.img.gz` and `manifest.toml` from\n"
         f"there into `/srv/tftp/pi400/`, then reboot the Pi 400.\n"
         f"<!-- /stable-image-pi400 -->")
pat = r"<!-- stable-image-pi400.*?<!-- /stable-image-pi400 -->"
if re.search(pat, text, flags=re.S):
    text = re.sub(pat, lambda m: block, text, flags=re.S)
else:
    end = "<!-- /stable-image -->"
    if end not in text:
        sys.exit(f"no stable-image block in {path}")
    text = text.replace(end, end + "\n\n" + block, 1)
open(path, "w").write(text)
EOF
    out="$TESTS/reports/stable-pi400-$date.md"
    {
        [ -s "$out" ] && echo
        echo "# Nightly Pi 400 stable image, $date"
        echo
        echo "\`$build_id\` (\`scripts/update-stable-pi400.sh\`, options \`${options[*]}\`), two boots over the serial console:"
        echo
        sed 's/^/- /' "$output"
    } >> "$out"
    git -C "$TESTS" add lab.md "reports/stable-pi400-$date.md"
    git -C "$TESTS" -c user.name="redox-rpi nightly" -c user.email="zehrer-xyz@users.noreply.github.com" \
        commit -q -m "Nightly: $build_id is the Pi 400's stable image"
    if [ "$push" = 1 ]; then
        if git_push "$TESTS" ||
            { git -C "$TESTS" fetch -q origin && git -C "$TESTS" rebase -q origin/main && git_push "$TESTS"; }; then
            log "pushed the report to redox-rpi/pi-tests"
        else
            log "could not push the report; commit kept in $TESTS"
        fi
    else
        log "--no-push: commit $(git -C "$TESTS" rev-parse --short HEAD) in $TESTS not pushed"
    fi
    exit 0
fi

# 5. Fail: back to the previous image, and tell people.
log "$build_id failed on the Pi 400, staging $previous_id again"
stage "$previous"
back="the Pi 400 is back on \`$previous_id\`"
reboot_pi400 || back="the Pi 400 did **not** come back to a login prompt on \`$previous_id\`; it has no power plug, so a person has to power-cycle it"
body="Build \`$build_id\` (options \`${options[*]}\`) failed on the lab Pi 400 on $(date -u +%Y-%m-%d) ($back).

\`\`\`text
$(grep -E '^(FAIL|PASS) ' "$output")
\`\`\`

Serial log: \`$SERIAL_LOG\` on the build host."
if [ "$push" = 0 ]; then
    log "--no-push: would open or update the issue \"$ISSUE_TITLE\":"
    echo "$body"
    exit 1
fi
number="$(github "https://api.github.com/repos/$REPO/issues?state=open&per_page=100" |
    python3 -c 'import json, sys; t = sys.argv[1]
print(next((str(i["number"]) for i in json.load(sys.stdin) if i["title"] == t and "pull_request" not in i), ""))' "$ISSUE_TITLE")" || true
if [ -n "$number" ]; then
    payload="$(python3 -c 'import json, sys; print(json.dumps({"body": sys.argv[1]}))' "$body")"
    github -X POST "https://api.github.com/repos/$REPO/issues/$number/comments" -d "$payload" > /dev/null &&
        log "commented on issue #$number" || true
else
    payload="$(python3 -c 'import json, sys; print(json.dumps({"title": sys.argv[1], "body": sys.argv[2], "labels": ["topic:ci", "needs:pi"]}))' "$ISSUE_TITLE" "$body")"
    github -X POST "https://api.github.com/repos/$REPO/issues" -d "$payload" > /dev/null &&
        log "opened an issue: $ISSUE_TITLE" || true
fi
exit 1

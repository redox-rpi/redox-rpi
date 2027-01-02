#!/usr/bin/env bash
# Nightly stable image for the lab Pi 400 (#939): build the stable image's
# commit with config/stable-image-pi400.conf, boot it in QEMU's raspi4b, then
# twice on the Pi 400, and make it the Pi 400's stable image if all pass.
#
# scripts/update-stable.sh runs it after the 3B+ image passed, in the same
# clone and on the same commit; by hand:
#
#   scripts/update-stable-pi400.sh [--no-push] [--no-pi]
#   scripts/update-stable-pi400.sh [--no-push] --promote <build ID> --row <N>
#
#   --no-push   do not commit, push or open an issue; print what would be done
#   --no-pi     build and check in QEMU only, keep the files in the backup
#               directory and leave the Pi 400 alone: for a run by hand whose
#               Pi boot is a row in the test queue (pi-tests queue.md)
#   --promote   make an earlier --no-pi build the Pi 400's stable image after
#               row <N> passed with it (steps 4 only)
#
# The Pi 400 has no power plug, and the checks need no network (GENET works
# since Test 1016, but the image is checked as the rows use it: over serial),
# so everything goes over its serial console: the log
# REDOX_PI400_SERIAL_LOG (default serial-pi400.log in REDOX_LAB_LOGS, written
# by the host's serial logger, the only reader of the port) and printf to
# REDOX_PI400_SERIAL. If the Pi 400 hangs, only a person brings it back.
#
# Steps:
#   1. Skip if REDOX_PI400_SERIAL is not set, or a row in the test queue has
#      the Pi 400 (Status "on the Pi 400" or "running on the lab Pi 400").
#   2. Build; the image goes to /srv/tftp/backup-pi400-<build ID>/
#      (harddrive.img.gz, manifest.toml). Boot it in QEMU's raspi4b
#      (scripts/qemu-raspi4b.sh: kernel, interrupts, SMP, serial console up to
#      the login, no PCIe or GENET there); a fail there leaves the Pi 400
#      alone and opens or updates the issue below.
#   3. Stage it in /srv/tftp/pi400/ (the files the Pi test agent stages; its
#      *.325 files stay), reboot over the serial console (U-Boot prompt after
#      a failed load: "boot", up to 3 times), and check two boots: login
#      prompt, root login, usbhidd in ps, /scheme/ddc answers (#1782), no
#      panic, UNHANDLED or RELIBC PANIC.
#   4. Pass: /srv/tftp/stable-pi400 points to the backup; the "Stable image,
#      Pi 400" block in lab.md and reports/stable-pi400-<date>.md in
#      redox-rpi/pi-tests.
#   5. Fail: stage the previous stable-pi400 image (or the files that were
#      staged before) again, reboot, and open or update the issue
#      "Nightly: main fails on the Pi 400".
#      Exception (#1363): when the only failing check is the banner and the
#      Pi booted a *different* redox-rpi build (a card in its slot netboots
#      its own path, e.g. a pending daily-use card), the staged image was
#      never tested here. That is treated as a skip, not a fail: restore the
#      previous image in the slot without rebooting and open no issue.
#
# Never fails the caller: exit 0 on skip and pass, 1 on fail.

set -euo pipefail

# True when the serial text on stdin shows a redox-rpi banner whose build is
# not <want>: the Pi 400 booted a different image than the one just staged,
# because a card in its slot netboots its own path (e.g. the pending
# daily-use card for a person test, #1363). That is not a failure of the
# staged build. A boot that never reached a banner (a real boot failure) is
# not "another image" and returns false.
booted_other_image() {
    local want=$1 text
    text="$(cat)"
    grep -aq 'redox-rpi v[0-9]' <<< "$text" || return 1
    ! grep -a 'redox-rpi v[0-9]' <<< "$text" | grep -qF "$want"
}

# Pure-logic self-test for booted_other_image (scripts/test-pi400-foreign-image.sh);
# runs before any setup so it needs no serial console, TFTP or network.
if [ "${1:-}" = "--selftest" ]; then
    set +e
    f=0
    assert_rc() { if [ "$1" = "$2" ]; then echo "PASS $3"; else echo "FAIL $3 (rc $1, want $2)"; f=1; fi; }
    ours="v0.11.0-dev-145-gbb010034+x576a+o6da5"
    printf 'redox-rpi v0.11.0-dev-152-gb99ffe84+x8eba+o1751 (pi400-sdcard, 2026-12-20T20:14:29Z)\n' |
        booted_other_image "$ours"; assert_rc "$?" 0 "a different redox-rpi banner is another image"
    printf 'redox-rpi %s (pi400, 2026-12-23T03:00:00Z)\n' "$ours" |
        booted_other_image "$ours"; assert_rc "$?" 1 "our own banner is not another image"
    printf 'U-Boot> \nboot noise, no banner reached\n' |
        booted_other_image "$ours"; assert_rc "$?" 1 "no banner (real boot failure) is not another image"
    [ "$f" = 0 ] && echo "ALL PASS" || echo "SOME FAIL"
    exit "$f"
fi

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
. "$ROOT/scripts/lab-env.sh"
REPO=redox-rpi/redox-rpi
TESTS="${PI_TESTS_CLONE:-$(lab_folder "$REDOX_NIGHTLY_DIR/pi-tests" "$HOME/pi-tests-stable")}"
TFTP=/srv/tftp
STAGE="$TFTP/pi400"
STABLE_LINK="$TFTP/stable-pi400"
TOKEN_FILE="$HOME/.config/redox-rpi/github-token"
ISSUE_TITLE="Nightly: main fails on the Pi 400"
SERIAL_LOG="${REDOX_PI400_SERIAL_LOG:-$REDOX_LAB_LOGS/serial-pi400.log}"
# Seconds from "reboot" to the login prompt (U-Boot over TFTP, the image is
# about 80 MB).
BOOT_TIMEOUT=600

push=1
pi=1
promote=
row=
while [ $# -gt 0 ]; do
    case "$1" in
        --no-push) push=0; shift ;;
        --no-pi) pi=0; shift ;;
        --promote) promote="$2"; shift 2 ;;
        --row) row="$2"; shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 1 ;;
    esac
done
if [ -n "$promote" ] && [ -z "$row" ]; then
    echo "--promote needs --row <N>, the pi-tests row that booted it" >&2; exit 1
fi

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

# Open the issue, or comment on it if it is open; with --no-push only print it.
report_fail() {
    local body=$1 number payload
    if [ "$push" = 0 ]; then
        log "--no-push: would open or update the issue \"$ISSUE_TITLE\":"
        echo "$body"
        return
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
}

# 4. Make <backup dir> the stable image; lab.md block and report from the
# file <output> (PASS/FAIL lines). Commits to pi-tests, pushes unless --no-push.
promote_image() {
    local backup=$1 output=$2 tested=$3 build_id date out
    build_id="$(sed -n 's/^build_id = "\(.*\)"$/\1/p' "$backup/manifest.toml")"
    ln -sfn "$(basename "$backup")" "$STABLE_LINK"
    log "$build_id is the Pi 400's stable image"
    date="$(date -u +%Y-%m-%d)"
    [ -d "$TESTS/.git" ] || git clone -q "https://github.com/redox-rpi/pi-tests" "$TESTS"
    git -C "$TESTS" fetch -q origin
    git -C "$TESTS" checkout -q --detach origin/main
    python3 - "$build_id" "$date" "$TESTS/lab.md" "$tested" <<'EOF'
import re, sys
build_id, date, path, tested = sys.argv[1:]
text = open(path).read()
block = (f"<!-- stable-image-pi400: written by scripts/update-stable-pi400.sh -->\n"
         f"**Pi 400:** `{build_id}`, tested {date} {tested}\n"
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
        echo "\`$build_id\` (\`scripts/update-stable-pi400.sh\`, options \`${options[*]}\`), $tested:"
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
        git -C "$TESTS" show --stat HEAD | cat
    fi
}

mapfile -t options < <(grep -v '^#' config/stable-image-pi400.conf | tr -s ' \t' '\n' | grep -v '^$')

# --promote: an earlier --no-pi build, after its pi-tests row passed.
if [ -n "$promote" ]; then
    backup="$TFTP/backup-pi400-$promote"
    [ -f "$backup/manifest.toml" ] && [ -f "$backup/harddrive.img.gz" ] ||
        { echo "no files in $backup (build with --no-pi first)" >&2; exit 1; }
    (cd "$backup" && sha256sum -c --quiet SHA256SUMS) || { echo "SHA256SUMS in $backup do not match" >&2; exit 1; }
    output="$(mktemp)"
    trap 'rm -f "$output"' EXIT
    [ -f "$backup/qemu.txt" ] && cat "$backup/qemu.txt" > "$output"
    echo "PASS Pi 400 boots: pi-tests Test $row (reports/$row.md)" >> "$output"
    promote_image "$backup" "$output" "in QEMU and on the Pi 400 by Test $row"
    exit 0
fi

# 1. Is there a Pi 400, and is it free?
if [ "$pi" = 0 ]; then
    log "--no-pi: build and QEMU only, the Pi 400 is not touched"
elif [ -z "${REDOX_PI400_SERIAL:-}" ]; then
    log "REDOX_PI400_SERIAL not set in $lab_env_file, no Pi 400 image"
    exit 0
else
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
    # The Status cell (the last one) of a row that has the Pi 400: rule 2's
    # "**on the Pi 400**", or "running on the lab Pi 400, started …".
    if awk -F'|' '/^\| *[0-9]/ {print $(NF-1)}' <<< "$queue" |
            grep -qiE '^ *(\*\*)?(running )?on the (lab )?Pi 400'; then
        log "a test is on the Pi 400 (queue.md), not touching it"
        exit 0
    fi
fi

# 2. Build.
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

# QEMU's raspi4b before the real Pi 400 (#939).
[ -f build/u-boot/u-boot.bin ] && [ -f build/u-boot/dtb/bcm2711-rpi-4-b.dtb ] || scripts/build-uboot.sh > /dev/null
# An absolute path: qemu-raspi4b.sh works in images/. Its own output, and the
# log only when this run wrote it, go into the issue on a fail.
qemu_out="$(mktemp)"
rm -f images/qemu-raspi4b.log
if scripts/qemu-raspi4b.sh --test --image "$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img" --timeout 600 \
        --expect "redox-rpi $(sed 's/[.+]/\\&/g' <<< "$build_id")" --expect "redox login:" > "$qemu_out" 2>&1; then
    echo "PASS QEMU raspi4b: banner with $build_id and the login prompt ($(grep -o 'pass after [0-9]*s' "$qemu_out"))" > "$backup/qemu.txt"
    log "QEMU raspi4b: pass"
else
    log "QEMU raspi4b: fail, the Pi 400 keeps its image"
    report_fail "Build \`$build_id\` (options \`${options[*]}\`) did not boot to the login prompt in QEMU's raspi4b on $(date -u +%Y-%m-%d); the lab Pi 400 was not touched.

\`\`\`text
$(cat "$qemu_out"; tail -n 15 images/qemu-raspi4b.log 2>/dev/null | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | tr -d '\r' | cut -c1-200)
\`\`\`"
    rm -f "$qemu_out"
    exit 1
fi
rm -f "$qemu_out"
if [ "$pi" = 0 ]; then
    log "--no-pi: boot it on the Pi 400 through a pi-tests row (files in $backup), then"
    log "  scripts/update-stable-pi400.sh --promote $build_id --row <N>"
    exit 0
fi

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
    if grep -a "redox-rpi " <<< "$text" | grep -aqF "$build_id"; then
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
    # As regression-set.py's ddc-scheme (#1648, #1782): a live server refuses
    # a path below /scheme/ddc before it touches the bus. With a monitor on
    # at power-on that server is vc4d, without one ddcd.
    start="$(size)"; serial_type 'cat /scheme/ddc/probe'
    sleep 5
    if since "$start" | grep -aq 'Permission denied'; then
        echo "PASS boot $n ddc: /scheme/ddc answers"
    else
        echo "FAIL boot $n ddc: nothing serves /scheme/ddc"; ok=0
    fi
    [ "$ok" = 1 ]
}

output="$(mktemp)"
trap 'rm -f "$output"' EXIT
stage "$backup"
log "staged $build_id in $STAGE"
passed=0
run_start="$(size)"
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

# The Pi 400 may boot a different image than the one just staged: a card in
# its slot netboots its own path (e.g. the pending daily-use card for a
# person test, #1363), so U-Boot loads pi400-home/<ver>/ instead of
# /srv/tftp/pi400, and only the banner check fails while login, faults and
# usbhidd pass on that other image. The staged build was never tested here,
# so this is not a failure of main: skip it, like the main nightly skips a
# busy Pi. Restore the slot to the previous stable image but do not reboot
# (the Pi is set up for another test; its card is not ours to touch) and do
# not open the fail issue. Only when every failing check is the banner and a
# different redox-rpi build actually booted.
if [ "$passed" = 0 ] &&
    grep -q '^FAIL ' "$output" &&
    ! grep -qE '^FAIL boot [0-9]+ (login|faults|usbhidd)|^FAIL boot [0-9]+:' "$output" &&
    since "$run_start" | booted_other_image "$build_id"; then
    other="$(since "$run_start" | grep -ao 'redox-rpi v[^ )]*' | tail -1)"
    log "the Pi 400 booted ${other:-another redox-rpi image}, not the staged $build_id: a card or another netboot path is in its slot (a pending person test, #1363). Skipping, not failing; restoring $previous_id in $STAGE, not rebooting."
    stage "$previous"
    exit 0
fi

# 4. Pass.
if [ "$passed" = 1 ]; then
    cat "$backup/qemu.txt" "$output" > "$output.all" && mv "$output.all" "$output"
    promote_image "$backup" "$output" "in QEMU and with two boots over the Pi 400's serial console"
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
report_fail "$body"
exit 1

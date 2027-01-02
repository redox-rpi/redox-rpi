#!/usr/bin/env bash
# Nightly stable image: build origin/main as the network-boot image, test it
# on the real Pi and make it the stable image if it passes
# (lab.md in redox-rpi/pi-tests, "Stable image").
#
# Runs on the build host from its own clone (~/redox/build/nightly/redox-rpi),
# started nightly by a timer on the build server (set up by the admins), or by hand:
#
#   scripts/update-stable.sh [--force] [--taken <N>] [--no-push] [--ref <ref>]
#                            [--queue-only] [--no-pi]
#
#   --force     build and test even if nothing that goes into the image
#               changed since the current stable image
#   --taken <N> for a run by hand: row N of the test queue is this run
#               and marked "on the Pi"; any other test on the Pi still stops
#               the script
#   --no-push   do not commit, push or open an issue; print what would be done
#   --ref       build this ref instead of origin/main (for testing the script)
#   --queue-only  only step 2: say whether the Pi 3B+ is free, then exit
#               (0 free, 3 taken), for testing the queue check
#   --no-pi     build and check in QEMU only: nothing is staged, the stable
#               image stays, no issue about the Pi is opened, exit 0 when the
#               build works. The script does the same by itself, and says why,
#               when the Pi's serial console is not there
#
# Steps:
#   1. Exit if patches/, config/, scripts/ and tools/ on origin/main are the
#      same as in the commit of the current stable image.
#   2. Exit if a row in the test queue (queue.md on main of
#      redox-rpi/pi-tests) has the lab Pi 3B+: marked **on the Pi**, as
#      scripts/pi-board-busy.py reads it (#1335). Rows on other boards do not
#      count, nor a mark older than $STALE_MARK_HOURS hours (logged as stale).
#   3. Build with the options in config/stable-image.conf.
#   4. Stage the image on TFTP, reset the Pi, wait for the login prompt on the
#      serial console and run the regression set's oom and end checks
#      (#676), then scripts/pi-test.py with the serial check (#674); both
#      must pass. Network records (#259,
#      scripts/network-record.py): the boot (seconds from the login prompt to
#      the first devsh login), then a 15-minute soak after pi-test.py, pass
#      or fail; they go into network.jsonl in redox-rpi/pi-tests with the
#      KPIs, on failed nights too.
#   5. Pass: back up the TFTP files to /srv/tftp/backup-<build ID>/, point
#      /srv/tftp/stable at it, publish its packages to the pkg repository
#      /srv/tftp/pkg (scripts/publish-pkg-repo.sh; a build with a test-only
#      experiment is built again with --no-test-experiments for the
#      packages), and in redox-rpi/pi-tests
#      update "Stable image" in lab.md, write the report to
#      reports/stable-<date>.md, commit and push to its main.
#   6. Fail: stage the previous stable image again, reset the Pi, and open or
#      update the issue "Nightly: main fails on the Pi".
#   After 5: scripts/update-stable-pi400.sh builds the same commit for the
#   lab Pi 400, boots it in QEMU's raspi4b, then twice over its serial
#   console, and makes it the
#   Pi 400's stable image (/srv/tftp/stable-pi400) if it passes (#939).
#   After 1 (nothing new) or 5: start redox-visit.service, the images in
#   config/visit-images.conf (scripts/build-visit-images.sh).
#   Every night (1, 5 and 6): scripts/clippy-redox.py --fetch (our base
#   drivers, report-only, #272), then scripts/quality-kpis.py at the checked-out
#   commit writes kpis.md and kpis.json into redox-rpi/pi-tests; on a pass
#   its --summary goes into the day's report too. Skipped while the script
#   does not exist; never fails this script.
#   Every night: scripts/check-patches.sh --report lists the experiments
#   that do not apply and are not parked (#672); experiments.md in
#   redox-rpi/pi-tests, and on a pass in the day's report too.
#   Every night: scripts/check-pkg-repo.py over the pi400-min package
#   repository (Game, Graphics and Apps publish into it) against the minimal
#   Pi 400 card image -- repo.toml whole, every package finds its libraries;
#   a broken repository opens or updates "Nightly: the pi400-min package
#   repository is broken". Report-only, never fails this script (#1418).
#   Every night, after the Redox part: the TinyCC VC4 track (#410), not
#   gating. scripts/tcc-track.sh builds the bootcode with GCC and TCC and
#   runs the resim tests; scripts/tcc-track-pi.py
#   compares both on the Pi when it exists and no row is on the Pi; the
#   record (scripts/tcc-track-record.py) goes into tcc.jsonl in
#   redox-rpi/pi-tests. Logs in tcc-track/<date>/ in REDOX_LAB_LOGS.
#
# GitHub access: a token in ~/.config/redox-rpi/github-token (mode 600) with
# write access to issues of redox-rpi/redox-rpi and to contents of
# redox-rpi/pi-tests. The pi-tests clone is $PI_TESTS_CLONE (default
# pi-tests in REDOX_NIGHTLY_DIR); the script clones it if it is missing.
# Folders and lab values: scripts/lab-env.sh, docs/build-host.md "Nightly".

set -euo pipefail

# A stalled upstream git server must not hang the run (#1079): git over
# HTTPS gives up after 120 s below 1000 bytes/s. Exported, so every git
# below (the cookbook's fetches too) gets it.
export GIT_HTTP_LOW_SPEED_LIMIT="${GIT_HTTP_LOW_SPEED_LIMIT:-1000}"
export GIT_HTTP_LOW_SPEED_TIME="${GIT_HTTP_LOW_SPEED_TIME:-120}"

ROOT="${UPDATE_STABLE_ROOT:-$(cd "$(dirname "$0")/.." && pwd)}"
# The script checks out origin/main in its own clone, which may change this
# file while bash reads it: run from a copy.
if [ -z "${UPDATE_STABLE_ROOT:-}" ]; then
    copy="$(mktemp)"
    cp "$0" "$copy"
    UPDATE_STABLE_ROOT="$ROOT" exec bash "$copy" "$@"
fi
trap 'rm -f "$0"' EXIT
REPO=redox-rpi/redox-rpi
TESTS_REPO=redox-rpi/pi-tests
TFTP="${REDOX_TFTP_DIR:-/srv/tftp}"
STABLE_LINK="$TFTP/stable"
# Build server and test Pi addresses: scripts/lab-env.sh (lab.env).
. "$ROOT/scripts/lab-env.sh"
TESTS="${PI_TESTS_CLONE:-$(lab_folder "$REDOX_NIGHTLY_DIR/pi-tests" "$HOME/pi-tests-stable")}"
TCC_WORK="$(lab_folder "$REDOX_NIGHTLY_DIR/tcc-track" "$HOME/rpi-project/tcc-vc4/tcc-track")"
SERVER="${REDOX_BUILD_SERVER:-}"
PI="${REDOX_PI:-}"
# The test Pi's serial console: REDOX_PI_SERIAL in lab.env, a by-path name,
# because ttyUSB numbers move between adapters across host restarts (the
# Zero's adapter became ttyUSB0 on 2026-11-19); no guessed default. Only
# printf writes to it: stty can hang on some adapters.
SERIAL_DEV="${REDOX_PI_SERIAL:-}"
SERIAL_LOG="$REDOX_LAB_LOGS/serial.log"
TOKEN_FILE="$HOME/.config/redox-rpi/github-token"
# Minutes of chaos in QEMU before the Pi test (#677); 0 leaves it out.
CHAOS_MINUTES="${CHAOS_MINUTES:-15}"
# Serial logs of the lab Pis, read for the panic KPI (#675).
SERIAL_LOGS="${SERIAL_LOGS:-$REDOX_LAB_LOGS}"
ISSUE_TITLE="Nightly: main fails on the Pi"
ISSUE_TITLE_PKG="Nightly: the pi400-min package repository is broken"
# The pi400-min pkg repository on the build host (Game, Graphics and Apps
# publish into it), checked every night by run_pkg_repo_check.
PKG_MIN_REPO="${REDOX_PI400_MIN_REPO:-$TFTP/pkg/pi400-min}"
# Seconds from the reset to "redox-rpi: network boot", and to the login prompt
# (U-Boot falls back to TFTP when HTTP fails, which takes about 15 minutes).
RESET_TIMEOUT=120
BOOT_TIMEOUT=1500
# Network soak after pi-test.py (#259): ping every 10 s, devsh login every
# minute.
SOAK_MINUTES=15
# A Pi 3B+ mark in the test queue older than this is a leftover: logged, it
# no longer stops the night (#1335). Long tests on the 3B+ run in the day.
STALE_MARK_HOURS="${STALE_MARK_HOURS:-12}"

args=("$@")
force=0
push=1
ref=origin/main
taken=""
queue_only=0
no_pi=""     # why this run leaves the Pi alone; empty: it does not
while [ $# -gt 0 ]; do
    case "$1" in
        --force) force=1; shift ;;
        --no-push) push=0; shift ;;
        --ref) ref="$2"; shift 2 ;;
        --taken) taken="$2"; shift 2 ;;
        --queue-only) queue_only=1; shift ;;
        --no-pi) no_pi="--no-pi"; shift ;;
        *) echo "unknown argument: $1" >&2; exit 1 ;;
    esac
done

log() { echo "$(date -u +%H:%M:%S) $*"; }

# Without the serial console there is no Pi test: that says nothing about
# main, so it is not a failure on the Pi.
if [ -n "$no_pi" ]; then
    :
elif [ -z "$PI" ] || [ -z "$SERIAL_DEV" ]; then
    no_pi="REDOX_PI or REDOX_PI_SERIAL is not set in $lab_env_file"
elif [ ! -c "$SERIAL_DEV" ]; then
    no_pi="no serial console at $SERIAL_DEV (REDOX_PI_SERIAL)"
elif [ ! -r "$SERIAL_LOG" ]; then
    no_pi="no serial log at $SERIAL_LOG"
else
    lab_need REDOX_BUILD_SERVER
fi

# pi3_busy [<ignore row>]: true while a row of the test queue has the lab Pi
# 3B+, printing those rows; notes on rows on other boards and on stale marks
# go to the log (#1335). Exit 2 of the helper (no queue) counts as taken.
pi3_busy() {
    local out notes rc=0
    [ -d "$TESTS/.git" ] || git clone -q "https://github.com/$TESTS_REPO" "$TESTS" || return 0
    git -C "$TESTS" fetch -q origin 2> /dev/null || true
    notes="$(mktemp)"
    out="$(python3 "$ROOT/scripts/pi-board-busy.py" --clone "$TESTS" --board 3b+ \
        --ignore "${1:-}" --stale-hours "$STALE_MARK_HOURS" 2> "$notes")" || rc=$?
    while read -r l; do log "queue: $l" >&2; done < "$notes"
    rm -f "$notes"
    if [ -n "$out" ]; then echo "$out"; fi
    [ "$rc" = 0 ] && return 1
    [ "$rc" = 2 ] && log "cannot read the test queue from $TESTS_REPO, counting the Pi as taken"
    return 0
}

# True when the file holds the signature of an upstream fetch that failed for a
# network reason (DNS, a refused or dropped connection, TLS, the low-speed
# abort above), as opposed to a real build error. A transient flake must not
# fail the night on the first try (#1335): on 2026-12-22 the night failed only
# because gitlab.redox-os.org did not resolve for a few minutes while the
# kernel source was fetched.
# "Unable to sync keys" is the cookbook without the package server's key: the
# try after a lost connection can still fail on it, the one after that works.
network_failure() {
    grep -qaiE \
        'could not resolve host|couldn.t resolve host|temporary failure in name resolution|unable to access .*\.git|could not connect to server|failed to connect to|connection (timed out|refused|reset)|connection was reset|gnutls_handshake|gnutls recv error|tls connect error|ssl_error|unexpected disconnect|the requested url returned error: 5|rpc failed|early eof|transfer closed|operation timed out|network is unreachable|unable to sync keys' \
        "$1"
}

# Start the visit images (scripts/build-visit-images.sh) in their own unit,
# which outlives this one; they build only on top of a stable image that
# passed. Never fails this script.
start_visit_images() {
    [ "$push" = 1 ] || { log "--no-push: not starting the visit images"; return 0; }
    if systemctl --user cat redox-visit.service > /dev/null 2>&1; then
        systemctl --user start --no-block redox-visit.service &&
            log "started redox-visit.service (status in $TFTP/visit/status.txt)" ||
            log "could not start redox-visit.service"
    else
        log "redox-visit.service not installed, no visit images"
    fi
    return 0
}

cd "$ROOT"
git fetch -q --tags --prune origin
git checkout -q --detach "$ref"
# The service copies this script from the clone before the fetch, so it may
# be yesterday's version: run the one just checked out instead, once.
if [ -z "${UPDATE_STABLE_REEXEC:-}" ] && ! cmp -s "$0" "$ROOT/scripts/update-stable.sh"; then
    log "scripts/update-stable.sh changed in $ref, running the new version"
    copy="$(mktemp)"
    cp "$ROOT/scripts/update-stable.sh" "$copy"
    rm -f "$0"
    UPDATE_STABLE_REEXEC=1 exec bash "$copy" "${args[@]}"
fi
if [ "$queue_only" = 1 ]; then
    if pi3_busy "$taken"; then log "the Pi 3B+ is taken (queue.md in $TESTS_REPO)"; exit 3; fi
    log "the Pi 3B+ is free"; exit 0
fi
head="$(git rev-parse HEAD)"
log "$ref is $(git describe --tags --match 'v[0-9]*') ($head)"

# The token never appears on a command line, in a URL or in .git/config:
# the credential helper and curl read it from the file.
# git_push <dir>: push HEAD of the clone in <dir> to its main.
git_push() {
    git -C "$1" -c credential.helper= \
        -c "credential.helper=!f() { echo username=x-access-token; printf 'password='; tr -d '[:space:]' < '$TOKEN_FILE'; echo; }; f" \
        push -q origin HEAD:main
}

github() {
    curl -fsS -H @<(printf 'Authorization: Bearer %s\n' "$(tr -d '[:space:]' < "$TOKEN_FILE")") \
        -H "Accept: application/vnd.github+json" "$@"
}

# clippy for our Redox drivers (#272, scripts/clippy-redox.py): report-only
# counts per crate in build/clippy-redox.json, which run_kpis passes to
# quality-kpis.py --clippy, and a table in build/clippy-redox/summary.md for
# the day's report. --fetch: base at this commit's config/upstream.lock with
# patches/base, so it matches HEAD whether or not tonight builds. Never
# fails the night.
run_clippy_redox() {
    rm -rf build/clippy-redox.json build/clippy-redox/summary.md
    [ -x scripts/clippy-redox.py ] || return 0
    if timeout 1800 scripts/clippy-redox.py --fetch > /dev/null 2> build/clippy-redox.log; then
        log "clippy-redox: $(head -n 1 build/clippy-redox/summary.md | sed 's/.*: //')"
    else
        log "clippy-redox.py failed: $(tail -n 1 build/clippy-redox.log)"
        rm -f build/clippy-redox.json
    fi
    return 0
}

# Quality KPIs (Quality's scripts/quality-kpis.py, PR #262; interface agreed
# 2026-11-10): reads GitHub and git only, writes $kpis_dir. Never fails.
kpis_dir=""
# Network records of this night (scripts/network-record.py, #259), appended
# to network.jsonl in pi-tests with the KPIs.
netrec=""
run_kpis() {
    [ -x scripts/quality-kpis.py ] || { log "no scripts/quality-kpis.py at $ref, no KPIs"; return 0; }
    kpis_dir="$(mktemp -d)"
    local clippy=()
    [ -s build/clippy-redox.json ] && clippy=(--clippy build/clippy-redox.json)
    # Panic KPI (#675): the kernel source of the last build and the serial logs.
    local panic=()
    [ -d upstream/redox/recipes/core/kernel/source/src ] && panic+=(--kernel upstream/redox/recipes/core/kernel/source)
    [ -d "$SERIAL_LOGS" ] && panic+=(--serial-logs "$SERIAL_LOGS")
    if GH_TOKEN="$(tr -d '[:space:]' < "$TOKEN_FILE")" timeout 600 scripts/quality-kpis.py --rev HEAD \
        --out "$kpis_dir/kpis.md" --json "$kpis_dir/kpis.json" --summary "${clippy[@]}" "${panic[@]}" \
        > "$kpis_dir/summary.md" 2> "$kpis_dir/log.txt"; then
        log "quality KPIs collected"
    else
        log "quality-kpis.py failed: $(tail -n 1 "$kpis_dir/log.txt")"
        rm -rf "$kpis_dir"
        kpis_dir=""
    fi
    return 0
}

# Experiments that do not apply on the pinned commits and are not parked
# (scripts/check-patches.sh --report, #672). Written to experiments.md in
# pi-tests with the KPIs. Never fails.
exprep=""
run_experiments() {
    exprep="$(mktemp)"
    local work
    work="$(mktemp -d)"
    if ! grep -q -- '--report' scripts/check-patches.sh 2> /dev/null; then
        log "scripts/check-patches.sh at $ref has no --report, no experiments report"
        : > "$exprep"
    elif timeout 900 scripts/check-patches.sh --work "$work" --report "$exprep" > "$work/log.txt" 2>&1 ||
        [ -s "$exprep" ]; then
        log "experiments: $(head -n 1 "$exprep")"
    else
        log "check-patches.sh failed: $(tail -n 1 "$work/log.txt")"
        : > "$exprep"
    fi
    rm -rf "$work"
    return 0
}

# The pi400-min package repository (Game, Graphics and Apps publish into it),
# checked every night so one broken library link does not reach the
# maintainer's daily card. scripts/check-pkg-repo.py verifies that repo.toml
# lists every package file and has no stale entries, and (with the minimal
# Pi 400 card image its users install onto) that every package finds its
# shared libraries. The image is REDOX_PI400_MIN_IMAGE, else the newest
# $TFTP/sdcard/redox-rpi-pi400-min-v*.img.xz. A broken repository (exit 1)
# opens or updates the issue "$ISSUE_TITLE_PKG"; a check that cannot run (no
# repository yet, no image, no pkgar) is only logged. Never fails this script.
run_pkg_repo_check() {
    [ -x scripts/check-pkg-repo.py ] ||
        { log "no scripts/check-pkg-repo.py at $ref, no pkg-repo check"; return 0; }
    if [ ! -f "$PKG_MIN_REPO/repo.toml" ] &&
        [ ! -f "$PKG_MIN_REPO/aarch64-unknown-redox/repo.toml" ]; then
        log "pkg-repo: no repository at $PKG_MIN_REPO, nothing to check"
        return 0
    fi

    local image image_args=()
    image="${REDOX_PI400_MIN_IMAGE:-}"
    [ -n "$image" ] ||
        image="$(ls -t "$TFTP"/sdcard/redox-rpi-pi400-min-v*.img.xz 2>/dev/null | head -1 || true)"
    # The image is mounted with the redoxfs of an earlier build (mount-image.sh).
    # A new clone has none, which says nothing about the repository.
    if [ ! -x "${REDOXFS:-upstream/redox/build/fstools/bin/redoxfs}" ] && ! command -v redoxfs > /dev/null; then
        image=""
        log "pkg-repo: no redoxfs before this clone's first build, the completeness check only"
    elif [ -n "$image" ] && [ -f "$image" ]; then
        image_args=(--image "$image")
        log "pkg-repo: checking $PKG_MIN_REPO against $(basename "$image")"
    else
        image=""
        log "pkg-repo: no minimal image (REDOX_PI400_MIN_IMAGE or" \
            "$TFTP/sdcard/redox-rpi-pi400-min-v*.img.xz), the completeness check only"
    fi

    local out rc=0
    out="$(mktemp)"
    timeout 900 scripts/check-pkg-repo.py "${image_args[@]}" "$PKG_MIN_REPO" > "$out" 2>&1 || rc=$?
    # A script that crashed (a missing tool, a failed mount) also exits with 1,
    # but found nothing out about the repository.
    if [ "$rc" = 1 ] && grep -q '^Traceback ' "$out"; then rc=2; fi
    log "pkg-repo: $(tail -n 1 "$out")"
    if [ "$rc" != 1 ]; then
        # 0: whole. 2/124/other: the check could not run (no pkgar, mount or
        # timeout) -- infrastructure, not a broken repository, so no issue.
        [ "$rc" = 0 ] || {
            log "pkg-repo: the check did not run (exit $rc):"
            tail -n 5 "$out" | while IFS= read -r l; do log "pkg-repo:   $l"; done
        }
        rm -f "$out"
        return 0
    fi

    local body
    body="The pi400-min package repository (\`$PKG_MIN_REPO\` on the build host) is broken on $(date -u +%Y-%m-%d). Game, Graphics and Apps publish into it, so one broken library link reaches a card made from it.

\`\`\`text
$(cat "$out")
\`\`\`

Checked by \`scripts/check-pkg-repo.py\`${image:+ against \`$(basename "$image")\`}."
    rm -f "$out"
    if [ "$push" = 0 ]; then
        log "--no-push: would open or update the issue \"$ISSUE_TITLE_PKG\":"
        echo "$body"
        return 0
    fi

    local number payload
    number="$(github "https://api.github.com/repos/$REPO/issues?state=open&per_page=100" 2>/dev/null |
        python3 -c 'import json, sys; t = sys.argv[1]
print(next((str(i["number"]) for i in json.load(sys.stdin) if i["title"] == t and "pull_request" not in i), ""))' "$ISSUE_TITLE_PKG" 2>/dev/null || true)"
    if [ -n "$number" ]; then
        payload="$(python3 -c 'import json, sys; print(json.dumps({"body": sys.argv[1]}))' "$body")"
        if github -X POST "https://api.github.com/repos/$REPO/issues/$number/comments" -d "$payload" >/dev/null 2>&1; then
            log "pkg-repo: commented on issue #$number"
        else
            log "pkg-repo: could not comment on issue #$number"
        fi
    else
        payload="$(python3 -c 'import json, sys; print(json.dumps({"title": sys.argv[1], "body": sys.argv[2], "labels": ["topic:ci"]}))' "$ISSUE_TITLE_PKG" "$body")"
        number="$(github -X POST "https://api.github.com/repos/$REPO/issues" -d "$payload" 2>/dev/null |
            python3 -c 'import json, sys; print(json.load(sys.stdin).get("number", ""))' 2>/dev/null || true)"
        if [ -n "$number" ]; then
            log "pkg-repo: opened issue #$number"
        else
            log "pkg-repo: could not open the issue \"$ISSUE_TITLE_PKG\""
        fi
    fi
    return 0
}

# TinyCC VC4 track (#410, WBS 2.15 point 3), once per night after the Redox
# part, so the Pi is on the stable image (or the night's) when it starts.
# Not gating: never fails this script and never changes the stable image.
tccrec=""
run_tcc_track() {
    [ -z "$tccrec" ] || return 0
    tccrec="$(mktemp)"
    [ -x scripts/tcc-track.sh ] || { log "no scripts/tcc-track.sh at $ref, no TCC track"; return 0; }
    local dir pi=() queue
    dir="$REDOX_LAB_LOGS/tcc-track/$(date -u +%Y-%m-%d)"
    mkdir -p "$dir"
    log "TCC track: host part (log in $dir)"
    rm -f "$dir/host.json" "$dir/pi.json"
    timeout 1200 scripts/tcc-track.sh --out "$dir" --work "$TCC_WORK" > "$dir/run.log" 2>&1 ||
        log "TCC track: host part failed: $(tail -n 1 "$dir/run.log")"
    if [ -x scripts/tcc-track-pi.py ] && [ -s "$dir/G.bin" ] && [ -s "$dir/T.bin" ]; then
        # The night's own check (step 2) did not run on a night without changes.
        if [ -n "$no_pi" ]; then
            log "TCC track: no Pi part ($no_pi)"
        elif pi3_busy > /dev/null; then
            log "TCC track: a test is on the Pi (or no queue), no Pi part"
        else
            log "TCC track: Pi part"
            timeout 900 scripts/tcc-track-pi.py --g "$dir/G.bin" --t "$dir/T.bin" --out "$dir/pi.json" \
                --rbc-load "$TCC_WORK/rpi-open-firmware/bootcode/rbc-load.sh" \
                --pi "$PI" --serial "$SERIAL_DEV" >> "$dir/run.log" 2>&1 || log "TCC track: Pi part failed"
            pi=(--pi "$dir/pi.json")
            # Not back on Redox (or no answer at all): tell the Pi test agent
            # and the maintainer; their rules decide about a power cycle.
            if ! grep -q '"pi_back": true' "$dir/pi.json" 2> /dev/null; then
                log "TCC track: the Pi is NOT back on Redox"
                tcc_pi_not_back "$dir"
            fi
        fi
    fi
    # A record every night, also when the host part failed (resim_pass false).
    # When it failed in its setup it wrote no host.json; pass on its last log
    # line (e.g. "no vc4emul at ...") so the record says why resim did not run
    # (#1335), instead of a bare resim_pass false.
    local host_err=()
    [ -s "$dir/host.json" ] || host_err=(--host-error "$(tail -n 1 "$dir/run.log" 2> /dev/null)")
    python3 scripts/tcc-track-record.py --host "$dir/host.json" "${host_err[@]}" "${pi[@]}" \
        --build "${build_id:-${stable_id:-none}}" --out "$tccrec" | sed 's/^/TCC track: /' ||
        log "TCC track: no record"
    return 0
}

# The TCC track's Pi part left the Pi off Redox: open or update an issue for
# the Pi test agent (labels needs:pi, topic:ci). Never fails.
tcc_pi_not_back() {
    [ "$push" = 1 ] || { log "--no-push: no issue about the Pi"; return 0; }
    local title="Nightly TCC track: the Pi did not come back to Redox" number payload body
    body="The TinyCC VC4 track's Pi part (scripts/tcc-track-pi.py) ended on $(date -u '+%Y-%m-%d %H:%M') UTC without \`redox login:\` (step: $(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("step","?"))' "$1/pi.json" 2> /dev/null || echo "no pi.json")). The Pi may still be in the bootcode monitor. Pi test agent: please bring it back under your rules (power cycle to /srv/tftp/redox). Logs: \`$1\` on the build host."
    number="$(github "https://api.github.com/repos/$REPO/issues?state=open&per_page=100" |
        python3 -c 'import json, sys; t = sys.argv[1]
print(next((str(i["number"]) for i in json.load(sys.stdin) if i["title"] == t and "pull_request" not in i), ""))' "$title" 2> /dev/null)" || true
    if [ -n "$number" ]; then
        payload="$(python3 -c 'import json, sys; print(json.dumps({"body": sys.argv[1]}))' "$body")"
        github -X POST "https://api.github.com/repos/$REPO/issues/$number/comments" -d "$payload" > /dev/null &&
            log "commented on issue #$number" || true
    else
        payload="$(python3 -c 'import json, sys; print(json.dumps({"title": sys.argv[1], "body": sys.argv[2], "labels": ["topic:ci", "needs:pi"]}))' "$title" "$body")"
        github -X POST "https://api.github.com/repos/$REPO/issues" -d "$payload" > /dev/null &&
            log "opened an issue: $title" || true
    fi
    return 0
}

# Copy the KPI page into the pi-tests clone (checked out on origin/main) and
# stage it.
stage_kpis() {
    if [ -n "$netrec" ] && [ -s "$netrec" ]; then
        cat "$netrec" >> "$TESTS/network.jsonl"
        git -C "$TESTS" add network.jsonl
    fi
    if [ -n "$tccrec" ] && [ -s "$tccrec" ]; then
        cat "$tccrec" >> "$TESTS/tcc.jsonl"
        git -C "$TESTS" add tcc.jsonl
    fi
    if [ -n "$exprep" ] && [ -s "$exprep" ]; then
        { echo "# Experiments that do not apply"; echo; echo "Nightly $(date -u +%Y-%m-%d), \`scripts/check-patches.sh --report\` on the pinned commits at $(git rev-parse --short HEAD)."; echo; cat "$exprep"; } > "$TESTS/experiments.md"
        git -C "$TESTS" add experiments.md
    fi
    [ -n "$kpis_dir" ] || return 0
    cp "$kpis_dir/kpis.md" "$kpis_dir/kpis.json" "$TESTS/"
    git -C "$TESTS" add kpis.md kpis.json
}

# Nights without a report (nothing new, or a failed build): the KPI page on
# its own commit. Never fails.
push_kpis_only() {
    run_tcc_track
    [ -n "$kpis_dir" ] || [ -s "$netrec" ] || [ -s "$tccrec" ] || [ -s "$exprep" ] || return 0
    [ -d "$TESTS/.git" ] || git clone -q "https://github.com/$TESTS_REPO" "$TESTS" || return 0
    git -C "$TESTS" fetch -q origin && git -C "$TESTS" checkout -q --detach origin/main || return 0
    stage_kpis
    git -C "$TESTS" diff --cached --quiet && { log "KPIs unchanged"; return 0; }
    git -C "$TESTS" -c user.name="redox-rpi nightly" -c user.email="zehrer-xyz@users.noreply.github.com" \
        commit -q -m "Nightly: quality KPIs $(date -u +%Y-%m-%d)" || return 0
    if [ "$push" = 0 ]; then
        log "--no-push: KPI commit $(git -C "$TESTS" rev-parse --short HEAD) in $TESTS not pushed"
    elif git_push "$TESTS" ||
        { git -C "$TESTS" fetch -q origin && git -C "$TESTS" rebase -q origin/main && git_push "$TESTS"; }; then
        log "pushed the quality KPIs to $TESTS_REPO main"
    else
        log "could not push the quality KPIs to $TESTS_REPO"
    fi
    return 0
}

mkdir -p build    # a new clone has none yet
run_clippy_redox
run_kpis
run_experiments
run_pkg_repo_check

# Mondays: refresh the CI image mirror, release ci-image (#409,
# docs/build-host.md "CI image mirror"). Uses its own token
# (~/.config/redox-rpi/ci-image-token), never the nightly's; without one it
# only logs that. Never fails the night.
if [ "$(date -u +%u)" = 1 ] && [ -x scripts/refresh-ci-image.py ]; then
    { env -u GH_TOKEN timeout 900 scripts/refresh-ci-image.py 2>&1 || echo "failed ($?)"; } |
        while IFS= read -r l; do log "ci-image: $l"; done
fi

# 1. Anything new for the image?
stable_commit=""
[ -f "$STABLE_LINK/manifest.toml" ] &&
    stable_commit="$(sed -n 's/^commit = "\(.*\)"$/\1/p' "$STABLE_LINK/manifest.toml")"
stable_id="$(sed -n 's/^build_id = "\(.*\)"$/\1/p' "$STABLE_LINK/manifest.toml" 2>/dev/null || true)"
log "stable image: ${stable_id:-none} (${stable_commit:-no commit})"
if [ "$force" = 0 ] && [ -n "$stable_commit" ] &&
    git cat-file -e "$stable_commit" 2>/dev/null &&
    git diff --quiet "$stable_commit" HEAD -- patches config scripts tools; then
    log "no change to patches/, config/, scripts/ or tools/ since the stable image, nothing to do"
    push_kpis_only
    start_visit_images
    exit 0
fi

# 2. Is the Pi free? The queue is queue.md on main of pi-tests, whatever --ref is.
if [ -n "$no_pi" ]; then
    log "no test on the Pi tonight: $no_pi"
else
    [ -d "$TESTS/.git" ] || git clone -q "https://github.com/$TESTS_REPO" "$TESTS"
    queue="$(PI_TESTS_CLONE="$TESTS" scripts/pi-tests-queue.sh)" ||
        { log "cannot read the test queue from $TESTS_REPO, not touching the Pi"; exit 1; }
    if on_pi="$(pi3_busy "$taken")"; then
        log "a test is on the Pi (queue.md in $TESTS_REPO), not touching it"
        echo "$on_pi" | cut -c1-200
        exit 0
    fi
    if [ -n "$taken" ] && ! grep -q "^| $taken |.*\*\*on the Pi\*\*" <<< "$queue"; then
        log "test $taken is not marked on the Pi in queue.md of $TESTS_REPO; take the Pi first"
        exit 1
    fi
fi

# 3. Build.
# One option per word; the file may end without a newline.
mapfile -t options < <(grep -v '^#' config/stable-image.conf | tr -s ' \t' '\n' | grep -v '^$')
# The packages of main go into the package store for lab and rc builds
# (#985, REDOX_PKG_STORE in lab.env); not part of the options in the log line.
store_add=()
[ -n "${REDOX_PKG_STORE:-}" ] && store_add=(--store-add)
log "building with: ${options[*]}"
# A transient upstream-fetch failure (DNS, a dropped connection) must not fail
# the night on the first try (#1335): retry the build when its log shows a
# network problem, with a short backoff for the flake to clear. A real build
# error is not a network problem and fails at once. The build output still
# goes to the night's log through tee; build_log is only for the check.
build_log="$(mktemp)"
build_tries="${UPDATE_STABLE_BUILD_TRIES:-3}"
build_ok=0
build_net=0
for ((build_try = 1; build_try <= build_tries; build_try++)); do
    set +e
    scripts/build-image.sh "${options[@]}" "${store_add[@]}" 2>&1 | tee "$build_log"
    build_rc=${PIPESTATUS[0]}
    set -e
    [ "$build_rc" = 0 ] && { build_ok=1; break; }
    if network_failure "$build_log"; then
        build_net=1
        if [ "$build_try" -lt "$build_tries" ]; then
            log "the build failed on an upstream fetch (network), try $build_try/$build_tries; retrying in 120 s"
            sleep 120
            continue
        fi
    else
        build_net=0
    fi
    break
done
rm -f "$build_log"
if [ "$build_ok" = 0 ]; then
    # A failed build still gets the night's KPIs and TCC track record. A build
    # that only failed on the network is reported as such, so a transient
    # outage is not read as main breaking (#1335).
    if [ "$build_net" = 1 ]; then
        log "the build failed (network): the upstream fetch did not recover after $build_tries tries"
    else
        log "the build failed"
    fi
    push_kpis_only
    exit 1
fi
image="$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img"
manifest="$(readlink -f build/manifests/netboot-latest.toml)"
build_id="$(sed -n 's/^build_id = "\(.*\)"$/\1/p' "$manifest")"
log "built $build_id"

# Reset the Pi and wait for the login prompt of the new boot.
reset_pi() {
    local start
    start="$(stat -c %s "$SERIAL_LOG")"
    log "resetting the Pi through devshd"
    timeout 30 python3 scripts/devsh.py "$PI" 2323 'echo reset > /scheme/sys/kstop' >/dev/null 2>&1 || true
    if ! wait_serial "$start" 'redox-rpi: network boot' "$RESET_TIMEOUT"; then
        # devshd is not answering: log in on the serial console instead. If a
        # shell is already open there, "root" and "password" only fail.
        log "no reset through devshd, trying the serial console"
        start="$(stat -c %s "$SERIAL_LOG")"
        serial_type ''; sleep 2
        serial_type root; sleep 3
        serial_type password; sleep 5
        serial_type 'echo reset > /scheme/sys/kstop'
        wait_serial "$start" 'redox-rpi: network boot' "$RESET_TIMEOUT" ||
            { log "the Pi did not reset"; return 1; }
    fi
    if [ "${1:-}" = record ]; then
        # Waits for the login prompt, then for the first devsh login (#259).
        python3 scripts/network-record.py boot --serial-log "$SERIAL_LOG" --start "$start" \
            --timeout "$BOOT_TIMEOUT" --pi "$PI" --build "$build_id" --out "$netrec" ||
            { log "no login prompt after $BOOT_TIMEOUT s"; return 1; }
    else
        wait_serial "$start" 'redox login:' "$BOOT_TIMEOUT" ||
            { log "no login prompt after $BOOT_TIMEOUT s"; return 1; }
    fi
    # devshd starts shortly before the prompt; give the network a moment.
    sleep 20
}

# Type a line on the serial console, one character every 0.15 s, then Enter:
# the console drops characters that come faster (#28).
serial_type() {
    local text=$1 i
    if [ ! -c "$SERIAL_DEV" ]; then
        # Not an error here: the caller's wait for the reset then fails.
        log "no serial console to type on (REDOX_PI_SERIAL in $lab_env_file: '${SERIAL_DEV}')"
        return 0
    fi
    for ((i = 0; i < ${#text}; i++)); do
        printf '%s' "${text:i:1}" > "$SERIAL_DEV"
        sleep 0.15
    done
    printf '\r' > "$SERIAL_DEV"
}

# Wait until <pattern> appears in the serial log after byte <start>.
wait_serial() {
    local start=$1 pattern=$2 timeout=$3 t=0
    while [ "$t" -lt "$timeout" ]; do
        tail -c +"$((start + 1))" "$SERIAL_LOG" | tr -d '\r' | grep -aq "$pattern" && return 0
        sleep 1; t=$((t + 1))
    done
    return 1
}

stage() {
    scripts/netboot.sh --server "$SERVER" --tftp-dir "$TFTP" --image "$1" >/dev/null
}

restore_stable() {
    [ -d "$STABLE_LINK" ] || { log "no stable image to restore"; return 1; }
    log "staging the stable image $stable_id again"
    cp -p "$STABLE_LINK"/* "$TFTP/redox/"
    reset_pi || true
}

# 4. Stage and test.
report="$(mktemp)"
output="$(mktemp)"
netrec="$(mktemp)"
trap 'rm -f "$report" "$output" "$netrec" "$tccrec" "$exprep" "$0"' EXIT
# Chaos in QEMU (#677): the new image under chaos with no memory reserve,
# CHAOS_MINUTES minutes, before the Pi test. Reported, never fails the night
# (QEMU first; the 3B+ follows through a pi-tests row once it is stable).
if [ "$CHAOS_MINUTES" -gt 0 ] && grep -q '"chaos"' "$manifest"; then
    log "chaos in QEMU, $CHAOS_MINUTES min"
    # QEMU boots the image through our U-Boot; a new clone has to build it.
    [ -f build/u-boot/u-boot.bin ] || scripts/build-uboot.sh > build/u-boot.log 2>&1 ||
        log "U-Boot does not build, see build/u-boot.log"
    chaos_out="build/regression/chaos-$(date -u +%Y%m%dT%H%M%S)"
    mkdir -p build/regression
    DEVSH_PORT=12731 SSH_PORT=12732 timeout $((CHAOS_MINUTES * 60 + 900)) scripts/regression-qemu.sh \
        --image "$image" --manifest "$manifest" --out "$chaos_out" --only chaos \
        --chaos-minutes "$CHAOS_MINUTES" > "$chaos_out.log" 2>&1 || true
    if [ -s "$chaos_out/report.md" ]; then
        sed 's/^## Regression set/## Chaos in QEMU, regression set/' "$chaos_out/report.md" >> "$report"
        log "chaos in QEMU: $(grep -E '^(PASS|FAIL|SKIP) chaos' "$chaos_out.log" | cut -c1-200)"
    else
        log "chaos in QEMU gave no report, see $chaos_out.log"
    fi
fi
if [ -n "$no_pi" ]; then
    push_kpis_only
    log "$build_id builds, but was NOT tested on the Pi: $no_pi"
    log "the stable image stays ${stable_id:-none}"
    exit 0
fi
stage "$image"
log "staged $build_id on $TFTP/redox"
passed=0
if reset_pi record; then
    # Out of memory (#676, #644): oomtest in its three modes must end by
    # SIGKILL, devsh must answer afterwards. pi-test.py follows, so its serial
    # check (#674) sees any panic of this boot and its checks show that the
    # system still works.
    log "running the regression set's oom and end checks"
    oom_ok=1
    # Raw output of a failed check stays in the logs (#611); the report is a temp file.
    python3 scripts/regression-set.py "$PI" --only oom --only end --report "$report" \
        --raw-dir "$REDOX_LAB_LOGS/regression-raw/$build_id" 2>&1 | tee "$output" ||
        oom_ok=0
    log "running scripts/pi-test.py"
    if python3 scripts/pi-test.py "$PI" --manifest "$manifest" --report "$report" --extended \
        --serial-log "$SERIAL_LOG" \
        --note "Nightly stable image test (scripts/update-stable.sh)." 2>&1 | tee -a "$output" &&
        [ "$oom_ok" = 1 ]; then
        passed=1
    fi
    # Soak on the tested build, pass or fail (#259, #92).
    log "network soak, $SOAK_MINUTES min"
    python3 scripts/network-record.py soak --minutes "$SOAK_MINUTES" --pi "$PI" \
        --build "$build_id" --out "$netrec" || true
else
    echo "FAIL boot: no login prompt on the serial console" | tee "$output"
fi

# Our pkg repository follows the stable image (#44). Never devshd, and the
# signing key stays in ~/.config/redox-rpi/pkg-key. Every non-release build
# has the test experiments (config/test-experiments.conf), and
# scripts/publish-pkg-repo.sh refuses packages from a build with a test-only
# one (netstack-watch). Then the same commit and options are built again with
# --no-test-experiments, only for the packages: the stable image on TFTP stays
# the tested one. Never fails this script.
publish_pkg_repo() {
    local plog="$backup/pkg-publish.log" exp test_only=""
    for exp in $(sed -n 's/^experiments = \[\(.*\)\]/\1/p' "$manifest" | tr -d '",'); do
        [ -f "patches/experiments/$exp/test-only" ] && test_only="$test_only $exp"
    done
    : > "$plog"
    if [ -n "$test_only" ]; then
        log "test-only experiment(s)$test_only in $build_id: building the packages again with --no-test-experiments"
        if ! scripts/build-image.sh "${options[@]}" --no-test-experiments >> "$plog" 2>&1; then
            log "the package build without test experiments failed, pkg repository not published, see $plog"
            return 0
        fi
        log "packages from $(sed -n 's/^build_id = "\(.*\)"$/\1/p' "$(readlink -f build/manifests/netboot-latest.toml)")"
    fi
    scripts/publish-pkg-repo.sh --title "Pi 3B+ / Zero 2 W" --boards rpi3,zero2w \
        --purpose "Packages from main for the 3B+ and Zero 2 W cards, new with each stable nightly image" \
        --purpose-de "Pakete aus main für die Karten von 3B+ und Zero 2 W, neu mit jedem stabilen Nightly-Image" \
        >> "$plog" 2>&1 &&
        log "published the pkg repository: $(tail -n 1 "$plog")" ||
        log "publishing the pkg repository failed, see $plog"
    return 0
}

# 5. Pass: make it the stable image.
if [ "$passed" = 1 ]; then
    backup="$TFTP/backup-$build_id"
    mkdir -p "$backup"
    cp -p "$TFTP/redox"/* "$backup/"
    ln -sfn "$(basename "$backup")" "$STABLE_LINK"
    log "$build_id is the stable image, backup in $backup"
    publish_pkg_repo
    run_tcc_track
    summary="$(grep -E '^(PASS|FAIL) ' "$output" | cut -d: -f1 | paste -sd ' ' -)"
    starts="$(sed -n 's/^PASS starts: //p' "$output" | head -1)"
    # The report goes to pi-tests, on top of its newest main.
    date="$(date -u +%Y-%m-%d)"
    git -C "$TESTS" fetch -q origin
    git -C "$TESTS" checkout -q --detach origin/main
    python3 - "$build_id" "$date" "${starts:-see report}" "$TESTS/lab.md" <<'EOF'
import re, sys
build_id, date, starts, path = sys.argv[1:]
text = open(path).read()
block = (f"<!-- stable-image: written by scripts/update-stable.sh -->\n"
         f"Staged on the TFTP server whenever no test runs: `{build_id}`, tested\n"
         f"{date} with `scripts/pi-test.py` ([report](reports/stable-{date}.md), starts:\n"
         f"{starts}). A copy is in `/srv/tftp/backup-{build_id}/`, and\n"
         f"`/srv/tftp/stable` points to it.\n"
         f"<!-- /stable-image -->")
new, n = re.subn(r"<!-- stable-image.*?<!-- /stable-image -->", lambda m: block, text, flags=re.S)
if n != 1:
    sys.exit(f"no stable-image block in {path}")
open(path, "w").write(new)
EOF
    # A second run on the same day adds to that day's file.
    out="$TESTS/reports/stable-$date.md"
    { [ -s "$out" ] && echo; sed '1s/^## /# /' "$report"; } >> "$out"
    if [ -n "$kpis_dir" ] && [ -s "$kpis_dir/summary.md" ]; then
        { echo; echo "## Quality KPIs"; echo; cat "$kpis_dir/summary.md"; } >> "$out"
    fi
    if [ -s "$exprep" ]; then
        { echo; echo "## Experiments"; echo; cat "$exprep"; } >> "$out"
    fi
    if [ -s build/clippy-redox/summary.md ]; then
        { echo; echo "## clippy for the Redox drivers"; echo; cat build/clippy-redox/summary.md; } >> "$out"
    fi
    stage_kpis
    git -C "$TESTS" add lab.md "reports/stable-$date.md"
    git -C "$TESTS" -c user.name="redox-rpi nightly" -c user.email="zehrer-xyz@users.noreply.github.com" \
        commit -q -m "Nightly: $build_id is the stable image

scripts/update-stable.sh built redox-rpi $ref ${head:0:7} and ran
scripts/pi-test.py on the real Pi: $summary."
    if [ "$push" = 1 ]; then
        if git_push "$TESTS" ||
            { git -C "$TESTS" fetch -q origin && git -C "$TESTS" rebase -q origin/main && git_push "$TESTS"; }; then
            log "pushed $(git -C "$TESTS" rev-parse --short HEAD) to $TESTS_REPO main"
        else
            # The image is the stable image all the same; only the record is late.
            log "could not push the report to $TESTS_REPO (token access?); commit kept in $TESTS"
        fi
    else
        log "--no-push: commit $(git -C "$TESTS" rev-parse --short HEAD) in $TESTS not pushed"
        git -C "$TESTS" show --stat HEAD | cat
    fi
    # The lab Pi 400 on the same commit (#939); never fails this script.
    pi400_args=()
    [ "$push" = 1 ] || pi400_args+=(--no-push)
    scripts/update-stable-pi400.sh "${pi400_args[@]}" || log "the Pi 400 image did not pass (see above)"
    start_visit_images
    exit 0
fi

# 6. Fail: back to the stable image, and tell people.
log "$build_id failed on the Pi"
restore_stable
# The failing checks, or the end of the output if pi-test.py stopped early.
failed="$(grep -E '^FAIL ' "$output" || tail -n 4 "$output" | cut -c1-300)"
body="Build \`$build_id\` ($ref ${head:0:7}, options \`$(grep -v '^#' config/stable-image.conf | tr '\n' ' ')\`) failed on the real Pi on $(date -u +%Y-%m-%d).

Failing checks:

\`\`\`text
$failed
\`\`\`

The stable image \`$stable_id\` is staged again. The log is on the build host, with the nightly's logs."
if [ "$push" = 0 ]; then
    log "--no-push: would open or update the issue \"$ISSUE_TITLE\":"
    echo "$body"
    exit 1
fi
number="$(github "https://api.github.com/repos/$REPO/issues?state=open&per_page=100" |
    python3 -c 'import json, sys; t = sys.argv[1]
print(next((str(i["number"]) for i in json.load(sys.stdin) if i["title"] == t and "pull_request" not in i), ""))' "$ISSUE_TITLE")"
payload="$(python3 -c 'import json, sys; print(json.dumps({"body": sys.argv[1]}))' "$body")"
if [ -n "$number" ]; then
    github -X POST "https://api.github.com/repos/$REPO/issues/$number/comments" -d "$payload" >/dev/null
    log "commented on issue #$number"
else
    payload="$(python3 -c 'import json, sys; print(json.dumps({"title": sys.argv[1], "body": sys.argv[2], "labels": ["topic:ci", "needs:pi"]}))' "$ISSUE_TITLE" "$body")"
    number="$(github -X POST "https://api.github.com/repos/$REPO/issues" -d "$payload" |
        python3 -c 'import json, sys; print(json.load(sys.stdin)["number"])')"
    log "opened issue #$number"
fi
push_kpis_only
exit 1

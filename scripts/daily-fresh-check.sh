#!/usr/bin/env bash
# Daily check (#1670): does a fresh clone of main still build and boot, and is
# Redox's prebuilt toolchain still the one in config/toolchain.lock?
#
# Two build breaks were found only by chance, a day or two late: a patch that
# broke every fresh clone (#1444) and a toolchain Redox replaced in place
# (#1624). The nightly (scripts/update-stable.sh) builds in a warm clone, and
# the weekly jobs check our patches, not the toolchain. This check:
#
#   1. probe: fetches Redox's prebuilt toolchain archives (only when the
#      server's copy is newer than the last one fetched) and compares their
#      sha256 with config/toolchain.lock of the ref. A difference means
#      upstream moved: fresh clones still build from the toolchain cache
#      (#1633), but the next toolchain bump (#1634) is due.
#   2. build: clones the ref from GitHub, runs scripts/build-image.sh
#      --no-store (every package cooked, none taken from the store), builds
#      U-Boot and boots the image in QEMU (scripts/qemu-raspi3b.sh --test).
#
# Each failure opens or comments on its issue ("Daily check: ..."), the way
# update-stable.sh reports. Exit status: 0 all passed, 1 a check failed,
# 2 the check could not run.
#
#   scripts/daily-fresh-check.sh [--ref <ref>] [--probe-only | --build-only]
#                                [--no-push]
#
#   --ref        build and read the lock of this ref (default origin/main)
#   --probe-only only step 1; --build-only only step 2
#   --no-push    open or comment on no issue; print what would be sent
#
# Runs on the build host, nice'd, from a timer the admins set up outside the
# nightly window (03:30 UTC), for example at 13:00 UTC. Work folder
# $DAILY_FRESH_DIR (default ~/rpi-project/daily-fresh): probe/ keeps the
# fetched archives, clone/ the last fresh clone (replaced on each run),
# logs/<date>.log the output. The toolchain cache is build-image.sh's
# ($REDOX_TOOLCHAIN_CACHE). GitHub access: the nightly's token,
# ~/.config/redox-rpi/github-token, issues of redox-rpi/redox-rpi.

set -uo pipefail

REPO=redox-rpi/redox-rpi
URL=https://github.com/$REPO.git
TOOLCHAIN_URL=https://static.redox-os.org/toolchain/x86_64-unknown-linux-gnu/aarch64-unknown-redox
WORK="${DAILY_FRESH_DIR:-$HOME/rpi-project/daily-fresh}"
TOKEN_FILE="$HOME/.config/redox-rpi/github-token"
ISSUE_BUILD="Daily check: a fresh clone of main does not build or boot"
ISSUE_PROBE="Daily check: Redox's prebuilt toolchain is no longer the one in config/toolchain.lock"

ref=origin/main probe=1 build=1 push=1
while [ $# -gt 0 ]; do
    case "$1" in
        --ref) ref="${2:?--ref needs a ref}"; shift 2 ;;
        --probe-only) build=0; shift ;;
        --build-only) probe=0; shift ;;
        --no-push) push=0; shift ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
done

mkdir -p "$WORK/probe" "$WORK/logs"
# The work folder as the issue shows it: no home path.
shown="~${WORK#"$HOME"}"
log() { echo "$(date -u +%H:%M:%S) $*"; }
exec > >(tee -a "$WORK/logs/$(date -u +%Y-%m-%d).log") 2>&1

github() {
    curl -fsS -H @<(printf 'Authorization: Bearer %s\n' "$(tr -d '[:space:]' < "$TOKEN_FILE")") \
        -H "Accept: application/vnd.github+json" "$@"
}

# report <title> <body>: comment on the open issue with that title, or open it.
report() {
    local title="$1" body="$2" number payload
    if [ "$push" = 0 ]; then
        log "--no-push: would open or comment on the issue \"$title\":"
        echo "$body"
        return 0
    fi
    number="$(github "https://api.github.com/repos/$REPO/issues?state=open&per_page=100" 2>/dev/null |
        python3 -c 'import json, sys; t = sys.argv[1]
print(next((str(i["number"]) for i in json.load(sys.stdin) if i["title"] == t and "pull_request" not in i), ""))' "$title" 2>/dev/null || true)"
    if [ -n "$number" ]; then
        payload="$(python3 -c 'import json, sys; print(json.dumps({"body": sys.argv[1]}))' "$body")"
        github -X POST "https://api.github.com/repos/$REPO/issues/$number/comments" -d "$payload" >/dev/null 2>&1 &&
            log "commented on issue #$number" || log "could not comment on issue #$number"
    else
        payload="$(python3 -c 'import json, sys; print(json.dumps({"title": sys.argv[1], "body": sys.argv[2], "labels": ["topic:ci"]}))' "$title" "$body")"
        number="$(github -X POST "https://api.github.com/repos/$REPO/issues" -d "$payload" 2>/dev/null |
            python3 -c 'import json, sys; print(json.load(sys.stdin).get("number", ""))' 2>/dev/null || true)"
        [ -n "$number" ] && log "opened issue #$number" || log "could not open the issue \"$title\""
    fi
}

# The ref's commit and its config/toolchain.lock, without a clone.
mirror="$WORK/mirror.git"
[ -d "$mirror" ] || git init -q --bare "$mirror"
git -C "$mirror" fetch -q "$URL" "+refs/heads/*:refs/remotes/origin/*" ||
    { log "fetching $URL failed"; exit 2; }
commit="$(git -C "$mirror" rev-parse --verify -q "$ref^{commit}")" ||
    { log "no such ref: $ref"; exit 2; }
short="${commit:0:8}"
log "daily check of $ref ($short)"
failed=0

if [ "$probe" = 1 ]; then
    lock="$(git -C "$mirror" show "$commit:config/toolchain.lock" 2>/dev/null)"
    if [ -z "$lock" ]; then
        log "probe: $short has no config/toolchain.lock, skipped"
    else
        start=$SECONDS diffs=""
        while read -r file sum; do
            # -N: fetch only when the server's copy is newer than ours.
            if ! (cd "$WORK/probe" && nice -n 10 timeout 1800 wget -q -N "$TOOLCHAIN_URL/$file"); then
                log "probe: fetching $file failed, skipped"; continue
            fi
            have="$(sha256sum < "$WORK/probe/$file" | cut -d' ' -f1)"
            stamp="$(date -u -r "$WORK/probe/$file" +%Y-%m-%dT%H:%MZ)"
            if [ "$have" = "$sum" ]; then
                log "probe: $file matches the lock (${sum:0:12})"
            else
                log "probe: $file differs: upstream ${have:0:12} ($stamp), lock ${sum:0:12}"
                diffs+="| \`$file\` | \`${sum:0:12}\` | \`${have:0:12}\` | $stamp |"$'\n'
            fi
        done < <(awk '!/^#/ && NF == 2' <<< "$lock")
        log "probe: $((SECONDS - start)) s"
        if [ -n "$diffs" ]; then
            failed=1
            report "$ISSUE_PROBE" "Redox's prebuilt toolchain at \`$TOOLCHAIN_URL\` is no longer the set in \`config/toolchain.lock\` of $short ($(date -u +%Y-%m-%d)).

| Archive | Lock | Upstream now | Upstream date |
|---|---|---|---|
$diffs
Fresh clones still build from the toolchain cache (#1633). The next toolchain bump is due: new archives into the cache, the lock moved, a full test as in #1634.

Checked by \`scripts/daily-fresh-check.sh\`."
        fi
    fi
fi

if [ "$build" = 1 ]; then
    start=$SECONDS
    rm -rf "$WORK/clone"
    git clone -q "$URL" "$WORK/clone" && git -C "$WORK/clone" checkout -q "$commit" ||
        { log "cloning $URL failed"; exit 2; }
    cd "$WORK/clone"
    . "$HOME/.cargo/env" 2>/dev/null || true
    step="" rc=0
    rm -f "$WORK/build.log" "$WORK/uboot.log" "$WORK/qemu.log"
    nice -n 10 timeout 18000 scripts/build-image.sh --no-store > "$WORK/build.log" 2>&1 ||
        { rc=$?; step="scripts/build-image.sh --no-store"; }
    [ -n "$step" ] || nice -n 10 timeout 3600 scripts/build-uboot.sh > "$WORK/uboot.log" 2>&1 ||
        { rc=$?; step="scripts/build-uboot.sh"; }
    [ -n "$step" ] || timeout 900 scripts/qemu-raspi3b.sh --test > "$WORK/qemu.log" 2>&1 ||
        { rc=$?; step="scripts/qemu-raspi3b.sh --test"; }
    minutes=$(( (SECONDS - start + 59) / 60 ))
    if [ -z "$step" ]; then
        log "build: fresh clone of $short built and booted in $minutes min ($(tail -n 1 "$WORK/qemu.log" | cut -c1-60))"
    else
        failed=1
        log "build: $step failed (exit $rc) after $minutes min"
        # The lines around the first failure of the step's log, without colours.
        case "$step" in
            *build-image*) steplog="$WORK/build.log" ;;
            *uboot*) steplog="$WORK/uboot.log" ;;
            *) steplog="$WORK/qemu.log" ;;
        esac
        n="$(grep -anE " - failed|could not compile|error: linking|^FAIL" "$steplog" | head -n 1 | cut -d: -f1)"
        if [ -n "$n" ]; then
            last="$(sed -n "$((n > 15 ? n - 15 : 1)),$((n + 2))p" "$steplog")"
        else
            last="$(tail -n 18 "$steplog")"
        fi
        last="$(sed 's/\x1b\[[0-9;]*m//g' <<< "$last" | cut -c1-240)"
        report "$ISSUE_BUILD" "A fresh clone of $short ($ref) failed on $(date -u +%Y-%m-%d) at \`$step\` (exit $rc, after $minutes min).

\`\`\`text
$last
\`\`\`

Logs in \`$shown/\` on the build host (build.log, uboot.log, qemu.log; the clone stays until the next run). Checked by \`scripts/daily-fresh-check.sh\`."
    fi
fi

[ "$failed" = 0 ] && log "daily check: pass" || log "daily check: FAIL"
exit "$failed"

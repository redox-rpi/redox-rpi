#!/usr/bin/env bash
# Check hot keys in QEMU (#936, redox-rpi/apps#3): base patch 0302 (the
# inputd hotkeys handle) and the hotkeys package with the test config of the
# hotkeys-test experiment. Types on QEMU's USB keyboard through the QEMU
# monitor and looks at the results through devshd.
#
#   1. inputd logs that the service registered its list; `hotkeys --check`
#      lists the bindings and runs them as `user`.
#   2. Console: log in as root on the screen console. Super+9 creates
#      /home/user/hotkeys-9, owned by user; Ctrl+Alt+8 creates hotkeys-8.
#   3. Console: typing "touch /home/root/a", Super+9, "b", Return makes
#      /home/root/ab: the bound key did not type a 9.
#   4. Console: the same with the unbound Super+5 makes /home/root/c5d: other
#      keys pass.
#   5. inputd refuses a combination without Super, Ctrl or Alt (RFC 0009):
#      a second handle asks for 5, Shift+H and Super+Shift+6. inputd takes
#      only the last one; 5 and Shift+H still type, Super+Shift+6 does not.
#   6. Desktop (only if the image has `desktop`): `desktop` on the console,
#      then Super+9 with Orbital in front creates hotkeys-9 again.
#
# Usage:
#   scripts/test-hotkeys.sh [image]
#
# The image: scripts/build-image.sh --experiment hotkeys-test (network boot),
# with the desktop experiments for step 6. Exit status 0 pass, 1 fail.
# DEVSH_PORT and SSH_PORT pick other host ports (qemu-raspi3b.sh --usb-net)
# when another QEMU uses 12323 and 12222.

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
socket="$ROOT/images/qemu-monitor.sock"
log="$ROOT/images/qemu-hotkeys.log"
mkdir -p "$ROOT/images"
rm -f "$socket" "$log"

timeout 900 "$ROOT/scripts/qemu-raspi3b.sh" --usb-net --monitor "$socket" --image "$image" \
    < /dev/null > "$log" 2>&1 &
qemu=$!
trap 'kill $qemu 2>/dev/null || true' EXIT

fails=0
pass() { echo "PASS: $*"; }
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }

devsh() {
    python3 "$ROOT/scripts/devsh.py" 127.0.0.1 "${DEVSH_PORT:-12323}" "$@" 2>/dev/null
}

# Sends QEMU monitor commands, one per argument, 0.15 s apart.
mon() {
    python3 - "$socket" "$@" <<'PYEOF'
import socket, sys, time
m = socket.socket(socket.AF_UNIX)
m.connect(sys.argv[1])
for cmd in sys.argv[2:]:
    m.sendall((cmd + "\n").encode())
    time.sleep(0.15)
time.sleep(0.5)
PYEOF
}

# Types text on the USB keyboard.
type_text() {
    local keys=() ch
    local text="$1"
    for ((i = 0; i < ${#text}; i++)); do
        ch="${text:i:1}"
        case "$ch" in
            " ") keys+=("sendkey spc") ;;
            $'\n') keys+=("sendkey ret") ;;
            /) keys+=("sendkey slash") ;;
            .) keys+=("sendkey dot") ;;
            -) keys+=("sendkey minus") ;;
            *) keys+=("sendkey $ch") ;;
        esac
    done
    mon "${keys[@]}"
}

# Waits up to $2 seconds until `devsh $1` prints something matching $3.
wait_for() {
    local cmd="$1" seconds="$2" pattern="$3"
    for _ in $(seq $((seconds / 2))); do
        devsh "$cmd" | grep -aq -- "$pattern" && return 0
        sleep 2
    done
    return 1
}

# Waits up to $2 seconds until the file $1 exists in the guest. devsh gives
# back the whole terminal session, the typed command included, so the marker
# is written split in the command ("HAVE""_") and joined in the output.
wait_file() {
    wait_for "test -e $1 && echo HAVE\"\"_FILE" "$2" HAVE_FILE
}

for _ in $(seq 60); do
    devsh "echo ready" | grep -q ready && break
    sleep 3
done

# 1. The service and inputd.
if grep -aq "hotkeys: 5 key combinations" "$log"; then
    pass "inputd: the service registered 5 key combinations"
else
    fail "no 'hotkeys: 5 key combinations' in $log"
fi
check="$(devsh "hotkeys --check" | tr -d '\0')"
echo "$check" | grep -a -E "^(Super|Ctrl|Alt|Shift)|^runs as|^problem" | sed 's/^/  /'
echo "$check" | grep -aqE "runs as user \(uid [0-9]+" && pass "hotkeys --check: runs as user" ||
    fail "hotkeys --check does not say it runs as user"

# Log in on the screen console. It reads keys only some time after devshd
# is up (#802), so type until a command arrives.
logged_in=no
for attempt in $(seq 8); do
    type_text $'\n'; sleep 1
    type_text $'root\n'; sleep 2
    type_text $'password\n'; sleep 4
    type_text $'touch /home/root/login\n'; sleep 3
    if wait_file /home/root/login 6; then logged_in=yes; break; fi
    echo "attempt $attempt: the console login did not arrive yet"
    sleep 5
done
[ "$logged_in" = yes ] && pass "logged in on the screen console" || fail "no console login"

# 2. Bound combinations at the console.
devsh "rm -f /home/user/hotkeys-9 /home/user/hotkeys-8" > /dev/null
mon "sendkey meta_l-9"
if wait_file /home/user/hotkeys-9 10; then
    # The owner and group columns of ls -l; the session text has no clean
    # line ends, so look for the two columns anywhere in it.
    line="$(devsh "ls -l /home/user/hotkeys-9" | tr -d '\0\r' | grep -aoE "[-rwx]{10}.* user +user .*hotkeys-9" | tail -1)"
    echo "  $line"
    [ -n "$line" ] && pass "console: Super+9 ran its command as user" ||
        fail "console: hotkeys-9 is not owned by user"
else
    fail "console: Super+9 did not create /home/user/hotkeys-9"
fi
mon "sendkey ctrl-alt-8"
wait_file /home/user/hotkeys-8 10 && pass "console: Ctrl+Alt+8 ran its command" ||
    fail "console: Ctrl+Alt+8 did not create /home/user/hotkeys-8"

# 3. The bound key types nothing.
type_text "touch /home/root/a"; mon "sendkey meta_l-9"; type_text $'b\n'
if wait_file /home/root/ab 10; then
    pass "console: Super+9 typed nothing (/home/root/ab)"
else
    fail "console: no /home/root/ab after a, Super+9, b"
fi

# 4. An unbound Super combination passes.
type_text "touch /home/root/c"; mon "sendkey meta_l-5"; type_text $'d\n'
if wait_file /home/root/c5d 10; then
    pass "console: the unbound Super+5 typed 5 (/home/root/c5d)"
else
    fail "console: no /home/root/c5d after c, Super+5, d"
fi

# 5. No hot key without Super, Ctrl or Alt. The list is written at once (each
# write replaces it) and the handle stays open while the keys are typed.
devsh "echo '0 6' > /tmp/hotkeys-list" "echo '1 35' >> /tmp/hotkeys-list" \
    "echo '9 7' >> /tmp/hotkeys-list" > /dev/null
devsh "ion -c 'cat /tmp/hotkeys-list; sleep 40' > /scheme/input/hotkeys" > /dev/null &
holder=$!
for _ in $(seq 15); do
    grep -aqE "hotkeys: [0-4] key combinations" "$log" && break
    sleep 1
done
if grep -aq "hotkeys: 0 6 cannot be a hot key" "$log" &&
    grep -aq "hotkeys: 1 35 cannot be a hot key" "$log" &&
    grep -aq "hotkeys: 1 key combinations" "$log"; then
    pass "inputd: refused 5 and Shift+H, took Super+Shift+6"
else
    fail "inputd: the list 5, Shift+H, Super+Shift+6 did not leave just the last one"
fi
type_text "touch /home/root/e5"
mon "sendkey shift-h" "sendkey meta_l-shift-6"
type_text $'f\n'
if wait_file /home/root/e5Hf 10; then
    pass "console: 5 and Shift+H typed, Super+Shift+6 did not (/home/root/e5Hf)"
else
    fail "console: no /home/root/e5Hf after e, 5, Shift+H, Super+Shift+6, f"
fi
wait "$holder"

# 6. The desktop.
if wait_file /usr/bin/desktop 4; then
    devsh "rm -f /home/user/hotkeys-9" > /dev/null
    type_text $'desktop\n'
    if wait_for "ps" 90 orbital; then
        sleep 20
        mon "screendump $ROOT/images/qemu-hotkeys-desktop.ppm"
        mon "sendkey meta_l-9"
        if wait_file /home/user/hotkeys-9 10; then
            pass "desktop: Super+9 ran its command with Orbital in front"
        else
            fail "desktop: Super+9 did not create /home/user/hotkeys-9"
        fi
        devsh "ps" | grep -aq orbital && pass "desktop: Orbital still runs" || fail "desktop: Orbital ended"
    else
        fail "desktop: Orbital did not start"
    fi
else
    echo "SKIP: desktop (the image has no desktop command)"
fi

if grep -aqiE "panicked|kernel panic" "$log"; then
    fail "a panic in $log"
fi
grep -a "hotkeys" "$log" | sed 's/^/  log: /' | tail -20

if [ "$fails" -eq 0 ]; then
    echo "PASS: hot keys ($log)"
else
    echo "FAIL: $fails checks failed ($log)"
    exit 1
fi

# Lab values for scripts that talk to the build server, the test Pi or the
# image server. Host names and addresses are not in the repository: the
# admins keep them on the build server in
#   ${REDOX_LAB_ENV:-~/.config/redox-rpi/lab.env}
# as KEY=value lines (# starts a comment). A variable already set in the
# environment wins over the file.
#
#   REDOX_BUILD_SERVER  IPv4 address of the build server as the Pi sees it
#                       (U-Boot, boot.scr and pkg use it; names do not
#                       resolve everywhere)
#   REDOX_PI            IPv4 address of the test Pi (devshd, pi-test.py)
#   REDOX_HTTP_BASE     base URL of the image server for people, without a
#                       trailing slash, e.g. http://buildhost.lan:8080
#   REDOX_SHELLY_URL    status URL of the Pi's power plug (read only)
#   REDOX_PI_SERIAL     serial console device of the test Pi. Use a stable
#                       name (/dev/serial/by-path/...): ttyUSB numbers change
#                       when the host restarts or another adapter is plugged in
#
# Folders. Each has a default, so lab.env names one only when it is elsewhere:
#   REDOX_LAB_LOGS      serial console logs (serial.log, serial-pi400.log) and
#                       the logs of the nightly's parts: ~/redox/test/logs
#   REDOX_NIGHTLY_DIR   the nightly's own clones: ~/redox/build/nightly
#   REDOX_TOOLCHAIN_CACHE  the pinned toolchain archives:
#                       ~/redox/cache/toolchain
# The build host before 2027 has other folders. Where one of those still
# exists, it stays the default (lab_folder); remove that with the host (#910).
#
# Usage, in a bash script:
#   . "$ROOT/scripts/lab-env.sh"
#   lab_need REDOX_BUILD_SERVER REDOX_PI   # stops with a message if unset

lab_env_file="${REDOX_LAB_ENV:-$HOME/.config/redox-rpi/lab.env}"

# Sets every REDOX_* key from the file that is not already in the
# environment. Only KEY=value lines; the file is not run as a script.
lab_env_load() {
    [ -r "$lab_env_file" ] || return 0
    local line key value
    while IFS= read -r line || [ -n "$line" ]; do
        line="${line%%#*}"
        line="${line#"${line%%[![:space:]]*}"}"
        line="${line%"${line##*[![:space:]]}"}"
        [ -n "$line" ] || continue
        key="${line%%=*}"
        key="${key%"${key##*[![:space:]]}"}"
        value="${line#*=}"
        value="${value#"${value%%[![:space:]]*}"}"
        [[ "$key" =~ ^REDOX_[A-Z0-9_]+$ ]] || continue
        value="${value%\"}"; value="${value#\"}"
        [ -n "${!key:-}" ] || export "$key=$value"
    done < "$lab_env_file"
}

# lab_folder <new> <old>: the default for a folder, see above.
lab_folder() {
    if [ -d "$2" ]; then echo "$2"; else echo "$1"; fi
}

lab_need() {
    local key missing=()
    for key in "$@"; do
        [ -n "${!key:-}" ] || missing+=("$key")
    done
    if [ ${#missing[@]} -gt 0 ]; then
        echo "${0##*/}: ${missing[*]} not set. Set it in the environment or in $lab_env_file (scripts/lab-env.sh); the admins keep that file on the build server." >&2
        exit 1
    fi
}

lab_env_load
[ -n "${REDOX_LAB_LOGS:-}" ] || REDOX_LAB_LOGS="$(lab_folder "$HOME/redox/test/logs" "$HOME/redox-rpi/logs")"
[ -n "${REDOX_TOOLCHAIN_CACHE:-}" ] ||
    REDOX_TOOLCHAIN_CACHE="$(lab_folder "$HOME/redox/cache/toolchain" "$HOME/rpi-project/toolchain-cache")"
REDOX_NIGHTLY_DIR="${REDOX_NIGHTLY_DIR:-$HOME/redox/build/nightly}"
export REDOX_LAB_LOGS REDOX_TOOLCHAIN_CACHE REDOX_NIGHTLY_DIR

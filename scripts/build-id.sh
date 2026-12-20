# shellcheck shell=bash
# The build ID's option part and the manifest's file name
# (docs/versioning.md), sourced by scripts/build-image.sh.
# Host test: scripts/test-build-id.sh.

# build_options_part <keymap> <log server> <build server>
#
# "+o" and four hex digits: a hash of the options that make the image differ
# from a plain build. Nothing without any of them, so a plain build keeps its
# ID. Of the servers only whether one is set counts, never the address: build
# IDs are public, and lab addresses could be guessed from four digits.
build_options_part() {
    local options=""
    [ -z "$1" ] || options+="keymap=$1"$'\n'
    [ -z "$2" ] || options+="log-server"$'\n'
    [ -z "$3" ] || options+="build-server"$'\n'
    [ -n "$options" ] || return 0
    printf '+o%s' "$(printf '%s' "$options" | sha256sum | cut -c1-4)"
}

# manifest_file <directory> <name without .toml> <hash of harddrive.img>
#
# The file for this image's manifest: <name>.toml, or <name>-2.toml,
# <name>-3.toml and so on when the name belongs to another image. A manifest
# of the same image, or one without an image hash (a build that stopped while
# writing it), is replaced.
manifest_file() {
    local file="$1/$2.toml" n=1 other
    while [ -e "$file" ]; do
        other="$(sed -n 's/^"harddrive\.img" = "\(.*\)"$/\1/p' "$file")"
        [ -n "$other" ] && [ "$other" != "$3" ] || break
        n=$((n + 1))
        file="$1/$2-$n.toml"
    done
    echo "$file"
}

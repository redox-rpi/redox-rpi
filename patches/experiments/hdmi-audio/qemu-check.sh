#!/usr/bin/env bash
# Since #617 one driver, bcm2835-audiohwd (experiment sound), serves the
# jack and HDMI; its QEMU check is patches/experiments/sound/qemu-check.sh.
exec "$(dirname "$0")/../sound/qemu-check.sh" "$@"

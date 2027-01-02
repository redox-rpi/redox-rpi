#!/bin/sh
# Daily rotation of the serial console log, without logrotate (needs root).
# serial.log is copied to serial/serial-<date>.log.gz and emptied; the
# logger keeps writing (it opened the file for appending). Archives older
# than KEEP_DAYS are deleted.
KEEP_DAYS=14
dir="$HOME/redox-rpi/logs"
log="$dir/serial.log"
[ -s "$log" ] || exit 0
out="$dir/serial/serial-$(date -u +%Y-%m-%dT%H%M).log.gz"
gzip -c "$log" > "$out" && : > "$log"
find "$dir/serial" -name "serial-*.log.gz" -mtime +$KEEP_DAYS -delete

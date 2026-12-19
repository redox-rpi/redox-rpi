#!/usr/bin/env bash
# Generates the benchmark clips (#1261) on the build host with ffmpeg's own
# test sources: a Mandelbrot zoom with moving noise, so that the encoder
# spends its bits like on camera video. H.264 High, CABAC, 2 B-frames,
# 3 references, 20 s at 30 fps. Also writes the MD5 of the decoded frames.
set -euo pipefail
cd "$(dirname "$0")/recipes/tests/ffmpeg-bench"
mkdir -p clips
clip() { # name size bitrate
    ffmpeg -nostdin -loglevel error -y -f lavfi -i "mandelbrot=size=$2:rate=30" \
        -vf "noise=alls=6:allf=t,format=yuv420p" -frames:v 600 \
        -c:v libx264 -preset medium -profile:v high -b:v "$3" -maxrate "$3" -bufsize "$3" \
        "clips/$1.mp4"
    ffmpeg -nostdin -loglevel error -i "clips/$1.mp4" -f md5 - > "clips/$1.md5"
}
clip 480p 854x480 1500k
clip 720p 1280x720 4000k
clip 1080p 1920x1080 8000k
ls -l clips

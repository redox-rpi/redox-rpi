#!/usr/bin/env bash
# Generates the test clip for vidplay (#1261) on the build host: a moving
# test picture with a running clock. Once a second it flashes white for two
# frames and beeps for as long, so eye and ear can compare.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p clips
ffmpeg -nostdin -loglevel error -y \
    -f lavfi -i "testsrc2=size=1280x720:rate=30" \
    -f lavfi -i "aevalsrc='0.4*sin(2*PI*1000*t)*lt(mod(t,1),0.066)|0.4*sin(2*PI*1000*t)*lt(mod(t,1),0.066)':s=48000" \
    -vf "drawbox=x=440:y=260:w=400:h=200:color=black:t=fill,drawbox=x=440:y=260:w=400:h=200:color=white:t=fill:enable='lt(mod(n,30),2)',format=yuv420p" \
    -t 30 -c:v libx264 -preset medium -profile:v high -b:v 3000k -c:a aac -b:a 128k clips/sync-720p.mp4
ls -l clips

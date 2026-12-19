# Experiment: ffmpeg-bench, video decoding speed

A small ffmpeg 6.0 (H.264 and HEVC decoders only, NEON, threads) and
generated clips as the package `ffmpeg-bench`, to measure software video
decoding ([#1261](https://github.com/redox-rpi/redox-rpi/issues/1261)).

```bash
patches/experiments/ffmpeg-bench/make-clips.sh    # needs ffmpeg with libx264
scripts/build-image.sh --experiment ffmpeg-bench
```

On the Pi, `ffmpeg-bench-run` decodes each clip (854x480, 1280x720 and
1920x1080, 30 fps, 600 frames) with 1 to 4 threads, compares the MD5 of the
decoded frames with the build host's, and decodes once at playback speed
while `ps` shows CPU time and memory.

The clips are a Mandelbrot zoom with moving noise at 1.5, 4 and 8 Mbit/s,
H.264 High with CABAC and B-frames. They are not checked in.

# Experiment: video-plane, video frames on an HVS plane

Shows YUV 4:2:0 frames on an overlay plane of `vc4d`
([#1261](https://github.com/redox-rpi/redox-rpi/issues/1261)). The HVS
converts them to RGB and scales them while it scans them out, so the CPU
only puts each frame into display memory.

It replaces the `vc4d` recipe of experiment [`vc4d`](../vc4d/README.md) with
a newer commit, and adds the test program `yuvshow`
([tools/yuvshow](../../../tools/yuvshow/yuvshow.c)).

```bash
scripts/build-image.sh --experiment vc4d --experiment video-plane \
    --experiment ffmpeg-bench
```

On the Pi:

```bash
yuvshow --pattern                      # still test picture, full screen
yuvshow --pattern --window 640x360+100+100
ffmpeg-bench -v error -nostdin -threads 4 -i /usr/share/ffmpeg-bench/720p.mp4 \
    -f rawvideo -pix_fmt yuv420p - | yuvshow --size 1280x720
```

## What a client has to do

- Formats YUV420, YVU420 and NV12, up to 1920 pixels wide; even sizes.
- All planes of a frame lie in one dumb buffer without gaps: Y, then the
  colour planes. `driver-graphics` in base keeps only the first plane's
  handle and offset of `ADD_FB2`, so `vc4d` works the others out.
- The dumb buffer must be narrower than the screen in its 32-bit pixels
  (a quarter of the frame's width), because `vc4d` keeps screen-sized
  buffers in normal memory, which the HVS cannot read.
- `SET_PLANE` on an overlay plane shows the frame, scaled from the source to
  the destination rectangle. 720 lines and more use BT.709, others BT.601.

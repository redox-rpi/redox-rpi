# Experiment: video-player, a small player on the HVS plane

`vidplay` plays a video file on the console, without a desktop
([#1261](https://github.com/redox-rpi/redox-rpi/issues/1261)). ffmpeg decodes
on the CPU, and the display hardware converts and scales the picture
(experiment [`video-plane`](../video-plane/README.md)). Sound goes to
`/scheme/audio` (experiment `sound`) and sets the pace; without it the system
clock does.

```bash
patches/experiments/video-player/make-clips.sh   # on the host, needs ffmpeg with libx264
scripts/build-image.sh --experiment sound --experiment vc4d \
    --experiment video-plane --experiment video-player
```

On the Pi:

```bash
vidplay /usr/share/vidplay/sync-720p.mp4
```

| Key | Does |
|---|---|
| Space | pause and go on |
| Left, Right | 10 s back, 10 s forward |
| Q, Esc | end |

`--seconds N` ends after N seconds, `--no-audio` leaves the sound out,
`--threads N` sets the decoder's threads (default 4). The last line counts
the frames and says how far the pictures were from the clock; the time there
leaves out the pauses, which have their own number.

A jump goes to the exact time. A file can only be entered at a key frame, so
the player first decodes from the key frame before the target; picture and
sound stand still for that long. With a key frame every 250 frames (x264's
default) this is at most 249 frames. In the last second a jump forward does nothing.

The first line names the formats in the file. A file the player cannot show
ends with `FAIL` and the reason: 10-bit video, more than 1920 pixels each
way (4K), a codec without a decoder. Sound it cannot decode is left out with
a note. Files on a USB stick play from `/scheme/usb0/`
(experiment `usb-fat`).

## Limits

- 8-bit 4:2:0 video up to 1920 pixels each way: H.264, HEVC, MPEG-1, 2 and
  4, VP8 and VP9 in MP4, MKV, WebM, AVI and MPEG-TS. Decoding is software
  only; the 3B+ manages 36 H.264 frames a second at 1080p, the Pi 400 76.
- vc4d chooses BT.601 or BT.709 by the picture's height, not by what the
  file says. Full-range video looks a little too bright and too dark.
- Sound: AAC, MP3, AC-3, E-AC-3, ALAC, Opus, Vorbis, FLAC and PCM.
- Video that a phone marks as turned (upright) is shown as it is stored.
- No subtitles, no choice of the sound track, no window on the desktop.

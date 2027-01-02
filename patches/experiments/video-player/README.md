# Experiment: video-player, a small video player

The package `video-player` has `vidplay`, a video player for the desktop and
the console ([#1261](https://github.com/redox-rpi/redox-rpi/issues/1261)).
ffmpeg decodes on the CPU. Sound goes to `/scheme/audio` (experiment `sound`)
and sets the pace; without it the system clock does.

```bash
patches/experiments/video-player/make-clips.sh   # on the host, needs ffmpeg with libx264
scripts/build-image.sh --experiment rpi-fb --experiment orbital \
    --experiment desktop --experiment sound --experiment video-player
```

or on a card with the desktop: `pkg install video-player`. The launcher reads
its entries at login, so the icon "Video player" appears after the next
login.

## On the desktop

With the desktop running, `vidplay` opens a window (or `--window`): swscale
converts each frame from YUV and scales it into the window. Started from the
launcher's icon, or as `vidplay` without a file, it first shows a list of
folders and video files: Home, SD card (`/scheme/boot`, when `fatfsd` serves
the FAT partition, see [redox-fatfs2](../redox-fatfs2/README.md)), Samples
(the optional package `video-player.clips`) and the whole computer. The
launcher's "open with" also finds it for these file types.

Below the picture is a bar: play/pause, open (back to the file list), the
time, a seek bar to click or drag, full screen.

| Key or mouse | Does |
|---|---|
| Space, a click on the picture | pause and go on |
| Left, Right | 10 s back, 10 s forward |
| Up, Down or +, - | volume 10 louder, 10 softer (shown in the bar as "Vol") |
| F, a double click on the picture | full screen and back (Esc also leaves it) |
| O | the file list |
| Q, Esc | end |

The volume is audiod's, as the tool `volume` sets it; the player changes it
while it runs but does not save it (`volume` does).

In full screen the bar shows while the mouse moves and while the film
stands. At the end the window keeps the last picture; play starts it again.
A file that cannot be played says why in the window.

## On the console

Without the desktop (or with `--console`) each frame goes as YUV 4:2:0 to an
overlay plane of vc4d; the display hardware converts and scales it
(experiment [`video-plane`](../video-plane/README.md), or a `vc4d` pin with
YUV planes). vc4d must be the display driver.

```bash
vidplay /usr/share/vidplay/sync-720p.mp4
```

| Key | Does |
|---|---|
| Space | pause and go on |
| Left, Right | 10 s back, 10 s forward |
| Up, Down or +, - | volume 10 louder, 10 softer |
| Q, Esc | end |

## Both

`--seconds N` ends after N seconds, `--fullscreen` starts the window in full
screen, `--no-audio` leaves the sound out, `--threads N` sets the decoder's
threads (default 4). The last line counts the frames and says how far the
pictures were from the clock; the time there leaves out the pauses, which
have their own number. In the window a line more says how many frames a
second it showed and how long converting and scaling took for each.

A jump goes to the exact time. A file can only be entered at a key frame, so
the player first decodes from the key frame before the target; picture and
sound stand still for that long. With a key frame every 250 frames (x264's
default) this is at most 249 frames. In the last second a jump forward does nothing.

The first line names the formats in the file. A file the player cannot show
ends with `FAIL` and the reason: 10-bit video, more than 1920 pixels each
way (4K), a codec without a decoder. Sound it cannot decode is left out with
a note. Files on a USB stick play from `/scheme/usb0/`
(experiment `usb-fat`).

The window's text uses glyphs of Fira Sans (SIL Open Font License 1.1),
rendered into [`files/font.h`](files/font.h) by
[`tools/glyph-header`](../../../tools/glyph-header):

```bash
cargo run --release --manifest-path tools/glyph-header/Cargo.toml -- \
    .../usr/share/fonts/Sans/Fira/Regular.ttf 17 > patches/experiments/video-player/files/font.h
```

## Limits

- 8-bit 4:2:0 video up to 1920 pixels each way: H.264, HEVC, MPEG-1, 2 and
  4, VP8 and VP9 in MP4, MKV, WebM, AVI and MPEG-TS. Decoding is software
  only; the 3B+ manages 36 H.264 frames a second at 1080p, the Pi 400 76.
- vc4d chooses BT.601 or BT.709 by the picture's height, not by what the
  file says. Full-range video looks a little too bright and too dark.
- Sound: AAC, MP3, AC-3, E-AC-3, ALAC, Opus, Vorbis, FLAC and PCM.
- Video that a phone marks as turned (upright) is shown as it is stored.
- No subtitles, no choice of the sound track.
- In the window the CPU converts and scales; a large window or full screen
  costs more than the picture's own size.

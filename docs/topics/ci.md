# CI and tests

## State

- GitHub Actions boot the kernel in QEMU `raspi3b` on every push and run
  relibc's `sigregs` on Linux.
- Tests on the real Pi go through a shared queue,
  [test-plan.md](../test-plan.md), and `scripts/pi-test.py`; results are in
  [test-reports.md](../test-reports.md).
- Every night at 03:30 UTC the build host builds `main`, tests it on the Pi
  with `scripts/pi-test.py` and makes it the stable network-boot image if it
  passes; a failure goes to the issue "Nightly: main fails on the Pi"
  ([test-plan.md](../test-plan.md#nightly-update)). The Pi may reboot at
  night.
- On a pass, `scripts/update-stable-pi400.sh` builds the same commit for
  the lab Pi 400 (`config/stable-image-pi400.conf`), boots it in QEMU's
  `raspi4b`, then twice over the Pi 400's serial console, and makes it the
  Pi 400's stable image `/srv/tftp/stable-pi400` if all pass. A QEMU fail
  leaves the Pi 400 alone; a fail on the Pi 400 stages the previous image
  again. Both go to the issue "Nightly: main fails on the Pi 400" (#939).
  The Pi 400 has no power plug: if it hangs, a person brings it back. By
  hand, `--no-pi` stops after QEMU, so a pi-tests row boots the image, and
  `--promote <build ID> --row <N>` promotes it after that row passed.
- After it, the images in `config/visit-images.conf` for tests with a
  person at the Pi are built on the build host, never on the Pi
  ([below](#nightly-visit-images)).
- `scripts/pi-test.py --serial-log --crash-log` records the crash output of
  every failed start (#10). `scripts/qemu-raspi3b.sh --data` gives QEMU a
  data partition, so all standard checks also run in QEMU.
- `scripts/pr-order.py` lists the open pull requests in an order they can be
  merged in, with CI, Pi test, patch numbers and conflicts.
- The "Topic pages" job warns when a pull request or a push to main
  changes a topic's files without touching its page here.
  `config/topics.map` maps paths to topics. It is a warning only.
- Every Monday the "Upstream drift" job applies every patch, experiments
  included, on the pinned and on the newest upstream commits
  (`scripts/check-upstream-drift.py`) and updates the issue "Upstream drift
  report": per patch applies, 3-way, already upstream or conflicts, with the
  upstream commits behind each conflict. It never fails.
- The nightly TinyCC VC4 track
  ([#410](https://github.com/redox-rpi/redox-rpi/issues/410)):
  `scripts/tcc-track.sh` builds the fat-boot bootcode with GCC and TCC and
  runs the resim tests; `scripts/tcc-track-pi.py` compares both on the Pi
  over serial. Not gating. `VC4_TOOLCHAIN` names the compiler's folder
  (default `~/redox/cache/vc4-toolchain/prefix`).
- Regression set before a Pi row
  ([#265](https://github.com/redox-rpi/redox-rpi/issues/265), PR #396):
  `scripts/regression-set.py` and `scripts/regression-qemu.sh`, 8 checks in
  QEMU in under 3 minutes with the boot.
- `scripts/pi-test.py` crash details
  ([#10](https://github.com/redox-rpi/redox-rpi/issues/10), PR
  [#74](https://github.com/redox-rpi/redox-rpi/pull/74)): each failed start
  with its program, exit status and kernel crash dump; `--crash-log` writes
  JSON lines.
- Log triage with the local model
  ([#200](https://github.com/redox-rpi/redox-rpi/issues/200),
  [below](#log-triage)).
- Stale packages after an experiment recipe goes away
  ([#773](https://github.com/redox-rpi/redox-rpi/issues/773)):
  `scripts/package-origins.py` cleans a recipe whose recipe, patches or
  rule changed since the last build; the manifest gets
  `[package_origins]`.

## In progress

- [#272](https://github.com/redox-rpi/redox-rpi/issues/272) clippy for our Redox drivers,
  report-only: `scripts/clippy-redox.py --fetch` in the nightly before the
  KPIs, per-crate table in the day's report, baseline in
  `config/clippy-redox-baseline.json` (replaces PRs #355 and #360).
- [#309](https://github.com/redox-rpi/redox-rpi/issues/309) upstream drift: a patch that
  merges 3-way to nothing (already upstream) stopped the script (PR
  [#879](https://github.com/redox-rpi/redox-rpi/pull/879)).
- [#872](https://github.com/redox-rpi/redox-rpi/issues/872) the `exp/*` branches of the
  relibc fork are out of date with `patches/experiments/`.

## Nightly visit images

[#235](https://github.com/redox-rpi/redox-rpi/issues/235). A test with a
person at the Pi should never wait for a build, so the images for such
tests are built every night.

- `update-stable.sh` starts the systemd user unit `redox-visit.service`
  (set up by the admins) when the
  stable image passed or nothing changed since it; not when it failed or a
  test was on the Pi. The unit runs
  [`scripts/build-visit-images.sh`](../../scripts/build-visit-images.sh)
  from the nightly's clone, a unit of its own so the nightly ends as before.
- It builds in its own clone (`visit` in `REDOX_NIGHTLY_DIR`): the stable image's commit,
  or the newest `origin/<branch>` for an image with `ref=`. It never touches
  the Pi, the serial console, `/srv/tftp/redox` or the stable image, and
  makes no release and no package repository.
- An image whose newest build has the same commit and options is not built
  again. Builds still running at the deadline in the config (07:00 UTC)
  are stopped.
- Results: `/srv/tftp/visit/<name>/<build ID>/` (`redox/` with the
  network-boot files of `scripts/netboot.sh` and `manifest.toml`, to copy to
  `/srv/tftp/redox/`; `BUILD_ID`; `visit.txt` with ref, commit and
  options), the link
  `/srv/tftp/visit/<name>/latest`, for `--sdcard` also
  `/srv/tftp/sdcard/redox-rpi-visit-<name>-<build ID>.img.xz` with
  `.sha256`, `.manifest.toml` and `-latest` links. The last 3 stay.
- **Desktop smoke test** ([#261](https://github.com/redox-rpi/redox-rpi/issues/261)),
  for an image with `check=desktop` (today `desktop`): after its network-boot
  build, [`scripts/qemu-desktop-check.sh`](../../scripts/qemu-desktop-check.sh)
  boots it in QEMU raspi3b, runs `desktop` on the serial console, presses
  Enter at Orbital's login window through the QEMU monitor and checks: no
  panic, `orbital` and the launcher still running a minute later, and a
  screenshot that shows the launcher bar (many colours, not the dark text
  console). Report-only: the image counts as built whatever it says. The
  result is the `desktop-check =` line in `visit.txt`; `report.md`, `run.log`,
  `desktop.png` and `console.png` are in
  `/srv/tftp/visit/<name>/<build ID>/desktop-check/`. QEMU's framebuffer is
  the firmware mailbox model, so it checks Orbital, `rpi-fbd`, the launcher
  and the session, not HDMI. It also runs by hand on any desktop image:
  `scripts/qemu-desktop-check.sh --image <harddrive.img>`.
- **For a tester:** `/visit/` on the image server (`index.html` and
  `README.txt`, from `scripts/visit-index.py` after each image): per image
  OK or FAILED, build ID, date, the command to stage it, the SD image with
  its sha256 or why there is none, and the queued rows of
  [test-plan.md](../test-plan.md) whose Image column names
  "nightly visit `<name>`", with what they check.
- `/srv/tftp/visit/status.txt` has one line per image: built, unchanged,
  failed or deadline, with build ID, commit and ref. Log:
  with the nightly's logs. A failure does not touch the nightly.
- **Adding an image:** a line in the config with name, owner topic and the
  `scripts/build-image.sh` options, `ref=<branch>` (a branch of this
  repository) while its experiments are not on main (drop it at the
  merge), `clean=recipes/<path>` for a recipe under `upstream/redox/` to
  remove first, and `--sdcard` where the image boots from the card; if it
  can't, a comment at the end of the line says why (shown on the page). How a test row uses it:
  [test-plan.md](../test-plan.md#nightly-visit-images).

## Image server

SD card images for people are at `/sdcard/` on the image server
(`/srv/tftp/sdcard/`, requirements in
[build-host.md](../build-host.md#what-the-http-server-serves)), laid out for SwiftFlash
([build-server.md](https://github.com/zehrer/SwiftFlashCLI/blob/main/docs/build-server.md),
[#237](https://github.com/redox-rpi/redox-rpi/issues/237)). A tester:

```bash
swiftflash source add redox http://<server>:8080/sdcard/
sudo swiftflash redox:redox-rpi-openfw-3bp
```

**Who owns it:** Build and CI owns what is in the directory and the one
script that writes it ([#625](https://github.com/redox-rpi/redox-rpi/issues/625)).
The HTTP server itself (its setup, the `redox-sdcard-index.path` unit) stays
with the admin session for the build host; its config is not in this
repository.

**How to publish:** every SD image goes in with
`scripts/publish-sdcard.sh <card.img or card.img.xz> --family <family>
[--manifest build/manifests/<image>.toml] [--owner <topic>] [--latest]`,
never by copying into the directory, from any session or script (release
cards, visit images, the Open firmware card). It takes a card from
`scripts/make-sdcard.sh` or any finished card image (firmware-only cards
too), and prints the URL, the sha256 and the SwiftFlash command for the
test row. At the end it checks what `swiftflash redox:<family>` reads
(`scripts/sdcard-check.py`): the `index.json` entry, that the new image is
the family's newest (the one SwiftFlash takes), the checksum against the
file, and the manifest; with the image server's URL in `lab.env`, also
`index.json`, the image and the `.sha256` over HTTP. A failed check stops
with an error: fix it before you send anyone the command.
`scripts/publish-sdcard.sh --check <family>` runs the same check on what is
published, without publishing.

The rules it keeps:

- **Names** `<family>-<version>.img.xz`. The family is the image variant
  (`redox-rpi-<topic>-<variant>`, lower case, no version in it) and the
  version starts with `v<major>.<minor>` (the build ID from `--manifest`
  or `--version`) or a date `YYYYMMDD`. Without a manifest or `--version`
  it takes today's date, then `b`, `c`, … for more builds that day.
- **Never overwrite:** a name that is published already is refused; a new
  build gets a new name. Deleting old builds is fine.
- **Checksum** `<image>.sha256` in `sha256sum` format, of the `.xz`.
- **Manifest** `<image>.manifest.toml` for every image: the build manifest
  from `--manifest` (it must be TOML, `build/manifests/*.toml`), else a
  short one the script writes (family, version, build time, commit, owner,
  sha256).
- **`/.uuid`** on the card's FAT partition: `schemaVersion` 1 and only the
  image block (`id` = family, `version` = the version in the file name,
  `build`, `commit`), never a device or flash UUID. Cards without a FAT
  first partition need `--no-uuid`.
- **`index.json`**, rewritten atomically after each image
  (`scripts/sdcard-index.py`, safe to run by hand): per image file
  `family`, `version` and `date`, plus our own `board`, `commit`,
  `build_id`, `experiments`, `owner` and `rows` (the queued test-plan rows
  that name the family or file). The user unit `redox-sdcard-index.path`
  (set up by the admins)
  rewrites it whenever the directory changes, so a file copied in by hand
  is not hidden: SwiftFlash reads only `index.json` when there is one. Older images get their fields from the
  file name and manifest; `redox-rpi-zero2w-fastnet-db5ea27` has version
  `db5ea27`.
- **`-latest` links** (`--latest`, used by the visit images) are for
  people. `index.json` leaves them out, as SwiftFlash finds the newest build
  itself; `http.server` gives a link the size and Last-Modified of its
  target, so a new target is a new download.
- **ETag:** `http.server` sends none; SwiftFlash then uses Last-Modified
  plus size. `scripts/http-etag-server.py` is the same server with an ETag
  (`"<mtime>-<size>"`). Which server runs is the admins' choice
  ([#436](https://github.com/redox-rpi/redox-rpi/issues/436)).

## Log triage

The build server offers a local language model with an OpenAI-compatible
API (provided by the admins; ask them for the address). It is reachable
from the local network only.

- `tools/log-triage/log-triage.py LOG [--baseline GOOD]` pre-sorts a serial or
  QEMU log: per boot, reached login, panics and faults with line and program,
  failed daemons, first error, hang, lines new against a good log. Markdown
  and JSON; examples in `tools/log-triage/examples/`. Details in its README.
- Regexes find the facts and pick the lines; the model only reads boots that
  did not end clean, about 100–200 lines each (1k–6k tokens).
- Speed: one boot 2–25 s (mostly 5–15 s). The day log
  `serial-2026-11-01T0317.log.gz` (120k lines, 135 boots, 14 not clean) takes
  52 s with 4 boots in parallel; `--no-model` takes 6 s.
- Accuracy on 17 boots checked by hand (a good boot, the netstack hang of
  test 229, a QEMU fault, and the 14 not-clean boots of 2026-11-01):
  reached login 17/17; panics and faults with the right line and program
  16/17 (the sigregs test's 1000 handled faults were blamed on the kernel);
  hangs and boots that stopped early 5/5, no false hang; failed daemons
  right where named. The one-line summary had a wrong cause in 7 of 17
  ("failed to mount, leading to a crash in /tmp/r117"). **Use the facts and
  line numbers, not the reasons.**

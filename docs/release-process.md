# Release process

One session, Config (the role Release in the
[PMP](process/pmp.md#roles); "the build agent" on this page), builds all
release candidates and releases. Feature sessions keep doing their own
development builds. This page says how to ask for a candidate and what
happens until the release.

## Requesting a candidate

Send the build agent a request that names:

- the **branch or commit** to build (a branch is pinned to its commit when
  the build starts);
- the **experiments**, in order (`--experiment <name>` ...); the release
  set is the line "The release set" in
  [config/experiment-combos.conf](../config/experiment-combos.conf), and a
  change to it changes that line too;
- the **image type**: SD card (`--sdcard`), network boot, or Zero 2 W
  network boot (`--zero2w`);
- the **test to run** on the Pi: what to check and what counts as a pass.

Everything a candidate needs must be committed and pushed. The build agent
does not build uncommitted work or edit feature branches.

## Numbering

From v0.4.0 on there is one release per weekly sprint
([PMP](process/pmp.md#sprints-and-weekly-releases)). The version says
whether the week brought something new (the maintainer, 2026-11-08):

- **A release with at least one new feature raises the minor number:**
  v0.4.1 → v0.5.0. A feature is a closed issue of type Feature in the
  release's milestone.
- **A release with only fixes raises the patch number:** v0.4.0 → v0.4.1.
- **After v0.9 comes v0.10**, not v1.0. Version 1.0 is a separate decision
  with its own criteria (an RFC by Requirements).
- **Who decides:** the project lead proposes the number at sprint planning,
  the maintainer confirms it. If a feature lands or drops out by the
  cut-off, the number is fixed at the cut-off, and the week's milestone is
  renamed then (for example `v0.4.1` → `v0.5.0`).
- **Example:** after v0.4.0 the week's milestone started as `v0.4.1`. On
  2026-11-09 the maintainer chose v0.5.0, because the week brings
  features (the game on the desktop, TinyCC, the startup sound); the
  milestone was renamed to `v0.5.0` and the dev tag `v0.5.0-dev` set on
  `main`. The tag `v0.4.1-dev` stays, so builds named `v0.4.1-dev-…`
  remain traceable.
- **A week without a release** (failed candidate, nothing merged) does not
  use up a number: the next week takes it.
- **A fix between two weekly releases** that cannot wait gets the next
  patch number; the weekly release that follows takes the one after.
- **Milestones** are named after the release (`v0.4.1`). The project lead
  creates next week's milestone at planning; open issues of a closed
  milestone move to the next one.

Candidates are named `v<version>-rc<N>`, for example `v0.4.1-rc2`. `N`
only counts up: a rebuild with any change, even one experiment more or
less, gets the next number, and a number is never reused, also when its
candidate failed. A candidate built before the Saturday is allowed; the
Saturday candidate from `main` is the one that is tested for the release.
The release itself has no suffix (see
[versioning.md](versioning.md#release-names)).

## Weekly schedule

| When | Release does |
|---|---|
| Monday, after the release | Opens the checklist `docs/releases/v<version>-checklist.md` from the previous one and the release issue |
| Monday to Friday | Builds early candidates when asked, keeps the checklist's "in the image" table current with what is merged |
| Friday evening | Cut-off: only what the maintainer has merged by then is in |
| Saturday | Builds the candidate from `main` ([Building](#building)), runs the [candidate checks](#candidate-checks), queues the Pi rows and the regression set, drafts the release notes |
| Sunday evening | The person test, if one is due, on the Saturday candidate. The maintainer's OK on the exact commit closes the release and the sprint: the tag `v<version>` and the next development tag at once; the GitHub release follows ([Release](#release)). Monday evening is the fallback |

A release never waits for a feature. If the Saturday candidate fails and
neither a fix nor taking the change out works by the Monday evening
fallback, the week has no release.

## Building

- The build agent builds on the build server in one of the shared build
  clones, which it keeps until the candidate is checked (rule for clones:
  [PMP](process/pmp.md#all-repositories)).
- It checks out the requested commit on a branch `release-v<version>` and
  runs `scripts/build-image.sh --release v<version>-rc<N>` with the
  requested options. No `--allow-dirty`: a candidate must be reproducible
  from its manifest.
- `--release` leaves out the test experiments of
  `config/test-experiments.conf` (diagnostics such as `netstack-watch`)
  and refuses any experiment with a `test-only` file, so a candidate never
  has them; its manifest shows the experiments it has.
- `--release` puts the candidate's name above the login prompt, in
  `/etc/redox-rpi-release` and in the manifest
  ([versioning.md](versioning.md#release-name-in-the-image)), so a booted
  Pi shows which candidate it runs. The first candidate with it is
  v0.3.0-rc2.
- The build waits for other builds on the host (`build/.build-image.lock`).
- `devshd` stays out of candidate and release images.
- Next to each candidate it builds the **network-boot variant** from the
  same commit and options: `scripts/build-image.sh --release-netboot
  --release v<version>-rc<N>` (`config/raspi3bp-release-netboot.toml`: the
  SD image's packages and files, no `devshd`, a 256 MiB filesystem that
  U-Boot can load). Automated rows that need the image a user gets
  (T-SEC-1, T-SEC-2 in
  [v1-test-drafts.md](requirements/v1-test-drafts.md)) run on it over the
  serial console; the test that holds the Pi stages it with
  `scripts/netboot.sh --image upstream/redox/build/aarch64/release-netboot/harddrive.img`.
  Its manifest is `build/manifests/release-netboot-<build ID>-<release name>.toml`. It is
  not published as a download.
- The build ID (`git describe` plus the experiment hash) is shown next to
  the candidate's name, so `v0.3.0-rc2` can be traced to an exact build.

### The release card: a direct card

From v0.6.0 the SD card of a candidate and a release starts straight from
the Pi firmware, without U-Boot ([#324](https://github.com/redox-rpi/redox-rpi/issues/324),
maintainer decision 2026-11-10; Pi 3B+ row 205, Zero 2 W row 415 with
#421). One card serves both boards.

- It is made from the network-boot variant above, which has no `devshd`:
  `scripts/make-sdcard.sh --direct upstream/redox/build/aarch64/release-netboot/harddrive.img --card-root --data-size 0 --family redox-rpi`.
  Partition 1 (FAT) holds the firmware, `kernel8.img` (`tools/rpi-boot-stub`
  with the kernel) and the `initramfs` (the initfs); partition 2 is the root
  filesystem, with 128 MiB free. It is the last partition: on the first
  boot `growfs` grows it to the end of the card, and the board restarts
  once. There is no data partition and no `/scheme/data` on the release
  card from v0.11.0 on ([#1252](https://github.com/redox-rpi/redox-rpi/issues/1252));
  v0.7.1 to v0.10.0 had one as partition 3, and their root did not grow.
- Keyboard layout: release cards are US, so `make-sdcard.sh` runs without
  `--keymap` and `cmdline.txt` has no `KEYMAP=` (maintainer decision
  2026-12-12, #36). Internal cards (lab, test, homenode, visit) pass
  `--keymap de`. The image has no `/etc/keymap` either: `build-image.sh
  --release` refuses `--keymap` (#1089).
- The card's banner and release files say `direct` (`scripts/fw-direct-boot.sh`);
  the build ID is the release-netboot build's.
- The `--sdcard` build and the U-Boot card (`make-sdcard.sh --local`) stay
  as the fallback: if the direct card fails its Pi test and no fix comes
  in time, the maintainer can release the U-Boot card as in v0.5.0.

## Results

Each candidate goes to `/srv/tftp/sdcard/` on the build server, never to
anyone's own computer:

| File | Content |
|---|---|
| `redox-rpi-v<version>-rc<N>.img.xz` | the image, the direct card from `scripts/make-sdcard.sh --direct` ([above](#the-release-card-a-direct-card)), published with `scripts/publish-sdcard.sh <card> --family redox-rpi --version v<version>-rc<N> --manifest <manifest>` ([ci.md](topics/ci.md#image-server)) |
| `redox-rpi-v<version>-rc<N>.img.xz.sha256`, `.manifest.toml` | its checksum and manifest, written by `publish-sdcard.sh` |
| `index.json` | the list SwiftFlash reads, rewritten by `publish-sdcard.sh` (`scripts/sdcard-index.py`); there is no `SHA256SUMS` in `/srv/tftp/sdcard/`, each image has its own `.sha256` |

The image is offered at
`http://<server>:8080/sdcard/redox-rpi-v<version>-rc<N>.img.xz`, so
SwiftFlash or `curl` flashes it straight from there
([netboot.md](netboot.md#sd-card-images-for-download)). Network-boot
candidates are staged with `scripts/netboot.sh` only by the test that holds
the Pi.

## Candidate checks

The build agent runs these on every candidate's published SD image and
writes the results into the release checklist next to the checksum. They
come from the requirements REQ-REL-1 and REQ-REL-5 ([#496](https://github.com/redox-rpi/redox-rpi/issues/496), [#500](https://github.com/redox-rpi/redox-rpi/issues/500),
draft [PR #270](https://github.com/redox-rpi/redox-rpi/pull/270); method
agreed with V&V on 2026-11-08).

- **REQ-REL-1, no remote shell.** The automated Pi rows run the netboot
  image, which has `devshd`, so only these checks look at the SD image
  itself:
  1. Inspection by the build agent. On the direct card the system is the
     `initramfs` in partition 1: the initfs, then the RedoxFS partition of
     `build/fw-direct/harddrive.img`. That is the copy of the
     release-netboot `harddrive.img` (whose hash the card's manifest
     lists) in which `fw-direct-boot.sh` changed only `/etc/issue`,
     `/etc/redox-rpi-release` and `/etc/redox-rpi-manifest` to `direct`.
     `redoxfs-file` reads only GPT images, so check that the `initramfs`
     ends with a byte copy of that copy's RedoxFS partition (partition 3),
     then `redoxfs-file <copy> get /usr/bin/devshd <file>` must fail
     with "No such file or directory", and the string `devshd` must not
     occur anywhere in the card's partition 1, so no init service file
     names it. A control file such as `/usr/bin/ion` must be found. (On a
     U-Boot card, the fallback, the root filesystem is partition 2 of the
     card and partition 3 of the `--sdcard` build's `harddrive.img`.)
     On a `--card-root` card (v0.7.1 on, #786/#843) the root is the card's
     partition 2, rebuilt with free space, so it is no byte copy and the
     initramfs holds only the initfs: skip the `cmp` and check instead that
     the string `devshd` occurs neither in partition 1 nor in partition 2.
  2. In the visit, on the booted SD image: `nc -z -w 3 <pi> 2323` from the
     build host fails, and `ps` on the console shows no `devshd`.
- **Green CI on the commit ([#257](https://github.com/redox-rpi/redox-rpi/issues/257)).**
  A candidate is built only from a commit whose `QEMU boot test` run on
  main passed; the checklist names that run (its URL). While the issue
  "CI: main is red" is open (opened and closed by
  `.github/workflows/ci-main-red.yml`), no candidate is built.

  Since #445 a commit that changes only Markdown or `docs/` starts no
  `QEMU boot test` on push. If the candidate commit is such a commit, the
  build agent starts the run by hand (`workflow_dispatch`) on exactly that
  commit before the build:
  - If the commit is still the head of `main`:
    `gh workflow run qemu-boot.yml --ref main`.
  - If `main` has moved on: a dispatch takes a branch, not a commit, so
    first push a branch to the commit,
    `git push origin <commit>:refs/heads/candidate-v<version>-rc<N>`, then
    `gh workflow run qemu-boot.yml --ref candidate-v<version>-rc<N>`.
    The branch only serves the run; its deletion after the release is the
    maintainer's.

  Check that the run's commit is the candidate commit (`headSha` in
  `gh run list --workflow qemu-boot.yml --event workflow_dispatch --json headSha,url,conclusion`),
  and name that run in the checklist. A manual run does not open or close
  "CI: main is red"; that issue still follows the last push run.
- **REQ-REL-5, fits a 2 GB card:** the uncompressed image
  (`xz -dc <image>.img.xz | wc -c`) is at most 1 800 000 000 bytes.

```bash
# on the build server, in the clone of the candidate build (direct card)
img=/srv/tftp/sdcard/redox-rpi-v<version>-rc<N>.img.xz
hd=build/fw-direct/harddrive.img       # make-sdcard.sh --direct leaves it there
tool=tools/redoxfs-file/target/release/redoxfs-file
d=$(mktemp -d); xz -dc "$img" > $d/card.img
stat -c %s $d/card.img                                  # REQ-REL-5: <= 1800000000
read cs cn < <(partx -g -o START,SECTORS -n 1 $d/card.img)
dd if=$d/card.img bs=512 skip=$cs count=$cn status=none > $d/p1
mcopy -i $d/p1 ::initramfs $d/initramfs
read hs hn < <(partx -g -o START,SECTORS -n 3 $hd)
cmp <(tail -c $((hn * 512)) $d/initramfs) \
    <(dd if=$hd bs=512 skip=$hs count=$hn status=none)  # same root filesystem (not --card-root)
read rs rn < <(partx -g -o START,SECTORS -n 2 $d/card.img)
dd if=$d/card.img bs=512 skip=$rs count=$rn status=none | grep -c -a devshd  # --card-root: must print 0
$tool $hd get /usr/bin/devshd $d/x                      # REQ-REL-1: must fail
$tool $hd get /usr/bin/ion $d/ion                       # control: must work
grep -c -a devshd $d/p1                                 # must print 0
rm -rf $d
```

## Pi test

1. The build agent adds the candidate to the queue in
   [pi-tests queue.md](https://github.com/redox-rpi/pi-tests/blob/main/queue.md): name and build ID, the experiments, the
   download link, the test from the request, and who runs it.
2. The test follows the rules of the queue: it takes the Pi only when
   it is first in the queue, and gives it back afterwards.
3. The results go to [pi-tests reports/](https://github.com/redox-rpi/pi-tests/tree/main/reports) with the build ID,
   and the test moves to "Done" with its result. The evidence of the
   release is collected in `releases/<version>.md` there.
4. A failed candidate stays in "Done" with what failed. The fix comes as a
   new request and a new `rc<N+1>`.

## Release

A candidate that passed its Pi test becomes the release. **The maintainer's
OK on the exact commit closes the release and the sprint** (the maintainer,
2026-11-09). From that moment the next version counts: the tags come first,
everything else follows and holds nothing up. The OK is given in the build
agent's session.

**At the OK, right away:**

1. **Tag** `v<version>` (annotated) on the approved commit and push it.
2. **Development tag:** tag the newest commit on `main` with the next
   development tag (annotated; normally `vX.(Y+1).0-dev`, see
   [versioning.md](versioning.md#development-tags)) and push it, so the
   nightly and every other build from then on name the next release. Tell
   the other sessions to `git fetch --tags`.

**Afterwards, in this order, without holding up the next sprint:**

3. **Release image:** the image of the candidate that passed, not a new
   build. In a copy of its network-boot image only the release name
   changes, from `v<version>-rc<N>` to `v<version>`: in `/etc/issue`,
   `/etc/redox-rpi-release` and `/etc/redox-rpi-manifest`, and in the
   manifest file the `release` line and the image hash. The card is made
   from that copy with `make-sdcard.sh`, with the same options as the
   candidate's card. The build ID stays the same.
   [`scripts/release-from-candidate.sh`](../scripts/release-from-candidate.sh)
   does this, and runs the comparison and the candidate checks below.

   Why: not every package builds byte for byte the same (relibc does not).
   After a new build, the hashes on the card would differ from the published
   package set, and `pkg update` would replace packages on a new card
   ([#1135](https://github.com/redox-rpi/redox-rpi/issues/1135)). Users also
   get exactly the programs that were tested.

   Checks, with the results in the checklist:
   - Every file in the root and the boot partition has the same content,
     mode and owner as on the candidate's card, except those three files
     and `.uuid` in the boot partition. No file is missing or added.
   - The card boots in QEMU and installs a package from the package
     release (step 5), and the hashes of the installed packages are those
     in its `repo.toml`. This check is done before step 6.
   - The [candidate checks](#candidate-checks) run on the card.

   If anything but the name has to change, it is a new build and a new
   `rc<N+1>` with its own tests. The candidate's image, manifest and
   packages are kept until the release is published.
4. **Release notes** in `docs/releases/v<version>.md`, like
   [v0.4.0](releases/v0.4.0.md): status line, what is new, known issues,
   install steps, and "Built from" with the build ID, experiments and
   checksum. "What is new" may link the closed issues of the release's
   [milestone](https://github.com/redox-rpi/redox-rpi/milestones).
5. **Package release:** the packages of the candidate's build, published as
   in [packages.md](packages.md#the-releases-package-set) (`--image` for
   the card, `--closure` for the desktop and games) and uploaded as the
   assets of the release `v<version>` of redox-rpi/pkg, `repo.toml` last.
   Note the `repo.toml` hash in the checklist. Its `id_ed25519.pub.toml` must
   be the same as `patches/experiments/pkg-repo/id_ed25519.pub.toml`, the key
   the cards hold.
   **A new minor version** (`v0.11.0`) then gets its
   [channel file](packages.md#the-channel-file): a pull request in
   redox-rpi/pkg adds `channel/v0.11` with the line `v0.11.0`. Without it,
   every `pkg update` and `pkg install` on the new card prints a warning.
6. **GitHub release** `v<version>` with the notes as its text and three
   files of the release image: `redox-rpi-v<version>-pi3bplus.img.xz`,
   `redox-rpi-v<version>-pi3bplus.img.manifest.toml` and `SHA256SUMS`.
7. **One boot on the Pi** of the release image (the renamed network-boot
   image from step 3), queued for the Pi test agent. If it fails, the release
   notes and the GitHub release get a warning, and the fix goes into the
   next release.
   **A patch release** (`v0.11.1`) goes to the cards in use only now, after
   the uploaded packages are checked and this boot passed: a pull request in
   redox-rpi/pkg changes `channel/v0.11` to `v0.11.1`. From its merge on
   (GitHub serves the old file for some minutes more) `pkg update` finds the
   release on every card with v0.11. The maintainer's OK for the release
   covers this change; without a release the file does not change. It only
   moves forward: a bad patch release is followed by a new one.
8. **Close the milestone** `v<version>`; issues still open in it move to
   the next milestone. The release issue is closed with the release link.
9. The `release-v<version>` branch (checklist, candidate notes, release
   notes) reaches `main` by a docs pull request. The README, `ROADMAP.md`
   and the profile README name the new release.
10. **Experiments overview:** [experiments.md](experiments.md) gets the
   release's experiments (section "In the release"), new experiments, and
   those that became default patches, and its "State" line names the
   release.

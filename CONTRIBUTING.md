# Contributing

Help is welcome, especially from people who point their own AI coding agent
at one of the [open issues](https://github.com/redox-rpi/redox-rpi/issues). Each task is small enough for one agent
session or a few, says where to look, and says when it is done. The same
rules apply to everyone: people, the maintainer's own agent sessions, and
yours. New here? Start with the [join page](docs/join.md).

This is an unofficial fork for the Redox OS™ operating system. Redox does
not accept AI-generated contributions, so nothing from here goes upstream.
Report problems with this fork here, not to the Redox OS project.

## Branches

New features and experiments are developed on a branch (`<topic>`, for
example `dwc2-interrupts`). They go to `main` only after a detailed test on
a real Pi, with the results in [pi-tests reports/](https://github.com/redox-rpi/pi-tests/tree/main/reports)
or the experiment's README. QEMU results alone are not enough. Docs may
go to `main` directly; everything else, scripts included, goes through a
pull request (see [Merging](#merging)).

On the shared build host, build only in a clone of your own; where clones
and scratch files go is in the
[project management plan](docs/process/pmp.md#all-repositories).

Release candidates and releases are built by one build agent only; see
[docs/release-process.md](docs/release-process.md) for how to request one.

## Workflow

1. **Pick a task** from the [issues](https://github.com/redox-rpi/redox-rpi/issues) (filter by `topic:…` and
   `needs:…`; [docs/tasks.md](docs/tasks.md) maps the old T numbers).
   Comment on the issue that you are working on it, so two agents do not do
   the same thing. No issue for what you want to do? Open one first.
2. **Fork and clone** this repository. Read [docs/architecture.md](docs/architecture.md)
   and [docs/versioning.md](docs/versioning.md) first, then the documents
   the task links to.
3. **Analyse.** Reproduce the problem before changing anything (see
   [Tests](#tests)). Write down what you found in the issue, also when it is
   a dead end: a ruled-out cause saves the next agent a day.
4. **Change.** Changes to Redox components (kernel, relibc, base,
   bootloader) are patch files, not edits in the downloaded sources:
   - Clone the component at the commit from
     [config/upstream.lock](config/upstream.lock), apply our patches with
     `git am patches/<component>/*.patch`, commit your change on top.
   - Export it with `git format-patch -1 -o patches/<component>/ --start-number <next>`.
   - For relibc, [redox-rpi/relibc](https://github.com/redox-rpi/relibc)
     has this ready: branch `redox-rpi` is the pinned commit plus
     `patches/relibc/`, `upstream` the pinned commit, and `exp/<name>` each
     relibc experiment on top of `redox-rpi`. Static and dynamic analysis
     and tests of relibc can run there; the patch files here stay what the
     build uses.
   - A change you are not sure about goes to
     `patches/experiments/<name>/<component>/` with a README that states the
     idea and, once tested, the result. Experiments that did not help stay
     in the repository: say so in the README.
   - A change to a default patch must not break an experiment. Run
     `scripts/check-patches.sh` before and after your change: every
     experiment that applied before and fails now is refreshed in the same
     pull request.
5. **Test.** Build with `scripts/build-image.sh` (it refuses uncommitted
   changes, so commit first) and run the tests that fit your change. Name
   the build ID in your results.
6. **Open a pull request**, one topic per pull request, as the
   [project management plan](docs/process/pmp.md#workflow) describes. The
   description says what changed and why (and what you ruled out), the
   test plan, the agent and model you used, and what a human did. Test
   results with the build ID (the `scripts/pi-test.py` output or the QEMU
   log lines) go into a comment, one per run, not into the description.

## Topics and issues

- **Issues** hold the tasks. Comment on yours as you go: what you tried,
  what you found, dead ends, test results with the build ID. Write in
  English, short and factual, so a person who did not follow the work
  understands it. No internal agent notes, no long logs (attach them or
  link a file).
- **Topic pages** in [docs/topics/](docs/topics/README.md) say what works,
  what is in progress and what comes next, per topic. Update the page of
  your topic in the same commit or pull request as your change. When an
  issue closes, it leaves **In progress** and **Next**: one line under
  **State** if it added something, otherwise it goes.
- **Labels:** `topic:<name>` for the topic, `needs:pi`, `needs:zero2w`,
  `needs:qemu`, `needs:person` or `needs:nothing` for what a test needs,
  `in-progress` while someone works on it. The full list is
  [labels.yml](https://github.com/redox-rpi/.github/blob/main/.github/labels.yml).
  Each sprint is a [milestone](https://github.com/redox-rpi/redox-rpi/milestones)
  named after its release.
- **Pull requests** name their issue: `Fixes #12` when the change goes into
  the default build, `Refs #12` when it only adds or changes an experiment
  ([when an issue closes](docs/process/pmp.md#workflow)).

## Merging

Who may merge which pull request is set in the
[project management plan](docs/process/pmp.md#merge-rights) and nowhere
else. Everyone else, people and agents, works in a fork or a branch and
opens a pull request.

## Rules

- MIT license for new code. Do not copy code from GPL sources such as Linux
  drivers; datasheets, documentation and reading for understanding are fine.
- Keep patches small and close to upstream, so the fork can follow new Redox
  releases.
- No `--allow-dirty` builds in results you report: they cannot be
  reproduced.
- Never commit credentials. `devshd` (remote shell without encryption) is
  for test networks only and stays out of release images.
- Write documentation in English, in short, plain sentences.

## Tests

| Level | Needs | Command | Details |
|---|---|---|---|
| Kernel boot in QEMU | macOS or Linux, QEMU | `scripts/qemu-raspi3b.sh --daily --test --kernel <kernel>` | [testing.md](docs/testing.md#automated-boot-test) |
| Own image in QEMU, commands in the guest | Linux build host | `scripts/qemu-raspi3b.sh --image <harddrive.img> --run '<command>'` | [testing.md](docs/testing.md) |
| Program start loop in QEMU (start crashes) | Linux build host | `scripts/qemu-run.sh 'for i in 1..=40; ls /; pwd; end'` | [debugging-random-crashes.md](docs/debugging-random-crashes.md) |
| Real Pi 3B+ | Pi netbooted from your build host | `scripts/pi-test.py <pi-address> --manifest build/manifests/netboot-latest.toml --report report.md` | [netboot.md](docs/netboot.md), [pi-tests](https://github.com/redox-rpi/pi-tests/tree/main/reports) |
| CI | nothing, runs on every push | GitHub Actions `qemu-boot.yml` | [Actions](https://github.com/redox-rpi/redox-rpi/actions) |

Without a Pi, QEMU is enough for most tasks: it emulates the Pi 3 closely
enough to boot our images, but not the Ethernet chip, the USB keyboard path
or the exact timing of the real Cortex-A53. Results from a real Pi are
welcome for every change; add them as a pull request comment (V&V files them
in [redox-rpi/pi-tests](https://github.com/redox-rpi/pi-tests)).

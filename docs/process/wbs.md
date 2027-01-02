# Work breakdown structure (WBS)

All the work of the project, as work packages with an owner. The
[PBS](pbs.md) says what we build; the WBS says who does which work.
Status: draft, 2026-11-08; owned by the project lead.

How it is used:

- Each work package below gets one parent issue (label `wp`, issue type
  Task). The owner splits it into smaller issues and attaches them as
  sub-issues, so the issue tree is the detailed WBS.
- Releases are milestones; a work package delivers into several of them.
- A new work package or a change of owner is a pull request to this page.
- Packages owned by "project lead" have no owner yet and are open to a
  contributor who joins ([join page](../join.md)).

## 1 Management and process

| WP | Work | Owner | PBS | Delivers |
|---|---|---|---|---|
| 1.1 | Project management: PMP, WBS, work packages, status, risks and opportunities, reporting | project lead | — | [pmp.md](pmp.md), `STATUS.md`, `risk`/`opportunity` issues |
| 1.2 | Quality management: QMP, process audits, bug analysis, KPIs and dashboard, code quality baseline, merging build and test system PRs ([PMP merge rights](pmp.md#merge-rights)) | Quality | — | `qmp.md`, KPI dashboard |
| 1.3 | Requirements: requirements management plan, IDs, acceptance criteria, trace to issues and tests | project lead (no owner yet) | all | `rmp.md`, `docs/requirements/` |
| 1.4 | Architecture, coding standards and rules, RFC drafts | Quality | all | [architecture.md](../architecture.md), `coding-standards.md`, RFCs |
| 1.5 | Project structure (RFC 0002): split repositories, issues per repository | Quality, project lead | — | [RFC 0002](../rfcs/), migration PRs |
| 1.6 | Community: org profile, join page, Discussions, contributor onboarding | project lead | 5.4 | profile, [join.md](../join.md) |
| 1.7 | Process: process rules in the PMP and its sub-plans, CONTRIBUTING.md, issue and PR templates, labels, rulesets, new-repository setup, RFC procedure, process improvement from sprint reviews | Config | — | [pmp.md](pmp.md) (process parts), [CONTRIBUTING.md](../../CONTRIBUTING.md) |

## 2 Platform development

| WP | Work | Owner | PBS | Topic page |
|---|---|---|---|---|
| 2.1 | Boot chain and console: firmware config, U-Boot, boot menu, bootloader, boot time, serial console, init and login | project lead (no owner yet) | 2.1.1, 2.1.3–2.1.5, 2.3.1, 2.4.6, 2.5.1 | [boot](../topics/boot.md) |
| 2.2 | Kernel stability: start crashes, signals, memory, SMP, chaos test | RedoxCore | 2.2.1 | [stability](../topics/stability.md), [chaos](../topics/chaos.md) |
| 2.3 | relibc on aarch64 | RedoxCore | 2.4.1 | [relibc](../topics/relibc.md) |
| 2.4 | Storage: SD card driver, RedoxFS | project lead (no owner yet) | 2.3.3, 2.4.3 | [sdcard](../topics/sdcard.md) |
| 2.5 | USB: host driver, hubs, input, hotplug, mass storage | IO | 2.3.2 | [usb](../topics/usb.md) |
| 2.6 | Firmware interface and CPU clock | project lead (no owner yet) | 2.3.8 | [firmware](../topics/firmware.md) |
| 2.7 | Network and time: Ethernet drivers, netstack, Wi-Fi, IPv6, NTP, time zones, SSH | Network | 2.3.4, 2.3.5, 2.4.2, 2.4.4, 2.5.6 | [network](../topics/network.md), [time](../topics/time.md) |
| 2.8 | Peripherals and smart home: GPIO, I2C, SPI, RTC | project lead (no owner yet) | 2.3.9 | [gpio](../topics/gpio.md) |
| 2.9 | Graphics: framebuffer, display driver vc4d, desktop | Graphics | 2.3.6, 2.3.7, 2.5.4 | [graphics](../topics/graphics.md) |
| 2.10 | Audio: PWM driver, audio server | IO | 2.3.10, 2.4.5 | [audio](../topics/audio.md) |
| 2.11 | Developer tools on the Pi: TinyCC | Development | 2.5.3 | [tcc](../topics/tcc.md) |
| 2.12 | Assistant (local language model) | project lead (no owner yet) | 2.5.5 | [assistant](../topics/assistant.md) |
| 2.13 | Open-source VPU firmware | Firmware | 2.1.2 | [open-firmware](../topics/open-firmware.md) |
| 2.14 | Timers and DMA | project lead (no owner yet) | 2.3.11 | [dma](../topics/dma.md), [time](../topics/time.md) |
| 2.15 | TinyCC VC4 backend in [redox-rpi/tinycc](https://github.com/redox-rpi/tinycc): own compiler for the VPU, to understand the VPU and own the toolchain; not used for the firmware build yet (GCC stays) | Development | 2.1.2 | [tcc](../topics/tcc.md), tinycc [docs/vc4-decisions.md](https://github.com/redox-rpi/tinycc/blob/main/docs/vc4-decisions.md) |

### 2.15 TinyCC VC4: quality track

Decided by the maintainer on 2026-11-13. These rules are written down only
here; the QMP and the [PMP](pmp.md#merge-rights) link to them.

1. **Two tracks.** Everything shipped (releases, and later firmware images)
   is built with GCC (vc4-elf-gcc), and the release notes say so. TCC is a
   nightly track: not gating, reported in the KPIs. A red TCC track never
   blocks a release or the promotion of the stable image.
2. **CI in redox-rpi/tinycc** (Build). Every PR runs native
   `make test`, `make test` with `-DTCC_LOOP_ROTATE` passed to both stages of
   `tccb`, and the VC4 tests that need no simulator (`tests/vc4`: enc, asm,
   bootcode-build `LINK=tcc`). It runs on GitHub-hosted runners, never
   self-hosted. The vc4 toolchain is built once and published as a release
   asset ([redox-rpi/vc4-toolchain](https://github.com/redox-rpi/vc4-toolchain)).
   The simulator is our fork [redox-rpi/resim](https://github.com/redox-rpi/resim)
   (MIT). Until CI builds it, the simulator tests (abi-sim, fat-sim) run
   on the build host (nightly track, and before a PR).
3. **Nightly TCC track** (Build, Test). Open firmware
   `fat-boot` is built with GCC (G) and TCC (T) from pinned commits (tinycc
   `vc4`, `fat-boot` and the GCC version in the manifest), and the resim tests
   run on both. On the Pi, right after the nightly's own reset and through
   the Pi test agent's flow, G and T are loaded over serial with the monitor
   (`l` and `chain`) and run the same commands. Nothing is written to the
   selector card unattended. **Pass:** T gives the same replies and crc32
   as G, compared after removing the banner and `BUILD_ID` line and all
   time-dependent values (`fl` timings, mbox counters, udelay values).
4. **Differential tests** (TinyCC VC4). Every week, random programs
   (csmith, limited to the supported subset) are compiled by host gcc and
   by vc4-tcc and run in resim, outside the nightly window. Every mismatch
   is reduced to a minimal case and becomes an issue with a test in
   `tests/vc4`.
5. **KPIs** (Quality, on the KPI dashboard). TCC track pass rate over 14
   nights, size T/G (`bootcode.bin`) and speed T/G (`fl START.ELF`) to watch, csmith
   programs and mismatches per week, and open TCC VC4 bugs by severity.
6. **Bugs.** A failure in the TCC track is a normal bug owned by TinyCC
   VC4, with the QMP's severity and flaky rules.
7. **Switching to TCC.** Criteria are set once the open firmware is in a
   release and has run stably with the TCC build over a longer time. Until
   then, size and speed are KPIs to watch, with no limit and no target. The
   linker.ld hard limits (bss end, trampoline size) stay as checks in
   bootcode-build `LINK=tcc`.
8. **Upstream sync** (TinyCC VC4). Every week the `upstream-sync`
   workflow in redox-rpi/tinycc test-merges upstream TinyCC `mob`
   (repo.or.cz) into `main`, runs the CI of point 2 on it and offers the
   result as a PR "upstream sync YYYY-Www"; a conflict becomes an issue.
   It never merges: the maintainer merges like any code PR, with a merge
   commit. The aarch64 TCC-on-Redox track uses the same fork, so arm64
   changes are flagged in the PR. How it works: tinycc
   [docs/vc4-decisions.md](https://github.com/redox-rpi/tinycc/blob/main/docs/vc4-decisions.md).

## 3 Boards

| WP | Work | Owner | PBS | Topic page |
|---|---|---|---|---|
| 3.1 | Pi Zero 2 W and the other BCM2837 boards (3B, 3A+) | project lead (no owner yet) | 1.2, 1.3 | [zero2w](../topics/zero2w.md) |
| 3.2 | Pi 4 family (BCM2711), [#299](https://github.com/redox-rpi/redox-rpi/issues/299) | project lead (no owner yet) | 1.4 | [pi400](../topics/pi400.md) |
| 3.3 | Pi 5 family (BCM2712, RP1) | project lead (no owner yet) | 1.5 | [boards](../topics/boards.md) |

## 4 Verification and validation

| WP | Work | Owner | PBS | Delivers |
|---|---|---|---|---|
| 4.1 | Test standards, test plan, regression set | Test | — | `test-standards.md`, [pi-tests queue.md](https://github.com/redox-rpi/pi-tests/blob/main/queue.md) |
| 4.2 | Automated Pi tests and the Pi queue, special tests, person tests prepared | Test | 3.3 | Pi rows, [pi-tests reports/](https://github.com/redox-rpi/pi-tests/tree/main/reports) |
| 4.3 | Test lab: more boards, no card swaps | Test | 3.3 | [boards](../topics/boards.md) |
| 4.4 | Log triage of test and nightly logs | Test | 3.2, 3.3 | triage notes in issues |

## 5 Build, CI and release

| WP | Work | Owner | PBS | Delivers |
|---|---|---|---|---|
| 5.1 | Reproducible build, upstream pin, drift check, rebases | Build; RedoxCore (upstream state) | 3.1 | [versioning.md](../versioning.md) |
| 5.2 | CI, nightly, image server, network boot server | Build | 3.2, 3.4 | [topics/ci.md](../topics/ci.md) |
| 5.3 | Release candidates and releases | Config | 4.1, 4.2 | [release-process.md](../release-process.md) |
| 5.4 | Package repository and prebuilt programs | Config | 2.4.7 | package repo |

## 6 Documentation

| WP | Work | Owner | PBS | Delivers |
|---|---|---|---|---|
| 6.1 | User guide and getting started | project lead, with each topic owner | 5.1 | [user-guide.md](../user-guide.md) |
| 6.2 | Topic pages | each topic owner | 5.2 | [topics/](../topics/README.md) |

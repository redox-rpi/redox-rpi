# Topics

One page per topic: what works, what is being worked on, what comes next.
The tasks themselves are [GitHub issues](https://github.com/redox-rpi/redox-rpi/issues), labelled `topic:<name>`.
Whoever works on a topic keeps its page current, in the same commit as the
change ([CONTRIBUTING.md](../../CONTRIBUTING.md#topics-and-issues)).

| Topic | Page | Issues |
|---|---|---|
| Start crashes, kernel and signal bugs | [stability.md](stability.md) | [topic:stability](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Astability) |
| Chaos test (fault injection, part of stability) | [chaos.md](chaos.md) | [topic:stability](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Astability) |
| relibc on aarch64 | [relibc.md](relibc.md) | [topic:relibc](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Arelibc) |
| SD card | [sdcard.md](sdcard.md) | [topic:sdcard](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Asdcard) |
| USB | [usb.md](usb.md) | [topic:usb](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Ausb) |
| Network | [network.md](network.md) | [topic:network](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Anetwork) |
| Time | [time.md](time.md) | [topic:time](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Atime) |
| Firmware interface | [firmware.md](firmware.md) | [topic:firmware](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Afirmware) |
| Boot | [boot.md](boot.md) | [topic:boot](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Aboot) |
| System update with `pkg`, A/B boot slots (design) | [system-update.md](system-update.md) | [#1512](https://github.com/redox-rpi/redox-rpi/issues/1512), [topic:boot](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Aboot) |
| Pi Zero 2 W | [zero2w.md](zero2w.md) | [topic:zero2w](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Azero2w) |
| Pi 400 and the Pi 4 family (plan) | [pi400.md](pi400.md) | [#299](https://github.com/redox-rpi/redox-rpi/issues/299), [topic:boards](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Aboards) |
| More boards (Pi 4, Pi 5) and the test lab | [boards.md](boards.md) | [topic:boards](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Aboards) |
| CI and tests | [ci.md](ci.md) | [topic:ci](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Aci) |
| Smart home, MQTT | [smarthome.md](smarthome.md) | [topic:smarthome](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Asmarthome) |
| GPIO, I2C and other Pi peripherals | [gpio.md](gpio.md) | [topic:gpio](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Agpio) |
| Graphics (effort analysis) | [graphics.md](graphics.md) | [topic:graphics](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Agraphics) |
| GPU stack of the Pi 3 family (part of graphics) | [graphics-pi3-gpu.md](graphics-pi3-gpu.md) | [#664](https://github.com/redox-rpi/redox-rpi/issues/664), [#1113](https://github.com/redox-rpi/redox-rpi/issues/1113) |
| Vulkan on the Pi 400 (part of graphics) | [graphics-vulkan.md](graphics-vulkan.md) | [#1548](https://github.com/redox-rpi/redox-rpi/issues/1548) |
| Assistant, local language model (effort analysis) | [assistant.md](assistant.md) | [topic:assistant](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Aassistant) |
| Native C compilers (TinyCC, QBE) | [tcc.md](tcc.md) | [topic:tcc](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Atcc) |
| Audio (plan) | [audio.md](audio.md) | [#250](https://github.com/redox-rpi/redox-rpi/issues/250), [topic:audio](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Aaudio) |
| Quality: test coverage, regressions, known issues | [quality.md](quality.md) | [topic:quality](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Aquality) |
| DMA | [dma.md](dma.md) | [#21](https://github.com/redox-rpi/redox-rpi/issues/21), [topic:dma](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Adma) |
| Applications and ported software (own repository, packages) | [apps.md](apps.md) | [redox-rpi/apps](https://github.com/redox-rpi/apps/issues) |
| WebAssembly apps (wasm32-wasip1, wasmtime) | [wasm.md](wasm.md) | [#1377](https://github.com/redox-rpi/redox-rpi/issues/1377) |
| Open-source VPU firmware (experiment, own repository) | [open-firmware.md](open-firmware.md) | [topic:boot](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Aboot) |
| Smart home: MQTT, Home Assistant | no topic page yet; user guide [smarthome.md](../smarthome.md) | [topic:smarthome](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Asmarthome) |
| Verification and validation: Pi tests, regression set | no topic page; queue and reports in [redox-rpi/pi-tests](https://github.com/redox-rpi/pi-tests) | [topic:verification](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Averification) |
| Process rules | no topic page; the rules are in [docs/process/](../process/pmp.md) | [topic:process](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aopen+label%3Atopic%3Aprocess) |

Each page has the same sections: **State** (on `main` and tested on a real
Pi), **In progress** (branch, experiment, Pi test number), **Next**
(issues) and **Later** (wish list).

[pr-triage.md](pr-triage.md) is not a topic page: it is a dated report
(2026-11-12) on the old open pull requests.

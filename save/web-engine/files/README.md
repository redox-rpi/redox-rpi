# save/web-engine/files (#1229)

Saved when the build host was freed. Nothing here is built by CI.

- `servo-webview-min/`: Servo feasibility build (parked, see #1229).
  - `webview-min.patch`: the only change to the Redox Servo fork
    (gitlab.redox-os.org/redox-os/servo, branch redox-0.7.0, c5aff46ed): adds the workspace member.
  - `servo-redox/ports/webview-min/`: the minimal libservo embedder (winit), untracked in that fork.
  - `servo-build.sh`: cross build for aarch64-unknown-redox, no JIT
    (uses willnode's surfman/webrender/winit Redox forks and a sysroot of unpacked Redox packages).
  - `awslc-cpuid-stub.c`: stub linked in for aws-lc.
  - `mozjs-test/`: SpiderMonkey (mozjs) alone, builds and runs in QEMU.
- `qemu-scripts/`: headless QEMU runs of the Blitz webview demo and of boa.
  The packaged QEMU check is `scripts/qemu-webview-check.sh` in redox-rpi/apps (PR #15).

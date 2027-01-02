# Release & CI: loose scripts

Saved before the build host was replaced (2027-01-02). Not maintained, not
meant for main. Most scripts expect to be started in a release clone of
redox-rpi on the build server (they `cd` to it) and write logs next to
themselves. The release steps themselves are in
[docs/release-process.md](../../docs/release-process.md) and the checklists
in [docs/releases/](../../docs/releases/).

- Release candidates and releases: `rc*-*.sh`, `rel*.sh`, `rc3-build.sh`,
  `rebuild-1190.sh` (rebuild a card from a manifest, #1190),
  `release-from-candidate.sh` (turn a tested rc card into the release card,
  only renamed), `tester-check.sh` (checks a card for keys, tokens and
  private names; the name patterns come from a local file, see line 48),
  `fit-rc1.sh`, `trial0101.sh`, `soak*.sh`.
- Packages: `pkg-prerelease.sh`, `pkg-add-libs.sh`, `pkg-rc1.sh` (GitHub
  token on stdin, never in the file), `pkgfix/`.
- QEMU checks for single issues: `*-qemu.sh`, `ns-*.sh` (netstack, #1293),
  `clk*.sh` and `clkq.py` (#1294), `hang/` (pkg install hangs, #1293),
  `pkg-lost-packet/pkg-lost-packet.py` (the v0.11.0 checklist's lost-packet
  check), `grow.py` (#1252), `exit-*.sh`, `keymap1096.sh`, `k1089.sh`.
- Upstream test suites on main (#1393): `ut/` (`run-basic.sh`,
  `run-wasi.sh`, `osmk.py` rebuilds os-test .out files from the serial log,
  `oscmp.py` compares with the x86 results). The local experiment
  `upstream-tests` (acid-bins, os-test-bins, runner scripts) was not kept;
  its runner is described in #1393.
- `upstream-survey/drift.md`: patch drift survey against upstream.

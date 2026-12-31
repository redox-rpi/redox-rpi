# Network: loose test tools

Saved before the build host was replaced (2026-12-31). Not maintained, not
meant for main. Each file says in its first lines what it does.

- `host/`: run on the host next to a Pi or QEMU, for example `tos-check.py`
  (#1737), `conn-check.py` (#1325), `ra-rdnss.py` (#1568), `ack-clock.py`
  (#1293), `line-keeper.py` (#1291), `backlog-clients.py` (#1269).
- `qemu/`: one-off QEMU runs for single issues. Most expect to be started in
  a redox-rpi checkout. `qemu-relay.sh` is an old copy of
  `scripts/qemu-raspi3b.sh` with a packet relay, used by `host/icmptest.py`,
  `host/pingprobe.py` and `stall2.py`.
- `pi/`: small C programs for Redox, and the steps of the Pi 3 Model B test
  card (#1002, #1033).
- `bt-pair-trial/`: the first pairing trial with TrouBLE (#54); the finished
  code is in `tools/bt`.
- `diag/`: local diagnostic patches for #1272 and #1568.

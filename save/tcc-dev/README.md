# TCC session helper scripts (saved 2027-01-02)

Ad-hoc scripts the TCC session ran in its build clone (from the clone
root, as `logs/<name>.sh`). Not maintained; kept for the handover to the
Development session. `copt1-*.txt` are the QEMU probe and cproc.ion
results of PR #457 (build v0.5.1-dev-99-gf583fb23+x4ca7).

- `cproc-opt.sh <tag>`: build with experiment cproc-qbe, keep the image, boot
  QEMU, run the cproc probes and cproc.ion, stop QEMU (#327, PR #457).
- `cprobe-run.sh`, `cproc-build.sh`, `cproc-test.sh`, `bu-test.sh`: earlier
  cproc/binutils rounds (#327).
- `pkg-rounds.sh`: repeated pkg install/remove rounds in QEMU (#197, PR #402).
- `scanf-*.sh`, `sig-test.sh`, `wp-*.sh`, `sc-test.sh`, `bt-test.sh`: A/B runs
  for #338, #205, #386 and related relibc fixes.
- `tcc-release-build.sh`: release-option build with experiment tcc.
- `rotate-serial-log.sh`, `noop.sh`: small helpers.

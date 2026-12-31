# save/architect/files

Helper scripts of the Architect work package, from the old build host (2026-12-31). Paths are written as $WORK (the work folder). One-off scripts of finished pi-tests rows and PRs; kept for reference.

- tsq.py: stamps each output line of a command with the time since its start (serial timing).
- tl1175.py: boot timeline from stamped serial logs (#1175).
- boot-1175/: the local init DEBUG-log patch and QEMU loop used to measure #1175.
- dead-1212/, eintr-1728/: draft checks and row scripts for #1212, #1222, #1728, #1732 (the final checks are in tools/kerncheck and scripts/regression-set.py).

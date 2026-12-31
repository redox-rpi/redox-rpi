# Saved files (firmware area)

Scripts and reproducers from the build host, kept when it was cleared
(2026-12-31). Not part of any build; paths inside may need adjusting.

## reproducers/ (C, built with tcc on the target or the cross compiler)

| file | for | what |
|---|---|---|
| big2.c, bigcall.c | #1193, #1202 | a service answers into a payload of whole pages without CallFlags::READ |
| lent.c, pay.c | #1216, #1644 | the caller changes or unmaps the payload pages while the service holds the call |
| dead.c, dead2.c, race.c, pollw.c | #1212 | callers of a service that ends or never answers |
| hunt.c | #1212 | repeats a run and reports one that hangs (its helper khp is lost) |
| orphan.c, sleeprace.c, t2w.c | #1116, #1201 | process end, short sleeps and signal races without services |
| tput.c | – | file or TCP throughput in MB/s |

## repro-372/

The #372 and #1116 experiment: `repro372.c` (threads that sleep, with a
watchdog), `repro1116s.c`, `idle1116.c` (scheduler idle cost from the
sched-trace switchlog), and its experiment files.

## tools/

- `qfix.py CARD TAG`: boots a card image twice in QEMU (raspi3b, 4 GiB card
  file, -no-reboot), writes files on root and data, and compares the
  partition table, RedoxFS sizes and MBR (#1262 check).
- `bcard.sh`: builds the rof release card (`build-rof-card.sh --minimal`)
  from a redox-rpi clone and runs `qfix.py` on it.

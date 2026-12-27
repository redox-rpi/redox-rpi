# Experiment: sshd, OpenSSH server instead of devshd

For [#45](https://github.com/redox-rpi/redox-rpi/issues/45). Builds
OpenSSH 10.6p2 (#190) with our own recipe `net/openssh` (it is not in Redox'
prebuilt aarch64 repository) and starts `sshd` on port 22.

Since #1366 the fixes in relibc, ptyd and ion and the user `sshd` with
`/var/empty` are in the default build, so `pkg install openssh` works on a
plain image. This experiment now adds only the package, the host keys at
boot and the service that starts `sshd`. The list below gives the default
patch numbers.

- `91_sshd-keys.service` runs `/usr/lib/redox-rpi/sshd-keys` at boot: it
  makes the host keys that are missing (`ssh-keygen -A`, about 2 minutes in
  QEMU, mostly RSA). With the SD card's data partition mounted
  (`/scheme/data`, network-boot image) the keys are kept there and copied
  to `/etc/ssh`, so they stay the same across boots; otherwise they are made
  in `/etc/ssh`.
- Root logs in with a key only (OpenSSH default `PermitRootLogin
  prohibit-password`); put the public key into
  `/home/root/.ssh/authorized_keys`. Users with a password can log in with
  it.
- `92_sshd.service` starts `/usr/bin/sshd -D -e` (sshd needs its absolute
  path to re-execute itself for each connection).
- The openssh package itself brings a `92_sshd.service` and a pkg trigger,
  so that `pkg install openssh` is enough on other images (#1365). This
  experiment's unit is written after the packages and replaces the
  package's; the trigger (run by init's `40_pkg_trigger` at boot) then
  only makes the ed25519 key and leaves starting sshd to this unit.
- User `sshd` and `/var/empty` for privilege separation: in
  `config/raspi3bp-sdcard.toml` (default).
- relibc `0053` (default): `setitimer(ITIMER_REAL)` and `getitimer` on top of the
  POSIX timer that `alarm()` uses. Without it sshd closes every connection
  ("login grace time setitimer failed").
- relibc `0054` (default): `setgroups` succeeds for root (the kernel has no
  supplementary groups); it returned ENOSYS and the privilege separation
  child exits on that.
- relibc `0055` (default): `poll`/`ppoll` merge entries that repeat an fd into one
  epoll registration (Redox keeps one per fd; the second `EPOLL_CTL_ADD`
  replaced the first). sshd polls its socket twice, for input and output;
  with nothing to write the socket was not watched at all, and the reply
  that opens a session never left.
- relibc `0056` (default): `ld.so` finds a program whose argv[0] starts with "-"
  (a login shell, "-ion"); it looks the program up by argv[0] and stopped
  with "failed to locate '-ion'".
- relibc `0057` (default, #1366): `poll` reports a file that epoll cannot
  watch (a regular file: EPERM) as ready, as on Linux. Before, `ssh host
  cmd > file` stopped with "poll: Operation not permitted".
- SIGCHLD from an exited process without the permission check of `kill()`
  (the pre-authentication child runs as user `sshd`; its SIGCHLD to the
  root parent failed with "Operation not permitted" and `sshd-session`
  waited forever) was base `0040` here; it is default base `0135` since
  redox-rpi#791.
- `recipes/net/openssh/redox-headers.patch`: upstream's `redox.patch` of
  our `redox` pin (e079d707), header fixes only. Upstream's newer one
  removes `setitimer`, `setgroups` and the PTY owner instead of fixing
  Redox, so the recipe keeps its own copy (#1365).
- `recipes/net/openssh/0001`: no `chroot` on Redox (relibc's `chroot`
  always fails with EPERM); the pre-authentication child changes into
  `/var/empty` and drops its privileges to user `sshd`, but keeps the
  whole file system. A Redox namespace could take the place of the
  chroot later.
- `recipes/net/openssh/0002`: a login with a terminal goes on when
  `chown`/`chmod` of the PTY fail with EOPNOTSUPP (ptyd's PTYs have no
  owner or mode); before, `sshd-session` exited at once.
- `recipes/net/openssh/0003`: no `/dev/tty` checks on Redox (#828). Redox
  has no `/dev/tty`; the terminal of a session is the pty whose foreground
  process group it is, which `TIOCSCTTY` sets (relibc `0029`, a default
  patch). Before, every login logged "open /dev/tty failed - could not set
  controlling tty".
- `recipes/net/openssh/0004`: a session with a terminal gets `TTY`, the
  same pty path as `SSH_TTY` (#1147). `/dev/tty` on Redox is
  `/scheme/libc/tty`, which relibc opens through `$TTY`; `login` and
  devshd set it. Before, `sudo` in an SSH session stopped with "a terminal
  is required to authenticate".
- base `0041` and `0046` (a listening socket is readable only when a
  connection waits; several connections can wait) are now one default
  patch, base `0254` (#1269).
- base `0267` (default): when the PTY master closes (the SSH session ends), `ptyd`
  sends SIGHUP and SIGCONT to every process group that was in front on
  that terminal, and `tcgetattr` on it fails with EIO, as on Linux. It
  logs one line per hangup.
- ion `0002` (default): Ion exits (status 129) when its terminal is
  gone. At the prompt it read the dead terminal forever (liner returns an
  empty line at end of file), and any message to the dead terminal
  panicked, e.g. the report that the job ended by SIGHUP: the
  `UNHANDLED EXCEPTION … /usr/bin/ion` after every SSH session. Ion now
  checks the terminal after each read, and a panic hook turns a panic
  while the terminal is gone into exit 129.
- `tools/polltest`: listens on a port and shows whether `poll` reports it
  readable without a connection (base `0254`).

The results below use the experiment's old numbers: relibc `0040`–`0043`
(`0001`–`0004` before 2026-10-30), base `0042`, ion `0001`. Since #1366
they are relibc `0053`–`0056`, base `0267` and ion `0002`.

```bash
scripts/build-image.sh --experiment timesync --experiment rtl8152 --experiment serial-rx --experiment sshd
scripts/qemu-raspi3b.sh --image <harddrive.img> --usb-net    # ssh -p 12222 root@localhost
```

## Results

Work in progress.

- QEMU, `v0.3.0-dev-180-g657818e+x0042` (without relibc `0001`): the
  host keys are made; sshd started by hand listens on port 22 but closes
  every connection: "login grace time setitimer failed". The service
  failed with "sshd requires execution with an absolute path".
- QEMU, `v0.3.0-dev-181-g35d1df3+x0042` (with relibc `0001`): the
  service starts sshd; a connection gets through key exchange, then the
  pre-authentication child stops: `chroot("/var/empty"): Operation not
  permitted`.
- QEMU, `v0.3.0-dev-182-g934d057+x0042` (relibc `0001`, `0002`, OpenSSH
  `0001`): key login is accepted ("Accepted publickey for root"), then the
  session hangs: the SIGCHLD of the `sshd` child is refused (base `0024`).
- QEMU, `v0.3.0-dev-183-g19dcace+x0042` (with base `0024`): no SIGCHLD
  error; after the login sshd queues the session-open reply (type 91) but
  never sends it, and `sshd-session` spins at about half a core (relibc
  `0003`).
- QEMU, `v0.3.0-dev-184-g1d6e2b6+x0042` (with relibc `0003`): **key
  login works**, `ssh root@… 'echo; id; uname -a'` returns the output in
  about 17 s (QEMU, including key exchange). With a terminal (`ssh -tt`)
  the session ends at once: `chmod(/scheme/pty/N, 0600) failed: Operation
  not supported on transport endpoint` (OpenSSH `0002`). The main `sshd`
  process used 10 minutes of CPU in 30 minutes, to be checked.
- QEMU, `v0.3.0-dev-185-g891ef54+x0042` (with OpenSSH `0002`): a login
  with a terminal shows the motd, then `[ld.so]: failed to locate '-ion'`
  (relibc `0004`). Also logged: `ioctl TIOCSCTTY` not implemented, "could
  not set controlling tty".
- QEMU, `v0.3.0-dev-186-g9106a62+x0042` (with relibc `0004`): key
  login, password login (root, with `-o PermitRootLogin=yes` for the test)
  and an interactive shell work: prompt, commands, backspace, `exit`.
  **Ctrl-C does not interrupt** a running program; it does not over devshd
  either: the shell gets no controlling terminal (`ioctl TIOCSCTTY` is not
  implemented in relibc) and no foreground process group, so ptyd has
  no one to send SIGINT to. `ion` panics when the session's PTY goes away
  (after the connection closed).
- relibc logs `madvise`, `getsockopt(IPPROTO_TCP, TCP_NODELAY)` and
  `setsockopt(IP_TOS)` as not implemented; sshd goes on.

## Pi test #59 and the host key fix (2026-10-29)

Pi test #59 (`v0.3.0-dev-187-g0f28c70+x0042`) failed: `ssh-keygen -A -f
/scheme/data` made the keys but could not rename them into place ("Unable to
move … into position"), so sshd had no host keys. Rename does not work inside
a RedoxFS mounted at `/scheme/data` (`mv /scheme/data/a /scheme/data/b` gives
"No such file or directory", also on the stable image; it works in `/tmp`).
QEMU had no data partition, so the other path of the script ran there.

`sshd-keys` now copies the saved keys from `/scheme/data/etc/ssh` to
`/etc/ssh`, lets `ssh-keygen -A` make the missing ones there, and copies new
ones back with plain `cp` (`cp -p` fails: Redox cannot set file times). It
also saves the `mldsa44_ed25519` key of OpenSSH 10. Its exit status says
whether the keys exist.

QEMU, with a 16 MB RedoxFS image mounted as `data` (reproduces the rename
failure): the keys go to the data partition; after deleting `/etc/ssh/ssh_host_*`
the script brings the same keys back (same fingerprints), makes only a missing
key type, exits 0, and SSH login works.

## Pi test #81, CPU and session end (2026-10-30)

Pi test #81 (`v0.3.0-dev-305-g2d679a2+x4ec1`) passed: keys made and kept on
`/scheme/data`, login in 1.3 s, `ssh-session.exp` passes, same fingerprints
after a reset. Notes: `ssh-keyscan` with several types in one call returned
only RSA; `authorized_keys` is lost on a reset (RAM root of the network
image).

After that, in QEMU:

- The listening `sshd` used a whole CPU: `poll` said its socket was readable
  without a connection (base `0041`). With the fix `polltest` waits its 2 s
  timeouts and `sshd` has about 2 s of CPU after 20 logins.
- Every session end aborted the session's Ion (`UNHANDLED EXCEPTION`).
  With base `0042` and the Ion patch, `v0.3.0-dev-402-g787acab+x4ec1`:
  15 sessions (5 dropped at the prompt, 5 dropped 12 s into `sleep 40`,
  5 normal `exit`): 0 exceptions, a `ptyd: pty … hangup` line for each, the
  `sleep` ends with the session, no shell left over.
- Known: a session dropped in the first seconds of a program start leaves
  that program running, because Ion gives it the terminal only after the
  exec, so ptyd does not know its group yet. Experiment `pty-sigint` (#55)
  closes that window.
- Seen now and then, also on devsh: the first start of a large program can
  take about 5 s in QEMU, before `ld.so` runs.

Pi test #101 (`v0.3.0-dev-402-g787acab+x4ec1`, 2026-10-30) passed:
`polltest` waits its 2 s timeouts (5 of 5), `sshd` has 2.9 s of CPU after
22 sessions, 10 killed clients (5 at the prompt, 5 during `sleep 40`) each
give a hangup line with no Ion exception and nothing left over, login in
1.2 s, the keys are kept. Report: `docs/test-reports.md` on main.

## Several connections at once, keys that survive a reset (2026-10-30)

Branch `sshd-keys`, after Pi test #101.

- `ssh-keyscan` with several key types returned only RSA. The host keys
  were all there: each type alone worked. ssh-keyscan opens one connection
  per type at once, and netstack listened with a single smoltcp socket and
  made the next one only at `accept()`, so the other connections were reset.
  Base `0046` gives each listening file 7 spare sockets listening on the same
  endpoint; `accept()` and `poll()` look at them too, and a spare that got a
  connection is replaced. QEMU: `ssh-keyscan -t rsa,ecdsa,ed25519` and the
  default both return all three keys. Bursts fired right after each other
  can miss one: sshd's `PerSourcePenalties` (OpenSSH default) penalises
  connections that never try to log in, as on Linux.
- `authorized_keys` was lost on a reset of the network-boot image (its root
  lives in memory). sshd now also reads
  `/scheme/data<home>/.ssh/authorized_keys` (`AuthorizedKeysFile` in
  `92_sshd.service`), on the SD card's data partition: for root
  `/scheme/data/home/root/.ssh/authorized_keys`. QEMU, with a 16 MB RedoxFS
  mounted as `data`: key login with only that file works, `StrictModes`
  accepts it. The host keys were already kept there (Pi test #101).

Pi test #120 (`v0.3.0-dev-407-g741b667+x4ec1`, 2026-10-30) passed:
`ssh-keyscan` returns 3 keys with and without `-t`; key login with the key
only on the data partition works, also after a reset, with the same host key
fingerprints; `ssh-session.exp` passes. Report: `docs/test-reports.md` on main.

## Controlling terminal, no TODO lines (#828, 2026-11-28)

Every login logged `TODO: ioctl TIOCSCTTY`, "open /dev/tty failed - could
not set controlling tty", "cfsetospeed/cfsetispeed failed", and about 18
`TODO` lines for `madvise` and `getsockopt(IPPROTO_TCP, TCP_NODELAY)`.
Fixed in the default patches, since all programs gain from it:

- relibc `0029`: `TIOCSCTTY` makes the caller's process group the pty's
  foreground group, so ptyd sends Ctrl-C to the session from its start;
  `cfsetispeed`/`cfsetospeed` accept every valid speed (Redox terminals
  have none); `madvise` does nothing for usage advice and `MADV_DONTDUMP`
  (`MADV_DONTNEED` still logs); options of level `IPPROTO_TCP` go to
  netstack.
- base `0152`: netstack maps `TCP_NODELAY` to smoltcp's Nagle switch.
- OpenSSH `0003` (above).

QEMU, `v0.8.0-dev-17-gae146872+x230e`: key login with `ssh -tt`, Ctrl-C
stops `sleep 100` (prompt back after 1 s), no `TODO`, `/dev/tty` or
`cfset` line in the log. The image has no `tty` command.

## Parallel logins use up the memory (#860, 2026-11-30)

A Zero 2 W hung completely after 10 parallel `ssh` connections. Each
connection before the login is `sshd-session` plus its child `sshd-auth`,
about 30 MB together: relibc's `ld.so` gives every process its own copy of
libcrypto (6.3 MB), libc (4.2 MB) and ldns (#853). Ten at once need about
300 MB, all a Zero has free. The kernel's OOM killer then ends whichever
process faults, also `redoxfs`, and after that every open fails with "No
such process".

`92_sshd.service` now passes `MaxStartups=2:50:3`: from 2 connections
waiting for their login sshd drops new ones with 50 % chance, from 3 all of
them. Logged-in sessions do not count.

It also passes `ClientAliveInterval=60`: sshd asks a quiet client every 60 s
and ends the session after 3 missed answers. netstack has no TCP keepalive
(`SO_KEEPALIVE` is ignored), so without it a client that vanished without
closing (Wi-Fi gone, laptop asleep) would leave its session and its memory
on the Pi for good. A client killed with SIGKILL is no such case: the close
reaches sshd and the session ends at once (QEMU, `-tt` and a printing loop
without a terminal).

QEMU with `oomtest hold MIB` (130 MB free, `v0.8.0-dev-41-g98e7f4e0+x230e`):
4 or 10 parallel connections, 3 of them log in, the others are dropped
(`drop connection #3 … Maxstartups`), no `OUT OF MEMORY` line, the system
stays usable. Without the limit, 4 parallel connections at 130 MB free
killed 4 `sshd-auth`, then `redoxfs`.

## OpenSSH 10.6p1 (#190)

`recipes/net/openssh/recipe.toml` replaces upstream's recipe with one for
the 10.6p1 tarball (security fixes; SHA256 from the release notes,
signature checked). Its build part is the same as upstream's. It lists the
three patches above itself: `build-image.sh` copies a folder with its own
`recipe.toml` and its patches as a whole recipe, without adding them to
the list. A new patch here must also go into that list. `0002` is refreshed for 10.6p1, `0001` and `0003` apply
as they are.

Privilege separation: configure finds `sendmsg`/`recvmsg` with
`SCM_RIGHTS` (relibc has them), so fd passing is on and the 10.6 change
for systems without it (GatewayPorts and StreamLocalForwarding forced off)
does not apply. During a login of `user` the root `sshd-session` is only
the monitor; the session, the shell and its commands run as uid 1001, with
and without a PTY.

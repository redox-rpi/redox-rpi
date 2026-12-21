# Packages of an open pull request on a standard image (`testpkg`, `svc`)

[#1344](https://github.com/redox-rpi/redox-rpi/issues/1344). **For tests
only, and only for root.** Not for release cards.

A test of a pull request that changes only packages needs no image of its
own: the standard image stays as it is, and [`testpkg`](../../../tools/testpkg)
installs the packages from a folder on the build host, starts their services
and brings the old state back.

## Use

`testpkg` is in every channel, so the standard image does not need it:

```bash
echo http://<build host>/pkg-pr/1323 > /etc/pkg.d/10_testpkg
pkg --yes install testpkg
testpkg on http://<build host>/pkg-pr/1323
testpkg status
testpkg off
```

| Command | Does |
|---|---|
| `testpkg on <address>` | checks that the channel fits the image, stops the channel's services if they run, installs or updates its packages, compares them with the channel's index, starts the services |
| `testpkg off` | stops the services, updates replaced packages from `back`, removes added ones, compares with the state before, starts the services that ran before |
| `testpkg status` | shows which channel is on, and what it added and replaced |
| `svc start\|stop\|restart <name.service>` | one service file from `/usr/lib/init.d` or `/etc/init.d`, without a reboot |

- `on` with a channel already on does `off` first.
- When `on` fails half way, `off` cleans up: the state before is in
  `/etc/testpkg.toml` until everything is as before.
- With the root in RAM a restart does the same as `off`.

## A channel

A folder with a normal `pkg` repository and one more file, `channel.toml`:

```toml
name = "1323"                       # the pull request, or main
commit = "0123abcd"                 # what the packages were built from
image = "v0.11.0-dev-152-gb99ffe84+x8eba"   # BUILD_ID of the image they fit
packages = ["bluetooth", "bt"]      # to install, or to update if present
services = ["50_bcm2835-btuartd.service", "51_btd.service"]   # to start, in order
back = "http://<build host>/pkg-pr/main"   # optional: the image's own packages
```

- **`image`** must be the running image's `BUILD_ID`
  (`/etc/redox-rpi-release`), else `on` refuses. `--force` turns this into a
  warning.
- **`back`** is needed when the channel replaces a package the image has.
- **One key for all channels of a host.** `pkg` remembers one key per host;
  with a second one it installs nothing and still reports success. `testpkg`
  checks this first. A root that has installed packages from the release
  repository on the same host cannot use a channel there.

## Limits

- **A scheme is visible only in the login that started it.** `svc` runs the
  program in the namespace of the shell, not in `init`'s. That is enough for
  a daemon with its own tool, such as `btd`. It is not enough for a network
  driver, which `netstack` must see. Those need a card root and a restart,
  or a way to start services through `init` (#1344).
- **No new rights.** A program can register a scheme only in a namespace it
  already holds, and `svc` uses the caller's own. It takes only names of
  service files in `init`'s two folders, which only root can write.
- A pull request that changes the kernel, relibc or programs of base itself
  still needs its own image.
- Only `http://` addresses, for the lab network. `pkg` checks the signature
  of the packages; `channel.toml` is not signed.

## Checks

`cargo test` in `tools/testpkg` runs on the build host and in CI. On the
target there is no script yet: the steps above, with the experiment
`bluetooth` and its `fake-hci.py` in QEMU.

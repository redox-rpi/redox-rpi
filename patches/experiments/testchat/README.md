# Experiment: testchat, a test chat for person tests

For [#1373](https://github.com/redox-rpi/redox-rpi/issues/1373): puts
[`tools/testchat`](../../../tools/testchat) into the image, with its launcher
entry ("Test chat"). During a person test the Pi Tests agent on the build host
sends the test steps and reads the person's answers, and every answer carries a
timestamp taken on the Pi and on the host, so a "jetzt" is timed by the Pi's own
clock and no longer depends on Remote Control.

`test-only`: never in a release image (`build-image.sh --release` refuses it).

## Pieces

- `tools/testchat` (Pi side): a plain Orbital window (`orbclient`, no large GUI
  deps) with the steps scrolling at the top, a text field at the bottom and
  quick buttons **Ja** / **Nein** / **jetzt**. A console fallback (`--console`,
  plain stdin/stdout) does the same without a desktop, for the Zero.
- `scripts/testchat.py` (build host): a small LAN daemon plus a CLI the agent
  uses — `serve`, `send`, `wait --timeout`, `history`.

## Running it

On the build host:

    scripts/testchat.py serve --port 7070 --log chat.jsonl
    scripts/testchat.py send "Step 1: press any key"
    scripts/testchat.py wait --timeout 120   # prints the answer as JSON
    scripts/testchat.py history

On the Pi (window, or `--console` on an image without a desktop):

    testchat <build-host> 7070
    testchat --console <build-host> 7070

The host and port may instead come from `$TESTCHAT_HOST` / `$TESTCHAT_PORT` or
from `/etc/testchat.conf` (one line `host port`); the default `10.0.2.2:7070`
reaches the build host from QEMU. The agent sets the real address at test time,
so no lab address is kept in the repository.

## Safety

LAN only and unencrypted, the same stance as `devshd` — for the lab network
during a person test, never on an open network and never in a release image.
Only the chat itself (steps, answers, timestamps) is recorded; no secrets and no
other user text.

## Package (#1344)

`testchat` is also built as a package, so a test card on the standard image can
`pkg install testchat` instead of needing a custom image.

# btd's API: `/scheme/bt`

What the CLI `bt` and the desktop app (#1497 step 10) use to work with Bluetooth. It implements decision 4 of [#1497](https://github.com/redox-rpi/redox-rpi/issues/1497). Everything is text in UTF-8, with one line per item, ending in `\n`.

There is no volume here. The desktop's volume control works in `audiod`, before the sound reaches `/scheme/btaudio`.

## Files

| File | Who | What |
|---|---|---|
| `status` | any user, read | `key value` lines, see below |
| `devices` | any user, read | one line per paired device, see below |
| `events` | any user, read | the change counter, once per change |
| `control` | root and the group `bluetooth` | requests, one at a time |

`status` and `devices` are a snapshot taken when the file is opened. Open them again to read them again.

### `status`

```text
chip on
firmware 344
adapter hci0
baud 921600
connected 1
starts 1
audio 1
changes 17
```

- `chip`: `off`, `starting`, `on` or `failed`.
- `connected`: how many devices are connected.
- `audio`: the number of the device the sound plays to, or `none`.
- `changes`: the change counter, the same number `events` gives.

Fields are only added, never renamed or removed. A reader ignores keys it does not know.

### `devices`

```text
1 classic connected audio headphones Test headset
2 le disconnected - keyboard Test keyboard
```

The fields, separated by single spaces:
1. The number. Requests use it; it is the same number `bt list` shows.
2. `classic` or `le`.
3. `connected`, `disconnected` or `held`. A held device was disconnected on request: btd does not connect it again until `connect` or a restart of btd.
4. `audio` if the sound plays there, else `-`.
5. The kind, as one word: `headphones`, `headset`, `loudspeaker`, `audio-device`, `input-device`, `keyboard`, `mouse`, `gamepad`, `phone`, `computer` or `device`.
6. The name: the rest of the line, as the device gave it.

The file holds no addresses and no keys.

New devices are not in this file. A `pair` request lists them with its own numbers.

### `events`

A read gives the change counter as `<number>\n`. The first read after the open answers at once. After that, a read answers only once the counter has changed; until then it fails with `EAGAIN`, as `control` does.

To wait, use the event queue: `poll` with `POLLIN`, or `/scheme/event` with `EVENT_READ`. After an event, read `events`, then open `status` and `devices` again.

The counter changes when:
- the chip changes state;
- a device connects or disconnects;
- a device is paired, forgotten, held or let go again;
- the sound starts or stops.

`bt events [count] [seconds]` is a small example client.

### `control`

Open it for reading and writing. Only one `control` can be open at a time; another open fails with `EBUSY`. Write one request line, then read answer lines until a line `done` or `error <text>`. Closing the file cancels a request that is still running.

| Request | Answer lines before `done` |
|---|---|
| `scan <seconds>` | the LE devices seen, as `bt scan` prints them, then `scan: N reports` and `scan: N devices` |
| `scan <seconds> classic` | the classic devices found, as `bt scan --classic` prints them, then `inquiry: N devices` |
| `pair` | `device <n> <kind> <name>` per device found, then `choose`. Write `choose <n>`. Then possibly `confirm <six digits>`: write `choose 1` if the device shows the same number, `choose 0` if not. Or `passkey <six digits>`, to be typed on the keyboard. Then `Paired.` |
| `list` | the paired devices, as `bt list` shows them |
| `connect <n>` | `connect: device <n> connected`. For headphones the sound starts there, with an `audio: …` line |
| `disconnect <n>` | `disconnect: device <n> held` |
| `forget <n>` | none |
| `audio <n>` / `audio off` | `audio: <SBC settings>…` / `audio: stopped` |

A request that fails ends with `error <text>`. The text is for the user and holds no address or key.

The two scans are tools for finding a device and show Bluetooth addresses, as `bt scan` always has. The app needs neither: `pair` finds devices itself and shows no addresses.

A device is paired only during `pair`: btd never advertises, so nothing can connect to it otherwise.

## What btd does by itself

- It connects paired devices whenever they show up: after a reboot, after they slept, and after the chip was reset.
- When paired headphones are connected and nothing plays, it starts the stream to them. Then `/scheme/btaudio` opens, and `audio-output bt` (audiod) plays there. So after a reboot, sound plays in the headphones with no command typed.
- After `audio off`, or after the headphones ended the stream themselves, the stream does not start by itself again until the headphones connect again.
- A paired game controller connects by itself when it wakes. btd reads its HID report descriptor and sends its buttons and sticks to inputd as controller events, as for a USB gamepad, so games need nothing else. A controller never sends keys ([#1551](https://github.com/redox-rpi/redox-rpi/issues/1551)).

## Access

- Root, and users in the group `bluetooth`, may use `control`. That is the group's ID as the primary group, or the user named in `/etc/group`. The experiment `bluetooth` puts `user` in the group.
- Any user may read the other files.
- Login gives a user only the schemes in `/etc/login_schemes.toml`; `bt` is on the user's list.

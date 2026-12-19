# RFC 0009: System-wide hot keys through inputd

| | |
|---|---|
| Status | Draft |
| Created | 2026-12-05 |
| Related | [#936](https://github.com/redox-rpi/redox-rpi/issues/936) (hot key service), [redox-rpi/apps#3](https://github.com/redox-rpi/apps/issues/3) (package `hotkeys`), [#917](https://github.com/redox-rpi/redox-rpi/issues/917) (monitor app), [RFC 0008](0008-display-control.md) (display control), [RFC 0005](0005-generic-extensions.md) (generic extensions) |
| Releases | after the decision; not tied to a release |

## Summary

A person wants to press a key combination, for example Super+1, and have
a command run, for example "switch the monitor to the other computer",
at the text console, on the login screen and on the desktop, right after
boot. Redox has no way to do this today.

This RFC proposes a small hook in `inputd`: a new handle,
`/scheme/input/hotkeys`, where a service (root only) registers key
combinations. `inputd` keeps a registered combination from every
program and tells the service it was pressed. All other keys pass
unchanged. The service, the configuration and the commands live outside
`inputd`, in the package `hotkeys` (redox-rpi/apps#3).

## Motivation

- **The first use:** switching the monitor input over DDC/CI (#917) today
  needs the desktop and the monitor app. When the monitor shows another
  computer, the Pi's screen is not visible, so the way back has to work
  blind and from any state of the Pi, including the console and the
  login.
- **More uses:** volume and audio output (#617), brightness, a terminal,
  a screenshot (upstream orbital#72 asks for one). These should not each
  invent their own key handling.
- **Nothing upstream:** Redox has no general hot key service and none is
  planned, as far as we found (issues and merge requests of base, redox,
  orbital, drivers). The nearest items are Orbital-only shortcuts.

## Today

- Keyboard drivers (`usbhidd`, `ps2d`, and `dwc2d` on the Pi) write key
  events to `inputd` as producers. `inputd` passes every event to the
  consumers of the **active virtual terminal** only: the console of that
  VT, or Orbital.
- `inputd` itself watches Super+F1..F12 and switches VTs. It does not
  keep these keys back; the consumer still sees them.
- Orbital has fixed Super shortcuts of its own (Super+Q, Tab, M, Enter,
  the arrows, C, X, V, `[`, `]`, `\`, Num0, F10, F12). It sends other
  Super combinations to its lowest window.
- So a program can only see keys while its own VT is active. Nothing can
  see a key combination system-wide.

## Proposal

### 1. Why inputd

`inputd` is the only place every key passes through, for every VT, from
the first keyboard driver on. A hot key service anywhere else would see
keys only while its VT is active, or would have to read every keyboard
driver itself (see Alternatives).

### 2. The interface

- A service opens `/scheme/input/hotkeys` (read and write).
- **Registering:** it writes its combinations, one per line:
  `<modifiers> <scancode>`, both decimal. The modifiers are a sum of
  1 Shift, 2 Ctrl, 4 Alt, 8 Super (left or right). The scancode is
  orbclient's, as everywhere in `inputd`. A write replaces the handle's
  whole list.
- **Receiving:** when a registered combination is pressed, on any VT,
  `inputd` puts the same line `<modifiers> <scancode>` into the handle.
  The service reads it like a consumer reads events. `EVENT_READ` (and so
  `poll`) works.
- **Consumed, not passed through:** the key's press, its repeats while
  held and its release are taken out of the producer's events before any
  consumer sees them, and before the VT switching code. The rest of the
  same write goes on as before, and the producer is told its whole write
  was taken (`ProducerHandle::write_event` expects that). Taking them out
  is better than turning them into empty events: Orbital logs an
  `EVENT_NONE` as an unexpected event. The modifier keys themselves always
  pass, so a held Super still shows Orbital's shortcut overlay and still
  releases cleanly.
- **Refused:** Super+F1..F12 (VT switching) and the modifier keys cannot
  be registered.
- **Several handles:** each has its own list. If two register the same
  combination, both get the line.

### 3. Who may register

Root only, checked when the handle is opened. A registered combination is
taken from every program, so registering is a system decision. The
service runs as root to open the handle and starts each command as a
configured user (`user = "user"` in `/etc/hotkeys.toml`), not as root
unless the file says so.

### 4. Security: no key logging

- The handle delivers only the combinations its owner registered, and
  only that they were pressed: no other key, no text, no timing of other
  keys.
- To keep it that way, this RFC proposes that a combination **must
  include Super, Ctrl or Alt**. Otherwise a service could register plain
  letters and learn, key by key, what someone types, a password for
  example. (The prototype does not enforce this yet; see Open questions.)
- Only root can open the handle, and root can already read the keyboard
  drivers' output, so the hook adds no new power beyond that.

### 5. Failure modes

- **The service ends or crashes:** its handle closes and `inputd` drops
  its list. From then on its combinations pass through as ordinary keys
  again. A key held at that moment still has its release kept back once.
- **No service, or an old `inputd`:** nothing changes for anyone. A
  service on an OS without the hook gets an error when it opens the
  handle and says so.
- **A command fails** (no monitor with DDC/CI, for example): that is the
  service's business; `inputd` is not involved.
- **`inputd` restarts:** the service's handle breaks; the service has to
  open it again. (Today the init system does not restart `inputd`.)

### 6. VT switching and Orbital

- Super+F1..F12 stay with `inputd`'s VT switching; they cannot be
  registered.
- Orbital's own Super shortcuts are not known to `inputd`. The `hotkeys`
  service refuses them in its configuration, so a hot key never takes a
  window shortcut away. Combinations Orbital passes on to its lowest
  window (Super+1, for example) are free.
- Neither `inputd` nor Orbital uses Ctrl+Alt or Super+Ctrl combinations
  today; an application may, and a hot key takes them from it.

### 7. Upstream fit

The hook is about 150 lines, in its own file (`hotkeys.rs`) with a few
lines in `main.rs`, and changes nothing when no service uses it. It does
not depend on anything Pi-specific. It could be offered upstream as it
is; whether and when is the maintainer's decision, as with every
upstream post.

## Alternatives considered

- **A separate reader of the keyboards:** the keyboard drivers write only
  to `inputd`; a second reader would need every driver (USB, PS/2, the
  Pi's dwc2d) to offer a second output, and could not keep a key from the
  console or Orbital. Rejected.
- **Orbital only:** Orbital could run commands on its own shortcuts. It
  would not work at the text console or before Orbital starts, which is
  exactly where the monitor switch is needed. It could come on top later
  for desktop-only actions.
- **Configuration inside inputd:** `inputd` would read a file and start
  commands itself. `inputd` runs from the initfs, before the root file
  system is there, and starting programs as other users from it would put
  process and user handling into a daemon every key depends on. A crash
  in that code would take all input with it. Keeping only the matching in
  `inputd` keeps it small.
- **Observe instead of consume:** the service sees the combination but
  the key still reaches the program. Simpler, but then Super+1 would also
  reach Orbital's lowest window and the console. Could be a per-line flag
  later if a use needs it.

## Not in this RFC

- The configuration format and the service itself: that is the package
  (apps#3).
- Media keys or a key that Orbital already handles (volume keys): they
  can be registered like any other key with a modifier, but no default
  is proposed here.
- Per-user hot keys, or hot keys only while a given user is logged in.

## Open questions

1. Root only, or root and a group (for example `input`), so the service
   need not run as root?
2. Enforce a modifier (Super, Ctrl or Alt) in `inputd`, as proposed in
   section 4, or leave it to the service?
3. Should `inputd` also refuse Orbital's shortcuts, or is the service's
   check enough?
4. Should a second registration of the same combination fail instead of
   both handles getting it?

## Steps

1. Decision on this RFC.
2. The hook as a base patch in redox-rpi (#936). A prototype exists on
   branch `hotkeys-936` (base patch 0175), held until the decision.
3. The package `hotkeys` in redox-rpi/apps (apps#3): service, recipe,
   default configuration. Ground work is on branch `hotkeys-3`.
4. `ddc set input #N` and steps like `ddc set brightness +10`, so hot keys
   work on any monitor (redox-rpi/vc4d#39).
5. A pi-tests row on the Pi 400 with the HP 27: Super+1 and Super+2 switch
   the monitor input at the console, the login and the desktop; unbound
   keys type normally.
6. Upstream: the maintainer decides whether to offer the hook.

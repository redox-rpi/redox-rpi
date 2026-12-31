# save/audio: files from the Game (Audio & Controller) build clone

Saved when the old build host was cleared (2026-12-31). Not part of the
build; nothing here is used by main.

- `padsend.c`: writes one orbclient controller event (button or axis) to
  inputd's producer, as usbhidd and dwc2d do for a gamepad. Used for the
  QEMU check of the SDL1 joystick driver (#1417, PR #1429), since QEMU has
  no gamepad. Build it with the Redox cross compiler.

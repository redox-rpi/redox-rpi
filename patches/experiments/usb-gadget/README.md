# Experiment: usb-gadget, the Zero 2 W's OTG port as a USB device

For [#422](https://github.com/redox-rpi/redox-rpi/issues/422): over one
cable to a computer, the Zero 2 W offers a serial console first, later a
USB stick and a network adapter. Zero 2 W only: on the 3B+ the controller
sits behind the onboard hub and can only be a host.

**Step 1a (this):** base `0231`.
- New crate `drivers/usb/dwc2-gadget`: the DWC2 controller in device mode, in slave mode (the CPU moves the data through the FIFOs).
  - core reset, forced device mode, full speed;
  - FIFO layout, checked against the controller's FIFO RAM;
  - soft connect;
  - bus reset, enumeration, suspend and resume;
  - SETUP packets;
  - IN and OUT transfers on endpoint 0 and three more endpoints.
- `dwc2d` runs it instead of host mode only when the controller's devicetree node says `dr_mode = "peripheral"`. Every event is logged (`dwc2d: device: ...`).
- Nothing answers the host yet: a computer sees a device appear and then gives up on its descriptor.
- Without `dr_mode = "peripheral"` nothing changes, so the experiment can be in any image.

**Tests:** the crate uses only `core` and `alloc`, with register access behind a trait. `cargo test` runs it on the build host against a model of the controller (`src/model.rs`); QEMU's DWC2 model is host only. In the base source:

    cargo test -p dwc2-gadget --target x86_64-unknown-linux-gnu

**Next steps** (plan in #422):
- 1b: endpoint 0 requests and the CDC-ACM descriptors.
- 1c: the console:
  - the `usb-acm` scheme and a `getty` unit;
  - `overlays/dwc2.dtbo` on the card;
  - `dtoverlay=dwc2,dr_mode=peripheral` for the Zero 2 W.
- 1d: the Zero 2 W row, which needs a cable from its USB port to the build host.

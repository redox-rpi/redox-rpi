# Experiment: usb-gadget, the Zero 2 W's OTG port as a USB device

For [#422](https://github.com/redox-rpi/redox-rpi/issues/422): over one
cable to a computer, the Zero 2 W offers a serial console first, later a
USB stick and a network adapter. Zero 2 W only: on the 3B+ the controller
sits behind the onboard hub and can only be a host.

**Steps 1a and 1b (this):** base `0231`, new crate `drivers/usb/dwc2-gadget`.

- `lib.rs`: the DWC2 controller in device mode, in slave mode (the CPU moves the data through the FIFOs).
  - core reset, forced device mode, full speed;
  - FIFO layout, checked against the controller's FIFO RAM;
  - soft connect;
  - bus reset, enumeration, suspend and resume;
  - SETUP packets;
  - IN and OUT transfers on endpoint 0 and three more endpoints.
- `acm.rs`: a CDC-ACM serial port on it.
  - USB ID `1209:0001`, the pid.codes test ID.
  - Endpoint 0's standard requests, and CDC's line coding and control line state.
  - The descriptors: a communication interface with interrupt IN `0x82`, and a data interface with bulk IN `0x81` and bulk OUT `0x01`.
  - The data on the bulk endpoints.
  - Output is dropped while no program on the host has the port open (DTR off), so a console never waits for a host.
- `dwc2d` runs it instead of host mode only when the controller's devicetree node says `dr_mode = "peripheral"`.
  - Until the console is attached (1c), it echoes what the host sends, behind a greeting when the port is opened.
  - Without `dr_mode = "peripheral"` nothing changes, so the experiment can be in any image.

**Tests:** the crate uses only `core` and `alloc`, with register access behind a trait. `cargo test` runs it on the build host against a model of the controller (`src/model.rs`); QEMU's DWC2 model is host only.
- 28 tests. One of them replays the requests Linux sends when it enumerates a full-speed device and `cdc_acm` opens it.
- To run them, in the base source:

      cargo test -p dwc2-gadget --target x86_64-unknown-linux-gnu

**Next steps** (plan in #422):
- 1c: the console:
  - the `usb-acm` scheme and a `getty` unit;
  - `overlays/dwc2.dtbo` on the card;
  - `dtoverlay=dwc2,dr_mode=peripheral` for the Zero 2 W.
- 1d: the Zero 2 W row, which needs a cable from its USB port to the build host.

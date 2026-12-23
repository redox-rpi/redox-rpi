//! The Bluetooth half of the Pi 3B+ Wi-Fi/Bluetooth chip (BCM43455,
//! CYW43455) over `/scheme/btuart` (driver `bcm2835-btuartd`), in the UART
//! framing of the Bluetooth spec (H4): a packet type byte, then the packet.
//!
//! Used by the daemon `btd` and by the tools `bt` and `legotrain`. The chip starts in ROM
//! without the firmware (build 0); [`chip::up`] loads `BCM4345C0.hcd`, as
//! Linux's btbcm does.

pub mod chip;
pub mod hci;
pub mod host;
#[cfg(target_os = "redox")]
pub mod inputd;
pub mod keys;
pub mod lego;
pub mod pair;
pub mod request;
pub mod rules;
pub mod scan;
pub mod session;
pub mod smp;
pub mod store;
pub mod train;

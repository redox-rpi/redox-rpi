//! The Bluetooth half of the Wi-Fi/Bluetooth chip of the Pi 3B+ (CYW43455,
//! BCM4345C0), the Pi 400 (CYW43456, BCM4345C5) and the Pi Zero 2 W (CYW43436,
//! BCM43430B0) over `/scheme/btuart` (driver `bcm2835-btuartd`), in the UART
//! framing of the Bluetooth spec (H4): a packet type byte, then the packet.
//!
//! Used by the adapter `bcm-hcid` (the chip as `/scheme/hci0`, see
//! [`transport`]), the daemon `btd` and the tools `bt` and
//! `legotrain`. The chip starts in ROM
//! without the firmware (build 0); [`chip::up`] loads the firmware file the
//! chip's subversion names (`BCM4345C0.hcd`, `BCM4345C5.hcd`,
//! `BCM43430B0.hcd`, `SYN43430A1.hcd` on the Zero 2 W), as Linux's
//! btbcm does.

#[cfg(target_os = "redox")]
pub mod adapter;
pub mod avdtp;
pub mod btaudio;
pub mod chip;
pub mod classic;
pub mod l2cap;
pub mod sdp;
pub mod hci;
pub mod host;
pub mod lego;
pub mod loopback;
pub mod pair;
pub mod request;
pub mod rules;
pub mod scan;
pub mod session;
pub mod store;
pub mod transport;
pub mod train;

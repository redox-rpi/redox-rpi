// The ARM clock as the firmware measures it (tag 0x00030047, GET_CLOCK_MEASURED)
// and as it is set (0x00030002), through /scheme/rpi-firmware/property (root).
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::FileExt;
fn ask(tag: u32) -> Option<u32> {
    // size, request, tag, value buffer bytes, request/response code, id, value, end tag
    let msg: [u32; 8] = [32, 0, tag, 8, 0, 3, 0, 0];
    let bytes: Vec<u8> = msg.iter().flat_map(|w| w.to_le_bytes()).collect();
    let mut f = OpenOptions::new().read(true).write(true).open("/scheme/rpi-firmware/property").ok()?;
    f.write_all(&bytes).ok()?;
    // The answer is the message itself, read from offset 0.
    let mut ans = [0u8; 32];
    f.read_at(&mut ans, 0).ok()?;
    let w: Vec<u32> = ans.chunks(4).filter(|c| c.len() == 4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    w.get(6).copied()
}
fn main() {
    let m = ask(0x0003_0047).map(|v| (v / 1_000_000).to_string()).unwrap_or("?".into());
    let s = ask(0x0003_0002).map(|v| (v / 1_000_000).to_string()).unwrap_or("?".into());
    println!("arm measured {m} MHz set {s} MHz");
}

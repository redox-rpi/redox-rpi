//! kernel8.img for the Raspberry Pi firmware: starts the unchanged Redox
//! kernel the way the Redox bootloader does on aarch64, without U-Boot and
//! UEFI (issue #15, README.md).
//!
//! The firmware (or QEMU `raspi3b` with `-kernel`) starts this image at
//! 0x80000 with the MMU off and `x0` pointing to the devicetree. The stub
//! drops to EL1, builds the memory areas from `/memory`, finds the initramfs
//! through `/chosen`, sets up the page tables the kernel expects and jumps to
//! the kernel's entry point with a `KernelArgs` block.
//!
//! The initramfs is the Redox initfs, optionally followed (at the next 4 KiB
//! boundary) by a RedoxFS image that becomes the live disk.

#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::fmt::Write;
use core::panic::PanicInfo;
use core::ptr::{addr_of, addr_of_mut};

const PAGE: u64 = 4096;
const BLOCK_2M: u64 = 2 * 1024 * 1024;
/// Where the kernel finds all physical memory (`PHYS_OFFSET` in the kernel).
const PHYS_OFFSET: u64 = 0xFFFF_8000_0000_0000;
/// Identity-mapped physical memory, as in the bootloader.
const IDENTITY_GIB: usize = 8;
/// Largest kernel the page tables below can map (4 L3 tables).
const KERNEL_MAX: u64 = 4 * BLOCK_2M;
const STACK_SIZE: usize = 128 * 1024;
const ENV_SIZE: usize = 64 * 1024;
/// Room for the copy of the devicetree (a Pi 3 one is about 36 KiB).
const DTB_MAX: usize = 128 * 1024;

// Page table entry bits, the same values as the bootloader (src/arch/aarch64.rs).
const PF_PRESENT: u64 = 1 << 0;
const PF_TABLE: u64 = 1 << 1;
const PF_PAGE: u64 = 1 << 1;
const PF_ACCESS: u64 = 1 << 10;
const PF_NORMAL_WB: u64 = 0b11 << 8; // inner shareable, MAIR index 0
const PF_DEV: u64 = (0b01 << 8) | (2 << 2); // outer shareable, MAIR index 2

/// Where the peripherals at bus address 0x7E00_0000 are for the ARM: on the
/// BCM2837 (Pi 3, 3B+, Zero 2 W) 0x3F00_0000, on the BCM2711 (Pi 4, Pi 400)
/// 0xFE00_0000 (redox-rpi #1372). `boot` reads it from the devicetree before
/// the first output; until then, and without a `/soc` `ranges` entry, it is
/// the BCM2837 one.
static PERIPHERALS: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(BCM2837_PERIPHERALS);
const BCM2837_PERIPHERALS: usize = 0x3F00_0000;
/// The peripherals' address as the VideoCore (and the devicetree's `/soc`)
/// sees it.
const PERIPHERALS_BUS: u64 = 0x7E00_0000;

/// The ARM address of the peripheral at `offset` from 0x7E00_0000.
fn peripheral(offset: usize) -> usize {
    PERIPHERALS.load(core::sync::atomic::Ordering::Relaxed) + offset
}

/// The power management block's watchdog (as in bootwatch, redox-rpi #1513).
const PM: usize = 0x10_0000;
const PM_RSTC: usize = PM + 0x1c;
const PM_WDOG: usize = PM + 0x24;
const PM_PASSWORD: u32 = 0x5a00_0000;
/// The most the 20-bit counter of 16 µs ticks holds: about 16.8 s.
const PM_WDOG_MAX: u32 = 0x000f_ffff;

/// For a try boot the firmware starts the watchdog (`kernel_watchdog_timeout`
/// in `tryboot.txt`) before it starts the stub, and its counter holds at most
/// about 16.8 s (Test 1285). Fed here, the kernel has the whole time again to
/// get to bootwatch in the initfs. Nothing happens when it is not running.
fn feed_boot_watchdog() -> bool {
    unsafe {
        let rstc = core::ptr::read_volatile(peripheral(PM_RSTC) as *const u32);
        if rstc & 0x30 != 0x20 {
            return false;
        }
        core::ptr::write_volatile(peripheral(PM_WDOG) as *mut u32, PM_PASSWORD | PM_WDOG_MAX);
    }
    true
}

/// The ARM address of bus address 0x7E00_0000, from the `ranges` of `/soc`
/// (child address, parent address, size; cell counts from `/soc` and `/`).
fn peripherals_from(fdt: &fdt::Fdt) -> Option<usize> {
    let cells = |path: &str, name: &str, default: usize| {
        fdt.find_node(path)
            .and_then(|n| n.property(name))
            .and_then(|p| p.as_usize())
            .unwrap_or(default)
    };
    let child = cells("/soc", "#address-cells", 1);
    let size = cells("/soc", "#size-cells", 1);
    let parent = fdt.root().cell_sizes().address_cells;
    let entry = child + parent + size;
    if child == 0 || child > 2 || parent == 0 || parent > 2 || size > 2 {
        return None;
    }
    let ranges = fdt.find_node("/soc")?.property("ranges")?.value;
    let word = |i: usize| -> u64 {
        let b = &ranges[i * 4..i * 4 + 4];
        u64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let number = |start: usize, n: usize| (start..start + n).fold(0u64, |v, i| (v << 32) | word(i));
    let words = ranges.len() / 4;
    let mut i = 0;
    while i + entry <= words {
        let (bus, arm, len) = (number(i, child), number(i + child, parent), number(i + child + parent, size));
        if bus <= PERIPHERALS_BUS && PERIPHERALS_BUS < bus + len {
            return usize::try_from(arm + (PERIPHERALS_BUS - bus)).ok();
        }
        i += entry;
    }
    None
}

/// PL011 UART0 (the firmware set it up; `disable-bt` on the Pi 400).
fn uart() -> usize {
    peripheral(0x20_1000)
}

const KERNEL_LEN: usize = include_bytes!(env!("REDOX_KERNEL")).len();

#[repr(C, align(4096))]
struct Aligned<T>(T);

/// The kernel ELF. Its linker script makes the file a flat image: file offset
/// 0 is `KERNEL_OFFSET`, and `.bss` is in the file as zeros. The kernel runs
/// in place, so this memory becomes the kernel's.
#[link_section = ".rodata.kernel"]
static KERNEL: Aligned<[u8; KERNEL_LEN]> = Aligned(*include_bytes!(env!("REDOX_KERNEL")));

#[repr(C, align(4096))]
struct Table([u64; 512]);

// The zero-initialised statics below go to a .data section, not .bss, so
// kernel8.img contains them (see link.ld).

const EMPTY: Table = Table([0; 512]);

#[link_section = ".data.zeroed"]
static mut L0: Table = EMPTY;
#[link_section = ".data.zeroed"]
static mut L1_IDENTITY: Table = EMPTY;
#[link_section = ".data.zeroed"]
static mut L2_IDENTITY: [Table; IDENTITY_GIB] = [EMPTY; IDENTITY_GIB];
#[link_section = ".data.zeroed"]
static mut L1_KERNEL: Table = EMPTY;
#[link_section = ".data.zeroed"]
static mut L2_KERNEL: Table = EMPTY;
#[link_section = ".data.zeroed"]
static mut L3_KERNEL: [Table; 4] = [EMPTY; 4];

#[link_section = ".data.zeroed"]
static mut STACK: Aligned<[u8; STACK_SIZE]> = Aligned([0; STACK_SIZE]);
#[link_section = ".data.zeroed"]
static mut ENV: Aligned<[u8; ENV_SIZE]> = Aligned([0; ENV_SIZE]);
/// The devicetree the kernel gets (#324): a copy inside this image, so it is
/// reserved with the image and page-aligned, and its size is padded with
/// zeros to a multiple of 8. The kernel reads the devicetree as `u32` words,
/// `hwdesc_size / 4` of them (src/startup/mod.rs): with the firmware's own
/// `totalsize`, which need not be a multiple of 4, the end of the strings
/// block fell off and the parse failed with "encountered end of data" (Zero
/// 2 W direct boot, devicetree at 0xf79d700).
#[link_section = ".data.zeroed"]
static mut DTB_COPY: Aligned<[u8; DTB_MAX]> = Aligned([0; DTB_MAX]);

/// Same layout as `KernelArgs` in the kernel (src/startup/mod.rs).
#[repr(C, packed(8))]
struct KernelArgs {
    kernel_base: u64,
    kernel_size: u64,
    stack_base: u64,
    stack_size: u64,
    env_base: u64,
    env_size: u64,
    hwdesc_base: u64,
    hwdesc_size: u64,
    areas_base: u64,
    areas_size: u64,
    bootstrap_base: u64,
    bootstrap_size: u64,
}

#[link_section = ".data.zeroed"]
static mut ARGS: KernelArgs = KernelArgs {
    kernel_base: 0,
    kernel_size: 0,
    stack_base: 0,
    stack_size: 0,
    env_base: 0,
    env_size: 0,
    hwdesc_base: 0,
    hwdesc_size: 0,
    areas_base: 0,
    areas_size: 0,
    bootstrap_base: 0,
    bootstrap_size: 0,
};

/// Same layout as `BootloaderMemoryEntry` in the kernel.
#[derive(Clone, Copy)]
#[repr(C, packed(8))]
struct Area {
    base: u64,
    size: u64,
    kind: u64,
}

const AREA_FREE: u64 = 1;
const AREA_RESERVED: u64 = 3;
const MAX_AREAS: usize = 32;

#[link_section = ".data.zeroed"]
static mut AREAS: [Area; MAX_AREAS] = [Area { base: 0, size: 0, kind: 0 }; MAX_AREAS];
#[link_section = ".data.zeroed"]
static mut AREA_COUNT: usize = 0;

extern "C" {
    static __start: u8;
    static __end: u8;
}

// Entry point. The first 64 bytes are an arm64 Linux `Image` header, so QEMU
// loads the file at text_offset (0x80000) and passes the devicetree in x0,
// as the Pi firmware does.
global_asm!(
    r#"
    .section .text.head, "ax"
    .global _start
_start:
    b       1f
    .word   0
    .quad   0x80000             // text_offset
    .quad   __image_size        // image_size, .bss included
    .quad   0x2                 // flags: little endian, 4 KiB pages
    .quad   0, 0, 0
    .ascii  "ARM\x64"
    .word   0
1:
    mov     x19, x0             // devicetree

    mrs     x1, currentel
    lsr     x1, x1, #2
    cmp     x1, #3
    b.ne    2f
    // EL3: go to EL2 (non-secure, AArch64, HVC enabled)
    msr     cptr_el3, xzr
    mov     x1, #0x5b1
    msr     scr_el3, x1
    mov     x1, #0x3c9          // EL2h, interrupts masked
    msr     spsr_el3, x1
    adr     x1, 2f
    msr     elr_el3, x1
    eret
2:
    mrs     x1, currentel
    lsr     x1, x1, #2
    cmp     x1, #2
    b.ne    3f
    // EL2: go to EL1, the same steps as the bootloader's kernel_entry
    mrs     x1, cnthctl_el2
    orr     x1, x1, #0x3        // timer access from EL1
    msr     cnthctl_el2, x1
    msr     cntvoff_el2, xzr
    mrs     x1, midr_el1
    msr     vpidr_el2, x1
    mrs     x1, mpidr_el1
    msr     vmpidr_el2, x1
    mov     x1, #0x33ff         // no traps
    msr     cptr_el2, x1
    msr     hstr_el2, xzr
    mov     x1, #(3 << 20)      // floating point
    msr     cpacr_el1, x1
    ldr     x1, =0x30d00800     // SCTLR_EL1: MMU and caches off
    msr     sctlr_el1, x1
    ldr     x1, =0xa0000000     // HCR_EL2: EL1 is AArch64, no HVC
    msr     hcr_el2, x1
    mov     x1, #0x3c5          // EL1h, interrupts masked
    msr     spsr_el2, x1
    adr     x1, 3f
    msr     elr_el2, x1
    eret
3:
    mov     x1, #(3 << 20)
    msr     cpacr_el1, x1
    isb
    adrp    x1, {stack}
    add     x1, x1, :lo12:{stack}
    mov     x2, #{stack_size}
    add     sp, x1, x2
    mov     x0, x19
    bl      {main}
4:
    wfe
    b       4b
"#,
    stack = sym STACK,
    stack_size = const STACK_SIZE,
    main = sym stub_main,
);

struct Uart;

impl Write for Uart {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for b in s.bytes() {
            if b == b'\n' {
                putc(b'\r');
            }
            putc(b);
        }
        Ok(())
    }
}

fn putc(b: u8) {
    unsafe {
        // Wait while the transmit FIFO is full.
        while core::ptr::read_volatile((uart() + 0x18) as *const u32) & (1 << 5) != 0 {}
        core::ptr::write_volatile(uart() as *mut u32, b as u32);
    }
}

/// False with `SERIAL=quiet` or `SERIAL=off` in `cmdline.txt` (redox-rpi
/// #619): the stub then prints nothing but a panic and, with `quiet`, one
/// milestone line before it starts the kernel.
static VERBOSE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);

fn verbose() -> bool {
    VERBOSE.load(core::sync::atomic::Ordering::Relaxed)
}

macro_rules! println {
    ($($arg:tt)*) => {{
        if crate::verbose() {
            let _ = writeln!(Uart, $($arg)*);
        }
    }};
}

/// The firmware's system timer (BCM2835 ST_CLO, us since power-on).
fn time_us() -> u64 {
    u64::from(unsafe { core::ptr::read_volatile(peripheral(0x3004) as *const u32) })
}

fn cntpct() -> u64 {
    let count: u64;
    unsafe { asm!("isb", "mrs {}, cntpct_el0", out(reg) count) };
    count
}

/// The value of `SERIAL=` in the command line, if any.
fn serial_level(bootargs: Option<&str>) -> Option<&str> {
    bootargs?
        .split_ascii_whitespace()
        .find_map(|word| word.strip_prefix("SERIAL="))
}

mod fb;

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    VERBOSE.store(true, core::sync::atomic::Ordering::Relaxed);
    println!("rpi-boot-stub: {}", info);
    loop {
        unsafe { asm!("wfe") };
    }
}

fn align_up(x: u64) -> u64 {
    (x + PAGE - 1) & !(PAGE - 1)
}

fn align_down(x: u64) -> u64 {
    x & !(PAGE - 1)
}

fn read_u64_le(addr: u64) -> u64 {
    let mut bytes = [0u8; 8];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = unsafe { core::ptr::read_volatile((addr + i as u64) as *const u8) };
    }
    u64::from_le_bytes(bytes)
}

fn bytes_at(addr: u64, len: usize) -> &'static [u8] {
    unsafe { core::slice::from_raw_parts(addr as *const u8, len) }
}

unsafe fn add_area(base: u64, size: u64, kind: u64) {
    unsafe {
        let count = AREA_COUNT;
        assert!(count < MAX_AREAS, "too many memory areas");
        (*addr_of_mut!(AREAS))[count] = Area { base, size, kind };
        AREA_COUNT = count + 1;
    }
}

/// Adds [base, end) as free memory, minus the ranges in `used` (sorted).
unsafe fn add_free(base: u64, end: u64, used: &[(u64, u64)]) {
    let mut cur = base;
    for &(start, stop) in used {
        if stop <= cur || start >= end {
            continue;
        }
        if start > cur {
            unsafe { add_free_aligned(cur, start) };
        }
        cur = cur.max(stop);
    }
    if cur < end {
        unsafe { add_free_aligned(cur, end) };
    }
}

unsafe fn add_free_aligned(base: u64, end: u64) {
    let (base, end) = (align_up(base), align_down(end));
    if base < end {
        unsafe { add_area(base, end - base, AREA_FREE) };
    }
}

/// Writes environment lines for the kernel and userspace, as the bootloader
/// does ("NAME=value", values in hex with 16 digits).
struct EnvWriter {
    len: usize,
}

impl Write for EnvWriter {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let env = unsafe { &mut (*addr_of_mut!(ENV)).0 };
        let end = self.len + s.len();
        if end > env.len() {
            return Err(core::fmt::Error);
        }
        env[self.len..end].copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

unsafe extern "C" fn stub_main(dtb_addr: u64) -> ! {
    unsafe { boot(dtb_addr) }
}

unsafe fn boot(dtb_addr: u64) -> ! {
    let fdt = unsafe { fdt::Fdt::from_ptr(dtb_addr as *const u8) }
        .unwrap_or_else(|e| panic!("no valid devicetree at {:#x}: {:?}", dtb_addr, e));
    let peripherals = peripherals_from(&fdt);
    if let Some(base) = peripherals {
        PERIPHERALS.store(base, core::sync::atomic::Ordering::Relaxed);
    }
    let serial = serial_level(
        fdt.find_node("/chosen")
            .and_then(|c| c.property("bootargs"))
            .and_then(|p| p.as_str()),
    );
    if matches!(serial, Some("quiet") | Some("off")) {
        VERBOSE.store(false, core::sync::atomic::Ordering::Relaxed);
    }
    let milestone = serial == Some("quiet");
    let watchdog = feed_boot_watchdog();
    println!("rpi-boot-stub: devicetree at {:#x}", dtb_addr);
    if watchdog {
        println!("rpi-boot-stub: the boot watchdog runs (try boot): fed");
    }
    match peripherals {
        Some(base) => println!("rpi-boot-stub: peripherals at {:#x} (devicetree /soc)", base),
        None => println!("rpi-boot-stub: no /soc ranges, peripherals at {:#x}", peripheral(0)),
    }
    let fw_dtb_size = fdt.total_size() as u64;
    assert!(
        fw_dtb_size as usize <= DTB_MAX,
        "devicetree of {} bytes, larger than {} KiB",
        fw_dtb_size,
        DTB_MAX >> 10
    );
    // Copy it before the initramfs move and before the mailbox calls below,
    // which could touch the firmware's copy.
    let dtb_copy = addr_of_mut!(DTB_COPY) as *mut u8;
    unsafe { core::ptr::copy_nonoverlapping(dtb_addr as *const u8, dtb_copy, fw_dtb_size as usize) };
    let fw_dtb_addr = dtb_addr;
    let dtb_addr = dtb_copy as u64;
    let dtb_size = (fw_dtb_size + 7) & !7;
    // Read everything below from the copy as well.
    let fdt = unsafe { fdt::Fdt::from_ptr(dtb_copy as *const u8) }
        .unwrap_or_else(|e| panic!("copied devicetree not valid: {:?}", e));
    println!(
        "rpi-boot-stub: devicetree {} bytes, copied from {:#x} to {:#x} ({} bytes for the kernel)",
        fw_dtb_size, fw_dtb_addr, dtb_addr, dtb_size
    );

    let image_start = addr_of!(__start) as u64;
    let image_end = addr_of!(__end) as u64;
    let kernel_base = addr_of!(KERNEL) as u64;
    let kernel_size = KERNEL_LEN as u64;
    assert!(kernel_size <= KERNEL_MAX, "kernel larger than {} MiB", KERNEL_MAX >> 20);
    let kernel = bytes_at(kernel_base, KERNEL_LEN);
    assert!(&kernel[..4] == b"\x7fELF", "embedded kernel is not an ELF file");
    let entry = read_u64_le(kernel_base + 24);

    // The initramfs: initfs, then optionally a RedoxFS image.
    let chosen = fdt.find_node("/chosen").expect("no /chosen in the devicetree");
    let initrd_start = chosen
        .property("linux,initrd-start")
        .and_then(|p| p.as_usize())
        .expect("no initramfs (linux,initrd-start in /chosen)") as u64;
    let initrd_end = chosen
        .property("linux,initrd-end")
        .and_then(|p| p.as_usize())
        .expect("no linux,initrd-end in /chosen") as u64;
    let mut initrd = initrd_start;
    if initrd % PAGE != 0 {
        // The kernel needs the initfs page-aligned: move it up.
        let target = align_up(initrd);
        unsafe {
            core::ptr::copy(
                initrd as *const u8,
                target as *mut u8,
                (initrd_end - initrd_start) as usize,
            )
        };
        initrd = target;
    }
    let initrd_len = initrd_end - initrd_start;
    let initrd_used_end = align_up(initrd + initrd_len);
    println!(
        "rpi-boot-stub: initramfs {:#x}..{:#x}, {} KiB",
        initrd,
        initrd + initrd_len,
        initrd_len >> 10
    );
    assert!(
        bytes_at(initrd, 8) == b"RedoxFtw",
        "the initramfs does not start with a Redox initfs"
    );
    // Ask for the framebuffer before the memory areas: the firmware takes it
    // from its own memory, which should not overlap /memory, but if it does,
    // the kernel must not hand it out.
    let bootargs = chosen.property("bootargs").and_then(|p| p.as_str());
    // U-Boot switches the USB power domain on in board_init; without it
    // dwc2d sees the hub only at full speed and its channels never halt.
    let before = fb::power_state(fb::POWER_USB_HCD);
    match fb::power_on(fb::POWER_USB_HCD) {
        Some(state) if state & 1 == 1 => println!("rpi-boot-stub: USB power on (was {:x?})", before),
        Some(state) => println!("rpi-boot-stub: USB power state {:#x}, not on (was {:x?})", state, before),
        None => println!("rpi-boot-stub: no answer to USB power on (was {:x?})", before),
    }
    let framebuffer = fb::setup(fb::Request::from_bootargs(bootargs));
    match &framebuffer {
        Some(f) => println!(
            "rpi-boot-stub: framebuffer {}x{} stride {} at {:#x}",
            f.width, f.height, f.stride, f.base
        ),
        None => println!("rpi-boot-stub: no framebuffer from the firmware"),
    }

    let initfs_size = read_u64_le(initrd + 0x0c);
    assert!(initfs_size <= initrd_len, "initfs larger than the initramfs");
    let live_base = initrd + align_up(initfs_size);
    let live = if live_base + PAGE <= initrd + initrd_len && bytes_at(live_base, 8) == b"RedoxFS\0" {
        let size = read_u64_le(live_base + 0x20).min(initrd + initrd_len - live_base);
        Some((live_base, size))
    } else {
        None
    };

    // Memory in use, sorted by start: everything below the end of this image
    // (firmware spin tables, stub, kernel, page tables, stack), the
    // devicetree, the initramfs and the /memreserve/ entries.
    let mut used = [(0u64, 0u64); 16];
    let mut n = 0;
    let mut reserve = |start: u64, end: u64| {
        if n < used.len() {
            used[n] = (start, end);
            n += 1;
        }
    };
    reserve(0, image_end);
    reserve(fw_dtb_addr, fw_dtb_addr + fw_dtb_size);
    reserve(initrd_start.min(initrd), initrd_used_end);
    if let Some(f) = &framebuffer {
        reserve(f.base, align_up(f.base + f.size));
    }
    for r in fdt.memory_reservations() {
        let start = r.address() as u64;
        reserve(start, start + r.size() as u64);
    }
    let used = &mut used[..n];
    used.sort_unstable_by_key(|r| r.0);

    let mut ram = [(0u64, 0u64); 8];
    let mut ram_count = 0;
    for region in fdt.memory().regions() {
        let base = region.starting_address as u64;
        let size = region.size.unwrap_or(0) as u64;
        if size != 0 && ram_count < ram.len() {
            ram[ram_count] = (base, base + size);
            ram_count += 1;
            unsafe { add_free(base, base + size, used) };
        }
    }
    let ram = &ram[..ram_count];
    assert!(!ram.is_empty(), "no /memory in the devicetree");
    if let Some((base, size)) = live {
        unsafe { add_area(base, align_up(size), AREA_RESERVED) };
    }

    // Environment
    let mut env = EnvWriter { len: 0 };
    let _ = writeln!(env, "DTB_ADDR={:016x}", dtb_addr);
    let _ = writeln!(env, "DTB_SIZE={:016x}", dtb_size);
    if let Some((base, size)) = live {
        let uuid = bytes_at(base + 0x10, 16);
        let _ = writeln!(env, "DISK_LIVE_ADDR={:016x}", base);
        let _ = writeln!(env, "DISK_LIVE_SIZE={:016x}", size);
        let _ = writeln!(env, "REDOXFS_BLOCK={:016x}", 0);
        let _ = write!(env, "REDOXFS_UUID=");
        for (i, b) in uuid.iter().enumerate() {
            if i == 4 || i == 6 || i == 8 || i == 10 {
                let _ = write!(env, "-");
            }
            let _ = write!(env, "{:02x}", b);
        }
        let _ = writeln!(env);
    }
    // As the bootloader does; below 8 GiB the framebuffer is already mapped
    // at PHYS_OFFSET by the page tables below.
    if let Some(f) = &framebuffer {
        let _ = writeln!(env, "FRAMEBUFFER_ADDR={:016x}", f.base);
        let _ = writeln!(env, "FRAMEBUFFER_VIRT={:016x}", f.base + PHYS_OFFSET);
        let _ = writeln!(env, "FRAMEBUFFER_WIDTH={:016x}", f.width);
        let _ = writeln!(env, "FRAMEBUFFER_HEIGHT={:016x}", f.height);
        let _ = writeln!(env, "FRAMEBUFFER_STRIDE={:016x}", f.stride);
    }
    // The command line (cmdline.txt, after the firmware's own Linux options)
    // is in /chosen bootargs. Words of the form NAME=value with an upper-case
    // NAME are Redox environment variables, as with the bootloader's
    // environment editor; the firmware's lower-case Linux options are left out.
    // The one exception is "quiet", as in Linux: it becomes QUIET=1, and Redox
    // keeps its boot messages off the screen (issue #518). The serial console
    // still gets everything, and the stub itself prints only there.
    let mut quiet = false;
    if let Some(bootargs) = bootargs {
        for word in bootargs.split_ascii_whitespace() {
            if word == "quiet" {
                quiet = true;
                println!("rpi-boot-stub: from the command line: quiet, QUIET=1");
                let _ = writeln!(env, "QUIET=1");
                continue;
            }
            if let Some((name, _)) = word.split_once('=') {
                if !name.is_empty()
                    && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                {
                    println!("rpi-boot-stub: from the command line: {}", word);
                    let _ = writeln!(env, "{}", word);
                }
            }
        }
    }

    // The kernel's milestones count from power-on: the firmware's timer
    // here, and the ARM counter at the same moment (redox-rpi #619).
    let (now_us, now_count) = (time_us(), cntpct());
    let _ = writeln!(env, "BOOT_TIME_US={:x}", now_us);
    let _ = writeln!(env, "BOOT_CNTPCT={:x}", now_count);

    unsafe {
        let args = &mut *addr_of_mut!(ARGS);
        args.kernel_base = kernel_base;
        args.kernel_size = kernel_size;
        args.stack_base = addr_of!(STACK) as u64;
        args.stack_size = STACK_SIZE as u64;
        args.env_base = addr_of!(ENV) as u64;
        args.env_size = env.len as u64;
        args.hwdesc_base = dtb_addr;
        args.hwdesc_size = dtb_size;
        args.areas_base = addr_of!(AREAS) as u64;
        args.areas_size = (AREA_COUNT * core::mem::size_of::<Area>()) as u64;
        args.bootstrap_base = initrd;
        args.bootstrap_size = align_up(initfs_size);
    }

    for i in 0..unsafe { AREA_COUNT } {
        let a = unsafe { (*addr_of!(AREAS))[i] };
        let (base, size, kind) = (a.base, a.size, a.kind);
        println!(
            "rpi-boot-stub: area {:#x}..{:#x} {}",
            base,
            base + size,
            if kind == AREA_FREE { "free" } else { "reserved" }
        );
    }
    match live {
        Some((base, size)) => println!("rpi-boot-stub: live disk {:#x}, {} MiB", base, size >> 20),
        None => println!("rpi-boot-stub: no RedoxFS image after the initfs, no live disk"),
    }

    let ttbr = unsafe { build_page_tables(ram, kernel_base, kernel_size) };
    // Quiet boot: the first of Redox's steps on our firmware's boot screen
    // (rpi-open-firmware #43, redox-rpi #518). rpi-firmwared sends the
    // later ones; between the kernel start and its first step the screen
    // had nothing new for up to 3.5 s on the Zero 2 W.
    if quiet && fb::boot_step(5, "kernel") {
        println!("rpi-boot-stub: boot step \"kernel\" on the firmware's boot screen");
    }
    if watchdog && feed_boot_watchdog() {
        println!("rpi-boot-stub: boot watchdog fed again: about 16 s until bootwatch must feed it");
    }
    println!("rpi-boot-stub: starting the kernel at {:#x}", entry);
    if milestone {
        let _ = writeln!(Uart, "[{:6} ms] redox: boot stub, starting the kernel", time_us() / 1000);
    }

    unsafe {
        // The tables were written with the MMU and caches off: drop any stale
        // cache lines for this image before the MMU reads it cached.
        let mut line = image_start & !63;
        while line < image_end {
            asm!("dc ivac, {}", in(reg) line);
            line += 64;
        }
        asm!("dsb sy", "ic iallu", "dsb sy", "isb");
        enter_kernel(
            ttbr,
            addr_of!(STACK) as u64 + STACK_SIZE as u64 + PHYS_OFFSET,
            entry,
            addr_of!(ARGS) as u64,
        )
    }
}

/// The same layout as the bootloader's `paging_create`: the first 8 GiB
/// identity-mapped and at `PHYS_OFFSET` (2 MiB blocks; RAM write-back,
/// everything else device memory), the kernel at `KERNEL_OFFSET`.
unsafe fn build_page_tables(ram: &[(u64, u64)], kernel_base: u64, kernel_size: u64) -> u64 {
    unsafe {
        let l0 = &mut (*addr_of_mut!(L0)).0;
        let l1 = &mut (*addr_of_mut!(L1_IDENTITY)).0;
        let l2s = &mut *addr_of_mut!(L2_IDENTITY);

        let table = |t: *const u64| t as u64 | PF_ACCESS | PF_TABLE | PF_PRESENT;

        l0[0] = table(l1.as_ptr());
        l0[256] = table(l1.as_ptr());
        for (gib, l2) in l2s.iter_mut().enumerate() {
            l1[gib] = table(l2.0.as_ptr());
            for (i, entry) in l2.0.iter_mut().enumerate() {
                let addr = gib as u64 * 0x4000_0000 + i as u64 * BLOCK_2M;
                let is_ram = ram.iter().any(|&(s, e)| s <= addr && addr + BLOCK_2M <= e);
                let flags = if is_ram { PF_NORMAL_WB } else { PF_DEV };
                *entry = addr | PF_ACCESS | flags | PF_PRESENT;
            }
        }

        let l1k = &mut (*addr_of_mut!(L1_KERNEL)).0;
        let l2k = &mut (*addr_of_mut!(L2_KERNEL)).0;
        let l3ks = &mut *addr_of_mut!(L3_KERNEL);
        l0[510] = table(l1k.as_ptr());
        l1k[0] = table(l2k.as_ptr());
        let pages = align_up(kernel_size) / PAGE;
        for page in 0..pages {
            let (l2_i, l3_i) = ((page / 512) as usize, (page % 512) as usize);
            if l3_i == 0 {
                l2k[l2_i] = table(l3ks[l2_i].0.as_ptr());
            }
            l3ks[l2_i].0[l3_i] =
                (kernel_base + page * PAGE) | PF_ACCESS | PF_NORMAL_WB | PF_PAGE | PF_PRESENT;
        }

        l0.as_ptr() as u64
    }
}

/// MMU on with the bootloader's MAIR, TCR and SCTLR values, then the jump.
unsafe fn enter_kernel(ttbr: u64, stack: u64, entry: u64, args: u64) -> ! {
    unsafe {
        // Fixed registers: a noreturn asm block cannot have outputs, and x0
        // must hold the arguments at the jump.
        asm!(
            "msr mair_el1, x4",
            "mrs x9, id_aa64mmfr0_el1",
            "bfi x5, x9, #32, #3",      // physical address size
            "msr tcr_el1, x5",
            "isb",
            "dsb sy",
            "msr ttbr1_el1, x3",
            "msr ttbr0_el1, x3",
            "isb",
            "tlbi vmalle1",
            "dsb ish",
            "isb",
            "mrs x9, sctlr_el1",
            "bic x9, x9, x6",
            "orr x9, x9, x7",
            "msr sctlr_el1, x9",
            "isb",
            "mov sp, x1",
            "br x2",
            in("x0") args,
            in("x1") stack,
            in("x2") entry,
            in("x3") ttbr,
            in("x4") 0x0000_0000_BB00_44FFu64, // MAIR: WB, NC, device, WT
            in("x5") 0x10b5103510u64,         // TCR, 48-bit, 4 KiB granule
            in("x6") 0x32802c2u64,            // SCTLR bits to clear
            in("x7") 0x3485d13du64,           // SCTLR bits to set (MMU, caches)
            in("x9") 0u64,
            options(noreturn)
        );
    }
}

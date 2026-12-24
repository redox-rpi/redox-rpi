//! A boot screen for a quiet boot (`quiet` in `cmdline.txt`, redox-rpi
//! #518, #1473) when the firmware shows none of its own: Broadcom's
//! `start.elf` leaves the framebuffer the stub asks for as it is, so under
//! `QUIET`, which keeps the kernel and inputd off the screen, HDMI stayed
//! black until the login. The stub draws "Redox" in large letters with a
//! bar below it; the first console replaces the picture.
//!
//! The firmware hands over a black (zeroed) framebuffer, so only the
//! rectangle of the word and the bar is written: about 70 000 pixels at
//! 1080p instead of two million, which matters with the MMU and caches
//! still off.
//!
//! The glyphs are our own 7x7 shapes in an 8x8 cell, bit 7 the leftmost
//! pixel.

use core::ptr::write_volatile;

use crate::fb::Framebuffer;

const BACKGROUND: u32 = 0;
const TEXT: u32 = 0x00f0_f0f0;
const BAR: u32 = 0x00e0_6a1a;

const R: [u8; 8] = [0xF8, 0x84, 0x84, 0xF8, 0x90, 0x88, 0x84, 0x00];
const E: [u8; 8] = [0x00, 0x00, 0x78, 0x84, 0xFC, 0x80, 0x7C, 0x00];
const D: [u8; 8] = [0x04, 0x04, 0x7C, 0x84, 0x84, 0x84, 0x7C, 0x00];
const O: [u8; 8] = [0x00, 0x00, 0x78, 0x84, 0x84, 0x84, 0x78, 0x00];
const X: [u8; 8] = [0x00, 0x00, 0x84, 0x48, 0x30, 0x48, 0x84, 0x00];
const WORD: [&[u8; 8]; 5] = [&R, &E, &D, &O, &X];

/// Where the word and the bar go on a `width` x `height` screen: the cell
/// scale, the word's top left corner and the bar's rectangle.
pub struct Layout {
    pub scale: u32,
    pub x: u32,
    pub y: u32,
    pub bar: (u32, u32, u32, u32),
}

pub fn layout(width: u32, height: u32) -> Layout {
    // The word is 5 cells of 8 pixels: about a third of the width, and no
    // more than a tenth of the height per cell.
    let scale = (width / (5 * 8 * 3)).min(height / 80).max(1);
    let (w, h) = (5 * 8 * scale, 7 * scale);
    let x = (width - w.min(width)) / 2;
    let y = (height - h.min(height)) / 2;
    let bar_h = (scale / 2).max(1);
    let bar_y = (y + h + 2 * scale).min(height - bar_h);
    Layout { scale, x, y, bar: (x, bar_y, w.min(width - x), bar_h) }
}

/// The colour of pixel (px, py) of the boot screen.
pub fn pixel(l: &Layout, px: u32, py: u32) -> u32 {
    let (bx, by, bw, bh) = l.bar;
    if px >= bx && px < bx + bw && py >= by && py < by + bh {
        return BAR;
    }
    if px >= l.x && py >= l.y {
        let (cx, cy) = ((px - l.x) / l.scale, (py - l.y) / l.scale);
        let (glyph, col) = ((cx / 8) as usize, cx % 8);
        if glyph < WORD.len() && cy < 8 && WORD[glyph][cy as usize] & (0x80 >> col) != 0 {
            return TEXT;
        }
    }
    BACKGROUND
}

/// Draws the boot screen into `f`: the rectangle from the word's top left
/// corner to the end of the bar. The MMU is still off, so these are plain
/// uncached stores, one per pixel.
pub fn draw(f: &Framebuffer) {
    let l = layout(f.width, f.height);
    let (_, by, bw, bh) = l.bar;
    for py in l.y..(by + bh).min(f.height) {
        let row = f.base + py as u64 * f.stride as u64 * 4;
        for px in l.x..(l.x + bw).min(f.width) {
            unsafe { write_volatile((row + px as u64 * 4) as *mut u32, pixel(&l, px, py)) };
        }
    }
}

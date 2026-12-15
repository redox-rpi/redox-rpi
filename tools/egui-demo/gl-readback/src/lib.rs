//! OpenGL into an Orbital window.
//!
//! Mesa draws into Orbital windows with its software renderer only, so a
//! program that wants the GPU draws off-screen (Mesa's surfaceless platform)
//! and reads the finished frame back into the window's pixels. [`Readback`]
//! does the second part. It needs only a current GL context and a slice of
//! pixels, so it also fits a program with a context of its own, such as
//! wgpu-hal. [`Offscreen`] makes a context for programs that have none.

#[cfg(feature = "egl")]
mod egl;
#[cfg(feature = "egl")]
pub use egl::Offscreen;

use glow::HasContext as _;

/// GL_PACK_REVERSE_ROW_ORDER_ANGLE
const PACK_REVERSE_ROW_ORDER: u32 = 0x93A4;

/// Where row 0 of the picture is in the framebuffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rows {
    /// At the bottom, as OpenGL draws.
    BottomUp,
    /// At the top: the picture was drawn upside down on purpose.
    TopDown,
}

/// Copies the framebuffer that is bound for reading into an Orbital
/// window's pixels (0xAARRGGBB, top row first, no gaps between rows).
pub struct Readback {
    bgra: bool,
    reverse: bool,
    scratch: Vec<u32>,
}

impl Readback {
    /// Looks at what the current context can do.
    pub fn new(gl: &glow::Context) -> Self {
        let version = gl.version();
        let ext = gl.supported_extensions();
        Self {
            bgra: !version.is_embedded || ext.contains("GL_EXT_read_format_bgra"),
            reverse: ext.contains("GL_ANGLE_pack_reverse_row_order"),
            scratch: Vec::new(),
        }
    }

    /// The same without any extension: RGBA into a buffer, then a copy that
    /// turns rows and colours round. For comparison.
    pub fn plain() -> Self {
        Self { bgra: false, reverse: false, scratch: Vec::new() }
    }

    /// Whether GL writes the window's pixels itself, without a second copy.
    pub fn is_direct(&self, rows: Rows) -> bool {
        self.bgra && (self.reverse || rows == Rows::TopDown)
    }

    /// Reads `width` x `height` pixels into `out`. Waits for the GPU.
    ///
    /// # Safety
    /// `gl` must be current, and no pixel pack buffer may be bound.
    pub unsafe fn read(
        &mut self,
        gl: &glow::Context,
        width: u32,
        height: u32,
        rows: Rows,
        out: &mut [u32],
    ) -> Result<(), String> {
        let (w, h) = (width as usize, height as usize);
        if w == 0 || h == 0 {
            return Ok(());
        }
        if out.len() < w * h {
            return Err(format!("{} pixels for a {w}x{h} picture", out.len()));
        }
        let out = &mut out[..w * h];
        let format = if self.bgra { glow::BGRA } else { glow::RGBA };
        gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
        if self.is_direct(rows) {
            let turn = rows == Rows::BottomUp;
            if turn {
                gl.pixel_store_i32(PACK_REVERSE_ROW_ORDER, 1);
            }
            read_pixels(gl, width, height, format, out);
            if turn {
                gl.pixel_store_i32(PACK_REVERSE_ROW_ORDER, 0);
            }
        } else {
            self.scratch.resize(w * h, 0);
            read_pixels(gl, width, height, format, &mut self.scratch);
            for (y, to) in out.chunks_exact_mut(w).enumerate() {
                let from = if rows == Rows::BottomUp { h - 1 - y } else { y };
                let from = &self.scratch[from * w..][..w];
                if self.bgra {
                    to.copy_from_slice(from);
                } else {
                    for (to, &p) in to.iter_mut().zip(from) {
                        *to = rgba_to_argb(p);
                    }
                }
            }
        }
        match gl.get_error() {
            glow::NO_ERROR => Ok(()),
            e => Err(format!("glReadPixels: GL error 0x{e:x}")),
        }
    }
}

unsafe fn read_pixels(gl: &glow::Context, width: u32, height: u32, format: u32, to: &mut [u32]) {
    // Any bit pattern is a u32, and the length is exact.
    let bytes = std::slice::from_raw_parts_mut(to.as_mut_ptr().cast::<u8>(), to.len() * 4);
    gl.read_pixels(
        0,
        0,
        width as i32,
        height as i32,
        format,
        glow::UNSIGNED_BYTE,
        glow::PixelPackData::Slice(Some(bytes)),
    );
}

/// Bytes R, G, B, A in memory to the number 0xAARRGGBB.
fn rgba_to_argb(p: u32) -> u32 {
    let [r, g, b, a] = p.to_ne_bytes();
    u32::from_be_bytes([a, r, g, b])
}

#[cfg(test)]
mod tests {
    #[test]
    fn colour_order() {
        assert_eq!(super::rgba_to_argb(u32::from_ne_bytes([1, 2, 3, 4])), 0x0401_0203);
    }
}

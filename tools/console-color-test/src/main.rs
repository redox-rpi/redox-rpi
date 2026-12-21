// Colour regression check for the "pkg error line is dark blue" report
// (issue #1313). The actual bug is a red/blue swap downstream of the console,
// in the rpi-fbd firmware-framebuffer path; this crate proves the other half:
// console-draw itself writes the *correct* colours, so the named and indexed
// SGR paths are identical and the pkg error line (termion color::Red =
// ESC[38;5;1m) is dark red 0xFF800000 in the buffer, not blue.
//
// It drives the real alacritty_terminal 0.26.0 parser (the version console-draw
// links at the v0.10.0 base 75edb05) and applies console-draw TextScreen::new's
// colour table + lookup_color VERBATIM (console-draw itself cannot build here,
// it pulls Redox-only deps), then reads the pixel u32 (0xAARRGGBB) console-draw
// would write to its Argb8888 buffer. No Pi, no QEMU. `cargo run` prints the
// table; `cargo test` asserts it.
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::{Color, NamedColor, Processor, Rgb};

struct L;
impl EventListener for L {
    fn send_event(&self, _: Event) {}
}

// ---- VERBATIM from console-draw TextScreen::new (base 75edb05) ----
fn build_colors() -> Colors {
    let rgb = |r, g, b| Rgb { r, g, b };
    let mut colors = Colors::default();
    for value in 0u8..=255 {
        colors[usize::from(value)] = Some(match value {
            0 => rgb(0x00, 0x00, 0x00),
            1 => rgb(0x80, 0x00, 0x00),
            2 => rgb(0x00, 0x80, 0x00),
            3 => rgb(0x80, 0x80, 0x00),
            4 => rgb(0x00, 0x00, 0x80),
            5 => rgb(0x80, 0x00, 0x80),
            6 => rgb(0x00, 0x80, 0x80),
            7 => rgb(0xc0, 0xc0, 0xc0),
            8 => rgb(0x80, 0x80, 0x80),
            9 => rgb(0xff, 0x00, 0x00),
            10 => rgb(0x00, 0xff, 0x00),
            11 => rgb(0xff, 0xff, 0x00),
            12 => rgb(0x00, 0x00, 0xff),
            13 => rgb(0xff, 0x00, 0xff),
            14 => rgb(0x00, 0xff, 0xff),
            15 => rgb(0xff, 0xff, 0xff),
            16..=231 => {
                let convert = |value: u8| -> u8 {
                    match value {
                        0 => 0,
                        _ => value * 0x28 + 0x28,
                    }
                };
                let r = convert((value - 16) / 36 % 6);
                let g = convert((value - 16) / 6 % 6);
                let b = convert((value - 16) % 6);
                rgb(r, g, b)
            }
            232..=255 => {
                let gray = (value - 232) * 10 + 8;
                rgb(gray, gray, gray)
            }
        });
    }
    colors[NamedColor::Foreground] = colors[NamedColor::White];
    colors[NamedColor::Background] = colors[NamedColor::Black];
    colors[NamedColor::Cursor] = Some(Rgb { r: 0, g: 0, b: 0 });
    colors
}

// VERBATIM lookup_color (here default_colors == term_colors)
fn lookup_color(term_colors: &Colors, default_colors: &Colors, color: Color) -> u32 {
    let rgb = match color {
        Color::Named(name) => term_colors[name].unwrap_or(default_colors[name].unwrap()),
        Color::Spec(rgb) => rgb,
        Color::Indexed(index) => {
            term_colors[usize::from(index)].unwrap_or(default_colors[usize::from(index)].unwrap())
        }
    };
    0xFF000000 | u32::from(rgb.r) << 16 | u32::from(rgb.g) << 8 | u32::from(rgb.b)
}
// -------------------------------------------------------------------

fn fg_of(seq: &[u8]) -> Color {
    let mut term = Term::new(Config::default(), &TermSize::new(40, 3), L);
    let mut p: Processor = Processor::new();
    let mut bytes = seq.to_vec();
    bytes.push(b'Z'); // a glyph that carries the current fg
    p.advance(&mut term, &bytes);
    p.stop_sync(&mut term); // mirror console-draw
    term.grid()[Point::new(Line(0), Column(0))].fg
}

fn run(label: &str, seq: &[u8]) {
    let colors = build_colors();
    let fg = fg_of(seq);
    let px = lookup_color(&colors, &colors, fg);
    println!("{label:<20} fg={fg:?}  pixel=0x{px:08X}");
}

fn main() {
    println!("seq -> alacritty Color -> pixel console-draw writes (0xAARRGGBB):\n");
    run("ESC[31m named-red", b"\x1b[31m");
    run("ESC[38;5;1m idx-1", b"\x1b[38;5;1m");
    run("ESC[91m bright-red", b"\x1b[91m");
    run("ESC[33m named-yel", b"\x1b[33m");
    run("ESC[38;5;3m idx-3", b"\x1b[38;5;3m");
    run("ESC[38;5;4m idx-4", b"\x1b[38;5;4m");
    run("ESC[32m named-grn", b"\x1b[32m");
}

#[cfg(test)]
mod tests {
    use super::*;
    fn px(seq: &[u8]) -> u32 {
        let c = build_colors();
        lookup_color(&c, &c, fg_of(seq))
    }
    // The pkg error line is termion color::Red = ESC[38;5;1m. If the console
    // path were correct it is dark red 0xFF800000; the report says dark blue
    // 0xFF000080. This pins what the buffer actually gets.
    #[test]
    fn named_red_equals_indexed1_dark_red() {
        assert_eq!(px(b"\x1b[31m"), 0xFF800000);
        assert_eq!(px(b"\x1b[38;5;1m"), 0xFF800000, "pkg error line (termion Red)");
    }
    #[test]
    fn yellow_named_equals_indexed3() {
        assert_eq!(px(b"\x1b[33m"), 0xFF808000);
        assert_eq!(px(b"\x1b[38;5;3m"), 0xFF808000);
    }
    #[test]
    fn index4_is_dark_blue() {
        assert_eq!(px(b"\x1b[38;5;4m"), 0xFF000080);
    }
    #[test]
    fn green_named() {
        assert_eq!(px(b"\x1b[32m"), 0xFF008000);
    }
}

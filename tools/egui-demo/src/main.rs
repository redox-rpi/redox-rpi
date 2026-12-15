//! egui-demo (#1217): a small egui window in Orbital, drawn with OpenGL ES
//! 2.0, the version the GPU of the Pi 3 family has.
//!
//!   egui-demo [WIDTHxHEIGHT [X Y]]           the window, default 640x480, and
//!                                            where it opens
//!   egui-demo --bench [WIDTHxHEIGHT ...]     times per frame, then ends
//!
//! Mesa's software renderer offers OpenGL ES 3.1; egui would then use other
//! shaders than on the Pi 3. So the program asks Mesa for 2.0, unless
//! MESA_GLES_VERSION_OVERRIDE is set.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use egui_glow::Painter;
use glow::HasContext as _;
use orbclient::{EventOption, Renderer as _, Window, WindowFlag};
use gl_readback::{Offscreen, Readback, Rows};

const BENCH_FRAMES: u32 = 100;

fn main() -> ExitCode {
    if std::env::var_os("MESA_GLES_VERSION_OVERRIDE").is_none() {
        std::env::set_var("MESA_GLES_VERSION_OVERRIDE", "2.0");
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bench = args.first().is_some_and(|a| a == "--bench");
    let sizes: Result<Vec<_>, String> =
        args.iter().skip(usize::from(bench)).filter(|a| a.contains('x')).map(|a| size(a)).collect();
    let at: Vec<i32> = args.iter().filter_map(|a| a.parse().ok()).collect();
    let at = if let [x, y] = at[..] { (x, y) } else { (-1, -1) };
    let result = sizes.and_then(|sizes| {
        if bench {
            run_bench(if sizes.is_empty() { &[(640, 480), (1280, 720)] } else { &sizes })
        } else {
            run_window(*sizes.first().unwrap_or(&(640, 480)), at)
        }
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            println!("egui-demo: FAIL: {e}");
            ExitCode::FAILURE
        }
    }
}

fn size(arg: &str) -> Result<(u32, u32), String> {
    arg.split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .filter(|&(w, h)| (64..=2048).contains(&w) && (64..=2048).contains(&h))
        .ok_or_else(|| format!("{arg}: give a size such as 640x480, at most 2048"))
}

/// What the window shows.
struct Ui {
    text: String,
    value: f32,
    clicks: u32,
    renderer: String,
}

impl Ui {
    fn show(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("egui on Redox");
            ui.label(&self.renderer);
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Click me").clicked() {
                    self.clicks += 1;
                    println!("egui-demo: click {}", self.clicks);
                }
                ui.label(format!("{} clicks", self.clicks));
            });
            let field = ui.add(egui::TextEdit::singleline(&mut self.text).hint_text("Type here"));
            if field.changed() {
                println!("egui-demo: text {:?}", self.text);
            }
            // The field has the keyboard from the start.
            if ctx.cumulative_pass_nr() == 0 {
                field.request_focus();
            }
            if ui.add(egui::Slider::new(&mut self.value, 0.0..=100.0).text("slider")).drag_stopped() {
                println!("egui-demo: slider {:.0}", self.value);
            }
            ui.add(egui::ProgressBar::new(self.value / 100.0).desired_width(300.0));
        });
    }
}

/// The GL context with egui's painter on it.
struct Gl {
    target: Offscreen,
    painter: Painter,
    ui: Ui,
}

impl Gl {
    fn new((w, h): (u32, u32)) -> Result<Self, String> {
        let start = Instant::now();
        let target = Offscreen::new(w, h)?;
        let gl = &target.gl;
        let (renderer, version, glsl) = unsafe {
            (
                gl.get_parameter_string(glow::RENDERER),
                gl.get_parameter_string(glow::VERSION),
                gl.get_parameter_string(glow::SHADING_LANGUAGE_VERSION),
            )
        };
        println!("egui-demo: GL_RENDERER {renderer}, GL_VERSION {version}, GLSL {glsl}");
        let painter = Painter::new(gl.clone(), "", None, false).map_err(|e| e.to_string())?;
        println!("egui-demo: context and shaders in {} ms", start.elapsed().as_millis());
        let ui = Ui { text: String::new(), value: 40.0, clicks: 0, renderer: format!("{renderer}, {version}") };
        Ok(Self { target, painter, ui })
    }

    /// Lays out and draws one frame; returns when egui wants the next one.
    fn draw(&mut self, ctx: &egui::Context, input: egui::RawInput) -> Result<Duration, String> {
        let (w, h) = self.target.size();
        self.target.resize(w, h)?; // binds it
        let out = ctx.run(input, |ctx| self.ui.show(ctx));
        let shapes = ctx.tessellate(out.shapes, out.pixels_per_point);
        self.painter.clear([w, h], [0.0, 0.0, 0.0, 1.0]);
        self.painter.paint_and_update_textures([w, h], out.pixels_per_point, &shapes, &out.textures_delta);
        Ok(out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay))
    }
}

impl Drop for Gl {
    fn drop(&mut self) {
        self.painter.destroy();
    }
}

fn input(size: (u32, u32), start: Instant) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(size.0 as f32, size.1 as f32),
        )),
        max_texture_side: Some(2048), // the limit of the V3D 2.1
        time: Some(start.elapsed().as_secs_f64()),
        focused: true,
        ..Default::default()
    }
}

fn open<const N: usize>((w, h): (u32, u32), (x, y): (i32, i32), flags: &[WindowFlag; N]) -> Result<Window, String> {
    Window::new_flags(x, y, w, h, "egui demo", flags).ok_or_else(|| "cannot open an Orbital window".into())
}

/// The window's pixels as numbers.
fn pixels(window: &mut Window) -> &mut [u32] {
    let data = window.data_mut();
    // orbclient's Color is a transparent u32.
    unsafe { std::slice::from_raw_parts_mut(data.as_mut_ptr().cast::<u32>(), data.len()) }
}

fn run_window(size: (u32, u32), at: (i32, i32)) -> Result<(), String> {
    let mut window = open(size, at, &[WindowFlag::Async, WindowFlag::Resizable])?;
    let mut gl = Gl::new(size)?;
    let mut readback = Readback::new(&gl.target.gl);
    let ctx = egui::Context::default();
    let start = Instant::now();
    let mut keys = Input::default();
    let mut next = Some(start);
    let mut first = true;
    loop {
        let mut events = Vec::new();
        for event in window.events() {
            match event.to_option() {
                EventOption::Quit(_) => return Ok(()),
                EventOption::Resize(r) => {
                    if let (1..=2048, 1..=2048) = (r.width, r.height) {
                        gl.target.resize(r.width, r.height)?;
                        next = Some(Instant::now());
                    }
                }
                other => keys.translate(other, &mut events),
            }
        }
        if events.is_empty() && next.is_none_or(|t| t > Instant::now()) {
            std::thread::sleep(Duration::from_millis(8));
            continue;
        }
        let (w, h) = gl.target.size();
        if (window.width(), window.height()) != (w, h) {
            window.set_size(w, h);
        }
        let raw = egui::RawInput { events, modifiers: keys.modifiers, ..input((w, h), start) };
        let delay = gl.draw(&ctx, raw)?;
        unsafe { readback.read(&gl.target.gl, w, h, Rows::BottomUp, pixels(&mut window))? };
        window.sync();
        if std::mem::take(&mut first) {
            println!("egui-demo: window {w}x{h} drawn, read back {}", way(&readback));
        }
        next = Instant::now().checked_add(delay);
    }
}

fn way(readback: &Readback) -> &'static str {
    if readback.is_direct(Rows::BottomUp) { "straight into the window" } else { "with a copy" }
}

/// Orbital's events as egui's.
#[derive(Default)]
struct Input {
    pointer: egui::Pos2,
    buttons: [bool; 3],
    modifiers: egui::Modifiers,
}

impl Input {
    fn translate(&mut self, event: EventOption, out: &mut Vec<egui::Event>) {
        match event {
            EventOption::Mouse(m) => {
                self.pointer = egui::pos2(m.x as f32, m.y as f32);
                out.push(egui::Event::PointerMoved(self.pointer));
            }
            EventOption::Hover(h) if !h.entered => out.push(egui::Event::PointerGone),
            EventOption::Button(b) => {
                use egui::PointerButton::{Middle, Primary, Secondary};
                let now = [b.left, b.middle, b.right];
                for (i, button) in [Primary, Middle, Secondary].into_iter().enumerate() {
                    if now[i] != self.buttons[i] {
                        out.push(egui::Event::PointerButton {
                            pos: self.pointer,
                            button,
                            pressed: now[i],
                            modifiers: self.modifiers,
                        });
                    }
                }
                self.buttons = now;
            }
            EventOption::Scroll(s) => out.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(s.x as f32, s.y as f32),
                modifiers: self.modifiers,
            }),
            EventOption::TextInput(t) if !t.character.is_control() && !self.modifiers.ctrl => {
                out.push(egui::Event::Text(t.character.into()));
            }
            EventOption::Key(k) => self.key(k.scancode, k.pressed, out),
            EventOption::Focus(f) => out.push(egui::Event::WindowFocused(f.focused)),
            _ => {}
        }
    }

    fn key(&mut self, scancode: u8, pressed: bool, out: &mut Vec<egui::Event>) {
        use egui::Key;
        let key = match scancode {
            orbclient::K_LEFT_SHIFT | orbclient::K_RIGHT_SHIFT => {
                self.modifiers.shift = pressed;
                return;
            }
            orbclient::K_CTRL => {
                self.modifiers.ctrl = pressed;
                self.modifiers.command = pressed;
                return;
            }
            orbclient::K_ALT => {
                self.modifiers.alt = pressed;
                return;
            }
            orbclient::K_BKSP => Key::Backspace,
            orbclient::K_DEL => Key::Delete,
            orbclient::K_ENTER => Key::Enter,
            orbclient::K_TAB => Key::Tab,
            orbclient::K_ESC => Key::Escape,
            orbclient::K_SPACE => Key::Space,
            orbclient::K_LEFT => Key::ArrowLeft,
            orbclient::K_RIGHT => Key::ArrowRight,
            orbclient::K_UP => Key::ArrowUp,
            orbclient::K_DOWN => Key::ArrowDown,
            orbclient::K_HOME => Key::Home,
            orbclient::K_END => Key::End,
            orbclient::K_PGUP => Key::PageUp,
            orbclient::K_PGDN => Key::PageDown,
            orbclient::K_A => Key::A,
            _ => return,
        };
        out.push(egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: self.modifiers,
        });
    }
}

/// Times each part of a frame, for both ways to read back. glFinish before
/// the read keeps the drawing out of its time.
fn run_bench(sizes: &[(u32, u32)]) -> Result<(), String> {
    let mut gl = Gl::new(sizes[0])?;
    for &(w, h) in sizes {
        let mut window = open((w, h), (-1, -1), &[WindowFlag::Async])?;
        gl.target.resize(w, h)?;
        let mut pictures = Vec::new();
        for mut readback in [Readback::new(&gl.target.gl), Readback::plain()] {
            let ctx = egui::Context::default();
            let start = Instant::now();
            let (mut draw, mut read, mut show) = (Duration::ZERO, Vec::new(), Duration::ZERO);
            for frame in 0..=BENCH_FRAMES {
                gl.ui.value = frame as f32 * 100.0 / BENCH_FRAMES as f32;
                let t0 = Instant::now();
                // A fixed time per frame, so both ways draw the same picture.
                let raw = egui::RawInput {
                    time: Some(f64::from(frame) / 60.0),
                    ..input((w, h), start)
                };
                gl.draw(&ctx, raw)?;
                unsafe { gl.target.gl.finish() };
                let t1 = Instant::now();
                unsafe { readback.read(&gl.target.gl, w, h, Rows::BottomUp, pixels(&mut window))? };
                let t2 = Instant::now();
                window.sync();
                // The first frame uploads the font.
                if frame > 0 {
                    draw += t1 - t0;
                    read.push(t2 - t1);
                    show += t2.elapsed();
                }
            }
            read.sort();
            let ms = |d: Duration| d.as_secs_f64() * 1000.0;
            let sum: Duration = read.iter().sum();
            println!(
                "egui-demo: bench {w}x{h}, {}: read back {:.2} ms (median {:.2}, worst {:.2}), draw {:.2} ms, show {:.2} ms",
                way(&readback),
                ms(sum) / f64::from(BENCH_FRAMES),
                ms(read[read.len() / 2]),
                ms(read[read.len() - 1]),
                ms(draw) / f64::from(BENCH_FRAMES),
                ms(show) / f64::from(BENCH_FRAMES),
            );
            pictures.push(pixels(&mut window).to_vec());
        }
        let differ = pictures[0].iter().zip(&pictures[1]).filter(|(a, b)| a != b).count();
        let colours = pictures[0].iter().collect::<std::collections::BTreeSet<_>>().len();
        if differ != 0 || colours < 8 {
            return Err(format!("{w}x{h}: {differ} pixels differ between the two ways, {colours} colours"));
        }
        // How fast plain memory is, to judge the read back.
        let from = pictures.remove(0);
        let t = Instant::now();
        for _ in 0..BENCH_FRAMES {
            pixels(&mut window).copy_from_slice(std::hint::black_box(&from));
        }
        println!(
            "egui-demo: bench {w}x{h}: memory copy into the window {:.2} ms; both ways gave the same picture, {colours} colours",
            t.elapsed().as_secs_f64() * 1000.0 / f64::from(BENCH_FRAMES)
        );
    }
    println!("egui-demo: PASS");
    Ok(())
}

//! iced-demo: a small iced app for the Pi desktop (redox-rpi #1180).
//!
//! A counter with two buttons and a text field, drawn by iced's software
//! renderer (tiny-skia) through winit and softbuffer in an Orbital window.
//! Each step is also printed to stdout, so a test can follow it without a
//! picture:
//!
//!   iced-demo: started
//!   iced-demo: first view after N ms
//!   iced-demo: count N            (after a click on + or -)
//!   iced-demo: text "..."         (after typing in the field)
//!   iced-demo: submitted "..."    (Enter in the field)

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use iced::widget::{button, column, row, text, text_input};
use iced::{Alignment, Element, Length, Task};

const INPUT: &str = "input";

static START: OnceLock<Instant> = OnceLock::new();
static SHOWN: AtomicBool = AtomicBool::new(false);

fn say(line: String) {
    println!("iced-demo: {line}");
    let _ = std::io::stdout().flush();
}

#[derive(Default)]
struct Demo {
    count: i64,
    input: String,
}

#[derive(Debug, Clone)]
enum Message {
    Plus,
    Minus,
    Input(String),
    Submit,
}

impl Demo {
    /// The text field has the keyboard focus from the start, so typing works
    /// without a click first.
    fn new() -> (Self, Task<Message>) {
        (Self::default(), iced::widget::operation::focus(INPUT))
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::Plus => {
                self.count += 1;
                say(format!("count {}", self.count));
            }
            Message::Minus => {
                self.count -= 1;
                say(format!("count {}", self.count));
            }
            Message::Input(value) => {
                self.input = value;
                say(format!("text {:?}", self.input));
            }
            Message::Submit => say(format!("submitted {:?}", self.input)),
        }
    }

    fn view(&self) -> Element<'_, Message> {
        if !SHOWN.swap(true, Ordering::Relaxed) {
            let ms = START.get().map_or(0, |t| t.elapsed().as_millis());
            say(format!("first view after {ms} ms"));
        }
        let counter = row![
            button(text("-").size(28)).padding([6, 18]).on_press(Message::Minus),
            text(self.count.to_string()).size(40).width(Length::Fixed(120.0)).center(),
            button(text("+").size(28)).padding([6, 18]).on_press(Message::Plus),
        ]
        .spacing(16)
        .align_y(Alignment::Center);
        column![
            text("iced on Redox (tiny-skia)").size(22),
            counter,
            text_input("Type here, Enter to submit", &self.input)
                .id(INPUT)
                .on_input(Message::Input)
                .on_submit(Message::Submit)
                .padding(8)
                .width(Length::Fixed(320.0)),
            text(format!("Typed: {}", self.input)).size(16),
        ]
        .spacing(20)
        .padding(24)
        .align_x(Alignment::Center)
        .into()
    }
}

fn main() -> iced::Result {
    START.get_or_init(Instant::now);
    say("started".into());
    iced::application(Demo::new, Demo::update, Demo::view)
        .title("iced demo")
        .window_size((420.0, 300.0))
        .run()
}

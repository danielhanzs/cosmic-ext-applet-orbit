// SPDX-License-Identifier: GPL-3.0-only

//! Views built, laid out and drawn with no display, in the software
//! renderer the panel runs the applet with. What an update of libcosmic or
//! iced breaks in a view shows here as a panic, or as a picture with
//! nothing in it.
//!
//! `ORBIT_SHOTS=<folder> cargo test` keeps each picture there as a PNG, to
//! look at. The tests ask only that a picture has something in it: what it
//! has depends on the fonts and icon themes of where they run.

use cosmic::iced::{
    self, Color, Point, Size,
    core::{
        clipboard, mouse,
        renderer::{self, Headless},
        window,
    },
    runtime::user_interface::{Cache, UserInterface},
};

/// What was drawn.
pub struct Shot {
    pub width: u32,
    pub height: u32,
    /// RGBA, a row after the other.
    pub rgba: Vec<u8>,
}

impl Shot {
    /// How many colors are in it: one is a picture of nothing.
    pub fn colors(&self) -> usize {
        self.rgba.chunks_exact(4).collect::<std::collections::HashSet<_>>().len()
    }
}

/// COSMIC's dark and light themes, each with its name.
pub fn themes() -> [(&'static str, cosmic::Theme); 2] {
    [("dark", cosmic::Theme::dark()), ("light", cosmic::Theme::light())]
}

/// The view built, laid out and drawn once at that size, with nothing
/// made of it: for a panic alone, where a picture each time would be slow.
pub fn draw<'a, Message: 'a>(view: cosmic::Element<'a, Message>, size: (f32, f32), theme: &cosmic::Theme) {
    _ = drawn(view, size, theme, false);
}

/// The view drawn at that size: at rest, then with the pointer over each
/// part of it in turn (what's under it lights, and its tooltip comes),
/// then at rest again, which is the picture given back. `name` is the
/// picture's among `ORBIT_SHOTS`.
pub fn shoot<'a, Message: 'a>(name: &str, view: cosmic::Element<'a, Message>, size: (f32, f32), theme: &cosmic::Theme) -> Shot {
    let (width, height) = (size.0.ceil() as u32, size.1.ceil() as u32);
    let shot = Shot { width, height, rgba: drawn(view, size, theme, true).expect("a picture") };
    if let Some(folder) = std::env::var_os("ORBIT_SHOTS") {
        let folder = std::path::PathBuf::from(folder);
        _ = std::fs::create_dir_all(&folder);
        image::save_buffer(folder.join(format!("{name}.png")), &shot.rgba, shot.width, shot.height, image::ColorType::Rgba8).expect("the picture saved");
    }
    shot
}

/// `picture`: with the pointer over each part of it first, then the
/// picture of it at rest. Taken here, while the view is still there: the
/// renderer keeps only weak references to its paragraphs, and draws no
/// text once the view is gone.
fn drawn<'a, Message: 'a>(view: cosmic::Element<'a, Message>, size: (f32, f32), theme: &cosmic::Theme, picture: bool) -> Option<Vec<u8>> {
    let bounds = Size::new(size.0, size.1);
    let mut renderer =
        iced::futures::executor::block_on(<cosmic::Renderer as Headless>::new(iced::Font::default(), iced::Pixels(14.0), Some("tiny-skia")))
            .expect("the software renderer");
    let mut ui = UserInterface::build(view, bounds, Cache::default(), &mut renderer);
    let on: Color = theme.cosmic().on_bg_color().into();
    let style = renderer::Style { icon_color: on, text_color: on, scale_factor: 1.0 };
    let mut messages = Vec::new();
    let redraw = iced::Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
    _ = ui.update(std::slice::from_ref(&redraw), mouse::Cursor::Unavailable, &mut renderer, &mut clipboard::Null, &mut messages);
    ui.draw(&mut renderer, theme, &style, mouse::Cursor::Unavailable);
    if !picture {
        return None;
    }
    // The pointer over it, a step at a time: every hover's style is asked for.
    // No closer than a small button is wide, and no more than some hundreds
    // of stops however large the view: a draw each.
    let step = (size.0 * size.1 / STOPS).sqrt().max(STEP);
    let (mut x, mut y) = (step / 2.0, step / 2.0);
    while y < size.1 {
        while x < size.0 {
            let cursor = mouse::Cursor::Available(Point::new(x, y));
            let moved = iced::Event::Mouse(mouse::Event::CursorMoved { position: Point::new(x, y) });
            _ = ui.update(&[moved, redraw.clone()], cursor, &mut renderer, &mut clipboard::Null, &mut messages);
            ui.draw(&mut renderer, theme, &style, cursor);
            x += step;
        }
        x = step / 2.0;
        y += step;
    }
    let left = iced::Event::Mouse(mouse::Event::CursorLeft);
    _ = ui.update(&[left, redraw], mouse::Cursor::Unavailable, &mut renderer, &mut clipboard::Null, &mut messages);
    ui.draw(&mut renderer, theme, &style, mouse::Cursor::Unavailable);
    Some(renderer.screenshot(Size::new(size.0.ceil() as u32, size.1.ceil() as u32), 1.0, theme.cosmic().bg_color().into()))
}

/// How far apart the pointer's stops are, at the closest.
const STEP: f32 = 28.0;
/// About how many stops the pointer makes over a large view.
const STOPS: f32 = 250.0;

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic::widget;

    #[test]
    fn a_view_is_drawn_and_an_empty_one_is_blank() {
        for (name, theme) in themes() {
            let column = widget::Column::new()
                .push(widget::text::body("Orbit"))
                .push(widget::button::standard("A button").on_press(()))
                .push(widget::icon::from_name("audio-volume-high-symbolic").size(32));
            let shot = shoot(&format!("headless-{name}"), column.into(), (240.0, 120.0), &theme);
            assert_eq!(shot.rgba.len(), 240 * 120 * 4);
            assert!(shot.colors() > 1, "text, a button and an icon drawn in {name}: {} colors", shot.colors());
            let nothing = shoot::<()>(&format!("headless-{name}-empty"), widget::space().into(), (40.0, 40.0), &theme);
            assert_eq!(nothing.colors(), 1);
        }
    }
}

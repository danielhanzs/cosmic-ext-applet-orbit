// SPDX-License-Identifier: GPL-3.0-only

//! The weather drawn moving: its icons, and the weather card's backdrop (sun
//! rays, stars, drifting clouds, rain, snow, lightning). Each is drawn for
//! the time `t`, in seconds; the card redraws them while the popup is open.

use std::f32::consts::{PI, TAU};

use cosmic::iced::{
    Color, Point, Radians, Rectangle, Renderer, Size, mouse,
    widget::canvas::{self, Frame, Geometry, LineCap, Path, Stroke, path::Arc},
};

use crate::weather::Condition;

/// A weather icon, drawn on a 16 by 16 grid in the text's color, its sun,
/// rain and lightning in the accent; or all of it in `color`.
pub struct Glyph {
    pub condition: Condition,
    pub day: bool,
    pub t: f32,
    pub color: Option<Color>,
    /// The moon's phase, drawn at night (see `moon::phase`).
    pub moon: f32,
}

/// What moves behind the weather's head: the weather now, faintly.
pub struct Backdrop {
    pub condition: Condition,
    pub day: bool,
    pub t: f32,
    /// How near sunrise and sunset it is, 0 to 1 (see `twilight`): their
    /// colors under the rest.
    pub dawn: f32,
    pub dusk: f32,
}

/// `c` at `a` of its opacity. Kept within 0 to 1: the software renderer
/// panics on a color outside it.
pub fn faded(c: Color, a: f32) -> Color {
    Color { a: (c.a * a).clamp(0.0, 1.0), ..c }
}

/// A number from 0 to 1 that looks random, the same for the same `i`.
fn hash(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

pub fn stroke(color: Color, width: f32) -> Stroke<'static> {
    Stroke::default().with_color(color).with_width(width).with_line_cap(LineCap::Round)
}

/// A cloud standing on (x, y), its middle, about `w` wide.
fn cloud(frame: &mut Frame, x: f32, y: f32, w: f32, color: Color) {
    let r = w / 3.6;
    let path = Path::new(|b| {
        b.circle(Point::new(x - r * 0.9, y - r * 0.8), r * 0.8);
        b.circle(Point::new(x + r * 0.2, y - r * 1.25), r * 1.15);
        b.circle(Point::new(x + r * 1.15, y - r * 0.75), r * 0.75);
        b.rounded_rectangle(Point::new(x - r * 1.7, y - r), Size::new(r * 3.6, r), (r / 2.0).into());
    });
    frame.fill(&path, color);
}

/// A sun, its rays slowly turning.
fn sun(frame: &mut Frame, c: Point, r: f32, t: f32, color: Color) {
    frame.fill(&Path::circle(c, r), color);
    for i in 0..8 {
        let (sin, cos) = (i as f32 * TAU / 8.0 + t * 0.4).sin_cos();
        let ray = Path::line(Point::new(c.x + cos * r * 1.5, c.y + sin * r * 1.5), Point::new(c.x + cos * r * 2.1, c.y + sin * r * 2.1));
        frame.stroke(&ray, stroke(color, r * 0.32));
    }
}

/// The moon at `phase` (0 new, 0.5 full), lit on the right while waxing as
/// seen from the north. Its dark part faint, so a new moon still shows.
// ponytail: northern view only; flip `side` by the place's latitude if the south asks.
fn moon(frame: &mut Frame, c: Point, r: f32, color: Color, phase: f32) {
    frame.fill(&Path::circle(c, r), faded(color, 0.15));
    let side = if phase < 0.5 { 1.0 } else { -1.0 };
    // The shadow's edge, an ellipse's half: as wide as the disc when new, flipped when full.
    let edge = 1.0 - 2.0 * crate::moon::illumination(phase as f64) as f32;
    const STEPS: usize = 16;
    let at = |i: usize, width: f32| {
        let a = -PI / 2.0 + PI * i as f32 / STEPS as f32;
        Point::new(c.x + side * width * r * a.cos(), c.y + r * a.sin())
    };
    let path = Path::new(|b| {
        b.move_to(at(0, 1.0));
        (1..=STEPS).for_each(|i| b.line_to(at(i, 1.0)));
        (0..=STEPS).rev().for_each(|i| b.line_to(at(i, edge)));
        b.close();
    });
    frame.fill(&path, color);
}

/// A lightning bolt from (x, y) down, `h` tall.
fn bolt(frame: &mut Frame, x: f32, y: f32, h: f32, color: Color) {
    let u = h / 6.0;
    let path = Path::new(|b| {
        b.move_to(Point::new(x + u, y));
        b.line_to(Point::new(x - u * 1.2, y + u * 3.4));
        b.line_to(Point::new(x + u * 0.2, y + u * 3.4));
        b.line_to(Point::new(x - u * 0.8, y + h));
        b.line_to(Point::new(x + u * 1.6, y + u * 2.4));
        b.line_to(Point::new(x + u * 0.2, y + u * 2.4));
        b.close();
    });
    frame.fill(&path, color);
}

/// Whether lightning flashes at `t`: twice, quickly, every few seconds.
fn flashing(t: f32, every: f32) -> bool {
    let f = (t / every).fract() * every;
    f < 0.12 || (0.22..0.3).contains(&f)
}

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for Glyph {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let cosmic = theme.cosmic();
        let (fg, warm) = match self.color {
            Some(c) => (c, c),
            None => (cosmic.on_bg_color().into(), cosmic.accent_color().into()),
        };
        let mut frame = Frame::new(renderer, bounds.size());
        frame.scale(bounds.width.min(bounds.height) / 16.0);
        let t = self.t;
        let bob = (t * 1.6).sin() * 0.4;
        let falling = |frame: &mut Frame, drops: u32, speed: f32, color: Color| {
            for i in 0..drops {
                let p = (t * speed + i as f32 / drops as f32).fract();
                let x = 4.5 + i as f32 * 7.0 / drops.max(2) as f32 * 1.5;
                let y = 10.0 + p * 4.0;
                frame.stroke(&Path::line(Point::new(x, y), Point::new(x - 0.5, y + 1.6)), stroke(faded(color, 1.0 - p * 0.8), 1.2));
            }
        };
        match (self.condition, self.day) {
            (Condition::Clear, true) => sun(&mut frame, Point::new(8.0, 8.0), 3.2, t, warm),
            (Condition::Clear, false) => moon(&mut frame, Point::new(8.0, 8.0 + bob), 5.2, fg, self.moon),
            (Condition::PartlyCloudy, day) => {
                if day {
                    sun(&mut frame, Point::new(5.5, 5.5), 2.2, t, warm);
                } else {
                    moon(&mut frame, Point::new(6.0, 5.0 + bob * 0.5), 3.4, faded(fg, 0.7), self.moon);
                }
                cloud(&mut frame, 9.3 + bob, 14.5, 12.0, fg);
            }
            (Condition::Cloudy, _) => {
                cloud(&mut frame, 10.5 - bob, 9.5, 9.5, faded(fg, 0.5));
                cloud(&mut frame, 7.5 + bob, 14.5, 13.0, fg);
            }
            (Condition::Fog, _) => {
                for i in 0..4 {
                    let y = 3.5 + i as f32 * 3.0;
                    let dx = (t * 1.2 + i as f32 * 1.7).sin() * 1.2;
                    let short = if i % 2 == 1 { 3.0 } else { 0.0 };
                    frame.stroke(&Path::line(Point::new(2.0 + dx, y), Point::new(14.0 + dx - short, y)), stroke(fg, 1.5));
                }
            }
            (Condition::Drizzle, _) => {
                cloud(&mut frame, 8.0, 10.0, 13.5, fg);
                falling(&mut frame, 2, 0.8, warm);
            }
            (Condition::Rain, _) => {
                cloud(&mut frame, 8.0, 10.0, 13.5, fg);
                falling(&mut frame, 3, 1.3, warm);
            }
            (Condition::Storm, _) => {
                cloud(&mut frame, 8.0, 9.5, 13.5, fg);
                falling(&mut frame, 2, 1.6, faded(fg, 0.7));
                bolt(&mut frame, 8.5, 8.5, 7.0, faded(warm, if flashing(t, 3.0) { 1.0 } else { 0.55 }));
            }
            (Condition::Snow, _) => {
                cloud(&mut frame, 8.0, 10.0, 13.5, fg);
                for i in 0..3 {
                    let p = (t * 0.45 + i as f32 / 3.0).fract();
                    let x = 5.0 + i as f32 * 3.0 + (t * 2.0 + i as f32).sin() * 0.6;
                    frame.fill(&Path::circle(Point::new(x, 10.6 + p * 4.6), 0.8), faded(fg, 1.0 - p * 0.7));
                }
            }
        }
        vec![frame.into_geometry()]
    }
}

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for Backdrop {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let cosmic = theme.cosmic();
        let (fg, accent): (Color, Color) = (cosmic.on_bg_color().into(), cosmic.accent_color().into());
        let (w, h, t) = (bounds.width, bounds.height, self.t);
        let mut frame = Frame::new(renderer, bounds.size());
        // Dawn's pink over peach, dusk's violet over orange: the low sky warmest.
        for (amount, high, low) in [
            (self.dawn, Color::from_rgb(1.0, 0.62, 0.72), Color::from_rgb(1.0, 0.78, 0.58)),
            (self.dusk, Color::from_rgb(0.6, 0.42, 0.85), Color::from_rgb(1.0, 0.55, 0.25)),
        ] {
            if amount > 0.0 {
                let sky = canvas::gradient::Linear::new(Point::ORIGIN, Point::new(0.0, h))
                    .add_stop(0.0, faded(high, 0.1 * amount))
                    .add_stop(1.0, faded(low, 0.2 * amount));
                frame.fill_rectangle(Point::ORIGIN, bounds.size(), sky);
            }
        }
        // Where the weather's icon is: in the head, the card open or not.
        let icon = Point::new(34.0, (h / 2.0).min(36.0));
        // As many drops, flakes and stars as on the head alone, for each
        // head's height of the card.
        let more = |n: u32| (n as f32 * (h / 70.0).max(1.0)) as u32;
        let glow = |frame: &mut Frame, rays: bool| {
            for k in 0..4 {
                frame.fill(&Path::circle(icon, 24.0 + k as f32 * 14.0), faded(accent, 0.06));
            }
            if rays {
                for i in 0..12 {
                    let (sin, cos) = (i as f32 * TAU / 12.0 + t * 0.12).sin_cos();
                    let ray = Path::line(Point::new(icon.x + cos * 36.0, icon.y + sin * 36.0), Point::new(icon.x + cos * 110.0, icon.y + sin * 110.0));
                    frame.stroke(&ray, stroke(faded(accent, 0.08), 4.0));
                }
            }
        };
        let stars = |frame: &mut Frame| {
            for i in 0..more(26) {
                let twinkle = 0.5 + 0.5 * (t * (0.8 + hash(i + 200) * 2.0) + i as f32).sin();
                let at = Point::new(hash(i) * w, hash(i + 100) * h);
                frame.fill(&Path::circle(at, 0.6 + hash(i + 300) * 0.9), faded(fg, 0.12 + 0.4 * twinkle));
            }
        };
        let clouds = |frame: &mut Frame, alpha: f32| {
            for i in 0..4 {
                let width = 80.0 + hash(i + 7) * 50.0;
                let span = w + width;
                let x = (hash(i + 11) * span + t * (5.0 + i as f32 * 3.0)) % span - width / 2.0;
                cloud(frame, x, h * (0.45 + hash(i + 13) * 0.5) + width * 0.1, width, faded(fg, alpha));
            }
        };
        let rain = |frame: &mut Frame, drops: u32, speed: f32| {
            for i in 0..drops {
                let fall = speed * (0.8 + hash(i + 50) * 0.4);
                let y = ((t * fall / (h + 20.0)) + hash(i + 60)).fract() * (h + 20.0) - 10.0;
                let x = hash(i) * (w + 30.0) - y * 0.25;
                frame.stroke(&Path::line(Point::new(x, y), Point::new(x - 2.5, y + 10.0)), stroke(faded(fg, 0.16), 1.2));
            }
        };
        match (self.condition, self.day) {
            (Condition::Clear, true) => glow(&mut frame, true),
            (Condition::Clear, false) => stars(&mut frame),
            (Condition::PartlyCloudy, true) => {
                glow(&mut frame, false);
                clouds(&mut frame, 0.06);
            }
            (Condition::PartlyCloudy, false) => {
                stars(&mut frame);
                clouds(&mut frame, 0.06);
            }
            (Condition::Cloudy, _) => clouds(&mut frame, 0.08),
            (Condition::Fog, _) => {
                for i in 0..5 {
                    let y = h * (0.15 + i as f32 * 0.18);
                    let dx = (t * 0.3 + i as f32 * 1.3).sin() * 30.0;
                    frame.stroke(&Path::line(Point::new(-20.0 + dx, y), Point::new(w * 0.8 + dx, y)), stroke(faded(fg, 0.07), 7.0));
                }
            }
            (Condition::Drizzle, _) => rain(&mut frame, more(14), 60.0),
            (Condition::Rain, _) => rain(&mut frame, more(30), 110.0),
            (Condition::Storm, _) => {
                if flashing(t, 5.0) {
                    frame.fill_rectangle(Point::ORIGIN, bounds.size(), faded(accent, 0.16));
                }
                rain(&mut frame, more(36), 140.0);
            }
            (Condition::Snow, _) => {
                for i in 0..more(28) {
                    let fall = 10.0 + hash(i + 50) * 10.0;
                    let y = ((t * fall / (h + 10.0)) + hash(i + 60)).fract() * (h + 10.0) - 5.0;
                    let x = hash(i) * w + (t * 0.8 + i as f32).sin() * 6.0;
                    frame.fill(&Path::circle(Point::new(x, y), 1.0 + hash(i + 70) * 1.3), faded(fg, 0.3));
                }
            }
        }
        vec![frame.into_geometry()]
    }
}

/// A card's arrow: pointing down, turned by `turn` (0 to 1) to point up.
pub struct Chevron {
    pub turn: f32,
}

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for Chevron {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        frame.translate(cosmic::iced::Vector::new(bounds.width / 2.0, bounds.height / 2.0));
        frame.rotate(self.turn * PI);
        let arrow = Path::new(|b| {
            b.move_to(Point::new(-4.5, -2.2));
            b.line_to(Point::new(0.0, 2.3));
            b.line_to(Point::new(4.5, -2.2));
        });
        frame.stroke(&arrow, stroke(theme.cosmic().on_bg_color().into(), 1.8));
        vec![frame.into_geometry()]
    }
}

/// A clock's face with its hands at a time: the seconds' in the accent.
pub struct Dial {
    pub hour: f32,
    pub minute: f32,
    pub second: f32,
}

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for Dial {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let cosmic = theme.cosmic();
        let (fg, accent): (Color, Color) = (cosmic.on_bg_color().into(), cosmic.accent_color().into());
        let mut frame = Frame::new(renderer, bounds.size());
        let c = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let r = bounds.width.min(bounds.height) / 2.0 - 1.0;
        frame.stroke(&Path::circle(c, r), stroke(faded(fg, 0.35), 1.2));
        for i in 0..4 {
            let (sin, cos) = (i as f32 * TAU / 4.0).sin_cos();
            frame.fill(&Path::circle(Point::new(c.x + cos * r * 0.78, c.y + sin * r * 0.78), 0.8), faded(fg, 0.5));
        }
        // Turns from 12 o'clock, clockwise.
        let mut hand = |turns: f32, length: f32, color: Color, width: f32| {
            let (sin, cos) = (turns * TAU - PI / 2.0).sin_cos();
            frame.stroke(&Path::line(c, Point::new(c.x + cos * r * length, c.y + sin * r * length)), stroke(color, width));
        };
        let minutes = self.minute + self.second / 60.0;
        hand((self.hour % 12.0 + minutes / 60.0) / 12.0, 0.5, fg, 2.0);
        hand(minutes / 60.0, 0.75, fg, 1.5);
        hand(self.second / 60.0, 0.82, accent, 1.0);
        frame.fill(&Path::circle(c, 1.4), accent);
        vec![frame.into_geometry()]
    }
}

/// Wi-Fi's waves lighting up outwards in turn, in the accent: looking for
/// networks.
pub struct Waves {
    pub t: f32,
}

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for Waves {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let accent: Color = theme.cosmic().accent_color().into();
        let mut frame = Frame::new(renderer, bounds.size());
        let c = Point::new(bounds.width / 2.0, bounds.height - 2.0);
        frame.fill(&Path::circle(c, 1.8), accent);
        for i in 0..3 {
            // Each wave brightest as the beat passes it.
            let lit = 1.0 - (self.t * 1.6 - i as f32 / 3.0).rem_euclid(1.0);
            let arc = Path::new(|b| {
                b.arc(Arc { center: c, radius: 5.5 + i as f32 * 5.0, start_angle: Radians(PI * 1.25), end_angle: Radians(PI * 1.75) });
            });
            frame.stroke(&arc, stroke(faded(accent, 0.2 + 0.8 * lit), 2.0));
        }
        vec![frame.into_geometry()]
    }
}

/// Levels (0 to 1) over time as a filled line, the newest at the right,
/// `grow` of their height.
pub struct Curve {
    pub values: Vec<f32>,
    pub grow: f32,
}

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for Curve {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let accent: Color = theme.cosmic().accent_color().into();
        let mut frame = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        if self.values.len() < 2 {
            return vec![frame.into_geometry()];
        }
        // As many steps as the card keeps levels: fewer start from the right.
        let step = w / 39.0;
        let first = w - step * (self.values.len() - 1) as f32;
        let at = |i: usize| Point::new(first + step * i as f32, h - 1.0 - (h - 3.0) * self.values[i].clamp(0.0, 1.0) * self.grow);
        // Smooth: through the middles, bent at the levels.
        let trace = |b: &mut canvas::path::Builder| {
            b.move_to(at(0));
            for i in 1..self.values.len() {
                let (p, q) = (at(i - 1), at(i));
                b.quadratic_curve_to(p, Point::new((p.x + q.x) / 2.0, (p.y + q.y) / 2.0));
            }
            b.line_to(at(self.values.len() - 1));
        };
        let area = Path::new(|b| {
            trace(b);
            b.line_to(Point::new(w, h));
            b.line_to(Point::new(first, h));
            b.close();
        });
        frame.fill(&area, faded(accent, 0.22));
        frame.stroke(&Path::new(trace), stroke(accent, 1.6));
        vec![frame.into_geometry()]
    }
}

/// The volume's icon, drawn to its level: a speaker with as many waves as
/// it's loud, crossed out when muted.
pub struct Level {
    pub level: f32,
    pub muted: bool,
    /// Its size, around the middle: 1 as drawn (see `flourish::bump`).
    pub bump: f32,
}

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for Level {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let fg: Color = theme.cosmic().on_bg_color().into();
        let mut frame = Frame::new(renderer, bounds.size());
        frame.scale(bounds.width.min(bounds.height) / 16.0);
        frame.translate(cosmic::iced::Vector::new(8.0, 8.0));
        frame.scale(self.bump);
        frame.translate(cosmic::iced::Vector::new(-8.0, -8.0));
        let level = self.level.clamp(0.0, 1.0);
        let body = Path::new(|b| {
            b.move_to(Point::new(1.5, 6.0));
            b.line_to(Point::new(4.0, 6.0));
            b.line_to(Point::new(7.5, 3.0));
            b.line_to(Point::new(7.5, 13.0));
            b.line_to(Point::new(4.0, 10.0));
            b.line_to(Point::new(1.5, 10.0));
            b.close();
        });
        frame.fill(&body, fg);
        if self.muted {
            frame.stroke(&Path::line(Point::new(10.0, 6.0), Point::new(14.0, 10.0)), stroke(fg, 1.4));
            frame.stroke(&Path::line(Point::new(14.0, 6.0), Point::new(10.0, 10.0)), stroke(fg, 1.4));
        } else {
            // Each wave comes in over its third of the way up.
            for i in 0..3 {
                let lit = ((level - i as f32 / 3.0) * 3.0).clamp(0.0, 1.0);
                let wave = Path::new(|b| {
                    b.arc(Arc { center: Point::new(7.5, 8.0), radius: 2.6 + i as f32 * 2.2, start_angle: Radians(-PI / 4.0), end_angle: Radians(PI / 4.0) });
                });
                frame.stroke(&wave, stroke(faded(fg, 0.18 + 0.82 * lit), 1.3));
            }
        }
        vec![frame.into_geometry()]
    }
}

/// A ring filled as far as `done` (0 to 1), in the accent: a timer's;
/// `confetti` seconds into a burst from it, a focus done.
pub struct Ring {
    pub done: f32,
    pub pulse: f32,
    pub confetti: Option<f32>,
}

/// Seconds the confetti flies.
pub const CONFETTI: f32 = 1.2;

/// A frame reaching `out` past the widget on every side: for what flies
/// beyond it. Drawn at the widget's own coordinates.
fn wide(renderer: &Renderer, bounds: Rectangle, out: f32) -> Frame {
    Frame::with_bounds(renderer, Rectangle::new(Point::new(-out, -out), Size::new(bounds.width + out * 2.0, bounds.height + out * 2.0)))
}

/// Confetti from `c`, `t` seconds in: two dozen bits thrown up and out,
/// falling, turning and fading.
fn confetti(frame: &mut Frame, c: Point, t: f32, accent: Color) {
    let colors = [accent, Color::from_rgb(1.0, 0.78, 0.2), Color::from_rgb(0.95, 0.42, 0.6), Color::from_rgb(0.3, 0.78, 0.72), Color::from_rgb(0.45, 0.6, 1.0)];
    let fade = 1.0 - (t / CONFETTI).clamp(0.0, 1.0).powi(2);
    for i in 0..24u32 {
        let (sin, cos) = (-PI / 2.0 + (hash(i) - 0.5) * PI * 1.5).sin_cos();
        let speed = 50.0 + hash(i + 24) * 60.0;
        let at = Point::new(c.x + cos * speed * t, c.y + sin * speed * t + 100.0 * t * t);
        let spin = t * (4.0 + hash(i + 48) * 8.0) + i as f32;
        frame.with_save(|f| {
            f.translate(cosmic::iced::Vector::new(at.x, at.y));
            f.rotate(spin);
            f.fill_rectangle(Point::new(-2.0, -1.0), Size::new(4.0, 2.0), faded(colors[i as usize % colors.len()], fade));
        });
    }
}

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for Ring {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let cosmic = theme.cosmic();
        let (fg, accent): (Color, Color) = (cosmic.on_bg_color().into(), cosmic.accent_color().into());
        let mut frame = Frame::new(renderer, bounds.size());
        let c = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let r = bounds.width.min(bounds.height) / 2.0 - 2.0;
        frame.stroke(&Path::circle(c, r), stroke(faded(fg, 0.18), 2.5));
        let done = self.done.clamp(0.0, 1.0);
        if done > 0.0 {
            let arc = Path::new(|b| {
                b.arc(Arc { center: c, radius: r, start_angle: Radians(-PI / 2.0), end_angle: Radians(-PI / 2.0 + TAU * done) });
            });
            frame.stroke(&arc, stroke(accent, 2.5));
        }
        frame.fill(&Path::circle(c, 1.5 + self.pulse), accent);
        let mut layers = vec![frame.into_geometry()];
        if let Some(t) = self.confetti.filter(|t| *t < CONFETTI) {
            let mut wide = wide(renderer, bounds, 120.0);
            confetti(&mut wide, c, t, accent);
            layers.push(wide.into_geometry());
        }
        layers
    }
}

/// A birthday's cake: in the accent (on it, when `on_accent`), its flame
/// warm; `sparkle` seconds into a twinkle around it, on the day.
pub struct Cake {
    pub on_accent: bool,
    pub sparkle: Option<f32>,
}

/// Seconds the sparkle twinkles.
pub const SPARKLE: f32 = 1.0;

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for Cake {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let cosmic = theme.cosmic();
        let accent: Color = cosmic.accent_color().into();
        let color: Color = if self.on_accent { cosmic.accent_button.on.into() } else { accent };
        let warm = Color::from_rgb(1.0, 0.62, 0.15);
        let mut frame = Frame::new(renderer, bounds.size());
        // Drawn on a 16 by 12 grid, in the middle.
        let k = (bounds.width / 16.0).min(bounds.height / 12.0);
        frame.translate(cosmic::iced::Vector::new((bounds.width - 16.0 * k) / 2.0, (bounds.height - 12.0 * k) / 2.0));
        frame.scale(k);
        frame.fill(&Path::rounded_rectangle(Point::new(2.0, 6.0), Size::new(12.0, 6.0), 1.5.into()), color);
        frame.fill_rectangle(Point::new(7.2, 2.6), Size::new(1.6, 3.4), color);
        frame.fill(&Path::circle(Point::new(8.0, 1.4), 1.4), warm);
        let mut layers = vec![frame.into_geometry()];
        if let Some(t) = self.sparkle.filter(|t| *t < SPARKLE) {
            let mut wide = wide(renderer, bounds, 16.0);
            let c = Point::new(bounds.width / 2.0, bounds.height / 2.0);
            let reach = bounds.width.max(bounds.height) * 0.6 + 2.0;
            for i in 0..6u32 {
                // Each star in its turn: grows, shines, shrinks.
                let p = ((t / SPARKLE - hash(i + 90) * 0.4) / 0.6).clamp(0.0, 1.0);
                let size = (p * PI).sin() * 2.6;
                if size <= 0.05 {
                    continue;
                }
                let (sin, cos) = (i as f32 * TAU / 6.0 + hash(i + 91)).sin_cos();
                let r = reach * (0.8 + 0.4 * p);
                let at = Point::new(c.x + cos * r, c.y + sin * r);
                let star = Path::new(|b| {
                    b.move_to(Point::new(at.x, at.y - size));
                    b.line_to(Point::new(at.x + size * 0.3, at.y - size * 0.3));
                    b.line_to(Point::new(at.x + size, at.y));
                    b.line_to(Point::new(at.x + size * 0.3, at.y + size * 0.3));
                    b.line_to(Point::new(at.x, at.y + size));
                    b.line_to(Point::new(at.x - size * 0.3, at.y + size * 0.3));
                    b.line_to(Point::new(at.x - size, at.y));
                    b.line_to(Point::new(at.x - size * 0.3, at.y - size * 0.3));
                    b.close();
                });
                wide.fill(&star, faded(if i % 2 == 0 { warm } else { accent }, (p * PI).sin()));
            }
            layers.push(wide.into_geometry());
        }
        layers
    }
}

/// How much of dawn's (or dusk's) colors, 0 to 1, `minutes` from sunrise
/// (or sunset): all within half an hour, easing out to none by fifty.
pub fn twilight(minutes: f32) -> f32 {
    let x = ((50.0 - minutes.abs()) / 20.0).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A check mark drawing itself in, `done` of it (0 to 1), in the accent.
pub struct Check {
    pub done: f32,
}

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for Check {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        frame.scale(bounds.width.min(bounds.height) / 16.0);
        let (a, b, c) = (Point::new(3.0, 8.5), Point::new(6.5, 12.0), Point::new(13.0, 4.0));
        let (first, second) = (a.distance(b), b.distance(c));
        // As far along the two strokes as it's done.
        let d = self.done.clamp(0.0, 1.0) * (first + second);
        let along = |p: Point, q: Point, f: f32| Point::new(p.x + (q.x - p.x) * f, p.y + (q.y - p.y) * f);
        if d > 0.0 {
            let path = Path::new(|p| {
                p.move_to(a);
                if d <= first {
                    p.line_to(along(a, b, d / first));
                } else {
                    p.line_to(b);
                    p.line_to(along(b, c, (d - first) / second));
                }
            });
            frame.stroke(&path, stroke(theme.cosmic().accent_color().into(), 2.0));
        }
        vec![frame.into_geometry()]
    }
}

/// What drifts behind the calendar's head, a picture for each month.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Season {
    /// January: snow, thick, and frost glinting.
    DeepSnow,
    /// February: hearts rising, a few flakes still.
    Hearts,
    /// March: spring rain and the first small leaves.
    SpringRain,
    /// April: cherry petals.
    Petals,
    /// May: butterflies.
    Butterflies,
    /// June: dandelion seeds floating.
    Seeds,
    /// July: fireflies.
    Fireflies,
    /// August: shooting stars (the Perseids).
    ShootingStars,
    /// September: the first leaves, green and yellow.
    EarlyLeaves,
    /// October: leaves in orange and red.
    Leaves,
    /// November: drizzle, and brown leaves.
    Drizzle,
    /// December: snow crystals.
    Snow,
}

impl Season {
    /// By the month; south of the equator six months on, but for
    /// February's hearts, which keep to the calendar.
    pub fn of(month: i8, south: bool) -> Season {
        const YEAR: [Season; 12] = [
            Season::DeepSnow,
            Season::Hearts,
            Season::SpringRain,
            Season::Petals,
            Season::Butterflies,
            Season::Seeds,
            Season::Fireflies,
            Season::ShootingStars,
            Season::EarlyLeaves,
            Season::Leaves,
            Season::Drizzle,
            Season::Snow,
        ];
        let at = (month.clamp(1, 12) - 1) as usize;
        if month == 2 || !south { YEAR[at] } else { YEAR[(at + 6) % 12] }
    }
}

/// Behind the calendar's head while the cards move, `fade` 1 to 0 as the
/// motion stops: the month's picture.
pub struct Seasonal {
    pub season: Season,
    pub t: f32,
    pub fade: f32,
}

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for Seasonal {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let fg: Color = theme.cosmic().on_bg_color().into();
        let (w, h, t, fade) = (bounds.width, bounds.height, self.t, self.fade);
        let mut frame = Frame::new(renderer, bounds.size());
        // Made for the head's height: more of them, a little faster, over
        // a whole open card.
        let tall = (h / 56.0).clamp(1.0, 5.0);
        let n = |count: u32| (count as f32 * tall).round() as u32;
        // Something going through the area and round again, swaying; up
        // when `speed` is negative.
        let drifting = |i: u32, speed: f32, sway: f32| {
            let span = h + 16.0;
            let fall = speed * tall.sqrt() * (0.7 + hash(i + 50) * 0.6);
            let y = ((t * fall / span) + hash(i + 60)).rem_euclid(1.0) * span - 8.0;
            let x = hash(i) * w + (t * (0.5 + hash(i + 80) * 0.5) + i as f32).sin() * sway;
            Point::new(x, y)
        };
        let at = |f: &mut Frame, p: Point, turn: f32, draw: &dyn Fn(&mut Frame)| {
            f.with_save(|f| {
                f.translate(cosmic::iced::Vector::new(p.x, p.y));
                f.rotate(turn);
                draw(f);
            });
        };
        let snow = |f: &mut Frame, count: u32, big: f32| {
            for i in 0..n(count) {
                let p = drifting(i, 7.0, 6.0);
                let r = (2.6 + hash(i + 70) * 2.2) * big;
                let spin = t * (0.3 + hash(i + 90) * 0.4) * if i % 2 == 0 { 1.0 } else { -1.0 };
                let color = faded(fg, (0.3 + hash(i + 100) * 0.2) * fade);
                at(f, p, spin, &|f| f.stroke(&flake(r), stroke(color, 0.7)));
            }
        };
        let rain = |f: &mut Frame, count: u32, color: Color, length: f32| {
            for i in 0..n(count) {
                let span = h + 16.0;
                let y = ((t * 40.0 * tall.sqrt() * (0.8 + hash(i + 50) * 0.4) / span) + hash(i + 60)).fract() * span - 8.0;
                let x = (hash(i) * w + y * 0.25).rem_euclid(w.max(1.0));
                let top = Point::new(x, y);
                f.stroke(&Path::line(top, Point::new(x + length * 0.25, y + length)), stroke(faded(color, 0.45 * fade), 0.8));
            }
        };
        let leaves = |f: &mut Frame, count: u32, colors: &[Color]| {
            for i in 0..n(count) {
                let p = drifting(i, 8.0, 12.0);
                let size = 3.2 + hash(i + 70) * 2.0;
                // Rocking as it falls, as leaves do.
                let rock = (t * (1.1 + hash(i + 90) * 0.6) + i as f32).sin() * 0.9 + hash(i + 95) * TAU;
                let color = faded(colors[i as usize % colors.len()], 0.6 * fade);
                at(f, p, rock, &|f| {
                    f.fill(&leaf(size), color);
                    f.stroke(&Path::line(Point::new(0.0, -size), Point::new(0.0, size * 1.25)), stroke(faded(Color::BLACK, 0.18 * fade), 0.5));
                });
            }
        };
        match self.season {
            Season::Snow => snow(&mut frame, 9, 1.0),
            Season::DeepSnow => {
                snow(&mut frame, 14, 1.15);
                // Frost glinting here and there.
                for i in 0..n(6) {
                    let glint = (0.5 + 0.5 * (t * 1.5 + hash(i + 120) * TAU).sin()).powi(6);
                    let p = Point::new(hash(i + 130) * w, hash(i + 140) * h);
                    let color = faded(fg, 0.6 * glint * fade);
                    frame.stroke(&Path::line(Point::new(p.x - 2.5, p.y), Point::new(p.x + 2.5, p.y)), stroke(color, 0.6));
                    frame.stroke(&Path::line(Point::new(p.x, p.y - 2.5), Point::new(p.x, p.y + 2.5)), stroke(color, 0.6));
                }
            }
            Season::Hearts => {
                snow(&mut frame, 4, 0.8);
                let reds = [Color::from_rgb8(0xf4, 0x3f, 0x5e), Color::from_rgb8(0xfb, 0x71, 0x85), Color::from_rgb8(0xf9, 0xa8, 0xd4)];
                for i in 0..n(6) {
                    let p = drifting(i + 20, -6.0, 7.0);
                    let size = 2.6 + hash(i + 70) * 1.8;
                    let tilt = (t * 1.3 + i as f32).sin() * 0.3;
                    let color = faded(reds[i as usize % 3], 0.6 * fade);
                    at(&mut frame, p, tilt, &|f| f.fill(&heart(size), color));
                }
            }
            Season::SpringRain => {
                rain(&mut frame, 12, Color::from_rgb8(0x7d, 0xd3, 0xfc), 5.0);
                leaves(&mut frame, 3, &[Color::from_rgb8(0x84, 0xcc, 0x16), Color::from_rgb8(0x4a, 0xde, 0x80)]);
            }
            Season::Petals => {
                let pinks = [Color::from_rgb8(0xf9, 0xa8, 0xd4), Color::from_rgb8(0xfb, 0xcf, 0xe8), Color::from_rgb8(0xfd, 0xf2, 0xf8)];
                for i in 0..n(9) {
                    let p = drifting(i, 6.0, 9.0);
                    let size = 2.2 + hash(i + 70) * 1.6;
                    let spin = t * (0.8 + hash(i + 90)) + hash(i + 95) * TAU;
                    let color = faded(pinks[i as usize % 3], 0.6 * fade);
                    // Tumbling: narrower as it turns edge-on.
                    let edge = 0.45 + 0.55 * (t * 1.7 + i as f32).sin().abs();
                    at(&mut frame, p, spin, &|f| {
                        f.scale_nonuniform(cosmic::iced::Vector::new(1.0, edge));
                        f.fill(&petal(size), color);
                    });
                }
            }
            Season::Butterflies => {
                let wings = [Color::from_rgb8(0xfb, 0xbf, 0x24), Color::from_rgb8(0x60, 0xa5, 0xfa), Color::from_rgb8(0xf4, 0x72, 0xb6)];
                for i in 0..n(4) {
                    // Fluttering across, up and down, wings beating.
                    let x = (hash(i) * w + t * (8.0 + hash(i + 80) * 6.0)).rem_euclid(w + 20.0) - 10.0;
                    let y = h * (0.25 + 0.5 * hash(i + 60)) + (t * 2.2 + i as f32).sin() * 5.0;
                    let beat = 0.25 + 0.75 * (t * 14.0 + i as f32).sin().abs();
                    let color = faded(wings[i as usize % 3], 0.75 * fade);
                    at(&mut frame, Point::new(x, y), (t * 2.2 + i as f32).cos() * 0.3, &|f| {
                        f.with_save(|f| {
                            f.scale_nonuniform(cosmic::iced::Vector::new(beat, 1.0));
                            f.fill(&butterfly(3.2), color);
                        });
                        f.fill(&Path::rectangle(Point::new(-0.4, -2.2), Size::new(0.8, 4.4)), faded(Color::BLACK, 0.4 * fade));
                    });
                }
            }
            Season::Seeds => {
                for i in 0..n(7) {
                    let p = drifting(i, -4.0, 14.0);
                    let r = 2.4 + hash(i + 70) * 1.4;
                    let color = faded(fg, 0.4 * fade);
                    let turn = (t * 0.6 + i as f32).sin() * 0.5;
                    at(&mut frame, p, turn, &|f| {
                        // A dandelion seed: a stalk and its fluff.
                        f.stroke(&Path::line(Point::new(0.0, 0.0), Point::new(0.0, r * 1.6)), stroke(color, 0.5));
                        for k in 0..7 {
                            let (s, c) = (-PI / 2.0 + (k as f32 - 3.0) * 0.38).sin_cos();
                            f.stroke(&Path::line(Point::ORIGIN, Point::new(c * r, s * r)), stroke(color, 0.4));
                        }
                    });
                }
            }
            Season::Fireflies => {
                let glow = Color::from_rgb8(0xfd, 0xe6, 0x8a);
                for i in 0..n(7) {
                    // Wandering, not falling; blinking on and off.
                    let x = (hash(i) * w + (t * (0.25 + hash(i + 80) * 0.3) + i as f32 * 2.1).sin() * 18.0).rem_euclid(w.max(1.0));
                    let y = h * (0.2 + 0.6 * hash(i + 60)) + (t * (0.4 + hash(i + 85) * 0.3) + i as f32).cos() * 6.0;
                    let blink = (0.5 + 0.5 * (t * (1.2 + hash(i + 90)) + hash(i + 95) * TAU).sin()).powi(3);
                    let p = Point::new(x, y);
                    frame.fill(&Path::circle(p, 3.4), faded(glow, 0.14 * blink * fade));
                    frame.fill(&Path::circle(p, 1.1), faded(glow, 0.8 * blink * fade));
                }
            }
            Season::ShootingStars => {
                // Faint stars, and now and then one shooting across.
                for i in 0..n(10) {
                    let twinkle = 0.5 + 0.5 * (t * (1.0 + hash(i + 90)) + hash(i + 95) * TAU).sin();
                    let p = Point::new(hash(i + 130) * w, hash(i + 140) * h);
                    frame.fill(&Path::circle(p, 0.7), faded(fg, (0.15 + 0.25 * twinkle) * fade));
                }
                for i in 0..n(2) {
                    let period = 3.5 + i as f32 * 1.7;
                    let phase = ((t + hash(i + 150) * period) / period).fract();
                    if phase < 0.25 {
                        let k = phase / 0.25;
                        let start = Point::new(w * (0.15 + 0.5 * hash(i + 160)), h * 0.1);
                        let head = Point::new(start.x + k * w * 0.3, start.y + k * h * 0.6);
                        let tail = Point::new(head.x - w * 0.08, head.y - h * 0.16);
                        let bright = (1.0 - k) * fade;
                        frame.stroke(&Path::line(tail, head), stroke(faded(fg, 0.5 * bright), 1.0));
                        frame.fill(&Path::circle(head, 1.1), faded(fg, 0.9 * bright));
                    }
                }
            }
            Season::EarlyLeaves => leaves(
                &mut frame,
                6,
                &[Color::from_rgb8(0xa3, 0xe6, 0x35), Color::from_rgb8(0xfa, 0xcc, 0x15), Color::from_rgb8(0xea, 0xb3, 0x08)],
            ),
            Season::Leaves => leaves(
                &mut frame,
                8,
                &[Color::from_rgb8(0xf5, 0x9e, 0x0b), Color::from_rgb8(0xef, 0x44, 0x44), Color::from_rgb8(0xd9, 0x77, 0x06), Color::from_rgb8(0xea, 0x58, 0x0c)],
            ),
            Season::Drizzle => {
                rain(&mut frame, 14, Color::from_rgb8(0x94, 0xa3, 0xb8), 4.0);
                leaves(&mut frame, 3, &[Color::from_rgb8(0x92, 0x40, 0x0e), Color::from_rgb8(0xa1, 0x62, 0x07)]);
            }
        }
        vec![frame.into_geometry()]
    }
}

/// A small heart, its point down.
fn heart(r: f32) -> Path {
    Path::new(|b| {
        b.move_to(Point::new(0.0, r));
        b.bezier_curve_to(Point::new(-r * 1.6, -r * 0.1), Point::new(-r * 0.6, -r * 1.3), Point::new(0.0, -r * 0.4));
        b.bezier_curve_to(Point::new(r * 0.6, -r * 1.3), Point::new(r * 1.6, -r * 0.1), Point::new(0.0, r));
        b.close();
    })
}

/// A butterfly's wings, round the origin: a bigger pair above, a smaller below.
fn butterfly(r: f32) -> Path {
    Path::new(|b| {
        for side in [-1.0f32, 1.0] {
            b.move_to(Point::ORIGIN);
            b.quadratic_curve_to(Point::new(side * r * 1.4, -r * 1.3), Point::new(side * r * 0.9, r * 0.1));
            b.close();
            b.move_to(Point::ORIGIN);
            b.quadratic_curve_to(Point::new(side * r * 1.0, r * 1.1), Point::new(side * r * 0.3, r * 0.8));
            b.close();
        }
    })
}

/// A snow crystal of radius `r` round the origin: six arms, each with two
/// small branches.
fn flake(r: f32) -> Path {
    Path::new(|b| {
        for arm in 0..6 {
            let a = arm as f32 * TAU / 6.0;
            let (sin, cos) = a.sin_cos();
            b.move_to(Point::ORIGIN);
            b.line_to(Point::new(cos * r, sin * r));
            // The branches, two thirds out, angled back by 40°.
            let (bx, by) = (cos * r * 0.6, sin * r * 0.6);
            for side in [-1.0f32, 1.0] {
                let (s, c) = (a + side * 0.7).sin_cos();
                b.move_to(Point::new(bx, by));
                b.line_to(Point::new(bx + c * r * 0.35, by + s * r * 0.35));
            }
        }
    })
}

/// A cherry petal pointing up, its notched end down.
fn petal(r: f32) -> Path {
    Path::new(|b| {
        b.move_to(Point::new(0.0, -r));
        b.quadratic_curve_to(Point::new(r * 1.1, -r * 0.2), Point::new(r * 0.35, r));
        b.line_to(Point::new(0.0, r * 0.7));
        b.line_to(Point::new(-r * 0.35, r));
        b.quadratic_curve_to(Point::new(-r * 1.1, -r * 0.2), Point::new(0.0, -r));
        b.close();
    })
}

/// A leaf: pointed at both ends, wider near its stem.
fn leaf(r: f32) -> Path {
    Path::new(|b| {
        b.move_to(Point::new(0.0, -r));
        b.quadratic_curve_to(Point::new(r * 0.9, r * 0.1), Point::new(0.0, r));
        b.quadratic_curve_to(Point::new(-r * 0.9, r * 0.1), Point::new(0.0, -r));
        b.close();
    })
}

/// A small five-pointed star in the accent: Christmas, on the calendar.
pub struct Star;

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for Star {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let c = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let r = bounds.width.min(bounds.height) / 2.0;
        let path = Path::new(|b| {
            for i in 0..10 {
                let (sin, cos) = (i as f32 * PI / 5.0 - PI / 2.0).sin_cos();
                let k = if i % 2 == 0 { r } else { r * 0.42 };
                let p = Point::new(c.x + cos * k, c.y + sin * k);
                if i == 0 { b.move_to(p) } else { b.line_to(p) }
            }
            b.close();
        });
        frame.fill(&path, Color::from(theme.cosmic().accent_color()));
        vec![frame.into_geometry()]
    }
}

/// A limit's bar: filled as far as `fill` (0..1) in the color of `level`
/// (0..1 used: the accent, amber from three quarters, red from nine
/// tenths), deepening toward its end; a mark at `pace` (the window's time
/// gone); and for `t` seconds in, a light passing over once.
pub struct Meter {
    pub fill: f32,
    pub level: f32,
    pub pace: Option<f32>,
    pub t: Option<f32>,
}

impl Meter {
    pub const HEIGHT: f32 = 12.0;

    /// The color for so much used.
    pub fn color(level: f32, theme: &cosmic::Theme) -> Color {
        let cosmic = theme.cosmic();
        match level {
            l if l >= 0.9 => cosmic.destructive_color().into(),
            // An amber of its own: the theme's warning is pale as a bar.
            l if l >= 0.75 => Color::from_rgb8(0xFF, 0xA8, 0x1F),
            _ => cosmic.accent_color().into(),
        }
    }
}

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for Meter {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let on: Color = theme.cosmic().on_bg_color().into();
        let color = Self::color(self.level, theme);
        // The bar, with room above and below for the mark to stand out of it.
        let (w, h, top) = (bounds.width, bounds.height - 4.0, 2.0);
        let bar = |width: f32| Path::rounded_rectangle(Point::new(0.0, top), Size::new(width, h), (h / 2.0).into());
        frame.fill(&bar(w), faded(on, 0.12));
        let fill = self.fill.clamp(0.0, 1.0) * w;
        if fill > 0.5 {
            // Never narrower than its round ends.
            let fill = fill.max(h);
            let deepening = canvas::gradient::Linear::new(Point::new(0.0, 0.0), Point::new(fill, 0.0))
                .add_stop(0.0, faded(color, 0.55))
                .add_stop(1.0, color);
            frame.fill(&bar(fill), deepening);
            // The light: a soft band from end to end, once, as the popup opens.
            if let Some(t) = self.t.filter(|t| (0.6..1.7).contains(t)) {
                let (band, x) = (fill.min(28.0), (t - 0.6) / 1.1);
                let at = (fill - band) * x * x * (3.0 - 2.0 * x);
                let glint = canvas::gradient::Linear::new(Point::new(at, 0.0), Point::new(at + band, 0.0))
                    .add_stop(0.0, faded(Color::WHITE, 0.0))
                    .add_stop(0.5, faded(Color::WHITE, 0.45 * (x * PI).sin()))
                    .add_stop(1.0, faded(Color::WHITE, 0.0));
                frame.fill(&Path::rounded_rectangle(Point::new(at, top), Size::new(band, h), (h / 2.0).into()), glint);
            }
        }
        if let Some(pace) = self.pace {
            // (Not `clamp`: it panics on a bar narrower than its own mark.)
            let x = (pace.clamp(0.0, 1.0) * w).min(w - 1.0).max(1.0);
            frame.fill(&Path::rounded_rectangle(Point::new(x - 1.0, 0.0), Size::new(2.0, bounds.height), 1.0.into()), faded(on, 0.75));
        }
        vec![frame.into_geometry()]
    }
}

/// From 0 to 1 over `seconds`, fast then slow.
pub fn ease(elapsed: f32, seconds: f32) -> f32 {
    let x = (elapsed / seconds).clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_a_month_and_south_six_on() {
        assert_eq!(Season::of(12, false), Season::Snow);
        assert_eq!(Season::of(1, false), Season::DeepSnow);
        assert_eq!(Season::of(8, false), Season::ShootingStars);
        assert_eq!(Season::of(12, true), Season::Seeds);
        assert_eq!(Season::of(7, true), Season::DeepSnow);
        // February's hearts keep to the calendar, south too.
        assert_eq!((Season::of(2, false), Season::of(2, true)), (Season::Hearts, Season::Hearts));
    }

    #[test]
    fn eases_and_hashes() {
        assert_eq!((ease(0.0, 1.0), ease(2.0, 1.0)), (0.0, 1.0));
        assert!(ease(0.5, 1.0) > 0.5);
        assert!((0..1000).map(hash).all(|v| (0.0..=1.0).contains(&v)));
        assert_ne!(hash(1), hash(2));
        assert!(flashing(0.05, 5.0) && !flashing(1.0, 5.0));
        // Never past opaque, whatever it's asked: tiny-skia panics on that.
        assert_eq!(faded(Color::WHITE, 1.7).a, 1.0);
        assert_eq!(faded(Color::WHITE, -0.3).a, 0.0);
    }

    #[test]
    fn twilight_eases_out_around_the_sun() {
        assert_eq!((twilight(0.0), twilight(-30.0), twilight(30.0)), (1.0, 1.0, 1.0));
        assert_eq!((twilight(50.0), twilight(-90.0), twilight(f32::MAX)), (0.0, 0.0, 0.0));
        let edge = twilight(40.0);
        assert!(edge > 0.0 && edge < 1.0 && (edge - twilight(-40.0)).abs() < 1e-6);
        assert!(twilight(35.0) > twilight(45.0));
    }
}

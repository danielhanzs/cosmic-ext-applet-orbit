// SPDX-License-Identifier: GPL-3.0-only

//! A tile's icon answering a click once: dark style's sun turning into a
//! moon (or back), a plane gliding in, a moon nodding off. And a scene's
//! tiles lighting up in a wave. Each drawn for its progress, then the
//! tile's own icon again.

use std::f32::consts::{PI, TAU};

use cosmic::iced::{
    Color, Point, Radians, Rectangle, Renderer, Size, Vector, mouse,
    widget::canvas::{self, Fill, Frame, Geometry, Path, fill::Rule, path::Arc},
};

use crate::sky::{faded, stroke};

/// How long each plays, in seconds: within the tap's frames (INTRO).
pub const DARK: f32 = 0.8;
pub const PLANE: f32 = 0.8;
pub const DOZE: f32 = 0.9;

/// A scene's wave: how far apart the tiles light, and how long each glows.
const STAGGER: f32 = 0.06;
const GLOW: f32 = 0.3;

#[derive(Clone, Copy, PartialEq)]
pub enum Motion {
    /// Sun to moon when `dark` turned on, moon to sun when off.
    Dark { dark: bool },
    Plane,
    /// The moon tilting asleep, a few z's rising.
    Doze,
}

/// A tile's icon in motion, `t` from 0 to 1; `lit` on the accent.
#[derive(Clone, PartialEq)]
pub struct TileFx {
    pub motion: Motion,
    pub t: f32,
    pub lit: bool,
}

/// From 0 to 1 and back over a tile's glow, that tile `rank` places into a
/// scene's wave: each starts `STAGGER` after the one before.
pub fn wave(elapsed: f32, rank: usize) -> f32 {
    let local = (elapsed - rank as f32 * STAGGER) / GLOW;
    if (0.0..1.0).contains(&local) { (local * PI).sin() } else { 0.0 }
}

/// How long a wave of `n` tiles takes, in seconds.
pub fn wave_length(n: usize) -> f32 {
    n.saturating_sub(1) as f32 * STAGGER + GLOW
}

/// Slow, fast, slow, from 0 to 1.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A circle `c`, `r` with a bite out of it: the circle `bite`, `rb`. Drawn
/// as two arcs filled even-odd, each closed by their shared chord.
fn bitten(frame: &mut Frame, c: Point, r: f32, bite: Point, rb: f32, color: Color) {
    let (dx, dy) = (bite.x - c.x, bite.y - c.y);
    let d = (dx * dx + dy * dy).sqrt();
    if d >= r + rb || d <= r - rb {
        frame.fill(&Path::circle(c, r), color);
        return;
    }
    let toward = dy.atan2(dx);
    // From the middle to the chord, along the line between the middles.
    let a = (r * r - rb * rb + d * d) / (2.0 * d);
    let alpha = (a / r).clamp(-1.0, 1.0).acos();
    let beta = ((d - a) / rb).clamp(-1.0, 1.0).acos();
    let path = Path::new(|b| {
        // The circle's far side, and the bite's part within it.
        b.arc(Arc { center: c, radius: r, start_angle: Radians(toward + alpha), end_angle: Radians(toward + TAU - alpha) });
        b.close();
        b.arc(Arc { center: bite, radius: rb, start_angle: Radians(toward + PI - beta), end_angle: Radians(toward + PI + beta) });
        b.close();
    });
    frame.fill(&path, Fill { style: color.into(), rule: Rule::EvenOdd });
}

/// A plane seen from above, nose to the right, about 11 wide.
fn plane(frame: &mut Frame, color: Color) {
    let wing = |b: &mut canvas::path::Builder, s: f32| {
        b.move_to(Point::new(1.2, 0.4 * s));
        b.line_to(Point::new(-1.6, 5.2 * s));
        b.line_to(Point::new(-2.8, 5.2 * s));
        b.line_to(Point::new(-1.8, 0.4 * s));
        b.close();
        b.move_to(Point::new(-3.6, 0.4 * s));
        b.line_to(Point::new(-5.0, 2.6 * s));
        b.line_to(Point::new(-5.8, 2.6 * s));
        b.line_to(Point::new(-5.2, 0.4 * s));
        b.close();
    };
    let path = Path::new(|b| {
        b.rounded_rectangle(Point::new(-5.6, -0.9), Size::new(11.0, 1.8), 0.9_f32.into());
        wing(b, 1.0);
        wing(b, -1.0);
    });
    frame.fill(&path, color);
}

/// A "z", `h` tall, its middle at `at`.
fn z(frame: &mut Frame, at: Point, h: f32, color: Color) {
    let s = h / 2.0;
    let path = Path::new(|b| {
        b.move_to(Point::new(at.x - s, at.y - s));
        b.line_to(Point::new(at.x + s, at.y - s));
        b.line_to(Point::new(at.x - s, at.y + s));
        b.line_to(Point::new(at.x + s, at.y + s));
    });
    frame.stroke(&path, stroke(color, 0.9));
}

impl<M> canvas::Program<M, cosmic::Theme, Renderer> for TileFx {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &cosmic::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let cosmic = theme.cosmic();
        // As the tile's own icon would be: readable on the accent.
        let fg: Color = if self.lit { crate::style::readable(cosmic.accent_button.base.into()) } else { cosmic.button.on.into() };
        let mut frame = Frame::new(renderer, bounds.size());
        frame.scale(bounds.width.min(bounds.height) / 16.0);
        let t = self.t.clamp(0.0, 1.0);
        let mid = Point::new(8.0, 8.0);
        match self.motion {
            Motion::Dark { dark } => {
                // How far to night: the sun swells into the moon as the
                // bite slides in from the upper right and the rays draw in.
                let night = if dark { smooth(t) } else { 1.0 - smooth(t) };
                let r = 3.4 + 2.2 * night;
                let rb = r * 0.85;
                let toward = -PI / 4.0;
                let d = (r + rb + 0.5) * (1.0 - night) + r * 0.6 * night;
                let bite = Point::new(mid.x + toward.cos() * d, mid.y + toward.sin() * d);
                bitten(&mut frame, mid, r, bite, rb, fg);
                let day = 1.0 - night;
                if day > 0.02 {
                    for i in 0..8 {
                        let (sin, cos) = (i as f32 * TAU / 8.0 + night * PI / 4.0).sin_cos();
                        let (from, to) = (r + 1.2, r + 1.2 + 2.0 * day);
                        let ray = Path::line(Point::new(mid.x + cos * from, mid.y + sin * from), Point::new(mid.x + cos * to, mid.y + sin * to));
                        frame.stroke(&ray, stroke(faded(fg, day), 1.1));
                    }
                }
            }
            Motion::Plane => {
                // In from the left on a low arc, settling where the icon sits.
                let p = crate::sky::ease(t, 1.0);
                let x = -4.0 + 12.0 * p;
                let y = 8.0 - (p * PI).sin() * 2.5;
                frame.translate(Vector::new(x, y));
                frame.rotate(-0.35 * (p * PI).cos());
                frame.scale(0.8_f32);
                plane(&mut frame, faded(fg, (t * 4.0).min(1.0)));
            }
            Motion::Doze => {
                // The moon leans back as it drifts off; z's rise and fade.
                let lean = smooth((t / 0.5).min(1.0)) * 0.45 + (t * PI * 3.0).sin() * 0.04 * t;
                let fade = 1.0 - smooth((t - 0.8) / 0.2);
                frame.with_save(|frame| {
                    frame.translate(Vector::new(6.5, 9.0));
                    frame.rotate(-lean);
                    let r = 4.8;
                    let toward = -PI / 4.0;
                    let bite = Point::new(toward.cos() * r * 0.6, toward.sin() * r * 0.6);
                    bitten(frame, Point::ORIGIN, r, bite, r * 0.85, faded(fg, fade));
                });
                for i in 0..3 {
                    let p = (t - 0.2 - i as f32 * 0.18) / 0.5;
                    if (0.0..1.0).contains(&p) {
                        let at = Point::new(10.5 + i as f32 * 1.2 + p * 1.5, 8.0 - i as f32 * 1.6 - p * 3.0);
                        z(&mut frame, at, 1.6 + i as f32 * 0.4, faded(fg, (1.0 - p) * fade));
                    }
                }
            }
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_in_turn() {
        // Nothing before a tile's turn or after its glow.
        assert_eq!(wave(0.0, 1), 0.0);
        assert_eq!(wave(STAGGER + GLOW, 1), 0.0);
        // Brightest halfway through its own glow, each a step later.
        assert!((wave(GLOW / 2.0, 0) - 1.0).abs() < 1e-5);
        assert!((wave(2.0 * STAGGER + GLOW / 2.0, 2) - 1.0).abs() < 1e-5);
        assert!(wave(0.1, 0) > wave(0.1, 1));
        // The last tile done when the wave is.
        assert_eq!(wave(wave_length(4), 3), 0.0);
        assert!(wave(wave_length(4) - 0.01, 3) > 0.0);
        assert_eq!(wave_length(0), GLOW);
        assert!((smooth(0.5) - 0.5).abs() < 1e-6 && smooth(-1.0) == 0.0 && smooth(2.0) == 1.0);
    }
}

// SPDX-License-Identifier: GPL-3.0-only

//! Colors that read: on a bright accent (lime green, yellow…) the theme's
//! white text disappears, so lit surfaces pick black or white by contrast.

use crate::config::Palette;
use cosmic::{
    iced::{Background, Color},
    theme,
    widget::button,
};

/// How bright a color looks, as WCAG measures it.
fn luminance(c: Color) -> f32 {
    let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

/// Black or white, whichever stands out more on `background`.
pub fn readable(background: Color) -> Color {
    let l = luminance(background);
    // Contrast with black is (l + 0.05) / 0.05, with white 1.05 / (l + 0.05).
    if (l + 0.05) * (l + 0.05) > 0.05 * 1.05 {
        Color::from_rgb(0.07, 0.07, 0.07)
    } else {
        Color::WHITE
    }
}

#[derive(Clone, Copy)]
enum State {
    Active,
    Disabled,
    Hovered,
    Pressed,
}

fn surface(theme: &cosmic::Theme, lit: bool, state: State, radius: bool) -> button::Style {
    let cosmic = theme.cosmic();
    let component = if lit { &cosmic.accent_button } else { &cosmic.button };
    let background: Color = match state {
        State::Active | State::Disabled => component.base,
        State::Hovered => component.hover,
        State::Pressed => component.pressed,
    }
    .into();
    let text = if lit { readable(component.base.into()) } else { component.on.into() };
    let mut style = button::Style::new();
    style.background = Some(Background::Color(background));
    style.text_color = Some(text);
    style.icon_color = Some(text);
    if radius {
        style.border_radius = cosmic.corner_radii.radius_m.into();
    }
    style
}

fn custom(f: impl Fn(&cosmic::Theme, State) -> button::Style + Clone + 'static) -> theme::Button {
    let (a, d, h, p) = (f.clone(), f.clone(), f.clone(), f);
    theme::Button::Custom {
        active: Box::new(move |focused, t| ring(a(t, State::Active), focused, t)),
        disabled: Box::new(move |t| d(t, State::Disabled)),
        hovered: Box::new(move |focused, t| ring(h(t, State::Hovered), focused, t)),
        pressed: Box::new(move |focused, t| ring(p(t, State::Pressed), focused, t)),
    }
}

/// Reached with Tab: COSMIC's own buttons' ring, in the accent.
fn ring(mut style: button::Style, focused: bool, t: &cosmic::Theme) -> button::Style {
    if focused {
        style.outline_width = 1.0;
        style.outline_color = t.cosmic().accent.base.into();
    }
    style
}

/// A tile: the accent when on, the plain button color when off.
pub fn tile(on: bool) -> theme::Button {
    custom(move |t, s| surface(t, on, s, true))
}

/// A tile lit up for a moment by a scene, `glow` from 0 to 1: a wash and
/// an edge that stand out on the tile, lit or not.
pub fn tile_glow(on: bool, glow: f32) -> theme::Button {
    custom(move |t, s| {
        let mut style = surface(t, on, s, true);
        let cosmic = t.cosmic();
        let tint: Color = if on { readable(cosmic.accent_button.base.into()) } else { cosmic.accent_color().into() };
        let glow = glow.clamp(0.0, 1.0);
        style.overlay = Some(Background::Color(tint.scale_alpha(0.22 * glow)));
        style.border_width = 2.0 * glow;
        style.border_color = tint.scale_alpha(0.8 * glow);
        style
    })
}

/// A picked choice (a calendar day, a layout): the accent, readable, as
/// round as a hovered line.
pub fn picked() -> theme::Button {
    custom(|t, s| {
        let mut style = surface(t, true, s, false);
        style.border_radius = t.cosmic().corner_radii.radius_s.into();
        style
    })
}

/// One choice of a few side by side (the settings' segments): the accent
/// when picked, otherwise only a hover, on the track's color.
pub fn segment(picked: bool) -> theme::Button {
    custom(move |t, s| {
        let cosmic = t.cosmic();
        let mut style = if picked {
            surface(t, true, s, false)
        } else {
            let mut style = button::Style::new();
            style.background = match s {
                State::Active | State::Disabled => None,
                State::Hovered => Some(Background::Color(cosmic.text_button.hover.into())),
                State::Pressed => Some(Background::Color(cosmic.text_button.pressed.into())),
            };
            style.text_color = Some(cosmic.button.on.into());
            style.icon_color = style.text_color;
            style
        };
        style.border_radius = cosmic.corner_radii.radius_xl.into();
        style
    })
}

/// The track the segments sit on.
pub fn segments() -> theme::Container<'static> {
    theme::Container::custom(|theme| {
        let cosmic = theme.cosmic();
        cosmic::iced::widget::container::Style {
            background: Some(Background::Color(cosmic.button.base.into())),
            border: cosmic::iced::Border { radius: cosmic.corner_radii.radius_xl.into(), ..Default::default() },
            ..Default::default()
        }
    })
}

/// A whole line that lights on hover, edge to edge (the calendar's head).
pub fn flat() -> theme::Button {
    custom(|t, s| {
        let cosmic = t.cosmic();
        let mut style = button::Style::new();
        style.background = match s {
            State::Active | State::Disabled => None,
            State::Hovered => Some(Background::Color(cosmic.text_button.hover.into())),
            State::Pressed => Some(Background::Color(cosmic.text_button.pressed.into())),
        };
        style.text_color = Some(cosmic.background(t.transparent).on.into());
        style.icon_color = style.text_color;
        style.border_radius = cosmic.corner_radii.radius_s.into();
        style
    })
}

/// An action or icon button inside a card: transparent at rest so any row or
/// header hover fills behind it, then COSMIC's main background with an accent
/// border and accent icon/text on hover/press.
pub fn card_button() -> theme::Button {
    custom(|t, s| {
        let cosmic = t.cosmic();
        let mut style = button::Style::new();
        style.border_radius = cosmic.corner_radii.radius_s.into();
        match s {
            State::Active => {
                let on: Color = cosmic.background(t.transparent).on.into();
                style.text_color = Some(on);
                style.icon_color = Some(on);
            }
            State::Disabled => {
                let muted = Color::from(cosmic.background(t.transparent).on).scale_alpha(0.38);
                style.text_color = Some(muted);
                style.icon_color = Some(muted);
            }
            State::Hovered => {
                let accent: Color = cosmic.accent_color().into();
                style.background = Some(Background::Color(cosmic.bg_color().into()));
                style.border_width = 1.5;
                style.border_color = accent;
                style.text_color = Some(accent);
                style.icon_color = Some(accent);
            }
            State::Pressed => {
                let accent: Color = cosmic.accent_color().into();
                style.background = Some(Background::Color(cosmic.button.pressed.into()));
                style.border_width = 1.5;
                style.border_color = accent;
                style.text_color = Some(accent);
                style.icon_color = Some(accent);
            }
        }
        style
    })
}

/// An open window's tile: edged, in the accent while it's the one in use
/// or under the pointer.
pub fn window_tile(active: bool) -> theme::Button {
    custom(move |t, s| {
        let cosmic = t.cosmic();
        let accent: Color = cosmic.accent_color().into();
        let (background, edge, width): (Color, Color, f32) = match s {
            State::Active | State::Disabled if active => (Color::from(cosmic.button.base).scale_alpha(0.4), accent, 1.5),
            State::Active | State::Disabled => (Color::from(cosmic.button.base).scale_alpha(0.4), Color::from(cosmic.on_bg_color()).scale_alpha(0.12), 1.0),
            State::Hovered => (cosmic.button.hover.into(), accent.scale_alpha(0.75), 1.5),
            State::Pressed => (cosmic.button.pressed.into(), accent, 1.5),
        };
        let mut style = button::Style::new();
        style.background = Some(Background::Color(background));
        style.border_radius = 10.0.into();
        style.border_width = width;
        style.border_color = edge;
        style.text_color = Some(cosmic.on_bg_color().into());
        style
    })
}

/// What a small picture sits on (a window's, a copied image's): a faint
/// plate, its corners round.
pub fn thumb_frame() -> theme::Container<'static> {
    theme::Container::custom(|t| cosmic::widget::container::Style {
        background: Some(Color::from(t.cosmic().button.base).scale_alpha(0.5).into()),
        border: cosmic::iced::Border { radius: 8.0.into(), ..Default::default() },
        ..Default::default()
    })
}

/// A search result pre-highlighted as if hovered (the one Enter will run).
pub fn active_hover() -> theme::Button {
    custom(|t, s| {
        let cosmic = t.cosmic();
        let mut style = button::Style::new();
        style.background = match s {
            State::Active | State::Disabled | State::Hovered => Some(Background::Color(cosmic.button.hover.into())),
            State::Pressed => Some(Background::Color(cosmic.button.pressed.into())),
        };
        style.text_color = Some(cosmic.background(t.transparent).on.into());
        style.icon_color = style.text_color;
        style.border_radius = cosmic.corner_radii.radius_s.into();
        style
    })
}

/// A tile's icon on a little square of its own: the accent when lit (the
/// medium contrast tiles), or a faint one.
pub fn icon_box(lit: bool) -> theme::Container<'static> {
    theme::Container::custom(move |theme| {
        let cosmic = theme.cosmic();
        let background: Color = if lit { cosmic.accent_color().into() } else { Color::from(cosmic.button.on).scale_alpha(0.08) };
        let on = if lit { readable(background) } else { cosmic.button.on.into() };
        cosmic::iced::widget::container::Style {
            background: Some(Background::Color(background)),
            icon_color: Some(on),
            text_color: Some(on),
            border: cosmic::iced::Border { radius: cosmic.corner_radii.radius_s.into(), ..Default::default() },
            ..Default::default()
        }
    })
}

/// One of the tile-style picker cards on Appearance: framed with the
/// accent when selected, subtle divider otherwise.
pub fn style_card(picked: bool) -> theme::Button {
    custom(move |t, s| {
        let cosmic = t.cosmic();
        let component = &cosmic.button;
        let base: Color = match s {
            State::Active | State::Disabled => Color::from(component.base).scale_alpha(if picked { 0.9 } else { 0.55 }),
            State::Hovered => component.hover.into(),
            State::Pressed => component.pressed.into(),
        };
        let mut style = button::Style::new();
        style.background = Some(Background::Color(base));
        style.text_color = Some(component.on.into());
        style.icon_color = Some(component.on.into());
        style.border_radius = cosmic.corner_radii.radius_m.into();
        style.border_width = if picked { 2.0 } else { 1.0 };
        style.border_color = if picked { cosmic.accent_color().into() } else { cosmic.bg_divider().into() };
        style
    })
}

/// Miniature non-interactive tile inside a style picker thumbnail.
pub fn mini_tile(lit: bool) -> theme::Container<'static> {
    theme::Container::custom(move |theme| {
        let cosmic = theme.cosmic();
        let background: Color = if lit { cosmic.accent_button.base.into() } else { cosmic.button.base.into() };
        let on = if lit { readable(background) } else { cosmic.button.on.into() };
        cosmic::iced::widget::container::Style {
            background: Some(Background::Color(background)),
            text_color: Some(on),
            icon_color: Some(on),
            border: cosmic::iced::Border { radius: cosmic.corner_radii.radius_s.into(), ..Default::default() },
            ..Default::default()
        }
    })
}

/// An icon button inside a tile: no surface of its own, the tile's text color.
pub fn on_tile(on: bool) -> theme::Button {
    custom(move |t, s| {
        let mut style = surface(t, on, s, true);
        let text = style.text_color.unwrap_or(Color::WHITE);
        style.background = match s {
            State::Active | State::Disabled => None,
            _ => Some(Background::Color(text.scale_alpha(0.15))),
        };
        style
    })
}

fn hex(hex: u32) -> Color {
    Color::from_rgb8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn mix(a: Color, b: Color, f: f32) -> Color {
    Color::from_rgb(a.r + (b.r - a.r) * f, a.g + (b.g - a.g) * f, a.b + (b.b - a.b) * f)
}

/// clock-weather-card's temperatures to colors, °C, cold blue to hot orange.
fn stops() -> [(f64, Color); 6] {
    [(-10.0, 0x78A2CC), (0.0, 0xA4C3D2), (10.0, 0x79D2B3), (20.0, 0xFCF570), (30.0, 0xFF964F), (40.0, 0xFFC09F)].map(|(t, c)| (t, hex(c)))
}

/// The color of a temperature in °C, between the stops'.
fn ramp(celsius: f64, stops: &[(f64, Color); 6]) -> Color {
    let i = stops.iter().position(|(t, _)| celsius < *t).unwrap_or(stops.len());
    let (a, b) = match i {
        0 => (stops[0], stops[0]),
        i if i == stops.len() => (stops[i - 1], stops[i - 1]),
        i => (stops[i - 1], stops[i]),
    };
    mix(a.1, b.1, if b.0 > a.0 { ((celsius - a.0) / (b.0 - a.0)) as f32 } else { 0.0 })
}

/// A bar from `low` to `high`, left to right. With the theme's colors, the
/// accent's shades: faint at the coldest of `scale` (the days' lows to
/// highs), full at the warmest. Or clock-weather-card's colors, or the accent.
pub fn temperatures(low: f64, high: f64, scale: (f64, f64), fahrenheit: bool, palette: Palette, theme: &cosmic::Theme) -> Background {
    let accent = Color::from(theme.cosmic().accent_color());
    match palette {
        Palette::Accent => return accent.into(),
        Palette::Theme => {
            let bg = Color::from(theme.cosmic().bg_color());
            let shade = |t: f64| {
                let f = if scale.1 > scale.0 { ((t - scale.0) / (scale.1 - scale.0)).clamp(0.0, 1.0) } else { 1.0 };
                mix(bg, accent, 0.35 + 0.65 * f as f32)
            };
            let gradient = cosmic::iced::gradient::Linear::new(cosmic::iced::Degrees(90.0)).add_stop(0.0, shade(low)).add_stop(1.0, shade(high));
            return Background::Gradient(gradient.into());
        }
        Palette::Colorful => {}
    }
    let stops = stops();
    let celsius = |t: f64| if fahrenheit { (t - 32.0) * 5.0 / 9.0 } else { t };
    let (low, high) = (celsius(low), celsius(high));
    if high - low < 0.01 {
        return ramp(low, &stops).into();
    }
    // Two ends and at most the six stops between: the eight iced takes.
    let gradient = stops
        .iter()
        .filter(|(t, _)| low < *t && *t < high)
        .fold(cosmic::iced::gradient::Linear::new(cosmic::iced::Degrees(90.0)).add_stop(0.0, ramp(low, &stops)), |g, (t, c)| {
            g.add_stop(((t - low) / (high - low)) as f32, *c)
        })
        .add_stop(1.0, ramp(high, &stops));
    Background::Gradient(gradient.into())
}

/// The weather's bar colors: the accent's shades, full in sun, faint in
/// cloud and at night, darker in rain, lighter in snow; or
/// lovelace-hourly-weather's own.
pub fn sky(condition: crate::weather::Condition, day: bool, palette: Palette, theme: &cosmic::Theme) -> Color {
    use crate::weather::Condition::*;
    if palette == Palette::Colorful {
        return hex(match (condition, day) {
            (Clear, true) => 0x90cbff,
            (Clear, false) => 0x111111,
            (PartlyCloudy, true) => 0xb3dbff,
            (PartlyCloudy, false) => 0x333333,
            (Cloudy | Fog, _) => 0x777777,
            (Drizzle | Rain | Storm, _) => 0x44739d,
            (Snow, _) => 0xffffff,
        });
    }
    let cosmic = theme.cosmic();
    let (bg, accent) = (Color::from(cosmic.bg_color()), Color::from(cosmic.accent_color()));
    match (condition, day) {
        (Clear, true) => accent,
        (Clear, false) => mix(bg, accent, 0.15),
        (PartlyCloudy, true) => mix(bg, accent, 0.65),
        (PartlyCloudy, false) => mix(bg, accent, 0.28),
        (Cloudy, _) => mix(bg, accent, 0.42),
        (Fog, _) => mix(bg, accent, 0.32),
        (Drizzle, _) => mix(accent, Color::BLACK, 0.3),
        (Rain, _) => mix(accent, Color::BLACK, 0.5),
        (Storm, _) => mix(accent, Color::BLACK, 0.7),
        (Snow, _) => mix(accent, Color::WHITE, 0.7),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_contrast() {
        // Lime green and yellow take black; dark blue and red take white.
        assert_eq!(readable(Color::from_rgb(0.33, 1.0, 0.0)), Color::from_rgb(0.07, 0.07, 0.07));
        assert_eq!(readable(Color::from_rgb(1.0, 0.9, 0.2)), Color::from_rgb(0.07, 0.07, 0.07));
        assert_eq!(readable(Color::from_rgb(0.1, 0.2, 0.6)), Color::WHITE);
        assert_eq!(readable(Color::from_rgb(0.75, 0.1, 0.1)), Color::WHITE);
    }

    #[test]
    fn colors_temperatures() {
        let theme = cosmic::Theme::dark();
        let stops = stops();
        assert_eq!(ramp(-30.0, &stops), ramp(-10.0, &stops));
        assert_eq!(ramp(55.0, &stops), ramp(40.0, &stops));
        assert_eq!(ramp(20.0, &stops), hex(0xFCF570));
        // Halfway from 0 °C's light blue to 10 °C's turquoise.
        assert!((ramp(5.0, &stops).r - (0xA4 + 0x79) as f32 / 2.0 / 255.0).abs() < 1e-4);
        // 50 °F is 10 °C.
        assert_eq!(temperatures(50.0, 50.0, (50.0, 50.0), true, Palette::Colorful, &theme), Background::Color(ramp(10.0, &stops)));
    }
}

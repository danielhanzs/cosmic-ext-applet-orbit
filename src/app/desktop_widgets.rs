// SPDX-License-Identifier: GPL-3.0-only

//! Desktop widget stack layer-shell surfaces (dynamic auto-height masonry)
//! and 1:1 GPU drag-and-drop layout editor (`StackBoard`).

use super::*;
pub(super) use cosmic::cctk::sctk::reexports::client::protocol::wl_output::WlOutput;
use cosmic::iced::advanced::renderer::{self as adv_renderer, Quad};
use cosmic::iced::advanced::text::{self as adv_text, Renderer as TextRenderer};
use cosmic::iced::advanced::widget::{Tree, Widget, tree};
use cosmic::iced::advanced::{Clipboard, Layout as AdvLayout, Shell, layout};
pub(super) use cosmic::iced::platform_specific::runtime::wayland::layer_surface::IcedOutput;
use cosmic::iced::platform_specific::runtime::wayland::layer_surface::{
    IcedMargin, SctkLayerSurfaceSettings,
};
use cosmic::iced::platform_specific::shell::commands::layer_surface::{
    Anchor, KeyboardInteractivity, Layer, destroy_layer_surface, get_layer_surface,
    set_input_zone, set_layer, set_margin, set_size,
};
use cosmic::iced::{
    Event, Point, Rectangle, Size,
    mouse::{self, Interaction},
};

const HEADER_H: f32 = 30.0;
const CARD_ROW_H: f32 = 44.0;
const CARD_GAP: f32 = 6.0;
const STACK_PAD: f32 = 8.0;

#[derive(Debug, Clone)]
pub(super) struct OutputEntry {
    pub name: String,
    pub size: (u32, u32),
    pub position: (i32, i32),
    pub insets: widgets::SafeInsets,
    pub wl_output: WlOutput,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AppliedSurface {
    left: i32,
    top: i32,
    width: u32,
    layer: u8,
    click_through: bool,
    output_key: Option<String>,
}

fn layer_code(layer: Layer) -> u8 {
    match layer {
        Layer::Background => 0,
        Layer::Bottom => 1,
        Layer::Top => 2,
        Layer::Overlay => 3,
        _ => 4,
    }
}

fn card_panel<'a>(body: Element<'a, Message>, width: f32) -> Element<'a, Message> {
    container(body)
        .width(Length::Fixed(width))
        .class(theme::Container::custom(|theme| {
            let cosmic = theme.cosmic();
            let bg = cosmic.background(theme.transparent);
            container::Style {
                background: Some(Color::from(bg.base).into()),
                text_color: Some(bg.on.into()),
                icon_color: Some(bg.on.into()),
                border: iced::Border {
                    radius: cosmic.corner_radii.radius_m.into(),
                    width: 1.0,
                    color: bg.divider.into(),
                },
                ..Default::default()
            }
        }))
        .into()
}

fn hud_pill<'a>(body: impl Into<Element<'a, Message>>) -> widget::Container<'a, Message, cosmic::Theme> {
    container(body).class(theme::Container::custom(|theme| {
        let cosmic = theme.cosmic();
        let bg = cosmic.background(false);
        container::Style {
            background: Some(Color::from(bg.base).scale_alpha(0.94).into()),
            text_color: Some(bg.on.into()),
            icon_color: Some(bg.on.into()),
            border: iced::Border {
                radius: cosmic.corner_radii.radius_l.into(),
                width: 1.0,
                color: bg.divider.into(),
            },
            shadow: iced::Shadow {
                color: Color::BLACK.scale_alpha(0.35),
                offset: iced::Vector::new(0.0, 4.0),
                blur_radius: 16.0,
            },
            ..Default::default()
        }
    }))
}

fn layer_tag(layer: WidgetLayer) -> &'static str {
    match layer {
        WidgetLayer::Bottom => "BG",
        WidgetLayer::Top => "TOP",
        WidgetLayer::Overlay => "OVR",
    }
}

fn layer_btn<'a>(label: &'a str, active: bool, msg: Message) -> Element<'a, Message> {
    if active {
        button::suggested(label).on_press(msg).into()
    } else {
        button::standard(label).on_press(msg).into()
    }
}

/// One line of the board's text: at the left of `bounds` or centred in it.
fn label(renderer: &mut cosmic::Renderer, content: String, bounds: Rectangle, size: f32, centered: bool, color: Color) {
    let (align_x, x) = if centered {
        (adv_text::Alignment::Center, bounds.center_x())
    } else {
        (adv_text::Alignment::Left, bounds.x)
    };
    TextRenderer::fill_text(
        renderer,
        adv_text::Text {
            content,
            bounds: bounds.size(),
            size: size.into(),
            line_height: adv_text::LineHeight::default(),
            font: cosmic::font::default(),
            align_x,
            align_y: iced::alignment::Vertical::Center,
            shaping: adv_text::Shaping::Auto,
            wrapping: adv_text::Wrapping::None,
            ellipsize: adv_text::Ellipsize::None,
        },
        Point::new(x, bounds.center_y()),
        color,
        bounds,
    );
}

#[derive(Debug, Clone)]
struct CardMeta {
    section: Section,
    title: String,
    popup_also: bool,
}

#[derive(Debug, Clone)]
struct StackMeta {
    id: u32,
    x: i32,
    y: i32,
    width: u32,
    eff_layer: WidgetLayer,
    click_through: bool,
    cards: Vec<CardMeta>,
}

impl StackMeta {
    fn rect(&self) -> Rectangle {
        let count = self.cards.len().max(1) as f32;
        let h = HEADER_H + STACK_PAD + count * CARD_ROW_H + (count - 1.0) * CARD_GAP + STACK_PAD;
        Rectangle::new(
            Point::new(self.x as f32, self.y as f32),
            Size::new(self.width as f32, h),
        )
    }

    fn card_rect(&self, index: usize) -> Rectangle {
        let y = self.y as f32 + HEADER_H + STACK_PAD + index as f32 * (CARD_ROW_H + CARD_GAP);
        Rectangle::new(
            Point::new(self.x as f32 + STACK_PAD, y),
            Size::new((self.width as f32 - STACK_PAD * 2.0).max(80.0), CARD_ROW_H),
        )
    }

    fn close_rect(card: Rectangle) -> Rectangle {
        Rectangle::new(
            Point::new(card.x + card.width - 28.0, card.y + (card.height - 20.0) / 2.0),
            Size::new(20.0, 20.0),
        )
    }

    fn resize_rect(&self) -> Rectangle {
        let r = self.rect();
        Rectangle::new(
            Point::new(r.x + r.width - 10.0, r.y + 4.0),
            Size::new(10.0, (r.height - 8.0).max(24.0)),
        )
    }

    fn header_rect(&self) -> Rectangle {
        Rectangle::new(
            Point::new(self.x as f32, self.y as f32),
            Size::new((self.width as f32 - 10.0).max(60.0), HEADER_H),
        )
    }
}

#[derive(Debug, Clone, Copy, Default)]
enum DragState {
    #[default]
    Idle,
    MoveStack {
        id: u32,
        grab_dx: f32,
        grab_dy: f32,
        orig_pos: (i32, i32),
        cur_pos: (i32, i32),
    },
    ResizeStack {
        id: u32,
        orig_width: u32,
        cur_width: u32,
    },
    MoveCard {
        section: Section,
        from_stack: u32,
        grab_dx: f32,
        grab_dy: f32,
        cur_x: f32,
        cur_y: f32,
        target_stack: Option<u32>,
        target_index: Option<usize>,
        drop_pos: (i32, i32),
    },
}

#[derive(Debug, Clone, Copy)]
enum HitZone {
    Unpin(Section),
    Resize(u32),
    Header(u32),
    Card(u32, usize, Section),
}

struct StackBoard {
    stacks: Vec<StackMeta>,
    gap: u16,
    insets: widgets::SafeInsets,
    selected_stack: Option<u32>,
    selected_card: Option<Section>,
    bounds_measured: bool,
}

impl StackBoard {
    fn screen(bounds: Rectangle) -> (u32, u32) {
        (bounds.width.round().max(640.0) as u32, bounds.height.round().max(480.0) as u32)
    }

    fn other_rects(&self, exclude_id: Option<u32>) -> Vec<(i32, i32, u32)> {
        self.stacks
            .iter()
            .filter(|s| Some(s.id) != exclude_id)
            .map(|s| (s.x, s.y, s.width))
            .collect()
    }

    fn hit_test(&self, pos: Point) -> Option<(HitZone, &StackMeta)> {
        for s in self.stacks.iter().rev() {
            let r = s.rect();
            if !r.contains(pos) {
                continue;
            }
            if s.resize_rect().contains(pos) {
                return Some((HitZone::Resize(s.id), s));
            }
            if s.header_rect().contains(pos) {
                return Some((HitZone::Header(s.id), s));
            }
            for (idx, c) in s.cards.iter().enumerate() {
                let cr = s.card_rect(idx);
                if cr.contains(pos) {
                    if StackMeta::close_rect(cr).contains(pos) {
                        return Some((HitZone::Unpin(c.section), s));
                    }
                    return Some((HitZone::Card(s.id, idx, c.section), s));
                }
            }
            return Some((HitZone::Header(s.id), s));
        }
        None
    }

    fn card_drop_target(
        &self,
        screen: (u32, u32),
        pos: Point,
        card_top_left: (f32, f32),
    ) -> (Option<u32>, Option<usize>, (i32, i32)) {
        for s in self.stacks.iter().rev() {
            let r = s.rect();
            if r.contains(pos) {
                let mut idx = s.cards.len();
                for (i, _) in s.cards.iter().enumerate() {
                    let cr = s.card_rect(i);
                    if pos.y < cr.y + cr.height / 2.0 {
                        idx = i;
                        break;
                    }
                }
                return (Some(s.id), Some(idx), (s.x, s.y));
            }
        }
        let others = self.other_rects(None);
        let snapped = widgets::snap_stack_pos(
            screen,
            self.insets,
            self.gap,
            380,
            card_top_left.0.round() as i32,
            card_top_left.1.round() as i32,
            &others,
        );
        (None, None, snapped)
    }
}

impl Widget<Message, cosmic::Theme, cosmic::Renderer> for StackBoard {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<DragState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(DragState::Idle)
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &cosmic::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: AdvLayout<'_>,
        cursor: mouse::Cursor,
        _renderer: &cosmic::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let measured = Self::screen(bounds);
        // Only until measured: once known a mismatch would publish on every
        // event (each one a rebuild of every surface); resizes come as WindowResized.
        if !self.bounds_measured {
            shell.publish(Message::DesktopBounds(measured.0, measured.1));
        }

        let drag = tree.state.downcast_mut::<DragState>();
        let pos = cursor.position_in(bounds);

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(pos) = pos else { return };
                let Some((zone, stack)) = self.hit_test(pos) else {
                    *drag = DragState::Idle;
                    shell.publish(Message::StackSelect { stack: None, card: None });
                    shell.capture_event();
                    return;
                };
                match zone {
                    HitZone::Unpin(sec) => {
                        let stack_id = stack.id;
                        *drag = DragState::Idle;
                        shell.publish(Message::StackUnpin(Some(stack_id), sec));
                        shell.capture_event();
                    }
                    HitZone::Resize(id) => {
                        *drag = DragState::ResizeStack {
                            id,
                            orig_width: stack.width,
                            cur_width: stack.width,
                        };
                        shell.publish(Message::StackSelect { stack: Some(id), card: None });
                        shell.capture_event();
                    }
                    HitZone::Header(id) => {
                        *drag = DragState::MoveStack {
                            id,
                            grab_dx: pos.x - stack.x as f32,
                            grab_dy: pos.y - stack.y as f32,
                            orig_pos: (stack.x, stack.y),
                            cur_pos: (stack.x, stack.y),
                        };
                        shell.publish(Message::StackSelect { stack: Some(id), card: None });
                        shell.capture_event();
                    }
                    HitZone::Card(id, idx, sec) => {
                        let cr = stack.card_rect(idx);
                        *drag = DragState::MoveCard {
                            section: sec,
                            from_stack: id,
                            grab_dx: pos.x - cr.x,
                            grab_dy: pos.y - cr.y,
                            cur_x: cr.x,
                            cur_y: cr.y,
                            target_stack: Some(id),
                            target_index: Some(idx),
                            drop_pos: (stack.x, stack.y),
                        };
                        shell.publish(Message::StackSelect { stack: Some(id), card: Some(sec) });
                        shell.capture_event();
                    }
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let Some(pos) = pos else { return };
                match drag {
                    DragState::Idle => {}
                    DragState::MoveStack {
                        id,
                        grab_dx,
                        grab_dy,
                        cur_pos,
                        ..
                    } => {
                        let width = self.stacks.iter().find(|s| s.id == *id).map_or(380, |s| s.width);
                        let others = self.other_rects(Some(*id));
                        let raw_x = (pos.x - *grab_dx).round() as i32;
                        let raw_y = (pos.y - *grab_dy).round() as i32;
                        let next_pos = widgets::snap_stack_pos(measured, self.insets, self.gap, width, raw_x, raw_y, &others);
                        if next_pos != *cur_pos {
                            *cur_pos = next_pos;
                            shell.request_redraw();
                        }
                        shell.capture_event();
                    }
                    DragState::ResizeStack { id, cur_width, .. } => {
                        if let Some(s) = self.stacks.iter().find(|s| s.id == *id) {
                            let max_w = (measured.0 as i32 - self.insets.right - s.x - self.gap as i32).clamp(260, 720) as u32;
                            let next_w = ((pos.x - s.x as f32).round() as u32).clamp(260, max_w);
                            if next_w != *cur_width {
                                *cur_width = next_w;
                                shell.request_redraw();
                            }
                        }
                        shell.capture_event();
                    }
                    DragState::MoveCard {
                        grab_dx,
                        grab_dy,
                        cur_x,
                        cur_y,
                        target_stack,
                        target_index,
                        drop_pos,
                        ..
                    } => {
                        let next_x = pos.x - *grab_dx;
                        let next_y = pos.y - *grab_dy;
                        let (ts, ti, dp) = self.card_drop_target(measured, pos, (next_x, next_y));
                        if (next_x - *cur_x).abs() >= 1.0
                            || (next_y - *cur_y).abs() >= 1.0
                            || ts != *target_stack
                            || ti != *target_index
                            || dp != *drop_pos
                        {
                            *cur_x = next_x;
                            *cur_y = next_y;
                            *target_stack = ts;
                            *target_index = ti;
                            *drop_pos = dp;
                            shell.request_redraw();
                        }
                        shell.capture_event();
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let prev = std::mem::replace(drag, DragState::Idle);
                match prev {
                    DragState::Idle => {}
                    DragState::MoveStack { id, orig_pos, cur_pos, .. } => {
                        if cur_pos != orig_pos {
                            shell.publish(Message::StackMove {
                                id,
                                x: cur_pos.0,
                                y: cur_pos.1,
                                screen: measured,
                            });
                        } else {
                            shell.request_redraw();
                        }
                        shell.capture_event();
                    }
                    DragState::ResizeStack { id, orig_width, cur_width } => {
                        if cur_width != orig_width {
                            shell.publish(Message::StackResize {
                                id,
                                width: cur_width,
                                screen: measured,
                            });
                        } else {
                            shell.request_redraw();
                        }
                        shell.capture_event();
                    }
                    DragState::MoveCard {
                        section,
                        from_stack,
                        target_stack,
                        target_index,
                        drop_pos,
                        ..
                    } => {
                        let orig_idx = self
                            .stacks
                            .iter()
                            .find(|s| s.id == from_stack)
                            .and_then(|s| s.cards.iter().position(|c| c.section == section));
                        let same_slot = target_stack == Some(from_stack)
                            && orig_idx.is_some_and(|i| target_index == Some(i) || target_index == Some(i + 1));
                        if !same_slot {
                            shell.publish(Message::StackMoveCard {
                                source_stack: from_stack,
                                section,
                                target_stack,
                                index: target_index,
                                drop_pos,
                                screen: measured,
                            });
                        } else {
                            shell.request_redraw();
                        }
                        shell.capture_event();
                    }
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: AdvLayout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &cosmic::Renderer,
    ) -> Interaction {
        match tree.state.downcast_ref::<DragState>() {
            DragState::MoveStack { .. } | DragState::MoveCard { .. } => return Interaction::Grabbing,
            DragState::ResizeStack { .. } => return Interaction::ResizingHorizontally,
            DragState::Idle => {}
        }
        let bounds = layout.bounds();
        let Some(pos) = cursor.position_in(bounds) else {
            return Interaction::default();
        };
        match self.hit_test(pos).map(|(z, _)| z) {
            Some(HitZone::Unpin(..)) => Interaction::Pointer,
            Some(HitZone::Resize(_)) => Interaction::ResizingHorizontally,
            Some(HitZone::Header(_) | HitZone::Card(..)) => Interaction::Grab,
            None => Interaction::default(),
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut cosmic::Renderer,
        theme: &cosmic::Theme,
        _style: &adv_renderer::Style,
        layout: AdvLayout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let accent = Color::from(theme.cosmic().accent_color());
        let drag = tree.state.downcast_ref::<DragState>();
        let g = self.gap as f32;

        // Soft backdrop.
        adv_renderer::Renderer::fill_quad(
            renderer,
            Quad { bounds, ..Default::default() },
            Color::BLACK.scale_alpha(0.32),
        );

        // Safe work-area inset guide (excluding COSMIC panels/docks + `desktop_gap`).
        let safe_x = self.insets.left as f32 + g;
        let safe_y = self.insets.top as f32 + g;
        let safe_w = (bounds.width - safe_x - self.insets.right as f32 - g).max(40.0);
        let safe_h = (bounds.height - safe_y - self.insets.bottom as f32 - g).max(40.0);
        adv_renderer::Renderer::fill_quad(
            renderer,
            Quad {
                bounds: Rectangle::new(
                    Point::new(bounds.x + safe_x, bounds.y + safe_y),
                    Size::new(safe_w, safe_h),
                ),
                border: iced::Border {
                    radius: 12.0.into(),
                    width: 1.0,
                    color: Color::WHITE.scale_alpha(0.10),
                },
                ..Default::default()
            },
            Color::TRANSPARENT,
        );

        // Render each stack and its card rows.
        for s in &self.stacks {
            let mut r = s.rect();
            let mut dx = 0.0;
            let mut dy = 0.0;
            match *drag {
                DragState::MoveStack { id, cur_pos, .. } if id == s.id => {
                    dx = cur_pos.0 as f32 - s.x as f32;
                    dy = cur_pos.1 as f32 - s.y as f32;
                    r.x = cur_pos.0 as f32;
                    r.y = cur_pos.1 as f32;
                }
                DragState::ResizeStack { id, cur_width, .. } if id == s.id => {
                    r.width = cur_width as f32;
                }
                _ => {}
            }
            let stack_selected = self.selected_stack == Some(s.id);
            let draw_r = Rectangle::new(Point::new(bounds.x + r.x, bounds.y + r.y), r.size());

            adv_renderer::Renderer::fill_quad(
                renderer,
                Quad {
                    bounds: draw_r,
                    border: iced::Border {
                        radius: 12.0.into(),
                        width: if stack_selected { 2.0 } else { 1.2 },
                        color: if stack_selected { accent } else { Color::WHITE.scale_alpha(0.35) },
                    },
                    ..Default::default()
                },
                Color::BLACK.scale_alpha(0.38),
            );

            // Stack header bar.
            let hdr = Rectangle::new(
                Point::new(draw_r.x + 8.0, draw_r.y + 4.0),
                Size::new((draw_r.width - 20.0).max(40.0), HEADER_H - 4.0),
            );
            let ct = if s.click_through && s.eff_layer != WidgetLayer::Bottom {
                " · CT"
            } else {
                ""
            };
            let hdr_text = format!(
                "Stack #{}  ·  {}px · {}{ct}",
                s.id,
                r.width.round() as u32,
                layer_tag(s.eff_layer),
            );
            label(renderer, hdr_text, Rectangle { x: hdr.x + 4.0, width: hdr.width - 4.0, ..hdr }, 12.0, false, Color::WHITE.scale_alpha(0.85));

            // Right-edge width resize indicator.
            adv_renderer::Renderer::fill_quad(
                renderer,
                Quad {
                    bounds: Rectangle::new(
                        Point::new(draw_r.x + draw_r.width - 5.0, draw_r.y + 12.0),
                        Size::new(3.0, (draw_r.height - 24.0).max(12.0)),
                    ),
                    border: iced::Border {
                        radius: 2.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                if stack_selected { accent } else { Color::WHITE.scale_alpha(0.35) },
            );

            // Cards inside this stack.
            for (idx, c) in s.cards.iter().enumerate() {
                let mut cr = s.card_rect(idx);
                cr.x += bounds.x + dx;
                cr.y += bounds.y + dy;
                if matches!(*drag, DragState::ResizeStack { id, .. } if id == s.id) {
                    cr.width = (r.width - STACK_PAD * 2.0).max(80.0);
                }
                let card_selected = self.selected_card == Some(c.section);
                let being_dragged = matches!(*drag, DragState::MoveCard { section, .. } if section == c.section);

                adv_renderer::Renderer::fill_quad(
                    renderer,
                    Quad {
                        bounds: cr,
                        border: iced::Border {
                            radius: 8.0.into(),
                            width: if card_selected { 2.0 } else { 1.0 },
                            color: if card_selected { accent } else { Color::WHITE.scale_alpha(0.22) },
                        },
                        ..Default::default()
                    },
                    if being_dragged {
                        Color::WHITE.scale_alpha(0.05)
                    } else if card_selected {
                        accent.scale_alpha(0.18)
                    } else {
                        Color::WHITE.scale_alpha(0.10)
                    },
                );

                let split = if c.popup_also { "+Popup" } else { "Desktop" };
                let card_label = format!("{}  ·  {split}", c.title);
                let text_bounds = Rectangle::new(
                    Point::new(cr.x + 10.0, cr.y),
                    Size::new((cr.width - 46.0).max(20.0), cr.height),
                );
                label(renderer, card_label, text_bounds, 13.0, false, Color::WHITE.scale_alpha(if being_dragged { 0.4 } else { 1.0 }));

                // Card unpin `×` button.
                let xr = StackMeta::close_rect(cr);
                adv_renderer::Renderer::fill_quad(
                    renderer,
                    Quad {
                        bounds: xr,
                        border: iced::Border {
                            radius: 10.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    Color::from_rgba(0.85, 0.25, 0.25, 0.9),
                );
                label(renderer, "×".to_string(), xr, 13.0, true, Color::WHITE);
            }
        }

        // Draw dragged card preview + drop target indicator.
        if let DragState::MoveCard {
            section,
            cur_x,
            cur_y,
            target_stack,
            target_index,
            drop_pos,
            ..
        } = *drag
        {
            if let Some(tid) = target_stack
                && let Some(ts) = self.stacks.iter().find(|s| s.id == tid)
            {
                let idx = target_index.unwrap_or(ts.cards.len());
                let insert_y = if idx < ts.cards.len() {
                    ts.card_rect(idx).y - CARD_GAP / 2.0
                } else {
                    ts.y as f32 + ts.rect().height - STACK_PAD + 1.0
                };
                adv_renderer::Renderer::fill_quad(
                    renderer,
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(bounds.x + ts.x as f32 + STACK_PAD, bounds.y + insert_y - 1.5),
                            Size::new((ts.width as f32 - STACK_PAD * 2.0).max(40.0), 3.0),
                        ),
                        border: iced::Border {
                            radius: 2.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    accent,
                );
            } else {
                // Dropping onto empty desktop creates a new stack at `drop_pos`.
                adv_renderer::Renderer::fill_quad(
                    renderer,
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(bounds.x + drop_pos.0 as f32, bounds.y + drop_pos.1 as f32),
                            Size::new(380.0, HEADER_H + STACK_PAD * 2.0 + CARD_ROW_H),
                        ),
                        border: iced::Border {
                            radius: 12.0.into(),
                            width: 2.0,
                            color: accent,
                        },
                        ..Default::default()
                    },
                    accent.scale_alpha(0.18),
                );
            }

            let title = self
                .stacks
                .iter()
                .flat_map(|s| s.cards.iter())
                .find(|c| c.section == section)
                .map(|c| c.title.clone())
                .unwrap_or_default();
            let ghost = Rectangle::new(Point::new(bounds.x + cur_x, bounds.y + cur_y), Size::new(340.0, CARD_ROW_H));
            adv_renderer::Renderer::fill_quad(
                renderer,
                Quad {
                    bounds: ghost,
                    border: iced::Border {
                        radius: 8.0.into(),
                        width: 2.0,
                        color: accent,
                    },
                    ..Default::default()
                },
                Color::BLACK.scale_alpha(0.82),
            );
            label(renderer, title, Rectangle { x: ghost.x + 12.0, width: ghost.width - 20.0, ..ghost }, 13.0, false, Color::WHITE);
        }
    }
}

impl<'a> From<StackBoard> for Element<'a, Message> {
    fn from(board: StackBoard) -> Self {
        Element::new(board)
    }
}

impl App {
    fn widget_title(&self, section: Section) -> String {
        match section {
            Section::Script(id) => self
                .prefs
                .scripts
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.name.clone())
                .unwrap_or_else(|| "Script".to_string()),
            other => section_name(other).to_string(),
        }
    }

    pub(super) fn primary_output_name(&self) -> Option<String> {
        self.desktop_outputs
            .iter()
            .find(|o| o.position == (0, 0))
            .or_else(|| self.desktop_outputs.first())
            .map(|o| o.name.clone())
    }

    pub(super) fn refresh_output_insets(&mut self) {
        let panels = cosmic::applet::cosmic_panel_config::CosmicPanelContainerConfig::load()
            .unwrap_or_else(|(_, partial)| partial);
        self.panel_insets = widgets::panel_insets_from(&panels, &self.core.applet.output_name);
        for entry in &mut self.desktop_outputs {
            entry.insets = widgets::panel_insets_from(&panels, &entry.name);
        }
    }

    /// Pure in-memory lookup (zero disk I/O so per-frame view/draw calls stay fast).
    pub(super) fn output_geometry(
        &self,
        output: Option<&str>,
    ) -> Option<((u32, u32), widgets::SafeInsets, IcedOutput, Option<String>)> {
        let primary = self.primary_output_name();
        let resolved = output.or(primary.as_deref());
        if let Some(name) = resolved {
            if let Some(entry) = self.desktop_outputs.iter().find(|o| o.name == name) {
                return Some((
                    entry.size,
                    entry.insets,
                    IcedOutput::Output(entry.wl_output.clone()),
                    Some(entry.name.clone()),
                ));
            }
            if self.desktop_outputs.is_empty() {
                return Some((
                    self.screen,
                    self.panel_insets,
                    IcedOutput::Active,
                    Some("__pending__".to_string()),
                ));
            }
            return None;
        }
        Some((
            self.screen,
            self.panel_insets,
            IcedOutput::Active,
            None,
        ))
    }

    /// An output's size and panel insets (`None`: the primary one), or the
    /// screen's while that output isn't known.
    pub(super) fn geometry_or_screen(&self, output: Option<&str>) -> ((u32, u32), widgets::SafeInsets) {
        self.output_geometry(output)
            .map_or((self.screen, self.panel_insets), |(scr, insets, ..)| (scr, insets))
    }

    /// The same for a change made in the editor, by the size it measured.
    pub(super) fn stack_geometry(&mut self, output: Option<&str>, measured: (u32, u32)) -> ((u32, u32), widgets::SafeInsets) {
        let (mut scr, insets) = self.geometry_or_screen(output);
        if measured.0 >= 320 && measured.1 >= 240 {
            scr = measured;
            if self.editor_output.is_none() {
                self.screen = measured;
                self.desktop_bounds_measured = true;
            }
        }
        (scr, insets)
    }

    pub(super) fn stack_visible_in_editor(&self, stack: &crate::config::DesktopStack) -> bool {
        let primary = self.primary_output_name();
        let ed = self.editor_output.as_deref().or(primary.as_deref());
        let st = stack.output.as_deref().or(primary.as_deref());
        st == ed
    }

    pub(super) fn switch_editor_output(&mut self) -> app::Task<Message> {
        if let Some(id) = self.grid_overlay.take() {
            return Task::batch([
                destroy_layer_surface::<cosmic::Action<Message>>(id),
                self.open_grid_overlay(),
            ]);
        }
        Task::none()
    }

    pub(super) fn reconcile_widgets(&mut self) -> app::Task<Message> {
        if !self.mode_widgets {
            return Task::none();
        }
        // Not before the outputs are known: a surface made on a guessed one is
        // destroyed and made again as soon as they come (`Message::Screen`).
        // ponytail: still made twice if the primary output isn't the first to come.
        if self.desktop_outputs.is_empty() {
            return Task::none();
        }
        self.refresh_output_insets();
        let mut tasks = Vec::new();
        let wanted: Vec<u32> = self.prefs.desktop_stacks.iter().map(|s| s.id).collect();

        let stale: Vec<window::Id> = self
            .widget_surfaces
            .iter()
            .filter(|(_, sid)| !wanted.contains(sid))
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            self.widget_surfaces.remove(&id);
            self.widget_applied.remove(&id);
            tasks.push(destroy_layer_surface::<cosmic::Action<Message>>(id));
        }

        let editing = self.grid_overlay.is_some();
        let gap = self.prefs.desktop_gap;
        for s in &self.prefs.desktop_stacks {
            let Some((scr, insets, target_output, output_key)) = self.output_geometry(s.output.as_deref()) else {
                if let Some((&id, _)) = self.widget_surfaces.iter().find(|(_, sid)| **sid == s.id) {
                    self.widget_surfaces.remove(&id);
                    self.widget_applied.remove(&id);
                    tasks.push(destroy_layer_surface::<cosmic::Action<Message>>(id));
                }
                continue;
            };
            let (left, top) = widgets::clamp_stack_pos(scr, insets, gap, s.width, s.x, s.y);
            let width = s.width.clamp(260, 720);
            let eff_layer = self.prefs.stack_layer(s);
            let layer = if self.applet_popup_open
                && !editing
                && matches!(eff_layer, WidgetLayer::Top | WidgetLayer::Overlay)
            {
                Layer::Bottom
            } else if editing && eff_layer == WidgetLayer::Overlay {
                Layer::Top
            } else {
                widgets::to_wlr_layer(eff_layer)
            };
            let click_through = s.click_through && !editing && eff_layer != WidgetLayer::Bottom;
            let input_zone = if click_through { Some(Vec::new()) } else { None };
            let next = AppliedSurface {
                left,
                top,
                width,
                layer: layer_code(layer),
                click_through,
                output_key,
            };
            let max_h = (scr.1 as i32 - insets.bottom - top - gap as i32).max(120) as f32;

            let existing = self.widget_surfaces.iter().find(|(_, sid)| **sid == s.id).map(|(id, _)| *id);
            if let Some(id) = existing {
                let prev = self.widget_applied.get(&id).cloned();
                if prev.as_ref().is_some_and(|p| p.output_key != next.output_key) {
                    self.widget_surfaces.remove(&id);
                    self.widget_applied.remove(&id);
                    tasks.push(destroy_layer_surface::<cosmic::Action<Message>>(id));
                } else {
                    if prev.as_ref().is_none_or(|p| p.layer != next.layer) {
                        tasks.push(set_layer::<cosmic::Action<Message>>(id, layer));
                    }
                    if prev.as_ref().is_none_or(|p| (p.left, p.top) != (next.left, next.top)) {
                        tasks.push(set_margin::<cosmic::Action<Message>>(id, top, 0, 0, left));
                    }
                    if prev.as_ref().is_none_or(|p| p.width != next.width) {
                        tasks.push(set_size::<cosmic::Action<Message>>(id, Some(width), None));
                    }
                    if prev.as_ref().is_none_or(|p| p.click_through != next.click_through) {
                        tasks.push(set_input_zone::<cosmic::Action<Message>>(id, input_zone));
                    }
                    self.widget_applied.insert(id, next);
                    continue;
                }
            }

            let id = window::Id::unique();
            self.widget_surfaces.insert(id, s.id);
            self.widget_applied.insert(id, next);
            tasks.push(get_layer_surface::<cosmic::Action<Message>>(
                SctkLayerSurfaceSettings {
                    id,
                    layer,
                    keyboard_interactivity: KeyboardInteractivity::OnDemand,
                    input_zone,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    output: target_output,
                    namespace: format!("orbit-stack-{}", s.id),
                    margin: IcedMargin { top, left, right: 0, bottom: 0 },
                    size: None,
                    exclusive_zone: -1,
                    size_limits: Limits::NONE
                        .width(width as f32)
                        .min_height(1.0)
                        .max_height(max_h),
                },
            ));
        }
        Task::batch(tasks)
    }

    pub(super) fn open_grid_overlay(&mut self) -> app::Task<Message> {
        if self.grid_overlay.is_some() {
            return Task::none();
        }
        self.refresh_output_insets();
        if self.editor_output.is_none() {
            self.editor_output = self.primary_output_name();
        }
        let (_, insets, target_output, _) = self
            .output_geometry(self.editor_output.as_deref())
            .unwrap_or((self.screen, self.panel_insets, IcedOutput::Active, None));
        self.panel_insets = insets;
        if self.selected_stack.is_none_or(|sid| {
            self.prefs
                .desktop_stacks
                .iter()
                .find(|s| s.id == sid)
                .is_none_or(|s| !self.stack_visible_in_editor(s))
        }) {
            let first = self
                .prefs
                .desktop_stacks
                .iter()
                .find(|s| self.stack_visible_in_editor(s));
            self.selected_stack = first.map(|s| s.id);
            self.selected_card = first.and_then(|s| s.cards.first().copied());
        }
        self.grid_drawer_open = self.prefs.desktop_stacks.is_empty();
        let id = window::Id::unique();
        self.grid_overlay = Some(id);
        let reconcile = self.reconcile_widgets();
        let overlay = get_layer_surface::<cosmic::Action<Message>>(SctkLayerSurfaceSettings {
            id,
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            input_zone: None,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            output: target_output,
            namespace: "orbit-widget-grid".into(),
            margin: IcedMargin::default(),
            size: None,
            exclusive_zone: -1,
            size_limits: Limits::NONE,
        });
        Task::batch([reconcile, overlay])
    }

    pub(super) fn close_grid_overlay(&mut self) -> app::Task<Message> {
        let Some(id) = self.grid_overlay.take() else {
            return Task::none();
        };
        self.grid_drawer_open = false;
        Task::batch([
            destroy_layer_surface::<cosmic::Action<Message>>(id),
            self.reconcile_widgets(),
        ])
    }

    pub(super) fn desktop_stack_view(&self, stack_id: u32) -> Element<'_, Message> {
        let Some(stack) = self.prefs.desktop_stacks.iter().find(|s| s.id == stack_id) else {
            return text::body("").into();
        };
        let width = stack.width.clamp(260, 720) as f32;
        let gap = self.prefs.desktop_gap;
        let dense = self.prefs.dense;
        let (scr, insets) = self.geometry_or_screen(stack.output.as_deref());
        let (_, top) = widgets::clamp_stack_pos(scr, insets, gap, stack.width, stack.x, stack.y);
        let max_h = (scr.1 as i32 - insets.bottom - top - gap as i32).max(120) as f32;

        let mut col = widget::Column::new().spacing(gap).width(Length::Fixed(width));
        let stack_slots = super::slots_for(width);
        for &sec in &stack.cards {
            let rendered = match sec {
                Section::Windows => Some((self.windows_view(stack_slots), Look::Padded)),
                Section::Clipboard => Some((self.clipboard_view(stack_slots), Look::Flush)),
                Section::RecentFiles => Some((self.recent_files_view(stack_slots), Look::Flush)),
                _ => self.section(sec),
            };
            let card: Element<'_, Message> = if let Some((el, look)) = rendered {
                let pad = match look {
                    Look::Padded => iced::Padding::from(if dense { 9 } else { 14 }),
                    Look::Slim => iced::Padding::from(if dense { [7, 9] } else { [10, 14] }),
                    Look::Flush => iced::Padding::ZERO,
                };
                card_panel(container(el).width(Length::Fill).padding(pad).into(), width)
            } else {
                card_panel(
                    container(
                        widget::Column::new()
                            .spacing(4)
                            .push(text::heading(self.widget_title(sec)))
                            .push(text::caption("Idle — waiting for content")),
                    )
                    .width(Length::Fill)
                    .padding(14)
                    .into(),
                    width,
                )
            };
            col = col.push(card);
        }

        let body = widget::scrollable(col);
        cosmic::widget::autosize::autosize(body, widget::Id::new(format!("orbit-stack-{stack_id}")))
            .limits(Limits::NONE.width(width).min_height(1.0).max_height(max_h))
            .into()
    }

    pub(super) fn grid_overlay_view(&self) -> Element<'_, Message> {
        let gap = self.prefs.desktop_gap;
        let (ed_scr, insets) = self.geometry_or_screen(self.editor_output.as_deref());
        let stacks: Vec<StackMeta> = self
            .prefs
            .desktop_stacks
            .iter()
            .filter(|s| self.stack_visible_in_editor(s))
            .map(|s| {
                let (x, y) = widgets::clamp_stack_pos(ed_scr, insets, gap, s.width, s.x, s.y);
                StackMeta {
                    id: s.id,
                    x,
                    y,
                    width: s.width.clamp(260, 720),
                    eff_layer: self.prefs.stack_layer(s),
                    click_through: s.click_through,
                    cards: s
                        .cards
                        .iter()
                        .map(|&sec| CardMeta {
                            section: sec,
                            title: self.widget_title(sec),
                            popup_also: !self.prefs.hidden_in_popup(sec),
                        })
                        .collect(),
                }
            })
            .collect();

        let board: Element<'_, Message> = StackBoard {
            stacks,
            gap,
            insets,
            selected_stack: self.selected_stack,
            selected_card: self.selected_card,
            bounds_measured: self.desktop_bounds_measured || self.editor_output.is_some(),
        }
        .into();

        let mut top_row = widget::Row::new()
            .spacing(10)
            .align_y(Alignment::Center)
            .push(layer_btn(
                if self.grid_drawer_open { "Hide Gallery" } else { "+ Add Widget" },
                self.grid_drawer_open,
                Message::GridToggleDrawer,
            ))
            .push(text::caption(format!("Gap {gap}px")))
            .push(button::standard("-").on_press(Message::StackSetGap(-2)))
            .push(button::standard("+").on_press(Message::StackSetGap(2)))
            .push(text::caption("Default:"))
            .push(layer_btn(
                "Background",
                self.prefs.desktop_layer == WidgetLayer::Bottom,
                Message::StackSetDefaultLayer(WidgetLayer::Bottom),
            ))
            .push(layer_btn(
                "Top",
                self.prefs.desktop_layer == WidgetLayer::Top,
                Message::StackSetDefaultLayer(WidgetLayer::Top),
            ))
            .push(layer_btn(
                "Overlay",
                self.prefs.desktop_layer == WidgetLayer::Overlay,
                Message::StackSetDefaultLayer(WidgetLayer::Overlay),
            ));

        let primary = self.primary_output_name();
        let active_ed_out = self.editor_output.as_deref().or(primary.as_deref());
        if self.desktop_outputs.len() > 1 {
            top_row = top_row.push(text::caption("Monitor:"));
            for entry in &self.desktop_outputs {
                top_row = top_row.push(layer_btn(
                    &entry.name,
                    active_ed_out == Some(entry.name.as_str()),
                    Message::EditorSelectOutput(Some(entry.name.clone())),
                ));
            }
        }

        let top_pill = hud_pill(top_row.push(button::suggested("Done").on_press(Message::GridClose)))
            .padding([8, 14]);

        let drawer: Option<Element<'_, Message>> = self.grid_drawer_open.then(|| {
            let mut list = widget::Column::new().spacing(8);
            let mut sections: Vec<Section> = Section::ALL.to_vec();
            for sc in &self.prefs.scripts {
                sections.push(Section::Script(sc.id));
            }
            for sec in sections {
                let pinned = self
                    .prefs
                    .is_pinned_on_resolved(sec, active_ed_out, primary.as_deref());
                let action: Element<'_, Message> = if pinned {
                    button::destructive("Unpin").on_press(Message::StackUnpin(None, sec)).into()
                } else {
                    button::suggested("Pin").on_press(Message::StackPin(sec)).into()
                };
                list = list.push(
                    container(
                        widget::Row::new()
                            .spacing(10)
                            .align_y(Alignment::Center)
                            .push(icon::icon(crate::settings::section_icon_handle(sec)).size(18))
                            .push(text::body(self.widget_title(sec)).width(Length::Fill))
                            .push(action),
                    )
                    .padding([8, 10])
                    .class(theme::Container::Card),
                );
            }
            hud_pill(
                widget::Column::new()
                    .spacing(10)
                    .push(
                        widget::Row::new()
                            .align_y(Alignment::Center)
                            .push(text::heading("Widget Gallery").width(Length::Fill))
                            .push(button::text("Close").on_press(Message::GridToggleDrawer)),
                    )
                    .push(widget::scrollable(list).height(Length::Fill)),
            )
            .width(Length::Fixed(300.0))
            .height(Length::Fill)
            .padding(14)
            .into()
        });

        let active_stack = self
            .selected_stack
            .and_then(|id| self.prefs.desktop_stacks.iter().find(|s| s.id == id));

        let bottom_pill: Element<'_, Message> = if let Some(s) = active_stack {
            let sid = s.id;
            let eff = self.prefs.stack_layer(s);
            let card_controls = self.selected_card.filter(|c| s.cards.contains(c)).map(|sec| {
                let hidden = self.prefs.hidden_in_popup(sec);
                let panel_on = !self.prefs.hidden_on_panel(sec);
                widget::Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(text::caption("|"))
                    .push(text::body(self.widget_title(sec)))
                    .push(layer_btn(
                        if hidden { "Desktop only" } else { "Desktop + Popup" },
                        hidden,
                        Message::StackTogglePopup(sec),
                    ))
                    .push_maybe((hidden && sec.has_panel_info()).then(|| {
                        layer_btn(
                            if panel_on { "Panel info: ON" } else { "Panel info: OFF" },
                            panel_on,
                            Message::StackTogglePanelInfo(sec),
                        )
                    }))
                    .push(button::destructive("Unpin").on_press(Message::StackUnpin(Some(sid), sec)))
            });

            hud_pill(
                widget::Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(text::heading(format!("Stack #{sid}")))
                    .push(button::standard("Left").on_press(Message::StackSnapEdge(sid, false)))
                    .push(button::standard("Right").on_press(Message::StackSnapEdge(sid, true)))
                    .push_maybe((self.desktop_outputs.len() > 1).then(|| {
                        let resolved = s.output.as_deref().or(primary.as_deref());
                        let choices: Vec<&str> = self.desktop_outputs.iter().map(|o| o.name.as_str()).collect();
                        let next_out = resolved
                            .and_then(|cur| choices.iter().position(|c| *c == cur))
                            .map(|i| choices[(i + 1) % choices.len()].to_string())
                            .or_else(|| choices.first().map(|s| (*s).to_string()));
                        let label = format!("Monitor: {}", resolved.unwrap_or("Display"));
                        button::standard(label).on_press(Message::StackSetOutput(sid, next_out))
                    }))
                    .push(layer_btn("Default", s.layer.is_none(), Message::StackSetLayer(sid, None)))
                    .push(layer_btn(
                        "Background",
                        s.layer == Some(WidgetLayer::Bottom),
                        Message::StackSetLayer(sid, Some(WidgetLayer::Bottom)),
                    ))
                    .push(layer_btn(
                        "Top",
                        s.layer == Some(WidgetLayer::Top),
                        Message::StackSetLayer(sid, Some(WidgetLayer::Top)),
                    ))
                    .push(layer_btn(
                        "Overlay",
                        s.layer == Some(WidgetLayer::Overlay),
                        Message::StackSetLayer(sid, Some(WidgetLayer::Overlay)),
                    ))
                    .push_maybe((eff != WidgetLayer::Bottom).then(|| {
                        layer_btn(
                            if s.click_through { "Click-through: ON" } else { "Click-through: OFF" },
                            s.click_through,
                            Message::StackToggleClickThrough(sid),
                        )
                    }))
                    .push_maybe(card_controls),
            )
            .padding([8, 14])
            .into()
        } else {
            hud_pill(text::caption(
                "Drag stack header to move · Drag right edge to resize width · Drag a card to reorder or drop onto empty desktop for a new stack",
            ))
            .padding([8, 14])
            .into()
        };

        let hud = widget::Column::new()
            .spacing(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(iced::Padding {
                top: (insets.top + 14) as f32,
                bottom: (insets.bottom + 14) as f32,
                left: (insets.left + 14) as f32,
                right: (insets.right + 14) as f32,
            })
            .push(container(top_pill).center_x(Length::Fill))
            .push(
                widget::Row::new()
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .push_maybe(drawer),
            )
            .push(container(bottom_pill).center_x(Length::Fill));

        iced::widget::stack![board, hud]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

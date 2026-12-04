// SPDX-License-Identifier: GPL-3.0-only

//! Content drawn moved, its place in the layout kept.
//!
//! The cards rising into place as the popup opens were pushed down with
//! padding, which made the popup taller on every frame: the window was
//! resized (a new buffer, drawn whole) sixty times a second, lagged behind
//! its content, and a scrollbar showed meanwhile. Moved only where drawn,
//! the popup keeps its size.

use cosmic::iced::{
    Event, Length, Rectangle, Size, Vector,
    advanced::{
        Clipboard, Layout, Shell, layout, mouse, overlay, renderer,
        widget::{Operation, Tree, Widget, tree},
    },
};

pub struct Shift<'a, Message, Theme, Renderer> {
    content: cosmic::iced::Element<'a, Message, Theme, Renderer>,
    by: Vector,
}

/// `content`, drawn `down` pixels lower.
pub fn shift<'a, Message, Theme, Renderer>(
    content: impl Into<cosmic::iced::Element<'a, Message, Theme, Renderer>>,
    down: f32,
) -> Shift<'a, Message, Theme, Renderer> {
    moved(content, Vector::new(0.0, down))
}

/// `content`, drawn `by` away from its place.
pub fn moved<'a, Message, Theme, Renderer>(
    content: impl Into<cosmic::iced::Element<'a, Message, Theme, Renderer>>,
    by: Vector,
) -> Shift<'a, Message, Theme, Renderer> {
    Shift { content: content.into(), by }
}

impl<Message, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer> for Shift<'_, Message, Theme, Renderer> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let by = self.by;
        // What's under the pointer, as the content sees it.
        let cursor = match cursor {
            mouse::Cursor::Available(at) => mouse::Cursor::Available(at - by),
            other => other,
        };
        renderer.with_translation(by, |renderer| {
            self.content.as_widget().draw(tree, renderer, theme, style, layout, cursor, &(*viewport - by));
        });
    }

    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&mut self, tree: &mut Tree) {
        self.content.as_widget_mut().diff(tree);
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(tree, layout, renderer, operation);
    }

    // Input as if in place: it moves for a moment only.
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // Input as if in place, but the frost behind goes where it's drawn.
        crate::frost::moved(self.by, || {
            self.content.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        });
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(tree, layout, renderer, viewport, translation + self.by)
    }

    fn drag_destinations(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        dnd_rectangles: &mut cosmic::iced::advanced::clipboard::DndDestinationRectangles,
    ) {
        self.content.as_widget().drag_destinations(tree, layout, renderer, dnd_rectangles);
    }
}

impl<'a, Message: 'a, Theme: 'a, Renderer: renderer::Renderer + 'a> From<Shift<'a, Message, Theme, Renderer>>
    for cosmic::iced::Element<'a, Message, Theme, Renderer>
{
    fn from(shift: Shift<'a, Message, Theme, Renderer>) -> Self {
        Self::new(shift)
    }
}

/// Content's room in the layout and nothing else: not drawn, not pressed.
/// What's being read stands in a card the size of the one before it, so
/// the cards below don't jump up and back.
pub struct Room<'a, Message, Theme, Renderer>(cosmic::iced::Element<'a, Message, Theme, Renderer>);

pub fn room<'a, Message, Theme, Renderer>(
    content: impl Into<cosmic::iced::Element<'a, Message, Theme, Renderer>>,
) -> Room<'a, Message, Theme, Renderer> {
    Room(content.into())
}

impl<Message, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer> for Room<'_, Message, Theme, Renderer> {
    fn size(&self) -> Size<Length> {
        self.0.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.0.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.0.as_widget_mut().layout(tree, renderer, limits)
    }

    fn draw(&self, _: &Tree, _: &mut Renderer, _: &Theme, _: &renderer::Style, _: Layout<'_>, _: mouse::Cursor, _: &Rectangle) {}

    fn tag(&self) -> tree::Tag {
        self.0.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.0.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.0.as_widget().children()
    }

    fn diff(&mut self, tree: &mut Tree) {
        self.0.as_widget_mut().diff(tree);
    }
}

crate::frost::element!(Room);
